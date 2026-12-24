//! 帧编排：端到端的 GPU 驱动渲染管线。
//!
//! 单次 [`Renderer::render`] 调用按顺序执行：
//!
//! ```text
//! CPU：在瞬态环中线性分配、对场景哈希/差分并构建补丁
//!  1. upload      ：宿主写入瞬态环，补丁描述目标地址
//!  2. scatter     ：计算着色器将补丁拷贝到持久化池
//!  3. cull        ：计算着色器执行视口剔除并生成 64 位排序键
//!  4. sort        ：对 (key, index) 执行 8 趟稳定 LSD 基数排序
//!  5. indirect    ：计算着色器将连续同前缀键压缩为间接绘制命令
//!  6. opaque core ：由前向后的纯深度预 Pass，构建 Hi-Z 深度遮挡
//!  7. uber pass   ：单次 MDI 绘制（由后向前），Early-Z 剔除被遮挡片元
//! ```
//!
//! CPU 每帧仅处理 O(变更节点数)；O(可见图元数) 的工作全部在 GPU 完成。
//! 仅移动相机的帧上传 **0 字节**——测试 `camera_only_frame_uploads_nothing` 对此进行了断言。

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::Arc;

use ash::vk;

use crate::atlas::AtlasKind;
use crate::backdrop_blur::{
    BackdropBlurPipeline, backdrop_overlay_split_tiers, capped_blur_output_extent_with_limit,
};
use crate::bc7_atlas::Bc7AtlasManager;
use crate::custom_pass::{
    CustomViewportPass, ViewportId, ViewportReadback, ViewportRenderPassDesc,
};
use crate::custom_viewport::CustomViewportManager;
use crate::data::{
    BlendMode, CLIP_NONE, FramePushConstants, GpuClipNode, GpuCompareDiffParams,
    GpuInspectorParams, GpuPayload, GpuPrimitiveInstance, GpuScatterPatch, GpuTransform, PassLayer,
    PrimType, PushConstants,
};
use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, CompressedTextureCapabilities, FrameSync, Gpu, GpuError, MemoryKind};
use crate::exploded_plan::ExplodedFramePlan;
use crate::external_texture::ExternalTextureManager;
use crate::inspector::ExternalHeapCache;
pub use crate::memory_ledger::{GpuMemoryLedger, GpuMemoryWatermark};
use crate::pipeline::{
    COLOR_FORMAT, DEPTH_FORMAT, ExternalTextureSlots, GraphicsPipelineSet, Pipelines,
};
use crate::pool::{PersistentPool, PoolHandle};
pub use crate::readback_job::TextureReadbackJob;
use crate::ring::TransientRing;
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};
use crate::tile_atlas::{TileAtlasConfig, TileAtlasLayout, TileAtlasManager};
use crate::tlsf::TlsfTopologySnapshot;
use crate::upload_plan::{UploadGeneration, UploadPlan};

pub use crate::backdrop_blur::{
    BackdropBlurPyramidKey, BackdropBlurStats, BackdropPyramidGroup, BackdropRequest,
    MAX_BACKDROP_TIERS, TierBackdropPyramidPlan, plan_frame_backdrop_stats,
    plan_tier_backdrop_pyramids,
};
pub use crate::external_texture::{ExternalTextureFormat, ManagedExternalTextureDesc};

/// 完整 64 位键所需的基数位趟数（每趟 8 位）。
const RADIX_PASSES: u32 = 8;
/// 每个基数排序块的元素数；必须与排序着色器中的 `BLOCK` 一致。
const RADIX_BLOCK: u32 = 256;
/// 启动期排序/索引缓冲的轻量初始图元容量（32K 图元），超限时按 2 的幂次动态倍增扩容。
const INITIAL_CAPACITY_PRIMITIVES: u32 = 32_768;
/// 运行期排序/索引缓冲允许动态扩容的图元上限（1M 图元）。
const MAX_CAPACITY_PRIMITIVES: u32 = 1 << 20;
/// 运行期持久化显存池允许动态扩容的字节上限（128 MiB）。
const MAX_POOL_CAPACITY_BYTES: u64 = 128 << 20;
/// 回读暂存缓冲区的轻量启动初始容量（256 KiB）。
const INITIAL_STAGING_BYTES: u64 = 256 << 10;
/// 每个图层 Pass 允许的间接绘制批次上限。
pub const MAX_DRAW_RUNS: u32 = 16;
/// 单帧内允许的 `cull → sort → indirect` 多 Pass 独立计数器切片上限（覆盖 Canvas + 多段 Backdrop + Overlay）。
pub(crate) const MAX_PASSES_PER_FRAME: usize = 8;

/// 将毛玻璃背板正 `split_z` 切点与预浮层 ROI 捕获截断深度 `roi_cutoff` 去重升序归并。
///
/// 最坏单帧 Pass 数：`Canvas(1) + Tiers(4) + Cutoff(1) + Top(1) = 7 <= MAX_PASSES_PER_FRAME(8)`。
#[must_use]
pub(crate) fn merge_z_split_points(
    backdrop_tiers: &[u16],
    roi_cutoff: Option<u16>,
) -> ([u16; MAX_BACKDROP_TIERS + 1], usize) {
    let mut points = [0u16; MAX_BACKDROP_TIERS + 1];
    let mut count = 0usize;
    for &z in backdrop_tiers.iter().take(MAX_BACKDROP_TIERS) {
        if z > 0 && !points[..count].contains(&z) {
            points[count] = z;
            count += 1;
        }
    }
    if let Some(cutoff) = roi_cutoff.filter(|&z| z > 0)
        && !points[..count].contains(&cutoff)
        && count < points.len()
    {
        points[count] = cutoff;
        count += 1;
    }
    points[..count].sort_unstable();
    (points, count)
}
/// 写入命令缓冲区的阶段时间戳标记数量。
/// 瞬态上传环按需扩容的绝对总字节上限（256 MiB），防止异常场景无限占用宿主可见显存。
const MAX_TRANSIENT_RING_BYTES: u64 = 256 << 20;

/// 计算满足单帧槽位 `needed_slot_bytes` 的新瞬态环总字节容量（256B 对齐、按 2 的幂增长）。
///
/// 若超过 [`MAX_TRANSIENT_RING_BYTES`] 或 `u32::MAX` 则返回 `None`。
fn compute_grown_ring_total_bytes(
    current_slot_bytes: u32,
    needed_slot_bytes: usize,
    frames_in_flight: u32,
) -> Option<u32> {
    if frames_in_flight == 0 {
        return None;
    }
    let needed = u64::try_from(needed_slot_bytes).ok()?;
    let aligned_need = align_up(needed.max(256), 256);
    let max_slot =
        (MAX_TRANSIENT_RING_BYTES.min(u64::from(u32::MAX))) / u64::from(frames_in_flight);
    let max_slot_aligned = max_slot & !255;
    if aligned_need > max_slot_aligned {
        return None;
    }
    let min_slot = u64::from(current_slot_bytes)
        .saturating_mul(2)
        .max(aligned_need);
    let grown_slot = min_slot
        .checked_next_power_of_two()
        .map_or(max_slot_aligned, |v| align_up(v, 256).min(max_slot_aligned));
    let final_slot = grown_slot.max(aligned_need);
    let total = final_slot.checked_mul(u64::from(frames_in_flight))?;
    u32::try_from(total).ok()
}

/// 单帧槽位挂起的捕获上下文（等待对应围栏退役后拼装 `FrameCaptureResult`）。
#[derive(Debug)]
struct PendingSlotCapture {
    mode: crate::capture::CaptureMode,
    frame_index: u64,
    epoch: crate::capture::DualLayerEpoch,
    viewport_extent: (u32, u32),
    used_swapchain_mirror: bool,
    rt_collector: crate::capture::FrameRtCollector,
    frozen_scene: Option<crate::capture::FrozenSceneData>,
}

/// 离屏渲染目标（颜色 + 深度）。
#[derive(Debug)]
pub struct RenderTarget {
    pub width: u32,
    pub height: u32,
    pub color: vk::Image,
    color_memory: vk::DeviceMemory,
    pub color_view: vk::ImageView,
    color_allocation_bytes: u64,
    pub depth: vk::Image,
    depth_memory: vk::DeviceMemory,
    pub depth_view: vk::ImageView,
    depth_allocation_bytes: u64,
    layout: vk::ImageLayout,
}

/// 单个图层 Pass 的相机状态。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Camera {
    pub chunk: [i32; 2],
    pub local: [f32; 2],
    pub zoom: f32,
    pub dpi_scale: f32,
}

impl Camera {
    /// 静态 UI 图层的相机。
    ///
    /// 约定：`local`/`chunk` 表示映射到视口**中心**的世界坐标点，因此 UI 相机
    /// 位于逻辑坐标 `viewport_size / (2 · dpi_scale)`，画布相机位于 `canvas_centre`。
    /// 这使同一套着色器公式无需分支即可同时服务可平移画布与静态面板。
    #[must_use]
    pub fn ui(viewport: (f32, f32), dpi_scale: f32) -> Self {
        let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale
        } else {
            1.0
        };
        let vw = if viewport.0.is_finite() {
            viewport.0
        } else {
            0.0
        };
        let vh = if viewport.1.is_finite() {
            viewport.1
        } else {
            0.0
        };
        Self {
            chunk: [0, 0],
            local: [vw * 0.5 / scale, vh * 0.5 / scale],
            zoom: 1.0,
            dpi_scale: scale,
        }
    }

    /// 对准指定画布世界坐标中心的相机。
    #[must_use]
    pub fn canvas(chunk: [i32; 2], local: [f32; 2], zoom: f32, dpi_scale: f32) -> Self {
        Self {
            chunk,
            local,
            zoom,
            dpi_scale,
        }
    }
}

/// 向上对齐至 `align` 的整数倍（用于满足存储缓冲与非一致显存刷写对齐要求）。
#[inline]
/// 清理模糊裁剪 UV 矩形中的非有限值与越界坐标，退化时回落至全幅 `[0.0, 0.0, 1.0, 1.0]`。
fn sanitize_blur_uv_rect(uv_rect: [f32; 4]) -> [f32; 4] {
    if !uv_rect.iter().all(|v| v.is_finite()) {
        return crate::texture_blur::TextureBlurSourceKey::FULL_UV_RECT;
    }
    let left = uv_rect[0].clamp(0.0, 1.0);
    let top = uv_rect[1].clamp(0.0, 1.0);
    let right = (uv_rect[0] + uv_rect[2]).clamp(0.0, 1.0);
    let bottom = (uv_rect[1] + uv_rect[3]).clamp(0.0, 1.0);
    if right <= left || bottom <= top {
        return crate::texture_blur::TextureBlurSourceKey::FULL_UV_RECT;
    }
    [left, top, right - left, bottom - top]
}

pub(crate) const fn align_up(value: u64, align: u64) -> u64 {
    let a = if align == 0 { 1 } else { align };
    let rem = value % a;
    if rem == 0 {
        value
    } else {
        value.saturating_add(a - rem)
    }
}

/// 按在飞帧槽位切分的关键 CPU/GPU 缓冲步长布局。
///
/// 在 `frames_in_flight >= 2` 时，帧 `N+1` 的 CPU 写入（`patches`）与 GPU 计算/光栅化
/// （`keys`/`idx`/`sort_scratch`/`commands`/`counters`）严格落在各自槽位区间内，
/// 彻底消除跨帧写读踩踏。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameBufferSlices {
    pub frame_count: usize,
    pub keys_stride: u64,
    pub idx_stride: u64,
    pub sort_scratch_stride: u64,
    pub commands_stride: u64,
    /// 单个 Pass 计数器切片步长（至少 64B 并按 `host_align` 对齐）。
    pub counter_pass_stride: u64,
    /// 单帧全部 Pass 计数器总步长（`counter_pass_stride * MAX_PASSES_PER_FRAME`）。
    pub counters_stride: u64,
    pub patches_stride: u64,
}

impl FrameBufferSlices {
    /// 按设备存储缓冲偏移对齐与非一致内存刷写粒度计算各缓冲的单帧切片步长。
    #[must_use]
    pub(crate) const fn new(
        frame_count: usize,
        max_primitives: u64,
        radix_blocks: u64,
        max_draw_runs: u32,
        storage_align: u64,
        non_coherent_align: u64,
    ) -> Self {
        let frame_count = if frame_count == 0 { 1 } else { frame_count };
        let device_align = if storage_align > 64 {
            storage_align
        } else {
            64
        };
        let host_align = if non_coherent_align > device_align {
            non_coherent_align
        } else {
            device_align
        };
        let counter_pass_stride = align_up(64, host_align);
        Self {
            frame_count,
            keys_stride: align_up(max_primitives * 8, device_align),
            idx_stride: align_up(max_primitives * 4, device_align),
            sort_scratch_stride: align_up(
                radix_blocks * (RADIX_BLOCK as u64) * 4 * 2,
                device_align,
            ),
            commands_stride: align_up((max_draw_runs as u64) * 16, device_align),
            counter_pass_stride,
            counters_stride: counter_pass_stride * (MAX_PASSES_PER_FRAME as u64),
            patches_stride: align_up(64 * 1024 * 16, host_align),
        }
    }

    #[inline]
    pub(crate) const fn total_keys(&self) -> u64 {
        self.keys_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn total_idx(&self) -> u64 {
        self.idx_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn total_sort_scratch(&self) -> u64 {
        self.sort_scratch_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn total_commands(&self) -> u64 {
        self.commands_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn total_counters(&self) -> u64 {
        self.counters_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn total_patches(&self) -> u64 {
        self.patches_stride * (self.frame_count as u64)
    }

    #[inline]
    pub(crate) const fn keys_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.keys_stride
    }

    #[inline]
    pub(crate) const fn idx_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.idx_stride
    }

    #[inline]
    pub(crate) const fn sort_scratch_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.sort_scratch_stride
    }

    #[inline]
    pub(crate) const fn commands_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.commands_stride
    }

    #[inline]
    pub(crate) const fn counters_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.counters_stride
    }

    /// 计算指定帧槽位与 Pass 下标对应的独立 64B 计数器缓冲字节偏移。
    #[inline]
    pub(crate) const fn counters_pass_offset(&self, slot: usize, pass_index: usize) -> u64 {
        let clamped_pass = if pass_index < MAX_PASSES_PER_FRAME {
            pass_index
        } else {
            MAX_PASSES_PER_FRAME - 1
        };
        self.counters_offset(slot) + (clamped_pass as u64) * self.counter_pass_stride
    }

    #[inline]
    pub(crate) const fn patches_offset(&self, slot: usize) -> u64 {
        ((slot % self.frame_count) as u64) * self.patches_stride
    }
}

/// 计算共享深度附件的图像用途标志。
///
/// 默认仅包含 `DEPTH_STENCIL_ATTACHMENT | TRANSFER_DST`；仅在 DevTools `Inspect` 激活需要
/// 深度快照时追加 `TRANSFER_SRC`（ADR-0083 / ADR-0116 按需修订）。
#[must_use]
const fn depth_attachment_usage(supports_transfer_src: bool) -> vk::ImageUsageFlags {
    let mut usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT.as_raw()
        | vk::ImageUsageFlags::TRANSFER_DST.as_raw();
    if supports_transfer_src {
        usage |= vk::ImageUsageFlags::TRANSFER_SRC.as_raw();
    }
    vk::ImageUsageFlags::from_raw(usage)
}

/// 渲染器持有的单实例共享 `D32_SFLOAT` 深度附件图像与视图。
///
/// 普通 2D 帧通过帧初深度屏障同步跨帧访问，无需为每个在飞帧槽位重复分配；
/// 默认不附带 `TRANSFER_SRC`，仅在 DevTools `Inspect` 激活需要深度快照时按需重建切换。
#[derive(Debug)]
struct DepthAttachment {
    image: vk::Image,
    alloc_handle: crate::suballocator::SubAllocation<vk::DeviceMemory>,
    view: vk::ImageView,
    alloc: (u32, u32),
    allocation_bytes: u64,
    supports_transfer_src: bool,
}

impl DepthAttachment {
    fn new(
        gpu: &Gpu,
        width: u32,
        height: u32,
        supports_transfer_src: bool,
    ) -> Result<Self, GpuError> {
        let alloc_w = width.max(1);
        let alloc_h = height.max(1);
        let device = &gpu.device;
        let usage = depth_attachment_usage(supports_transfer_src);
        // SAFETY: 创建自有深度图像、经块式显存子分配器申请显存并创建视图，所有权移交调用方。
        unsafe {
            let image = device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(DEPTH_FORMAT)
                    .extent(vk::Extent3D {
                        width: alloc_w,
                        height: alloc_h,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(usage)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )?;
            let requirements = device.get_image_memory_requirements(image);
            let Some(type_index) = gpu
                .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
            else {
                device.destroy_image(image, None);
                return Err(GpuError::Allocation("no device-local memory".into()));
            };
            let alloc_handle = match gpu.allocate_image_memory(requirements, type_index) {
                Ok(a) => a,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(err);
                }
            };
            if let Err(err) =
                device.bind_image_memory(image, alloc_handle.memory, alloc_handle.offset)
            {
                device.destroy_image(image, None);
                gpu.free_suballocation(alloc_handle);
                return Err(GpuError::from(err));
            }
            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(DEPTH_FORMAT)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::DEPTH)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(view) => view,
                Err(err) => {
                    device.destroy_image(image, None);
                    gpu.free_suballocation(alloc_handle);
                    return Err(GpuError::from(err));
                }
            };
            Ok(Self {
                image,
                alloc_handle,
                view,
                alloc: (alloc_w, alloc_h),
                allocation_bytes: requirements.size,
                supports_transfer_src,
            })
        }
    }

    /// # Safety
    /// 设备必须处于空闲状态。
    unsafe fn destroy(&self, gpu: &Gpu) {
        let device = &gpu.device;
        device.destroy_image_view(self.view, None);
        device.destroy_image(self.image, None);
        gpu.free_suballocation(self.alloc_handle);
    }
}

/// 判定透明预乘合成窗口是否需要启用条件化 sRGB-Premul Resolve Pass。
///
/// 仅当设备支持 `independentBlend`、`clear_alpha < 1.0` 且
/// `composite_alpha == CompositeAlphaMode::PreMultiplied` 时返回 `true`；
/// 不透明窗口、不支持 `PRE_MULTIPLIED` 的平台或缺少 `independentBlend` 特性的设备自动绕过，
/// 避免多附件独立混合状态违反 `VUID-VkPipelineColorBlendStateCreateInfo-pAttachments-00605`。
#[must_use]
pub fn should_enable_srgb_premul_resolve(
    clear_alpha: f32,
    composite_alpha: crate::swapchain::CompositeAlphaMode,
    independent_blend: bool,
) -> bool {
    independent_blend
        && clear_alpha < 1.0
        && composite_alpha == crate::swapchain::CompositeAlphaMode::PreMultiplied
}

/// 渲染器执行单个图层 Pass 所需的全部输入数据。
#[derive(Debug)]
pub struct SceneUpload<'a> {
    pub primitives: &'a [GpuPrimitiveInstance],
    pub transforms: &'a [GpuTransform],
    pub clips: &'a [GpuClipNode],
    pub payloads: &'a [GpuPayload],
    /// 当四个数组任意一项变更时由调用方递增。版本号相同时完全跳过上传（使平移零开销）。
    pub generation: u64,
    pub camera: Camera,
    /// 64 位排序键的前缀：`(layer << 56) | (barrier << 40) | (variant << 36)`。
    pub key_prefix: u64,
    /// 自上次上传以来发生变更的图元索引区间。
    ///
    /// 空切片表示“全量上传”；非空切片表示“仅这些图元变更”：渲染器跳过其余场景，
    /// 仅将这些切片以补丁形式写入持久化池，使悬停或滑块拖拽仅消耗数字节上传。
    ///
    /// 区间为半开图元索引。变换、裁剪与载荷不会在此路径重传。
    pub dirty_ranges: &'a [(u32, u32)],
    /// 标记图元池未变但轻量级辅助表已变更，可在局部更新路径中单独暂存而无需全量上传。
    pub aux_changed: bool,
    /// 在主 Pass 之后、呈现之前合成的毛玻璃背景区域。
    pub backdrops: &'a [BackdropRequest],
    /// 可选画布通道相机（当 `canvas_primitive_count > 0` 时，先使用该相机绘制
    /// `primitives[0..canvas_primitive_count]` 至 `PassLayer::Canvas`，再以 `LOAD` 模式
    /// 使用 `camera` 绘制剩余 `primitives[canvas_primitive_count..]`）。
    /// 为 `None` 时回退使用 `camera`。
    pub canvas_camera: Option<Camera>,
    /// 归属 `PassLayer::Canvas` 的前导图元数量（须位于 `primitives` 切片头部）。
    pub canvas_primitive_count: u32,
}

impl Default for SceneUpload<'_> {
    fn default() -> Self {
        Self {
            primitives: &[],
            transforms: &[],
            clips: &[],
            payloads: &[],
            generation: 0,
            camera: Camera::ui((128.0, 128.0), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: false,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        }
    }
}

/// 逐帧统计计数器，供调试覆盖层展示及 KPI 测试断言。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub submitted: u32,
    pub visible: u32,
    /// 兼容口径：退役回读后更新为 GPU 累计间接绘制批次数，未回读前为 CPU 录制绘制调用数。
    pub draw_calls: u32,
    /// CPU 侧本帧录制的图形绘制调用次数（主 Pass 间接绘制命令 + 毛玻璃合成绘制），不会被 GPU 回读覆写。
    pub recorded_draw_calls: u32,
    /// GPU 侧 `indirect.comp` 生成的跨 Pass 累计间接绘制批次数（退役回读后更新）。
    pub indirect_draw_runs: u32,
    /// 本帧执行的 `cull → sort → indirect` Pass 次数。
    pub render_passes: u32,
    pub patches: u32,
    pub bytes_uploaded: u32,
    pub sort_dispatches: u32,
    pub compute_dispatches: u32,
}

impl FrameStats {
    /// 主 Pass 发出的间接绘制批次数，KPI 红线为 `<= 4`。
    #[must_use]
    pub const fn mdi_draw_calls(&self) -> u32 {
        if self.indirect_draw_runs > 0 {
            self.indirect_draw_runs
        } else {
            self.draw_calls
        }
    }
}

/// 为单个渲染器分配独立的图形命令池与逐帧同步原语。
fn create_renderer_frames(gpu: &Gpu) -> Result<(vk::CommandPool, Vec<FrameSync>), GpuError> {
    // SAFETY: 仅在有效设备上创建命令池、命令缓冲区与围栏；若中途失败会完整清理已创建句柄。
    unsafe {
        let command_pool = gpu
            .device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(gpu.families.graphics)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(GpuError::from)?;
        let frame_count = gpu.frames_in_flight().max(1);
        let cmd_buffers = match gpu.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(frame_count),
        ) {
            Ok(cmds) => cmds,
            Err(err) => {
                gpu.device.destroy_command_pool(command_pool, None);
                return Err(GpuError::from(err));
            }
        };
        let mut frames: Vec<FrameSync> = Vec::with_capacity(frame_count as usize);
        for cmd in cmd_buffers {
            let in_flight = match gpu.device.create_fence(
                &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                None,
            ) {
                Ok(fence) => fence,
                Err(err) => {
                    for created in &frames {
                        gpu.device.destroy_fence(created.in_flight, None);
                    }
                    gpu.device.destroy_command_pool(command_pool, None);
                    return Err(GpuError::from(err));
                }
            };
            frames.push(FrameSync {
                in_flight,
                command_buffer: cmd,
                timeline_value: 0,
            });
        }
        Ok((command_pool, frames))
    }
}

/// 渲染器主体：管理设备资源与帧执行调度。
pub struct Renderer {
    pub gpu: Arc<Gpu>,
    /// 本渲染器独占的图形命令池，避免多渲染器共享 `Arc<Gpu>` 时并发访问同一命令池。
    command_pool: vk::CommandPool,
    /// 本渲染器独占的逐帧同步原语（每在飞帧一份围栏与命令缓冲区）。
    frames: Vec<FrameSync>,
    pub pipelines: Pipelines,
    /// 离屏渲染目标（窗口模式下保持 `None` 懒分配，仅无头 `render()` / `read_pixels()` 时按需创建）。
    pub target: Option<RenderTarget>,
    /// 逻辑离屏渲染目标尺寸（在 `target` 尚未懒分配时仍保留期望宽高）。
    target_extent: (u32, u32),
    pool: PersistentPool,
    pool_buffer: Buffer,
    ring: TransientRing,
    ring_buffer: Buffer,
    ring_tracker: AdaptiveStagingTracker,
    lut_buffer: Buffer,
    /// 单个主题 LUT 槽位的字节步长（按存储缓冲偏移与非一致原子尺寸对齐，至少 4096 字节）。
    lut_stride: u64,
    /// CPU 侧暂存的最新 4 KiB 主题 LUT 表项，待目标帧槽位围栏退役后再刷入 GPU，避免在途竞争。
    lut_entries: [[u16; 4]; 512],
    /// 主题 LUT 写入代次；每次调用 `write_theme` 递增。
    lut_generation: u64,
    /// 各在飞帧槽位已刷入的 LUT 代次，用于跳过静态帧的重复刷写。
    lut_slot_generations: Vec<u64>,
    /// 副不透明主题 LUT 按在飞帧槽位隔离的宿主可见 BDA 缓冲（仅在透明窗口启用双 LUT 时懒分配）。
    opaque_lut_buffer: Option<Buffer>,
    /// CPU 侧暂存的最新 4 KiB 不透明副主题 LUT 表项（`None` 表示未启用双 LUT）。
    opaque_lut_entries: Option<Box<[[u16; 4]; 512]>>,
    /// 副不透明主题 LUT 写入代次；每次更新或清除递增。
    opaque_lut_generation: u64,
    /// 各在飞帧槽位已刷入的副不透明 LUT 代次。
    opaque_lut_slot_generations: Vec<u64>,
    /// 扩展检视参数按在飞帧槽位隔离的宿主可见 BDA 缓冲（懒分配并支持动态扩容）。
    inspector_params_buffer: Option<Buffer>,
    /// 单个扩展检视参数槽位的对齐字节步长。
    inspector_params_slot_stride: u64,
    /// CPU 侧暂存的当前帧扩展检视参数列表（索引与 `GpuPayload::_reserved[1]` 一一对应）。
    inspector_params_entries: Vec<GpuInspectorParams>,
    /// 扩展检视参数写入代次；每次更新递增。
    inspector_params_generation: u64,
    /// 各在飞帧槽位已刷入的扩展检视参数代次。
    inspector_params_slot_generations: Vec<u64>,
    /// 双纹理对比差值参数按在飞帧槽位隔离的宿主可见 BDA 缓冲（懒分配并支持动态扩容）。
    compare_diff_params_buffer: Option<Buffer>,
    /// 单个双纹理对比差值参数槽位的对齐字节步长。
    compare_diff_params_slot_stride: u64,
    /// CPU 侧暂存的当前帧双纹理对比差值参数列表（索引与 `GpuPayload::_reserved[2]` 一一对应）。
    compare_diff_params_entries: Vec<GpuCompareDiffParams>,
    /// 双纹理对比差值参数写入代次；每次更新递增。
    compare_diff_params_generation: u64,
    /// 各在飞帧槽位已刷入的双纹理对比差值参数代次。
    compare_diff_params_slot_generations: Vec<u64>,
    /// 按 `frames_in_flight` 隔离的 128 槽动态 GPU 时间戳查询池（ADR-0116）。
    timing: Option<crate::timing::DynamicTimestampPool>,
    /// 是否开启极轻量常驻 GPU 计时模式（仅记录帧起止与纹理模糊 Pass 起止）。
    lightweight_timing_enabled: bool,
    /// 常驻观测模式（`Off` / `TimingOnly` / `Inspect`）。
    capture_mode: crate::capture::CaptureMode,
    /// 单帧一次性武装的抓帧模式（消费一帧后自动回归 `capture_mode`）。
    one_shot_capture_mode: Option<crate::capture::CaptureMode>,
    /// 当前帧实际生效的观测模式（仅在 `render` / `record_frame` 期间有效）。
    active_frame_capture_mode: crate::capture::CaptureMode,
    /// 当前窗口对应的双层 `(device_epoch, surface_epoch)` 令牌。
    capture_epoch: crate::capture::DualLayerEpoch,
    /// 懒分配的 4 KiB/槽位 `HostVisible` Indirect 256B 异步回读缓冲（`Off` 态零分配）。
    indirect_readback_buffer: Option<Buffer>,
    /// 单个在飞帧槽位在 `indirect_readback_buffer` 中的字节步长。
    indirect_readback_slot_stride: u64,
    /// 各在飞帧槽位挂起的捕获上下文。
    slot_captures: Vec<Option<PendingSlotCapture>>,
    /// 最近一次已完成退役并装配好的单帧捕获交付物。
    completed_capture: Option<crate::capture::FrameCaptureResult>,
    /// 实时主视口热切的诊断视图模式（默认 `Normal`，零开销）。
    live_diagnostic_mode: crate::capture::DiagnosticViewMode,
    /// 离屏重放期间临时覆盖的诊断视图模式（重放结束后恢复为 `None`，不影响实时视口）。
    replay_diagnostic_override: Option<crate::capture::DiagnosticViewMode>,
    /// 当前帧已按需解析的 4 条诊断管线句柄（`Normal`/`PassIsolation` 为 `None`）。
    active_diagnostic_pipelines: Option<crate::diagnostic_pipelines::DiagnosticPipelineSet>,
    /// 冻结帧离屏重放结果有界 LRU 缓存。
    replay_cache: crate::replay::ReplayCache,
    /// 当前外部颜色目标是否支持 `TRANSFER_SRC`（离屏 `self.target` 默认为 `true`）。
    external_supports_transfer_src: bool,
    /// 可选爆炸视图 3D 渲染配置；为 `None` 时 100% 走既有 2D 零开销热路径。
    exploded_view: Option<crate::exploded::ExplodedViewConfig>,
    /// 爆炸视图 3D 参数块按在飞帧槽位隔离的宿主可见 BDA 缓冲（懒分配，关闭时释放）。
    exploded_params_buffer: Option<Buffer>,
    /// 单个爆炸视图参数槽位的对齐字节步长。
    exploded_params_slot_stride: u64,
    /// 爆炸视图紧凑层级侧表按在飞帧槽位隔离的宿主可见 BDA 缓冲（懒分配，关闭时释放）。
    exploded_layer_buffer: Option<Buffer>,
    /// 单个爆炸视图层级侧表槽位的对齐字节步长。
    exploded_layer_slot_stride: u64,
    /// 爆炸视图跨帧复用的合成图元切片缓冲（仅在存在毛玻璃代理/线框/舞台底板时使用）。
    exploded_staging_prims: Vec<GpuPrimitiveInstance>,
    /// 爆炸视图跨帧复用的合成载荷切片缓冲（仅在舞台网格需要追加载荷时使用）。
    exploded_staging_payloads: Vec<GpuPayload>,
    /// 爆炸视图跨帧复用的层级侧表 CPU 暂存缓冲。
    exploded_staging_layers: Vec<u32>,
    /// 标记持久化图元池当前是否驻留了爆炸视图合成图元（退出爆炸视图时自动触发重传）。
    exploded_synthetic_scene_uploaded: bool,
    /// 当前正在录制的帧的爆炸视图计划。
    exploded_active_plan: Option<ExplodedFramePlan>,
    /// 当前正在录制的在飞帧槽位下标。
    current_frame_slot: usize,
    /// 最近一次退役槽位零阻塞读回的 GPU 可见图元数与间接绘制调用数。
    retired_visible: u32,
    retired_draw_calls: u32,
    /// 每个在飞帧槽位最近一次录制执行的 `cull → sort → indirect` Pass 次数，用于多 Pass 计数器聚合回读。
    frame_pass_counts: Vec<u32>,

    prim_handle: PoolHandle,
    transform_handle: PoolHandle,
    clip_handle: PoolHandle,
    payload_handle: PoolHandle,
    prim_capacity: u64,
    transform_capacity: u64,
    clip_capacity: u64,
    payload_capacity: u64,

    keys_a: Buffer,
    keys_b: Buffer,
    idx_a: Buffer,
    idx_b: Buffer,
    sort_scratch: Buffer,
    commands: Buffer,
    counters: Buffer,
    patches: Buffer,
    staging: Buffer,
    /// 按在飞帧槽位隔离的缓冲切片步长布局。
    frame_slices: FrameBufferSlices,
    /// `idx_a` 动态倍增扩容代次；每次扩容递增，供各槽位在围栏退役后安全重绑描述符。
    idx_binding_generation: u64,
    /// 各在飞帧槽位已绑定的 `idx_a` 代次，避免修改在途帧正在使用的描述符集。
    idx_slot_generations: Vec<u64>,
    /// 单实例共享 `D32_SFLOAT` 深度附件，通过帧初深度屏障同步跨帧访问；默认无 `TRANSFER_SRC`。
    depth: DepthAttachment,
    /// 窗口扩缩容退役的旧深度附件延迟销毁队列（确保 `ensure_depth_size` 零 `wait_idle` 阻塞）。
    deferred_depth_destroys: DeferredDestroyQueue<DepthAttachment>,
    /// `ensure_depth_size` 触发同步 `wait_idle` 的次数（异步化后恒为 0，供回归单测断言）。
    depth_wait_idle_count: u64,

    capacity_primitives: u32,
    /// 持久化池当前所处的上传版本号。
    generation: UploadGeneration,
    frame_index: u64,
    pub stats: FrameStats,
    /// 应用内亚克力背景模糊与零拷贝外部纹理模糊子管线。
    backdrop_blur: BackdropBlurPipeline,
    /// 实时动效（LiveMotion）全屏程序化 Vulkan 渲染管线（懒编译、零描述符集）。
    live_motion_pipeline: crate::live_motion::LiveMotionPipeline,
    /// 当前帧启用的实时动效 Push Constants（`None` 时跳过全屏三角形 Pass）。
    live_motion: Option<crate::live_motion::LiveMotionPushConstants>,
    /// 用于暂存场景字节的复用缓冲区（跨帧保留容量，仅清空内容以实现每帧零分配）。
    staging_bytes: Vec<u8>,
    /// 跨帧复用的暂存字节区间列表。
    staging_spans: Vec<(u32, u32, u32)>,
    /// 跨帧复用的散布补丁列表。
    staging_patches: Vec<GpuScatterPatch>,
    /// 安装后绑定到 Bindless 描述符槽位的图集集合。
    atlases: Option<std::sync::Arc<crate::atlas::AtlasSet>>,
    /// 供调用方注册外部纹理的 Bindless 槽位（`48..304`）簿记器。
    external_slots: ExternalTextureSlots,
    /// 非托管外部纹理释放后待在飞帧围栏退役再解绑并归还的 Bindless 槽位队列。
    deferred_external_slot_unbinds: DeferredDestroyQueue<u32>,
    /// DevTools 双槽零拷贝预览复用的瞬态 `u_atlas_rgba` 外部槽位（槽 0 主/左，槽 1 副/右）。
    preview_slots: [Option<u32>; crate::capture::PREVIEW_SLOT_COUNT],
    /// 由渲染器全权托管生命周期的外部 RGBA8 纹理子管理器。
    external_textures: ExternalTextureManager,
    /// 按可选通用 `heap_cache_key` 复用的外部共享显存引用计数缓存。
    external_heap_cache: ExternalHeapCache,
    /// 已驱逐且待在飞帧围栏退役后释放的外部共享显存句柄队列。
    deferred_evicted_heaps: DeferredDestroyQueue<vk::DeviceMemory>,
    /// 双路径视频表面上传管理器（Tier 1 零拷贝导入 + Tier 2 异步 Staging 环 + 延迟销毁）。
    video: crate::video::VideoSurfaceManager,
    /// 自定义离屏 3D 视口渲染 Pass 子管理器。
    custom_viewport: CustomViewportManager,
    /// 动态多页 BC7 图集与持久化异步 Staging 上传管理器。
    bc7_atlas: Bc7AtlasManager,
    tile_atlas: TileAtlasManager,
    /// 若已设置，则渲染到外部拥有的颜色附件。
    /// 借用的颜色附件：图像句柄、视图与尺寸。
    ///
    /// 必须传入图像句柄，因为仅图像本体可执行布局转换（视图不携带布局信息）。
    external_color: Option<(vk::Image, vk::ImageView, u32, u32)>,
    /// 按需扩容退役的旧瞬态上传环缓冲延迟销毁队列（保护在飞帧 BDA 读取）。
    deferred_ring_destroys: DeferredDestroyQueue<Buffer>,
    /// 待在飞帧围栏退役的离屏 `SharedSnapshotTexture` 资源队列（退役后按策略回池或销毁）。
    retired_snapshots: DeferredDestroyQueue<crate::snapshot::RetiredSnapshotEntry>,
    /// 待在飞帧围栏退役且外部槽位解绑后再释放强引用的共享快照 `Arc` 队列。
    deferred_shared_snapshot_arcs:
        DeferredDestroyQueue<std::sync::Arc<crate::snapshot::SharedSnapshotTexture>>,
    /// 围栏退役后的同尺寸快照纹理有界回收池（硬顶 `<= 4` 项且 `<= 6 MiB`）。
    recycled_snapshots: crate::snapshot::RecycledSnapshotPool,
    /// 两步线性 ROI Blit 降采样持久化中间纹理（懒分配单队列复用，`<= 1536×1536` / `<= 9 MiB`）。
    roi_mid_scratch: Option<crate::snapshot::SharedSnapshotGpuResources>,
    /// 快照回收池清理世代号（`purge_snapshot_recycle_pool` 时递增，阻断旧在飞纹理退役后回池）。
    snapshot_recycle_epoch: u64,
    /// 累计通过 `vkAllocateMemory` 分配的 ROI 快照及中间 Scratch 纹理次数（只读诊断计数）。
    snapshot_gpu_alloc_count: u64,
    /// 累计从围栏退役回收池零分配复用快照纹理的命中次数（只读诊断计数）。
    snapshot_recycle_hit_count: u64,
    /// Whether `external_color` should be transitioned to `SHADER_READ_ONLY_OPTIMAL` at frame end.
    external_shader_read_only: bool,
    /// Whether `external_color` should be cleared on the first render pass (`false` for LOAD feather pass).
    external_clear_color_attachment: bool,
    /// Whether `record_graphics` uses `uber_alpha_erase` (and skips `opaque_core`) for edge feathering.
    external_alpha_erase: bool,
    /// 可选离屏超采线性降采样目标 `(dst_image, dst_width, dst_height)`。
    external_blit_target: Option<(vk::Image, u32, u32)>,
    /// 待在当前主帧最终合成后执行的 ROI GPU Blit 降采样捕获请求。
    pending_roi_capture: Option<crate::snapshot::PostFrameRoiCaptureRequest>,
    /// 最近一次主帧后 ROI GPU Blit 降采样捕获产物。
    completed_roi_capture: Option<crate::snapshot::PostFrameRoiCaptureResult>,
    /// 借用颜色附件的像素格式（默认 [`COLOR_FORMAT`]，窗口交换链可回退为 `R8G8B8A8_SRGB`）。
    external_color_format: vk::Format,
    /// 借用颜色附件的透明合成模式（仅 `PreMultiplied` 且 `clear_alpha < 1.0` 时启用 Resolve Pass）。
    external_composite_alpha: crate::swapchain::CompositeAlphaMode,
    /// 借用图像是否为交换链图像（渲染后须转换至 `PRESENT_SRC_KHR` 交给呈现引擎）。
    ///
    /// 直接以 `COLOR_ATTACHMENT_OPTIMAL` 呈现会触发 `VUID-VkPresentInfoKHR-pImageIndices-01430`；
    /// 离屏路径与借用附件测试则保留附件布局。
    external_present: bool,
    /// 借用图像就绪时触发的信号量；渲染提交在访问该图像前须等待它。
    external_ready: vk::Semaphore,
    /// 待呈现帧在渲染提交完成时触发的信号量。
    ///
    /// 即当前已获取交换链图像专属的渲染完成信号量（每张图像一个）；
    /// 若为空则回退到 [`Self::present_semaphore`]。
    external_signal: vk::Semaphore,
    /// 本帧渲染完成时触发的信号量，供呈现引擎在显示前等待。
    present_semaphore: vk::Semaphore,
    /// `begin_rendering` 使用的线性清屏色。
    ///
    /// 跟随主题的 `SURFACE` 令牌，确保缩放窗口时浅色 UI 后方不会闪现黑边。
    clear_color: [f32; 4],
    /// 主题表面的线性原色（未预乘）。
    ///
    /// 清屏 alpha 变化时据此重算 [`Self::clear_color`]，使主题切换后透明性保持不变。
    surface_color: [f32; 4],
    /// 根背景清屏 alpha：`1.0` 不透明，`0.0` 完全透明（预乘输出全零）。
    clear_alpha: f32,
    /// 本帧激活的局部重绘物理像素脏区（命中任一安全回退守卫时为 `None`）。
    active_render_damage: Option<crate::damage::DamageRect>,
    /// 借用颜色附件在局部重绘路径下的起始布局（已渲染交换链图像为 `PRESENT_SRC_KHR`）。
    external_initial_layout: vk::ImageLayout,
    /// 离屏主目标 `self.target` 是否已至少完成过一次渲染。
    offscreen_rendered: bool,
    /// 上一帧生效的相机参数（用于检测相机位置、缩放、视口或 DPI 变化）。
    last_camera: Option<Camera>,
    /// 上一帧生效的主题 LUT 代次（用于检测主题变化）。
    last_theme_generation: u64,
    /// 上一帧生效的不透明副主题 LUT 代次（用于检测双 LUT 变化）。
    last_opaque_theme_generation: u64,
    /// 上一帧生效的线性清屏色（用于检测清屏色或清屏 Alpha 变化）。
    last_clear_color: [f32; 4],
    /// 上一帧渲染目标物理像素尺寸（用于检测缩放/尺寸变化）。
    last_target_extent: Option<(u32, u32)>,
    /// 离屏快照渲染借用共享 SSBO 后保留的主窗已提交场景代数，用于避免误判 `SceneDiffWhole`。
    offscreen_preserved_generation: Option<u64>,
    /// 是否存在尚未被主渲染通道消费的外部 Bindless 纹理原位换绑（用于使局部重绘失效）。
    external_texture_rebound: bool,
    /// 局部重绘允许的最大脏区面积占比（默认 40%）。
    partial_redraw_max_area_ratio: f32,
    /// 最近一帧是否实际执行了局部重绘。
    last_frame_partial_redraw: bool,
    /// 最近一帧实际采用的局部重绘物理像素脏区（全帧回退时为 `None`）。
    last_frame_render_damage: Option<crate::damage::DamageRect>,
    /// 最近一帧触发全帧回退的具体原因（执行局部重绘时为 `None`）。
    last_frame_full_redraw_reason: Option<crate::damage::FullRedrawReason>,
}

impl core::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Renderer")
            .field(
                "target",
                &format_args!(
                    "{}x{}({})",
                    self.target_extent.0,
                    self.target_extent.1,
                    if self.target.is_some() {
                        "allocated"
                    } else {
                        "lazy"
                    }
                ),
            )
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn image_barrier(
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
    is_depth: bool,
) -> vk::ImageMemoryBarrier2<'static> {
    vk::ImageMemoryBarrier2::default()
        .src_stage_mask(src_stage)
        .src_access_mask(src_access)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)
        .old_layout(old)
        .new_layout(new)
        .image(image)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(if is_depth {
                    vk::ImageAspectFlags::DEPTH
                } else {
                    vk::ImageAspectFlags::COLOR
                })
                .level_count(1)
                .layer_count(1),
        )
}

/// 构造借用外部交换链图像提交时等待 `image_available` 信号量的同步信息。
///
/// 交换链写入路径同时涵盖图形颜色附件输出（直绘 / `srgb_premul_resolve`）与传输拷贝
/// （`finish_frame_scratch_copy`），等待阶段须同时覆盖 `COLOR_ATTACHMENT_OUTPUT` 与 `TRANSFER`，
/// 避免传输写入早于 `image_available` 就绪触发 `SYNC-HAZARD-WRITE-AFTER-PRESENT`。
#[must_use]
pub(crate) fn external_ready_wait_info(
    external_ready: vk::Semaphore,
) -> Option<vk::SemaphoreSubmitInfo<'static>> {
    if external_ready == vk::Semaphore::null() {
        return None;
    }
    Some(
        vk::SemaphoreSubmitInfo::default()
            .semaphore(external_ready)
            .value(0)
            .stage_mask(
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
                    | vk::PipelineStageFlags2::TRANSFER,
            ),
    )
}

/// 构造 `begin_rendering` 首 Pass 清屏时的颜色附件初始布局转换屏障。
///
/// - 离屏中转附件（`using_scratch == true`）：前序帧末可能刚完成片元采样（Resolve）或传输拷贝，
///   以 `FRAGMENT_SHADER | TRANSFER` 隔开读写冲突（WAR）；
/// - 直绘外部交换链图像（`using_scratch == false && is_external_color == true`）：从 `UNDEFINED`
///   转至 `COLOR_ATTACHMENT_OPTIMAL`，`src_stage` 对齐信号量等待的 `COLOR_ATTACHMENT_OUTPUT`，
///   防止布局转换提前于 `image_available` 就绪；
/// - 内部离屏目标：沿用 `target_layout` 与 `TOP_OF_PIPE`。
pub(crate) fn begin_rendering_clear_color_barrier(
    target_color: vk::Image,
    target_layout: vk::ImageLayout,
    using_scratch: bool,
    is_external_color: bool,
) -> vk::ImageMemoryBarrier2<'static> {
    let old_layout = if !using_scratch && is_external_color {
        vk::ImageLayout::UNDEFINED
    } else {
        target_layout
    };
    let src_stage = if using_scratch {
        vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::TRANSFER
    } else if is_external_color {
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
    } else {
        vk::PipelineStageFlags2::TOP_OF_PIPE
    };
    image_barrier(
        target_color,
        old_layout,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        src_stage,
        vk::AccessFlags2::NONE,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        false,
    )
}

impl RenderTarget {
    fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, GpuError> {
        // SAFETY: 仅创建资源；所有权移交调用方。
        unsafe {
            let (color, color_memory, color_view, color_allocation_bytes) =
                Self::create_image_sized(
                    gpu,
                    width,
                    height,
                    COLOR_FORMAT,
                    vk::ImageUsageFlags::COLOR_ATTACHMENT
                        | vk::ImageUsageFlags::SAMPLED
                        | vk::ImageUsageFlags::TRANSFER_SRC
                        | vk::ImageUsageFlags::TRANSFER_DST,
                    false,
                )?;
            let (depth, depth_memory, depth_view, depth_allocation_bytes) =
                match Self::create_image_sized(
                    gpu,
                    width,
                    height,
                    DEPTH_FORMAT,
                    vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
                        | vk::ImageUsageFlags::TRANSFER_DST,
                    true,
                ) {
                    Ok(res) => res,
                    Err(err) => {
                        let device = &gpu.device;
                        device.destroy_image_view(color_view, None);
                        device.destroy_image(color, None);
                        device.free_memory(color_memory, None);
                        return Err(err);
                    }
                };
            Ok(Self {
                width,
                height,
                color,
                color_memory,
                color_view,
                color_allocation_bytes,
                depth,
                depth_memory,
                depth_view,
                depth_allocation_bytes,
                layout: vk::ImageLayout::UNDEFINED,
            })
        }
    }

    /// 返回该离屏目标颜色与深度图像在驱动侧实际占用的总显存字节数。
    #[must_use]
    pub const fn allocation_bytes(&self) -> u64 {
        self.color_allocation_bytes
            .saturating_add(self.depth_allocation_bytes)
    }

    #[cfg(test)]
    pub(crate) unsafe fn create_image(
        gpu: &Gpu,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        is_depth: bool,
    ) -> Result<(vk::Image, vk::DeviceMemory, vk::ImageView), GpuError> {
        let (image, memory, view, _) =
            Self::create_image_sized(gpu, width, height, format, usage, is_depth)?;
        Ok((image, memory, view))
    }

    /// 创建 2D 设备本地图像并一并返回驱动实际分配的显存字节数（`requirements.size`）。
    pub(crate) unsafe fn create_image_sized(
        gpu: &Gpu,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        is_depth: bool,
    ) -> Result<(vk::Image, vk::DeviceMemory, vk::ImageView, u64), GpuError> {
        let device = &gpu.device;
        let image = device.create_image(
            &vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D {
                    width: width.max(1),
                    height: height.max(1),
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )?;
        let requirements = device.get_image_memory_requirements(image);
        let type_index = gpu
            .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
            .ok_or_else(|| GpuError::Allocation("no device-local memory".into()))?;
        let memory = device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(type_index),
            None,
        )?;
        device.bind_image_memory(image, memory, 0)?;
        let view = device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(if is_depth {
                            vk::ImageAspectFlags::DEPTH
                        } else {
                            vk::ImageAspectFlags::COLOR
                        })
                        .level_count(1)
                        .layer_count(1),
                ),
            None,
        )?;
        Ok((image, memory, view, requirements.size))
    }

    /// # Safety
    /// 设备必须处于空闲状态。
    unsafe fn destroy(&self, gpu: &Gpu) {
        let device = &gpu.device;
        device.destroy_image_view(self.color_view, None);
        device.destroy_image(self.color, None);
        device.free_memory(self.color_memory, None);
        device.destroy_image_view(self.depth_view, None);
        device.destroy_image(self.depth, None);
        device.free_memory(self.depth_memory, None);
    }
}

impl Renderer {
    /// 为离屏渲染目标构建全部持久化 GPU 资源（独占封装 [`Gpu`]，保持既有单窗口签名兼容）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new(gpu: Gpu, width: u32, height: u32) -> Result<Self, GpuError> {
        Self::new_shared(Arc::new(gpu), width, height)
    }

    /// 基于共享的 `Arc<Gpu>` 构建独立渲染器实例，供多窗口共享单一 `VkDevice`。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new_shared(gpu: Arc<Gpu>, width: u32, height: u32) -> Result<Self, GpuError> {
        Self::new_shared_with_format(gpu, width, height, Some(COLOR_FORMAT))
    }

    /// 基于共享的 `Arc<Gpu>` 与可选初始交换链颜色格式构建独立渲染器实例。
    ///
    /// 传入实际交换链格式（或 `None` 延迟至首帧确定）可让 Tier 0 仅编译首帧必需的最小图形管线集。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn new_shared_with_format(
        gpu: Arc<Gpu>,
        width: u32,
        height: u32,
        initial_format: Option<vk::Format>,
    ) -> Result<Self, GpuError> {
        let (command_pool, frames) = create_renderer_frames(&gpu)?;
        let pipelines = Pipelines::new_for_format(&gpu, initial_format)?;
        let video = crate::video::VideoSurfaceManager::new(&gpu, &pipelines)?;
        let target_extent = (width.max(1), height.max(1));
        // 标记“帧已完全绘制完成”的二值信号量，供呈现引擎等待。
        let present_semaphore = unsafe {
            gpu.device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(GpuError::from)?
        };

        let pool_bytes = gpu.config.pool_capacity;
        let mut pool = PersistentPool::new(pool_bytes as usize);
        let prim_handle = pool
            .allocate(64 * 1024)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let transform_handle = pool
            .allocate(16 * 1024)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let clip_handle = pool
            .allocate(16 * 1024)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let payload_handle = pool
            .allocate(16 * 1024)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        // 容量计数器以字节为单位：须匹配分配器实际切分的容量而非请求大小。
        let prim_capacity = u64::from(pool.capacity_of(prim_handle).unwrap_or(0));
        let transform_capacity = u64::from(pool.capacity_of(transform_handle).unwrap_or(0));
        let clip_capacity = u64::from(pool.capacity_of(clip_handle).unwrap_or(0));
        let payload_capacity = u64::from(pool.capacity_of(payload_handle).unwrap_or(0));

        let bda_usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let pool_buffer =
            gpu.create_buffer(pool_bytes, bda_usage, MemoryKind::DeviceLocal, "pool")?;
        let ring_bytes = gpu.config.ring_capacity;
        let ring_buffer = gpu.create_buffer(
            ring_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "transient-ring",
        )?;
        let lut_align = gpu
            .properties
            .limits
            .min_storage_buffer_offset_alignment
            .max(gpu.properties.limits.non_coherent_atom_size)
            .max(1);
        let lut_stride = align_up(4096, lut_align);
        let lut_slot_count = frames.len().max(1);
        let lut_total_bytes = lut_stride.saturating_mul(lut_slot_count as u64);
        let lut_buffer = gpu.create_buffer(
            lut_total_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "theme-lut",
        )?;

        // 启动期按轻量初始规格（32K 图元）分配排序缓冲，运行期按帧峰值安全倍增扩容至 1M 上限。
        let capacity_primitives =
            (pool_bytes / 64).clamp(4096, u64::from(INITIAL_CAPACITY_PRIMITIVES)) as u32;
        let max = capacity_primitives as u64;
        let blocks = max.div_ceil(RADIX_BLOCK as u64);
        let frame_slices = FrameBufferSlices::new(
            frames.len(),
            max,
            blocks,
            MAX_DRAW_RUNS,
            gpu.properties.limits.min_storage_buffer_offset_alignment,
            gpu.properties.limits.non_coherent_atom_size,
        );
        let keys_a = gpu.create_buffer(
            frame_slices.total_keys(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "keys-a",
        )?;
        let keys_b = gpu.create_buffer(
            frame_slices.total_keys(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "keys-b",
        )?;
        let idx_a = gpu.create_buffer(
            frame_slices.total_idx(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "idx-a",
        )?;
        let idx_b = gpu.create_buffer(
            frame_slices.total_idx(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "idx-b",
        )?;
        let sort_scratch = gpu.create_buffer(
            frame_slices.total_sort_scratch(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "sort-scratch",
        )?;
        let commands = gpu.create_buffer(
            frame_slices.total_commands(),
            // `vkCmdDrawIndirectCount` 要求命令缓冲区与计数缓冲区除计算阶段所需的
            // BDA/STORAGE 用途外，还必须具备 `INDIRECT_BUFFER` 用途。
            bda_usage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryKind::DeviceLocal,
            "indirect",
        )?;
        let counters = gpu.create_buffer(
            frame_slices.total_counters(),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                // 剔除与间接压缩阶段通过 BDA 寻址该缓冲区；若缺少该用途标志，地址为 0，
                // 着色器写入 NULL 会立即导致设备丢失。
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "counters",
        )?;
        let patches = gpu.create_buffer(
            frame_slices.total_patches(),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "scatter-patches",
        )?;
        // 像素回读暂存缓冲按轻量规格（256 KiB）起步，仅在 `read_pixels` 时按需扩容。
        let staging = gpu.create_buffer(
            INITIAL_STAGING_BYTES,
            vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "staging",
        )?;
        // 单实例共享 D32_SFLOAT 深度附件，默认不附带 TRANSFER_SRC；仅 Inspect 模式按需重建切换。
        let depth = DepthAttachment::new(&gpu, width, height, false)?;

        // SAFETY: 缓冲区为持久化资源且当前尚无在飞任务；各帧槽位绑定各自的对齐切片。
        for slot in 0..frame_slices.frame_count {
            unsafe {
                pipelines.bind_sorted_indices_range(
                    &gpu,
                    slot,
                    &idx_a,
                    frame_slices.idx_offset(slot),
                    frame_slices.idx_stride,
                );
            }
        }

        let ring = TransientRing::new(ring_bytes as u32, gpu.frames_in_flight());
        let ring_tracker =
            AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(ring_bytes));
        let bc7_atlas = Bc7AtlasManager::new(frames.len());
        let tile_atlas = TileAtlasManager::new(TileAtlasConfig::default(), frames.len());

        let frame_pass_counts = vec![0; frames.len()];
        let indirect_readback_slot_stride = align_up(
            (MAX_PASSES_PER_FRAME as u64)
                .saturating_mul(crate::capture::INDIRECT_READBACK_BYTES_PER_PASS)
                .max(4096),
            gpu.properties.limits.non_coherent_atom_size.max(1),
        );
        let external_textures = ExternalTextureManager::new_with_frames(frames.len());
        let mut renderer = Self {
            gpu,
            command_pool,
            frames,
            pipelines,
            target: None,
            target_extent,
            pool,
            pool_buffer,
            ring,
            ring_buffer,
            ring_tracker,
            lut_buffer,
            lut_stride,
            lut_entries: [[0u16; 4]; 512],
            lut_generation: 0,
            lut_slot_generations: vec![0; lut_slot_count],
            opaque_lut_buffer: None,
            opaque_lut_entries: None,
            opaque_lut_generation: 0,
            opaque_lut_slot_generations: vec![0; lut_slot_count],
            inspector_params_buffer: None,
            inspector_params_slot_stride: 0,
            inspector_params_entries: Vec::new(),
            inspector_params_generation: 0,
            inspector_params_slot_generations: vec![0; lut_slot_count],
            compare_diff_params_buffer: None,
            compare_diff_params_slot_stride: 0,
            compare_diff_params_entries: Vec::new(),
            compare_diff_params_generation: 0,
            compare_diff_params_slot_generations: vec![0; lut_slot_count],
            exploded_view: None,
            exploded_params_buffer: None,
            exploded_params_slot_stride: 0,
            exploded_layer_buffer: None,
            exploded_layer_slot_stride: 0,
            exploded_staging_prims: Vec::new(),
            exploded_staging_payloads: Vec::new(),
            exploded_staging_layers: Vec::new(),
            exploded_synthetic_scene_uploaded: false,
            exploded_active_plan: None,
            timing: None,
            lightweight_timing_enabled: false,
            capture_mode: crate::capture::CaptureMode::Off,
            one_shot_capture_mode: None,
            active_frame_capture_mode: crate::capture::CaptureMode::Off,
            capture_epoch: crate::capture::DualLayerEpoch::default(),
            indirect_readback_buffer: None,
            indirect_readback_slot_stride,
            slot_captures: (0..lut_slot_count).map(|_| None).collect(),
            completed_capture: None,
            live_diagnostic_mode: crate::capture::DiagnosticViewMode::Normal,
            replay_diagnostic_override: None,
            active_diagnostic_pipelines: None,
            replay_cache: crate::replay::ReplayCache::default(),
            external_supports_transfer_src: true,
            current_frame_slot: 0,
            retired_visible: 0,
            retired_draw_calls: 0,
            frame_pass_counts,
            prim_handle,
            transform_handle,
            clip_handle,
            payload_handle,
            prim_capacity,
            transform_capacity,
            clip_capacity,
            payload_capacity,
            keys_a,
            keys_b,
            idx_a,
            idx_b,
            sort_scratch,
            commands,
            counters,
            patches,
            staging,
            frame_slices,
            idx_binding_generation: 0,
            idx_slot_generations: vec![0; lut_slot_count],
            depth,
            deferred_depth_destroys: DeferredDestroyQueue::new(),
            depth_wait_idle_count: 0,
            capacity_primitives,
            generation: UploadGeneration::empty(),
            frame_index: 0,
            stats: FrameStats::default(),
            backdrop_blur: BackdropBlurPipeline::new(),
            live_motion_pipeline: crate::live_motion::LiveMotionPipeline::new(),
            live_motion: None,
            staging_bytes: Vec::new(),
            staging_spans: Vec::new(),
            staging_patches: Vec::new(),
            atlases: None,
            external_slots: ExternalTextureSlots::default(),
            deferred_external_slot_unbinds: DeferredDestroyQueue::new(),
            preview_slots: [None; crate::capture::PREVIEW_SLOT_COUNT],
            external_textures,
            external_heap_cache: ExternalHeapCache::new(),
            deferred_evicted_heaps: DeferredDestroyQueue::new(),
            video,
            custom_viewport: CustomViewportManager::new(),
            bc7_atlas,
            tile_atlas,
            external_color: None,
            deferred_ring_destroys: DeferredDestroyQueue::new(),
            retired_snapshots: DeferredDestroyQueue::new(),
            deferred_shared_snapshot_arcs: DeferredDestroyQueue::new(),
            recycled_snapshots: crate::snapshot::RecycledSnapshotPool::default(),
            roi_mid_scratch: None,
            snapshot_recycle_epoch: 0,
            snapshot_gpu_alloc_count: 0,
            snapshot_recycle_hit_count: 0,
            external_shader_read_only: false,
            external_clear_color_attachment: true,
            external_alpha_erase: false,
            external_blit_target: None,
            pending_roi_capture: None,
            completed_roi_capture: None,
            external_color_format: COLOR_FORMAT,
            external_composite_alpha: crate::swapchain::CompositeAlphaMode::Opaque,
            external_present: false,
            external_ready: vk::Semaphore::null(),
            external_signal: vk::Semaphore::null(),
            present_semaphore,
            clear_color: [0.07, 0.07, 0.08, 1.0],
            surface_color: [0.07, 0.07, 0.08, 1.0],
            clear_alpha: 1.0,
            active_render_damage: None,
            external_initial_layout: vk::ImageLayout::UNDEFINED,
            offscreen_rendered: false,
            last_camera: None,
            last_theme_generation: 0,
            last_opaque_theme_generation: 0,
            last_clear_color: [0.07, 0.07, 0.08, 1.0],
            last_target_extent: None,
            offscreen_preserved_generation: None,
            external_texture_rebound: false,
            partial_redraw_max_area_ratio: crate::damage::DEFAULT_PARTIAL_REDRAW_MAX_AREA_RATIO,
            last_frame_partial_redraw: false,
            last_frame_render_damage: None,
            last_frame_full_redraw_reason: None,
        };
        renderer.write_default_lut()?;
        Ok(renderer)
    }

    /// 返回当前渲染器持有的共享 [`Gpu`] 引用计数句柄。
    #[must_use]
    pub fn shared_gpu(&self) -> Arc<Gpu> {
        Arc::clone(&self.gpu)
    }

    /// 写入 4 KiB 主题 LUT。
    /// 切换主题时仅更新此缓冲区，无需重传图元或重新布局。
    ///
    /// # Errors
    /// 透传写入错误。
    pub fn write_theme(&mut self, colors: &[[u16; 4]]) -> Result<(), GpuError> {
        // 使用栈数组：LUT 固定为 4 KiB，每次切换主题无需堆分配。
        let mut entries = [[0u16; 4]; 512];
        for (i, c) in colors.iter().take(512).enumerate() {
            entries[i] = *c;
        }
        // 硬件清屏在绘制任何图元前执行，无法读取 LUT；因此在线性空间保存表面色用于清屏。
        let surface = entries[unbound_theme::Token::SURFACE.raw() as usize];
        self.surface_color = [
            unbound_math::f16_to_f32(surface[0]),
            unbound_math::f16_to_f32(surface[1]),
            unbound_math::f16_to_f32(surface[2]),
            unbound_math::f16_to_f32(surface[3]).clamp(0.0, 1.0),
        ];
        self.recompute_clear_color();
        // 仅更新 CPU 暂存表并递增代次；真正写入 GPU 环形槽延后到 `render` 等待该槽位围栏退役之后，
        // 彻底避免 `frames_in_flight >= 2` 连续逐帧切换主题时覆写 GPU 仍在读取的旧帧 LUT。
        self.lut_entries = entries;
        self.lut_generation = self.lut_generation.saturating_add(1).max(1);
        Ok(())
    }

    /// 将最新主题 LUT 刷入已退役的 `frame_slot` 环形槽位（若该槽位代次已同步则跳过）。
    fn sync_lut_slot(&mut self, frame_slot: usize) -> Result<(), GpuError> {
        let slot = frame_slot % self.lut_slot_generations.len().max(1);
        if self.lut_slot_generations[slot] == self.lut_generation {
            return Ok(());
        }
        let offset = (slot as u64) * self.lut_stride;
        // 布局：512 × RGBA16F = 4 KiB，每槽按 `lut_stride` 隔离。
        // SAFETY: `lut_buffer` 宿主可见且总容量为 `frames.len() * lut_stride`，目标槽位已通过围栏退役。
        unsafe {
            let ptr = self
                .lut_buffer
                .host_ptr(offset)
                .ok_or_else(|| GpuError::Allocation("lut not mapped".into()))?;
            core::ptr::copy_nonoverlapping(
                self.lut_entries.as_ptr().cast::<u8>(),
                ptr,
                self.lut_entries.len() * 8,
            );
            // 内存可能非宿主一致，按 `lut_stride`（已对齐 `non_coherent_atom_size`）刷写当前槽位。
            self.gpu.flush(&self.lut_buffer, offset, self.lut_stride);
        }
        self.lut_slot_generations[slot] = self.lut_generation;
        Ok(())
    }

    /// 返回指定在飞帧槽位对应的主题 LUT 物理设备地址。
    #[must_use]
    pub fn theme_lut_address_for_slot(&self, frame_slot: usize) -> u64 {
        let slot = frame_slot % self.lut_slot_generations.len().max(1);
        self.lut_buffer.address + (slot as u64) * self.lut_stride
    }

    /// 上传语义化主题。
    ///
    /// 主题切换仅需一次 4 KiB 写入：图元引用颜色令牌，由 LUT 在着色器中实时解析。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn write_theme_lut(&mut self, lut: &unbound_theme::ThemeLut) -> Result<(), GpuError> {
        self.write_theme(lut.entries())
    }

    /// 写入透明云母窗口下供 `PrimFlags::OPAQUE_SURFACE` 图元使用的不透明副主题 LUT。
    ///
    /// 仅更新 CPU 暂存表并递增代次；GPU 缓冲仅在透明窗口（`clear_alpha < 1.0` 且
    /// 非 `Opaque` 外部合成模式）渲染时按帧槽位懒分配并同步，不透明窗口保持零显存与零上传开销。
    ///
    /// # Errors
    /// 预留错误返回通道以与 `write_theme` 保持一致。
    pub fn write_opaque_theme(&mut self, colors: &[[u16; 4]]) -> Result<(), GpuError> {
        let mut entries = Box::new([[0u16; 4]; 512]);
        for (i, c) in colors.iter().take(512).enumerate() {
            entries[i] = *c;
        }
        self.opaque_lut_entries = Some(entries);
        self.opaque_lut_generation = self.opaque_lut_generation.saturating_add(1).max(1);
        Ok(())
    }

    /// 上传不透明副 `ThemeLut`，供透明云母窗口内的实底表面子树使用。
    ///
    /// # Errors
    /// 透传 `write_opaque_theme` 错误。
    pub fn write_opaque_theme_lut(
        &mut self,
        lut: &unbound_theme::ThemeLut,
    ) -> Result<(), GpuError> {
        self.write_opaque_theme(lut.entries())
    }

    /// 清除不透明副主题 LUT（后续图形 Pass 的 `scratch_bda2` 回归 `0`）。
    pub fn clear_opaque_theme_lut(&mut self) {
        if self.opaque_lut_entries.is_none() {
            return;
        }
        self.opaque_lut_entries = None;
        self.opaque_lut_generation = self.opaque_lut_generation.saturating_add(1).max(1);
    }

    /// 判定当前渲染目标是否允许使用双 LUT 通道（`scratch_bda2`）。
    ///
    /// 不透明窗口（`clear_alpha >= 1.0`）及外部非 `PreMultiplied` 合成模式或缺少
    /// `independentBlend` 的设备严格返回 `false`，保证零额外 LUT 上传与零额外显存分配。
    #[inline]
    fn dual_lut_allowed(&self) -> bool {
        should_enable_srgb_premul_resolve(
            self.clear_alpha,
            self.external_composite_alpha,
            self.gpu.features.independent_blend,
        )
    }

    /// 将最新不透明副主题 LUT 刷入已退役的 `frame_slot` 环形槽位（仅透明窗口按需懒分配）。
    fn sync_opaque_lut_slot(&mut self, frame_slot: usize) -> Result<(), GpuError> {
        if !self.dual_lut_allowed() {
            return Ok(());
        }
        let Some(entries) = self.opaque_lut_entries.as_deref() else {
            return Ok(());
        };
        let slot_count = self.opaque_lut_slot_generations.len().max(1);
        let slot = frame_slot % slot_count;
        if self.opaque_lut_slot_generations[slot] == self.opaque_lut_generation {
            return Ok(());
        }
        if self.opaque_lut_buffer.is_none() {
            let total_bytes = self.lut_stride.saturating_mul(slot_count as u64);
            let buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "opaque-theme-lut",
            )?;
            self.opaque_lut_buffer = Some(buf);
        }
        if let Some(buf) = &self.opaque_lut_buffer {
            let offset = (slot as u64) * self.lut_stride;
            // SAFETY: `opaque_lut_buffer` 为宿主可见映射缓冲，总容量为 `slot_count * lut_stride`，
            // 目标槽位已通过围栏退役。
            unsafe {
                let ptr = buf
                    .host_ptr(offset)
                    .ok_or_else(|| GpuError::Allocation("opaque lut not mapped".into()))?;
                debug_assert!(self.lut_stride >= 4096);
                core::ptr::copy_nonoverlapping(
                    entries.as_ptr().cast::<u8>(),
                    ptr,
                    entries.len() * 8,
                );
                self.gpu.flush(buf, offset, self.lut_stride);
            }
        }
        self.opaque_lut_slot_generations[slot] = self.opaque_lut_generation;
        Ok(())
    }

    /// 返回指定在飞帧槽位对应的不透明副主题 LUT 物理设备地址。
    ///
    /// 不透明窗口、非 `PreMultiplied` 外部合成模式或未写入副 LUT 时严格返回 `0`。
    #[must_use]
    pub fn opaque_theme_lut_address_for_slot(&self, frame_slot: usize) -> u64 {
        if !self.dual_lut_allowed() || self.opaque_lut_entries.is_none() {
            return 0;
        }
        let Some(buf) = &self.opaque_lut_buffer else {
            return 0;
        };
        let slot = frame_slot % self.opaque_lut_slot_generations.len().max(1);
        buf.address + (slot as u64) * self.lut_stride
    }

    /// 整体写入当前帧的 64B 扩展检视参数列表（经 `PushConstants::scratch_bda5` BDA 通道传递）。
    ///
    /// 传入空切片等价于清空扩展检视参数，后续图形 Pass 的 `scratch_bda5` 将置 `0`。
    pub fn write_inspector_params(&mut self, params: &[GpuInspectorParams]) {
        self.inspector_params_entries.clear();
        self.inspector_params_entries.extend_from_slice(params);
        self.inspector_params_generation =
            self.inspector_params_generation.saturating_add(1).max(1);
    }

    /// 向当前帧扩展检视参数缓冲追加一条 64B 参数记录并返回对应的 `inspector_idx`。
    #[must_use]
    pub fn push_inspector_params(&mut self, params: GpuInspectorParams) -> u32 {
        let idx = self.inspector_params_entries.len() as u32;
        self.inspector_params_entries.push(params);
        self.inspector_params_generation =
            self.inspector_params_generation.saturating_add(1).max(1);
        idx
    }

    /// 清空当前帧的扩展检视参数列表（图形 Pass 的 `scratch_bda5` 回归 `0`）。
    pub fn clear_inspector_params(&mut self) {
        if self.inspector_params_entries.is_empty() {
            return;
        }
        self.inspector_params_entries.clear();
        self.inspector_params_generation =
            self.inspector_params_generation.saturating_add(1).max(1);
    }

    /// 返回指定在飞帧槽位对应的扩展检视参数 BDA 物理地址（无有效参数时返回 `0`）。
    #[must_use]
    pub fn inspector_params_address_for_slot(&self, frame_slot: usize) -> u64 {
        if self.inspector_params_entries.is_empty() {
            return 0;
        }
        let Some(buf) = &self.inspector_params_buffer else {
            return 0;
        };
        let slot = frame_slot % self.inspector_params_slot_generations.len().max(1);
        buf.address + (slot as u64) * self.inspector_params_slot_stride
    }

    /// 将最新扩展检视参数刷入已退役的 `frame_slot` 槽位（按需懒分配或动态扩容，旧缓冲延迟回收）。
    fn sync_inspector_params_slot(&mut self, frame_slot: usize) -> Result<(), GpuError> {
        let slot_count = self.inspector_params_slot_generations.len().max(1);
        let slot = frame_slot % slot_count;
        if self.inspector_params_slot_generations[slot] == self.inspector_params_generation {
            return Ok(());
        }
        if self.inspector_params_entries.is_empty() {
            self.inspector_params_slot_generations[slot] = self.inspector_params_generation;
            return Ok(());
        }

        let raw_bytes = self
            .inspector_params_entries
            .len()
            .saturating_mul(GpuInspectorParams::STRIDE) as u64;
        let align = self
            .gpu
            .properties
            .limits
            .min_storage_buffer_offset_alignment
            .max(self.gpu.properties.limits.non_coherent_atom_size)
            .max(16);
        let needed_stride = align_up(raw_bytes.max(GpuInspectorParams::STRIDE as u64), align);

        if self.inspector_params_buffer.is_none()
            || needed_stride > self.inspector_params_slot_stride
        {
            let grown_stride = align_up(
                needed_stride
                    .checked_next_power_of_two()
                    .unwrap_or(needed_stride)
                    .max(4096),
                align,
            );
            let total_bytes = grown_stride.saturating_mul(slot_count as u64);
            let new_buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "inspector-params",
            )?;
            if let Some(old_buf) = self.inspector_params_buffer.replace(new_buf) {
                let frames_in_flight = self.frames.len().max(1) as u32;
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old_buf);
            }
            self.inspector_params_slot_stride = grown_stride;
            // 缓冲重建后所有槽位均需重新刷写。
            self.inspector_params_slot_generations.fill(0);
        }

        let offset = (slot as u64) * self.inspector_params_slot_stride;
        let bytes = bytemuck::cast_slice(&self.inspector_params_entries);
        let flush_len = align_up(bytes.len() as u64, align).min(self.inspector_params_slot_stride);
        if let Some(buf) = &self.inspector_params_buffer {
            // SAFETY: `inspector_params_buffer` 为宿主可见映射缓冲，目标槽位已通过围栏退役，
            // 且 `bytes.len() <= inspector_params_slot_stride`。
            unsafe {
                let ptr = buf.host_ptr(offset).ok_or_else(|| {
                    GpuError::Allocation("inspector params buffer not mapped".into())
                })?;
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                self.gpu.flush(buf, offset, flush_len);
            }
        }
        self.inspector_params_slot_generations[slot] = self.inspector_params_generation;
        Ok(())
    }

    /// 整体写入当前帧的 64B 双纹理对比差值参数列表（经 `PushConstants::scratch_bda4` BDA 通道传递）。
    ///
    /// 传入空切片等价于清空对比差值参数，后续图形 Pass 的 `scratch_bda4` 将置 `0`。
    pub fn write_compare_diff_params(&mut self, params: &[GpuCompareDiffParams]) {
        self.compare_diff_params_entries.clear();
        self.compare_diff_params_entries.extend_from_slice(params);
        self.compare_diff_params_generation =
            self.compare_diff_params_generation.saturating_add(1).max(1);
    }

    /// 向当前帧双纹理对比差值参数缓冲追加一条 64B 参数记录并返回对应的 `compare_diff_idx`。
    #[must_use]
    pub fn push_compare_diff_params(&mut self, params: GpuCompareDiffParams) -> u32 {
        let idx = self.compare_diff_params_entries.len() as u32;
        self.compare_diff_params_entries.push(params);
        self.compare_diff_params_generation =
            self.compare_diff_params_generation.saturating_add(1).max(1);
        idx
    }

    /// 清空当前帧的双纹理对比差值参数列表（图形 Pass 的 `scratch_bda4` 回归 `0`）。
    pub fn clear_compare_diff_params(&mut self) {
        if self.compare_diff_params_entries.is_empty() {
            return;
        }
        self.compare_diff_params_entries.clear();
        self.compare_diff_params_generation =
            self.compare_diff_params_generation.saturating_add(1).max(1);
    }

    /// 返回指定在飞帧槽位对应的双纹理对比差值参数 BDA 物理地址（无有效参数时返回 `0`）。
    #[must_use]
    pub fn compare_diff_params_address_for_slot(&self, frame_slot: usize) -> u64 {
        if self.compare_diff_params_entries.is_empty() {
            return 0;
        }
        let Some(buf) = &self.compare_diff_params_buffer else {
            return 0;
        };
        let slot = frame_slot % self.compare_diff_params_slot_generations.len().max(1);
        buf.address + (slot as u64) * self.compare_diff_params_slot_stride
    }

    /// 将最新双纹理对比差值参数刷入已退役的 `frame_slot` 槽位（按需懒分配或动态扩容，旧缓冲延迟回收）。
    fn sync_compare_diff_params_slot(&mut self, frame_slot: usize) -> Result<(), GpuError> {
        let slot_count = self.compare_diff_params_slot_generations.len().max(1);
        let slot = frame_slot % slot_count;
        if self.compare_diff_params_slot_generations[slot] == self.compare_diff_params_generation {
            return Ok(());
        }
        if self.compare_diff_params_entries.is_empty() {
            self.compare_diff_params_slot_generations[slot] = self.compare_diff_params_generation;
            return Ok(());
        }

        let raw_bytes = self
            .compare_diff_params_entries
            .len()
            .saturating_mul(GpuCompareDiffParams::STRIDE) as u64;
        let align = self
            .gpu
            .properties
            .limits
            .min_storage_buffer_offset_alignment
            .max(self.gpu.properties.limits.non_coherent_atom_size)
            .max(16);
        let needed_stride = align_up(raw_bytes.max(GpuCompareDiffParams::STRIDE as u64), align);

        if self.compare_diff_params_buffer.is_none()
            || needed_stride > self.compare_diff_params_slot_stride
        {
            let grown_stride = align_up(
                needed_stride
                    .checked_next_power_of_two()
                    .unwrap_or(needed_stride)
                    .max(4096),
                align,
            );
            let total_bytes = grown_stride.saturating_mul(slot_count as u64);
            let new_buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "compare-diff-params",
            )?;
            if let Some(old_buf) = self.compare_diff_params_buffer.replace(new_buf) {
                let frames_in_flight = self.frames.len().max(1) as u32;
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old_buf);
            }
            self.compare_diff_params_slot_stride = grown_stride;
            // 缓冲重建后所有槽位均需重新刷写。
            self.compare_diff_params_slot_generations.fill(0);
        }

        let offset = (slot as u64) * self.compare_diff_params_slot_stride;
        let bytes = bytemuck::cast_slice(&self.compare_diff_params_entries);
        let flush_len =
            align_up(bytes.len() as u64, align).min(self.compare_diff_params_slot_stride);
        if let Some(buf) = &self.compare_diff_params_buffer {
            // SAFETY: `compare_diff_params_buffer` 为宿主可见映射缓冲，目标槽位已通过围栏退役，
            // 且 `bytes.len() <= compare_diff_params_slot_stride`。
            unsafe {
                let ptr = buf.host_ptr(offset).ok_or_else(|| {
                    GpuError::Allocation("compare diff params buffer not mapped".into())
                })?;
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                self.gpu.flush(buf, offset, flush_len);
            }
        }
        self.compare_diff_params_slot_generations[slot] = self.compare_diff_params_generation;
        Ok(())
    }

    /// 配置或关闭检查器爆炸视图真 3D 透视渲染模式。
    ///
    /// 传入 `None` 时释放爆炸视图专属 BDA 缓冲并恢复严格零开销 2D 热路径。
    pub fn set_exploded_view(&mut self, config: Option<crate::exploded::ExplodedViewConfig>) {
        if config.is_none() {
            let frames_in_flight = self.frames.len().max(1) as u32;
            if let Some(old) = self.exploded_params_buffer.take() {
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old);
            }
            if let Some(old) = self.exploded_layer_buffer.take() {
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old);
            }
            self.exploded_params_slot_stride = 0;
            self.exploded_layer_slot_stride = 0;
            if self.exploded_synthetic_scene_uploaded {
                self.generation = UploadGeneration::empty();
                self.exploded_synthetic_scene_uploaded = false;
            }
        }
        self.exploded_view = config;
    }

    /// 返回当前已配置的爆炸视图渲染参数（未启用时为 `None`）。
    #[must_use]
    pub fn exploded_view(&self) -> Option<&crate::exploded::ExplodedViewConfig> {
        self.exploded_view.as_ref()
    }

    /// 返回爆炸视图专属 BDA 缓冲（参数块或层级侧表）是否已分配（用于关闭态零分配验证）。
    #[must_use]
    pub const fn has_exploded_buffers_allocated(&self) -> bool {
        self.exploded_params_buffer.is_some() || self.exploded_layer_buffer.is_some()
    }

    /// 返回爆炸视图 3D 懒编译管线是否已触发编译（用于关闭态零编译验证）。
    #[must_use]
    pub fn is_exploded_pipelines_compiled(&self) -> bool {
        self.pipelines.is_exploded_pipelines_compiled()
    }

    /// 爆炸视图激活时构建单帧 3D/2D 合成场景与参数块，并完成本槽位持久化池全量上传。
    fn prepare_exploded_upload(
        &mut self,
        scene: &SceneUpload<'_>,
        frame_slot: usize,
        target_extent: (u32, u32),
    ) -> Result<UploadPlan, GpuError> {
        let Some(cfg) = self.exploded_view.take() else {
            self.exploded_active_plan = None;
            self.ensure_primitive_buffers_capacity(scene.primitives.len())?;
            self.sync_sorted_indices_slot(frame_slot);
            return self.prepare_upload(scene, frame_slot);
        };

        let host_3d_count = cfg.exploded_3d_count.map_or(scene.primitives.len(), |n| {
            (n as usize).min(scene.primitives.len())
        });
        let host_3d_prims = &scene.primitives[..host_3d_count];
        let overlay_2d_prims = &scene.primitives[host_3d_count..];

        crate::exploded::resolve_layer_table_into(
            host_3d_prims,
            &cfg.layer_table,
            &mut self.exploded_staging_layers,
        );

        self.exploded_staging_prims.clear();
        self.exploded_staging_prims.extend_from_slice(host_3d_prims);

        // 毛玻璃降级为同层半透明 3D 圆角代理图元，避免在 3D 旋转态破坏离屏模糊读回。
        for (idx, req) in scene.backdrops.iter().enumerate() {
            let layer = crate::exploded::resolve_backdrop_layer(
                req,
                cfg.backdrop_layers.get(idx).copied(),
                host_3d_prims,
                &self.exploded_staging_layers[..host_3d_count],
            );
            let proxy = crate::exploded::degrade_backdrop_to_proxy(req, scene.camera.dpi_scale);
            self.exploded_staging_prims.push(proxy);
            self.exploded_staging_layers
                .push(crate::exploded::pack_exploded_layer_entry(layer, 0));
        }

        // 可选辅助层级线框（默认关闭，仅在调用方启用时生成）。
        if let Some(wf) = &cfg.wireframe
            && wf.enabled
        {
            let (wf_prims, wf_layers) = crate::exploded::build_layer_wireframes(
                wf,
                &self.exploded_staging_layers,
                cfg.visible_layer_min,
                cfg.visible_layer_max,
                cfg.host_content_vp,
                (target_extent.0 as f32, target_extent.1 as f32),
                scene.camera.dpi_scale,
            );
            self.exploded_staging_prims.extend_from_slice(&wf_prims);
            self.exploded_staging_layers.extend_from_slice(&wf_layers);
        }

        let seg3d_count = self.exploded_staging_prims.len() as u32;
        let overlay_2d_start = seg3d_count;
        self.exploded_staging_prims
            .extend_from_slice(overlay_2d_prims);
        let overlay_2d_count = overlay_2d_prims.len() as u32;

        // 可选语义舞台暗场底板（2D 平面，渲染在 3D 段之前并受硬件 Scissor 裁剪）。
        let stage_start = self.exploded_staging_prims.len() as u32;
        self.exploded_staging_payloads.clear();
        let mut has_extra_payloads = false;
        if let Some(stage_style) = &cfg.stage_style {
            let (stage_prims, stage_payloads) = crate::exploded::build_stage_primitives(
                stage_style,
                cfg.host_content_vp,
                (target_extent.0 as f32, target_extent.1 as f32),
                scene.camera.dpi_scale,
                scene.payloads.len() as u32,
            );
            self.exploded_staging_prims.extend_from_slice(&stage_prims);
            if !stage_payloads.is_empty() {
                self.exploded_staging_payloads
                    .extend_from_slice(scene.payloads);
                self.exploded_staging_payloads
                    .extend_from_slice(&stage_payloads);
                has_extra_payloads = true;
            }
        }
        let stage_count = (self.exploded_staging_prims.len() as u32).saturating_sub(stage_start);

        let max_layer = self
            .exploded_staging_layers
            .iter()
            .map(|entry| (*entry & 0xFFFF) as u16)
            .max()
            .unwrap_or(0);
        let dist_quant_scale = if cfg.dist_quant_scale.is_finite() && cfg.dist_quant_scale > 0.0 {
            cfg.dist_quant_scale
        } else {
            crate::exploded::compute_auto_dist_quant_scale(cfg.cam_pos[2], max_layer, cfg.z_spacing)
        };
        let gpu_params = crate::exploded::GpuExplodedViewParams {
            view_proj: cfg.view_proj,
            cam_pos: cfg.cam_pos,
            z_spacing: cfg.z_spacing.max(0.0),
            dist_quant_scale,
            flags: cfg.flags,
            visible_layer_min: cfg.visible_layer_min,
            visible_layer_max: cfg.visible_layer_max,
            layer_table_bda: 0,
            layer_table_len: self.exploded_staging_layers.len() as u32,
            prim_base_index: 0,
            reserved: [0; 4],
        };
        let host_scissor = crate::exploded::compute_host_scissor(
            cfg.host_content_vp,
            scene.camera.dpi_scale,
            target_extent,
        );
        let freeze_custom_viewports = cfg.freeze_custom_viewports;

        // 提前归还配置，确保后续任何 `?` 提前返回都不会丢失用户的爆炸视图配置。
        self.exploded_view = Some(cfg);

        let layers_tmp = core::mem::take(&mut self.exploded_staging_layers);
        let params_bda_res = self.sync_exploded_buffers_slot(frame_slot, &layers_tmp, gpu_params);
        self.exploded_staging_layers = layers_tmp;
        let params_bda = params_bda_res?;

        let prims_tmp = core::mem::take(&mut self.exploded_staging_prims);
        let payloads_tmp = core::mem::take(&mut self.exploded_staging_payloads);
        let synth_generation = self.frame_index.wrapping_add(1) & !(1u64 << 63);
        let synth_scene = SceneUpload {
            primitives: &prims_tmp,
            payloads: if has_extra_payloads {
                &payloads_tmp
            } else {
                scene.payloads
            },
            backdrops: &[],
            generation: synth_generation,
            dirty_ranges: &[],
            aux_changed: true,
            ..*scene
        };
        self.generation = UploadGeneration::empty();
        self.exploded_synthetic_scene_uploaded = true;
        let upload_res = (|| -> Result<UploadPlan, GpuError> {
            self.ensure_primitive_buffers_capacity(synth_scene.primitives.len())?;
            self.sync_sorted_indices_slot(frame_slot);
            self.prepare_upload(&synth_scene, frame_slot)
        })();
        self.exploded_staging_prims = prims_tmp;
        self.exploded_staging_payloads = payloads_tmp;
        let upload = upload_res?;

        let plan = ExplodedFramePlan {
            seg3d_count,
            overlay_2d_start,
            overlay_2d_count,
            stage_start,
            stage_count,
            host_scissor,
            params_bda,
            freeze_custom_viewports,
        };
        self.stats.submitted = plan.total_submitted();
        self.exploded_active_plan = Some(plan);
        Ok(upload)
    }

    /// 为已退役的 `frame_slot` 懒分配并写入 `ExplodedLayerBuf` 与 `ExplodedViewParamsBuf`。
    fn sync_exploded_buffers_slot(
        &mut self,
        frame_slot: usize,
        layers: &[u32],
        mut params: crate::exploded::GpuExplodedViewParams,
    ) -> Result<u64, GpuError> {
        let slot_count = self.frames.len().max(1);
        let slot = frame_slot % slot_count;
        let align = self
            .gpu
            .properties
            .limits
            .min_storage_buffer_offset_alignment
            .max(self.gpu.properties.limits.non_coherent_atom_size)
            .max(16);

        // 1. 紧凑层级侧表缓冲（每图元 4B，懒分配 + 按需扩容）。
        let layer_bytes = (layers.len().max(1) as u64).saturating_mul(4);
        let needed_layer_stride = align_up(layer_bytes, align);
        if self.exploded_layer_buffer.is_none()
            || needed_layer_stride > self.exploded_layer_slot_stride
        {
            let grown_stride = align_up(
                needed_layer_stride
                    .checked_next_power_of_two()
                    .unwrap_or(needed_layer_stride)
                    .max(4096),
                align,
            );
            let total_bytes = grown_stride.saturating_mul(slot_count as u64);
            let new_buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "exploded-layers",
            )?;
            if let Some(old_buf) = self.exploded_layer_buffer.replace(new_buf) {
                let frames_in_flight = self.frames.len().max(1) as u32;
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old_buf);
            }
            self.exploded_layer_slot_stride = grown_stride;
        }
        let layer_offset = (slot as u64) * self.exploded_layer_slot_stride;
        let layer_bda = if let Some(buf) = &self.exploded_layer_buffer {
            if !layers.is_empty() {
                let bytes = bytemuck::cast_slice(layers);
                let flush_len =
                    align_up(bytes.len() as u64, align).min(self.exploded_layer_slot_stride);
                // SAFETY: `exploded_layer_buffer` 为宿主可见映射缓冲，目标槽位围栏已退役。
                unsafe {
                    let ptr = buf.host_ptr(layer_offset).ok_or_else(|| {
                        GpuError::Allocation("exploded layer buffer not mapped".into())
                    })?;
                    core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                    self.gpu.flush(buf, layer_offset, flush_len);
                }
            }
            buf.address + layer_offset
        } else {
            0
        };

        // 2. 128B 爆炸视图参数块缓冲（懒分配）。
        let params_stride = align_up(crate::exploded::GpuExplodedViewParams::STRIDE as u64, align);
        if self.exploded_params_buffer.is_none() || params_stride > self.exploded_params_slot_stride
        {
            let total_bytes = params_stride.saturating_mul(slot_count as u64);
            let new_buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "exploded-params",
            )?;
            if let Some(old_buf) = self.exploded_params_buffer.replace(new_buf) {
                let frames_in_flight = self.frames.len().max(1) as u32;
                self.deferred_ring_destroys
                    .defer(self.frame_index, frames_in_flight, old_buf);
            }
            self.exploded_params_slot_stride = params_stride;
        }
        params.layer_table_bda = layer_bda;
        params.layer_table_len = layers.len() as u32;
        let params_offset = (slot as u64) * self.exploded_params_slot_stride;
        let params_bda = if let Some(buf) = &self.exploded_params_buffer {
            let bytes = bytemuck::bytes_of(&params);
            let flush_len =
                align_up(bytes.len() as u64, align).min(self.exploded_params_slot_stride);
            // SAFETY: `exploded_params_buffer` 为宿主可见映射缓冲，目标槽位围栏已退役。
            unsafe {
                let ptr = buf.host_ptr(params_offset).ok_or_else(|| {
                    GpuError::Allocation("exploded params buffer not mapped".into())
                })?;
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                self.gpu.flush(buf, params_offset, flush_len);
            }
            buf.address + params_offset
        } else {
            0
        };
        Ok(params_bda)
    }

    /// 设置根背景清屏 alpha。
    ///
    /// `1.0` 输出主题表面色；小于 `1.0` 时输出预乘色（RGB 乘以 alpha）；
    /// `0.0` 输出全零，使根背景完全透明，让 DWM 材质从客户区透出。
    /// 切换主题只更新表面原色，透明性保持不变。
    pub fn set_clear_alpha(&mut self, alpha: f32) {
        let alpha = alpha.clamp(0.0, 1.0);
        if (self.clear_alpha - alpha).abs() <= f32::EPSILON {
            return;
        }
        self.clear_alpha = alpha;
        self.recompute_clear_color();
    }

    /// 当前根背景清屏 alpha。
    #[must_use]
    pub const fn clear_alpha(&self) -> f32 {
        self.clear_alpha
    }

    /// 判定当前外接渲染目标是否启用条件化透明预乘 sRGB Resolve Pass。
    ///
    /// 仅当设备支持 `independentBlend`、`clear_alpha < 1.0` 且
    /// `external_composite_alpha == CompositeAlphaMode::PreMultiplied` 时返回 `true`，
    /// 不透明窗口、不支持 `PRE_MULTIPLIED` 的平台或缺少 `independentBlend` 特性的设备自动零开销绕过。
    #[must_use]
    pub(crate) fn needs_srgb_premul_resolve(&self) -> bool {
        self.external_color.is_some()
            && should_enable_srgb_premul_resolve(
                self.clear_alpha,
                self.external_composite_alpha,
                self.gpu.features.independent_blend,
            )
    }

    /// 按当前 alpha 从主题表面原色重算预乘清屏色。
    fn recompute_clear_color(&mut self) {
        let [r, g, b, a] = self.surface_color;
        self.clear_color = if self.clear_alpha >= 1.0 {
            [r, g, b, a]
        } else {
            // 预乘 alpha：透明模式下清屏色必须与其 alpha 一致，否则合成结果会偏亮。
            [
                r * self.clear_alpha,
                g * self.clear_alpha,
                b * self.clear_alpha,
                self.clear_alpha,
            ]
        };
    }

    fn write_default_lut(&mut self) -> Result<(), GpuError> {
        use unbound_math::color::Color;
        let mut colors = vec![[0u16; 4]; 512];
        colors[1] = Color::from_srgb8(0, 0, 0, 40).to_rgba16f(); // 全局阴影颜色
        colors[2] = Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
        colors[3] = Color::from_srgb8(24, 24, 27, 255).to_rgba16f();
        colors[4] = Color::from_srgb8(63, 63, 70, 255).to_rgba16f();
        colors[5] = Color::from_srgb8(228, 228, 231, 255).to_rgba16f();
        self.write_theme(&colors)
    }

    /// 持久化池可容纳的图元容量（用于诊断）。
    #[must_use]
    pub fn capacity_primitives(&self) -> u32 {
        self.capacity_primitives
    }

    /// 返回当前持久化显存池总容量（字节）。
    #[must_use]
    pub fn pool_capacity_bytes(&self) -> u64 {
        self.pool_buffer.size
    }

    /// 返回当前等待在飞帧退役的延迟销毁缓冲数量（供动态扩容生命周期测试验证）。
    #[must_use]
    pub fn pending_deferred_buffer_destroys(&self) -> usize {
        self.deferred_ring_destroys.len()
    }

    /// 线程安全预热当前活跃表面格式对应的全部 Tier 1 管线（供 First Present 后空闲调用）。
    ///
    /// # Errors
    /// 透传 Vulkan 管线编译错误。
    pub fn warmup_tier1_pipelines(&self) -> Result<(), GpuError> {
        let active_format = if self.external_color.is_some() {
            self.external_color_format
        } else {
            COLOR_FORMAT
        };
        self.pipelines
            .warmup_tier1_pipelines(&self.gpu, active_format)
    }

    /// 在后台线程启动 Tier 1 管线空闲预热（与主线程按需懒编译共享 `VkPipelineCache` 且无重复编译）。
    #[must_use]
    pub fn spawn_tier1_warmup(&self) -> std::thread::JoinHandle<Result<(), GpuError>> {
        let active_format = if self.external_color.is_some() {
            self.external_color_format
        } else {
            COLOR_FORMAT
        };
        let handle = self
            .pipelines
            .tier1_warmup_handle(Arc::clone(&self.gpu), active_format);
        std::thread::spawn(move || handle.run())
    }

    /// 当前渲染目标尺寸。
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.target
            .as_ref()
            .map_or(self.target_extent, |t| (t.width, t.height))
    }

    /// 按需懒创建离屏渲染目标（供无头 `render()` / `render_with_damage()` / `read_pixels()` 使用）。
    fn ensure_offscreen_target(&mut self) -> Result<&mut RenderTarget, GpuError> {
        if self.target.is_none() {
            let (w, h) = self.target_extent;
            self.target = Some(RenderTarget::new(&self.gpu, w, h)?);
        }
        self.target
            .as_mut()
            .ok_or_else(|| GpuError::Allocation("failed to materialize offscreen target".into()))
    }

    /// 返回离屏主目标 `self.target` 当前占用的显存字节数（窗口模式未分配时为 0）。
    #[must_use]
    pub fn offscreen_target_vram_bytes(&self) -> u64 {
        self.target
            .as_ref()
            .map_or(0, RenderTarget::allocation_bytes)
    }

    /// 返回当前共享深度附件的实际分配尺寸（宽高，像素）。
    #[must_use]
    pub const fn depth_attachment_extent(&self) -> (u32, u32) {
        self.depth.alloc
    }

    /// 返回当前共享深度附件是否具备 `TRANSFER_SRC` 用途（仅 DevTools `Inspect` 激活时为 `true`）。
    #[must_use]
    pub const fn depth_attachment_supports_transfer_src(&self) -> bool {
        self.depth.supports_transfer_src
    }

    /// 返回当前活跃深度附件实例数量（单实例共享，恒为 1）。
    #[must_use]
    pub const fn depth_attachment_count(&self) -> usize {
        1
    }

    /// 返回当前排队等待在飞帧围栏退役的旧深度附件数量。
    #[must_use]
    pub fn pending_deferred_depth_destroys(&self) -> usize {
        self.deferred_depth_destroys.len()
    }

    /// 返回 `ensure_depth_size` 触发同步 `wait_idle` 的累计次数（异步延迟销毁后恒为 0）。
    #[must_use]
    pub const fn depth_wait_idle_count(&self) -> u64 {
        self.depth_wait_idle_count
    }

    /// 返回外部纹理同步阻塞上传次数（帧初异步化后恒为 0）。
    #[must_use]
    pub const fn external_texture_sync_upload_count(&self) -> u64 {
        self.external_textures.sync_upload_count()
    }

    /// 返回外部纹理经帧初主命令缓冲区异步录制的累计上传次数。
    #[must_use]
    pub const fn external_texture_async_upload_count(&self) -> u64 {
        self.external_textures.async_upload_count()
    }

    /// 返回当前排队待在帧初录制的外部纹理上传任务数量。
    #[must_use]
    pub fn external_texture_pending_upload_count(&self) -> usize {
        self.external_textures.pending_upload_count()
    }

    /// 调整离屏渲染目标及所有依赖图像视图的尺寸。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        if (width, height) == self.target_extent {
            return Ok(());
        }
        self.target_extent = (width, height);
        if let Some(old_target) = self.target.take() {
            self.gpu.wait_idle();
            // SAFETY: 设备处于空闲状态。
            unsafe { old_target.destroy(&self.gpu) };
            self.target = Some(RenderTarget::new(&self.gpu, width, height)?);
        }
        self.ensure_depth_size(width, height)?;
        self.purge_snapshot_recycle_pool();
        self.offscreen_rendered = false;
        self.last_target_extent = None;
        self.offscreen_preserved_generation = None;
        Ok(())
    }

    /// 确保单实例共享深度附件足以覆盖 `width × height`，并在窗口大幅缩小后安全缩容。
    ///
    /// 全程禁止调用 `gpu.wait_idle()`：按 256 px 步长分桶，扩容与滞后缩容（当前面积 `>= 2×` 目标分桶面积）
    /// 均分配新 [`DepthAttachment`] 并将旧附件推入 `deferred_depth_destroys`，待在飞帧围栏退役后自动释放。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn ensure_depth_size(&mut self, width: u32, height: u32) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let bucket_w = width.div_ceil(256) * 256;
        let bucket_h = height.div_ceil(256) * 256;
        let (cur_w, cur_h) = self.depth.alloc;

        let needs_grow = width > cur_w || height > cur_h;
        let cur_area = u64::from(cur_w).saturating_mul(u64::from(cur_h));
        let target_area = u64::from(bucket_w).saturating_mul(u64::from(bucket_h));
        let needs_shrink = !needs_grow
            && (cur_w > bucket_w || cur_h > bucket_h)
            && cur_area >= target_area.saturating_mul(2);

        if !needs_grow && !needs_shrink {
            return Ok(());
        }

        let new_depth = DepthAttachment::new(
            &self.gpu,
            bucket_w,
            bucket_h,
            self.depth.supports_transfer_src,
        )?;
        let frames_in_flight = self.frames.len().max(1) as u32;
        let old_depth = core::mem::replace(&mut self.depth, new_depth);
        self.deferred_depth_destroys
            .defer(self.frame_index, frames_in_flight, old_depth);
        Ok(())
    }

    /// 确保单实例共享深度附件的 `TRANSFER_SRC` 用途与当前观测需求一致。
    ///
    /// 当 DevTools `Inspect` 激活需要深度快照时按需重建为带 `TRANSFER_SRC` 的附件；
    /// 退出 `Inspect` 后自动恢复为默认无 `TRANSFER_SRC` 的轻量附件。
    /// 旧附件推入 `deferred_depth_destroys`，待在飞帧围栏退役后自动释放（零 `wait_idle`）。
    fn ensure_depth_transfer_src(&mut self, needs_transfer_src: bool) -> Result<(), GpuError> {
        if self.depth.supports_transfer_src == needs_transfer_src {
            return Ok(());
        }
        let (alloc_w, alloc_h) = self.depth.alloc;
        let new_depth = DepthAttachment::new(&self.gpu, alloc_w, alloc_h, needs_transfer_src)?;
        let frames_in_flight = self.frames.len().max(1) as u32;
        let old_depth = core::mem::replace(&mut self.depth, new_depth);
        self.deferred_depth_destroys
            .defer(self.frame_index, frames_in_flight, old_depth);
        Ok(())
    }

    /// 若当前槽位已退役且 `idx_a` 曾发生动态扩容，则将该槽位主描述符集 `binding 2` 重绑至最新 `idx_a` 切片。
    ///
    /// 仅更新已通过围栏退役的 `frame_slot`，确保其余在途帧的描述符集与旧 `idx_a` 缓冲零竞争、零验证报错。
    fn sync_sorted_indices_slot(&mut self, frame_slot: usize) {
        if self.idx_slot_generations.get(frame_slot).copied() == Some(self.idx_binding_generation) {
            return;
        }
        // SAFETY: 本槽位围栏已等待完成，且 `self.idx_a` 在至少 `frames_in_flight` 帧内保持存活。
        unsafe {
            self.pipelines.bind_sorted_indices_range(
                &self.gpu,
                frame_slot,
                &self.idx_a,
                self.frame_slices.idx_offset(frame_slot),
                self.frame_slices.idx_stride,
            );
        }
        if let Some(slot_gen) = self.idx_slot_generations.get_mut(frame_slot) {
            *slot_gen = self.idx_binding_generation;
        }
    }

    /// 确保排序与索引缓冲组（`keys_a/b`、`idx_a/b`、`sort_scratch`）可容纳 `needed_primitives` 个图元。
    ///
    /// 超出当前容量时按 2 的幂次安全倍增扩容至 [`MAX_CAPACITY_PRIMITIVES`]，
    /// 并将全部 5 个旧缓冲推入延迟销毁队列，保证所有在途帧安全退役后释放。
    fn ensure_primitive_buffers_capacity(
        &mut self,
        needed_primitives: usize,
    ) -> Result<(), GpuError> {
        let clamped_need = needed_primitives.min(MAX_CAPACITY_PRIMITIVES as usize);
        if clamped_need <= self.capacity_primitives as usize {
            return Ok(());
        }
        let mut new_cap = self.capacity_primitives.max(4096);
        while (new_cap as usize) < clamped_need && new_cap < MAX_CAPACITY_PRIMITIVES {
            new_cap = new_cap.saturating_mul(2).min(MAX_CAPACITY_PRIMITIVES);
        }
        if new_cap <= self.capacity_primitives {
            return Ok(());
        }

        let max = u64::from(new_cap);
        let blocks = max.div_ceil(u64::from(RADIX_BLOCK));
        let new_slices = FrameBufferSlices::new(
            self.frames.len(),
            max,
            blocks,
            MAX_DRAW_RUNS,
            self.gpu
                .properties
                .limits
                .min_storage_buffer_offset_alignment,
            self.gpu.properties.limits.non_coherent_atom_size,
        );
        let bda_usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let new_keys_a = self.gpu.create_buffer(
            new_slices.total_keys(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "keys-a",
        )?;
        let new_keys_b = self.gpu.create_buffer(
            new_slices.total_keys(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "keys-b",
        )?;
        let new_idx_a = self.gpu.create_buffer(
            new_slices.total_idx(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "idx-a",
        )?;
        let new_idx_b = self.gpu.create_buffer(
            new_slices.total_idx(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "idx-b",
        )?;
        let new_sort_scratch = self.gpu.create_buffer(
            new_slices.total_sort_scratch(),
            bda_usage,
            MemoryKind::DeviceLocal,
            "sort-scratch",
        )?;

        let frames_in_flight = self.frames.len().max(1) as u32;
        let old_keys_a = core::mem::replace(&mut self.keys_a, new_keys_a);
        let old_keys_b = core::mem::replace(&mut self.keys_b, new_keys_b);
        let old_idx_a = core::mem::replace(&mut self.idx_a, new_idx_a);
        let old_idx_b = core::mem::replace(&mut self.idx_b, new_idx_b);
        let old_scratch = core::mem::replace(&mut self.sort_scratch, new_sort_scratch);
        for old_buf in [old_keys_a, old_keys_b, old_idx_a, old_idx_b, old_scratch] {
            self.deferred_ring_destroys
                .defer(self.frame_index, frames_in_flight, old_buf);
        }
        self.frame_slices = new_slices;
        self.capacity_primitives = new_cap;
        self.idx_binding_generation = self.idx_binding_generation.wrapping_add(1);
        Ok(())
    }

    /// 按 2 的幂次倍增扩容持久化显存池，并将旧 `pool_buffer` 推入延迟销毁队列保护在途帧。
    fn grow_persistent_pool(
        &mut self,
        min_required_bytes: u64,
        prim_bytes: usize,
        transform_bytes: usize,
        clip_bytes: usize,
        payload_bytes: usize,
    ) -> Result<(), GpuError> {
        let current_bytes = self.pool_buffer.size;
        let mut target_bytes = current_bytes.max(8 << 20);
        while target_bytes < min_required_bytes && target_bytes < MAX_POOL_CAPACITY_BYTES {
            target_bytes = target_bytes.saturating_mul(2).min(MAX_POOL_CAPACITY_BYTES);
        }
        if target_bytes < min_required_bytes || target_bytes <= current_bytes {
            return Err(GpuError::Allocation(format!(
                "persistent pool exhausted: {min_required_bytes} bytes needed, max {MAX_POOL_CAPACITY_BYTES} bytes"
            )));
        }

        let bda_usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let new_pool_buffer =
            self.gpu
                .create_buffer(target_bytes, bda_usage, MemoryKind::DeviceLocal, "pool")?;
        let mut new_pool = PersistentPool::new(target_bytes as usize);
        let to_u32 = |n: usize| -> Result<u32, GpuError> {
            u32::try_from(n).map_err(|_| GpuError::Allocation("pool allocation exceeds u32".into()))
        };
        let prim_handle = new_pool
            .allocate(to_u32(prim_bytes.max(64 * 1024))?)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let transform_handle = new_pool
            .allocate(to_u32(transform_bytes.max(16 * 1024))?)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let clip_handle = new_pool
            .allocate(to_u32(clip_bytes.max(16 * 1024))?)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;
        let payload_handle = new_pool
            .allocate(to_u32(payload_bytes.max(16 * 1024))?)
            .map_err(|e| GpuError::Allocation(e.to_string()))?;

        let prim_capacity = u64::from(new_pool.capacity_of(prim_handle).unwrap_or(0));
        let transform_capacity = u64::from(new_pool.capacity_of(transform_handle).unwrap_or(0));
        let clip_capacity = u64::from(new_pool.capacity_of(clip_handle).unwrap_or(0));
        let payload_capacity = u64::from(new_pool.capacity_of(payload_handle).unwrap_or(0));

        let frames_in_flight = self.frames.len().max(1) as u32;
        let old_pool_buffer = core::mem::replace(&mut self.pool_buffer, new_pool_buffer);
        self.deferred_ring_destroys
            .defer(self.frame_index, frames_in_flight, old_pool_buffer);
        new_pool.begin_frame(self.pool.current_epoch(), self.current_frame_slot as u32);
        self.pool = new_pool;
        self.prim_handle = prim_handle;
        self.transform_handle = transform_handle;
        self.clip_handle = clip_handle;
        self.payload_handle = payload_handle;
        self.prim_capacity = prim_capacity;
        self.transform_capacity = transform_capacity;
        self.clip_capacity = clip_capacity;
        self.payload_capacity = payload_capacity;
        self.generation.invalidate();
        Ok(())
    }

    /// 确保支撑 `which` 数组的池块可容纳 `len` 个元素；若池空间不足则自动倍增扩容持久化显存池。
    ///
    /// 比较容量前先按元素步长将元素数换算为字节，防止单位混淆导致越界覆写相邻数组。
    fn ensure_pool_capacity(&mut self, len: usize, which: Which) -> Result<(), GpuError> {
        let handle = match which {
            Which::Primitives => self.prim_handle,
            Which::Transforms => self.transform_handle,
            Which::Clips => self.clip_handle,
            Which::Payloads => self.payload_handle,
        };
        // 退役块需隔离等待的 epoch（即当前帧将触发的时间线值）。
        let epoch = self.pool.current_epoch();
        match self
            .pool
            .ensure_capacity(handle, len as u64, which.stride() as u64, epoch)
        {
            Ok((new_handle, capacity)) => {
                let moved = new_handle != handle;
                match which {
                    Which::Primitives => {
                        self.prim_handle = new_handle;
                        self.prim_capacity = u64::from(capacity);
                    }
                    Which::Transforms => {
                        self.transform_handle = new_handle;
                        self.transform_capacity = u64::from(capacity);
                    }
                    Which::Clips => {
                        self.clip_handle = new_handle;
                        self.clip_capacity = u64::from(capacity);
                    }
                    Which::Payloads => {
                        self.payload_handle = new_handle;
                        self.payload_capacity = u64::from(capacity);
                    }
                }
                if moved {
                    // 数组发生搬迁：强制本帧执行全量重传。
                    self.generation.invalidate();
                }
                Ok(())
            }
            Err(crate::tlsf::AllocError::OutOfMemory { .. }) => {
                let req_bytes = len.saturating_mul(which.stride()).max(which.stride());
                let prim_bytes = if matches!(which, Which::Primitives) {
                    req_bytes
                } else {
                    self.prim_capacity as usize
                };
                let transform_bytes = if matches!(which, Which::Transforms) {
                    req_bytes
                } else {
                    self.transform_capacity as usize
                };
                let clip_bytes = if matches!(which, Which::Clips) {
                    req_bytes
                } else {
                    self.clip_capacity as usize
                };
                let payload_bytes = if matches!(which, Which::Payloads) {
                    req_bytes
                } else {
                    self.payload_capacity as usize
                };
                // 预留 2 倍余量以覆盖 TLSF 元数据头与后续帧增量分配。
                let sum = (prim_bytes as u64)
                    .saturating_add(transform_bytes as u64)
                    .saturating_add(clip_bytes as u64)
                    .saturating_add(payload_bytes as u64);
                let min_required = sum.saturating_mul(2).max(16 << 20);
                self.grow_persistent_pool(
                    min_required,
                    prim_bytes,
                    transform_bytes,
                    clip_bytes,
                    payload_bytes,
                )
            }
            Err(err) => Err(GpuError::Allocation(err.to_string())),
        }
    }

    /// 确保宿主可见瞬态上传环的单帧槽位至少可容纳 `needed_slot_bytes` 字节。
    ///
    /// 当密集文本或大型场景单帧上传超出当前槽位容量时，按 2 的幂次自动扩容至安全上限，
    /// 并将旧 `ring_buffer` 推入延迟销毁队列，确保在飞帧的 BDA 散射拷贝安全完成。
    fn ensure_ring_capacity(&mut self, needed_slot_bytes: usize) -> Result<(), GpuError> {
        let current_slot = self.ring.slot_capacity();
        if needed_slot_bytes <= current_slot as usize {
            return Ok(());
        }
        let frames_in_flight = self.frames.len() as u32;
        let Some(new_total) =
            compute_grown_ring_total_bytes(current_slot, needed_slot_bytes, frames_in_flight)
        else {
            return Err(GpuError::Allocation(format!(
                "transient ring exhausted: {needed_slot_bytes} bytes needed, {current_slot} available (max {} bytes)",
                MAX_TRANSIENT_RING_BYTES / u64::from(frames_in_flight.max(1))
            )));
        };
        let new_buffer = self.gpu.create_buffer(
            u64::from(new_total),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "transient-ring",
        )?;
        let old_buffer = core::mem::replace(&mut self.ring_buffer, new_buffer);
        self.deferred_ring_destroys
            .defer(self.frame_index, frames_in_flight, old_buffer);
        self.ring = TransientRing::new(new_total, frames_in_flight);
        self.ring.begin_frame(self.frame_index);
        self.ring_tracker.reset();
        Ok(())
    }

    /// 将瞬态上传环缩容重建至 `target_total_bytes` 并将旧环推入延迟销毁队列，返回回收字节数。
    fn shrink_ring_buffer(&mut self, target_total_bytes: u64) -> u64 {
        let frames_in_flight = self.frames.len().max(1) as u32;
        let min_total = self.ring_tracker.policy().min_resident_bytes;
        let target = target_total_bytes.max(min_total);
        if target >= self.ring_buffer.size {
            return 0;
        }
        let Ok(target_u32) = u32::try_from(target) else {
            return 0;
        };
        let Ok(new_buffer) = self.gpu.create_buffer(
            target,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "transient-ring",
        ) else {
            return 0;
        };
        let old_size = self.ring_buffer.size;
        let old_buffer = core::mem::replace(&mut self.ring_buffer, new_buffer);
        self.deferred_ring_destroys
            .defer(self.frame_index, frames_in_flight, old_buffer);
        self.ring = TransientRing::new(target_u32, frames_in_flight);
        self.ring.begin_frame(self.frame_index);
        old_size.saturating_sub(target)
    }

    /// 离屏渲染单个图层 Pass 并返回帧统计信息。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含设备丢失）。
    pub fn render(&mut self, scene: &SceneUpload<'_>) -> Result<FrameStats, GpuError> {
        self.render_with_damage_internal(scene, None, false, true, vk::ImageLayout::UNDEFINED)
    }

    /// 将单帧渲染至离屏主目标，并在满足全部安全回退守卫时仅局部重绘 `damage` 区域（ADR-0107）。
    ///
    /// # Errors
    /// 透传 Vulkan 错误（含设备丢失）。
    pub fn render_with_damage(
        &mut self,
        scene: &SceneUpload<'_>,
        damage: Option<crate::damage::DamageRect>,
    ) -> Result<FrameStats, GpuError> {
        let rendered = self.offscreen_rendered;
        let layout = self.ensure_offscreen_target()?.layout;
        self.render_with_damage_internal(scene, damage, rendered, true, layout)
    }

    /// 最近一帧是否实际走了 GPU 局部重绘路径。
    #[must_use]
    pub const fn last_frame_partial_redraw(&self) -> bool {
        self.last_frame_partial_redraw
    }

    /// 最近一帧实际采用的局部重绘物理像素脏区（全帧重绘时返回 `None`）。
    #[must_use]
    pub const fn last_frame_render_damage(&self) -> Option<crate::damage::DamageRect> {
        self.last_frame_render_damage
    }

    /// 最近一帧触发全帧回退的具体原因（执行局部重绘时返回 `None`）。
    #[must_use]
    pub const fn last_frame_full_redraw_reason(&self) -> Option<crate::damage::FullRedrawReason> {
        self.last_frame_full_redraw_reason
    }

    /// 主动失效局部重绘历史状态（强制下一帧走全帧 `LOAD_OP_CLEAR`）。
    pub fn invalidate_partial_redraw_history(&mut self) {
        self.offscreen_rendered = false;
        self.last_target_extent = None;
        self.offscreen_preserved_generation = None;
    }

    fn render_with_damage_internal(
        &mut self,
        scene: &SceneUpload<'_>,
        requested_damage: Option<crate::damage::DamageRect>,
        target_previously_rendered: bool,
        wsi_preserves_contents: bool,
        preserved_layout: vk::ImageLayout,
    ) -> Result<FrameStats, GpuError> {
        if self.external_color.is_none() {
            let _ = self.ensure_offscreen_target()?;
        }
        let frame_count = self.frames.len() as u32;
        let frame_slot = (self.frame_index % u64::from(frame_count)) as usize;
        let cmd = self.frames[frame_slot].command_buffer;
        self.current_frame_slot = frame_slot;
        // 复用命令缓冲区前，上次使用该槽位的帧必须已退役。
        self.wait_for_previous_frame()?;
        // 本槽位前序帧已退役，零阻塞聚合读回其跨 Pass GPU 计数器、动态时间戳与挂起捕获。
        if self.frame_index >= u64::from(frame_count) {
            let (visible, runs) = self.read_frame_counters(frame_slot);
            self.retired_visible = visible;
            self.retired_draw_calls = runs;
            self.finalize_retired_slot_capture(frame_slot, false);
        }
        // 围栏等待完成后，至少 `frames_in_flight` 帧前解绑的托管外部纹理已不再被 GPU 引用。
        let completed_generation = self.frame_index.saturating_add(1);
        self.external_textures.reclaim_deferred(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            &mut self.external_heap_cache,
            completed_generation,
            frame_slot,
            self.frame_index,
            frame_count,
        );
        if let Some(atlases) = &self.atlases {
            atlases.reclaim_deferred(
                &self.gpu,
                completed_generation,
                frame_slot,
                self.frame_index,
                frame_count,
            );
        }
        let gpu_ref = &self.gpu;
        self.deferred_depth_destroys
            .drain_ready_with(completed_generation, |depth| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用旧深度附件。
                unsafe {
                    depth.destroy(gpu_ref);
                }
            });
        self.video.reclaim_deferred(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            completed_generation,
        );
        self.custom_viewport.reclaim_deferred(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            completed_generation,
        );
        self.deferred_external_slot_unbinds
            .drain_ready_with(completed_generation, |slot| {
                let _ = self.pipelines.unbind_external_texture(&self.gpu, slot);
                self.external_slots.release(slot);
            });
        // 严格位于 deferred_external_slot_unbinds 之后排空，确保外部描述符槽位完成解绑后再释放 Arc。
        self.deferred_shared_snapshot_arcs
            .drain_ready_with(completed_generation, drop);
        let recycle_epoch = self.snapshot_recycle_epoch;
        let recycled_snapshots = &mut self.recycled_snapshots;
        self.retired_snapshots
            .drain_ready_with(completed_generation, |entry| {
                if entry.recyclable && entry.recycle_epoch == recycle_epoch {
                    recycled_snapshots.push_or_destroy(entry.resources);
                } else {
                    entry.resources.destroy_now();
                }
            });
        self.custom_viewport.promote_pending_attachments(
            &self.gpu,
            &self.pipelines,
            self.frame_index,
        )?;
        self.bc7_atlas.reclaim_deferred(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            completed_generation,
            frame_slot,
            self.frame_index,
            frame_count,
        );
        self.tile_atlas.reclaim_deferred(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            &mut self.external_heap_cache,
            completed_generation,
            frame_slot,
            self.frame_index,
            frame_count,
        );
        self.deferred_evicted_heaps
            .drain_ready_with(completed_generation, |memory| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用已驱逐的共享显存。
                unsafe {
                    self.gpu.device.free_memory(memory, None);
                }
            });
        self.sync_lut_slot(frame_slot)?;
        self.sync_opaque_lut_slot(frame_slot)?;
        self.sync_inspector_params_slot(frame_slot)?;
        self.sync_compare_diff_params_slot(frame_slot)?;
        self.pipelines.sync_atlas_bindings(&self.gpu);
        {
            let gpu = &self.gpu;
            // SAFETY: 命令缓冲区归本渲染器独占，且前序提交围栏已等待完成。
            // 围栏重置延后至紧邻 `submit_graphics_queue2` 前执行，防止提交前失败造成下帧死锁。
            unsafe {
                gpu.device
                    .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            }
        }

        self.stats = FrameStats {
            submitted: scene.primitives.len() as u32,
            ..Default::default()
        };

        // 池的帧生命周期：从共享时间线获取严格递增的 epoch，并按本槽位已退役的时间线值回收隔离块。
        // 多渲染器共享 `Arc<Gpu>` 时必须经原子递增获取时间线值，防止不同窗口发出非递增信号值。
        let timeline_value = self.gpu.timeline.next();
        self.pool.begin_frame(timeline_value, frame_slot as u32);
        let retired_timeline = self.frames[frame_slot].timeline_value;
        if retired_timeline > 0 {
            self.pool.reclaim(retired_timeline);
        }

        let target_extent = match self.external_color {
            Some((_, _, w, h)) => (w, h),
            None => self.size(),
        };
        let upload = if self.exploded_view.is_some() {
            self.prepare_exploded_upload(scene, frame_slot, target_extent)?
        } else {
            self.exploded_active_plan = None;
            self.ensure_primitive_buffers_capacity(scene.primitives.len())?;
            self.sync_sorted_indices_slot(frame_slot);
            self.prepare_upload(scene, frame_slot)?
        };
        self.stats.patches = upload.patch_count;
        self.stats.bytes_uploaded = upload.bytes;

        let ssbo_only_reupload = self.offscreen_preserved_generation == Some(scene.generation);
        let roi_capture_needs_full_redraw = self.pending_roi_capture.is_some_and(|req| {
            let needs_mirror =
                self.external_color.is_some() && !self.external_supports_transfer_src;
            needs_mirror || req.max_z_cutoff.is_some()
        });
        let guards = crate::damage::PartialRedrawGuards {
            scene_diff_whole: (upload.full_upload && !ssbo_only_reupload)
                || self.exploded_active_plan.is_some()
                || roi_capture_needs_full_redraw
                || self
                    .replay_diagnostic_override
                    .unwrap_or(self.live_diagnostic_mode)
                    != crate::capture::DiagnosticViewMode::Normal
                || self.one_shot_capture_mode.is_some()
                || self.capture_mode != crate::capture::CaptureMode::Off,
            camera_changed: self.last_camera != Some(scene.camera),
            theme_changed: self.last_theme_generation != self.lut_generation
                || self.last_opaque_theme_generation != self.opaque_lut_generation
                || self.last_clear_color != self.clear_color,
            external_texture_rebound: self.external_texture_rebound,
            backdrop_active: !scene.backdrops.is_empty() || self.needs_srgb_premul_resolve(),
            custom_viewport_active: self.custom_viewport.has_active_passes(),
            canvas_layer_active: scene.canvas_primitive_count > 0,
            alpha_erase_active: self.external_alpha_erase,
            wsi_preserves_contents,
        };
        let partial_plan = crate::damage::evaluate_partial_redraw_plan(
            target_previously_rendered,
            target_extent,
            self.last_target_extent,
            requested_damage,
            guards,
            preserved_layout,
            self.partial_redraw_max_area_ratio,
        );
        match partial_plan {
            crate::damage::PartialRedrawPlan::Partial {
                damage,
                initial_layout,
            } => {
                self.active_render_damage = Some(damage);
                self.external_initial_layout = initial_layout;
                self.last_frame_partial_redraw = true;
                self.last_frame_render_damage = Some(damage);
                self.last_frame_full_redraw_reason = None;
            }
            crate::damage::PartialRedrawPlan::Full {
                initial_layout,
                reason,
            } => {
                self.active_render_damage = None;
                self.external_initial_layout = initial_layout;
                self.last_frame_partial_redraw = false;
                self.last_frame_render_damage = None;
                self.last_frame_full_redraw_reason = Some(reason);
            }
        }

        // SAFETY: 在提交前命令缓冲区由本帧独占，且围栏已保证前次提交退役。
        unsafe {
            self.gpu.device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
        }
        // 解析本帧生效的三态观测模式（支持一次性单帧武装后自动退回常驻模式）。
        let active_mode = self
            .one_shot_capture_mode
            .take()
            .unwrap_or(self.capture_mode);
        self.active_frame_capture_mode = active_mode;
        self.ensure_depth_transfer_src(active_mode.captures_rt())?;
        if active_mode.records_timing() {
            self.ensure_capture_resources()?;
            if let Some(pool) = &mut self.timing {
                pool.set_enabled(true);
                pool.set_lightweight_enabled(self.lightweight_timing_enabled);
                // SAFETY: 刚开启的自有命令缓冲区，且当前槽位前序帧已退役。
                unsafe {
                    pool.begin_slot(&self.gpu, cmd, frame_slot)?;
                }
            }
            let (vp_w, vp_h) = self
                .external_color
                .map_or(self.target_extent, |(_, _, w, h)| (w, h));
            let used_swapchain_mirror = active_mode.captures_rt()
                && self.external_color.is_some()
                && !self.external_supports_transfer_src;
            let frozen_scene = active_mode
                .captures_rt()
                .then(|| self.snapshot_frozen_scene(scene, (vp_w, vp_h)));
            if let Some(old_pending) = self.slot_captures[frame_slot].take() {
                for tex in old_pending.rt_collector.textures {
                    // SAFETY: 目标槽位前序帧围栏已退役，不再被 GPU 引用。
                    unsafe { tex.destroy(&self.gpu) };
                }
            }
            self.slot_captures[frame_slot] = Some(PendingSlotCapture {
                mode: active_mode,
                frame_index: self.frame_index,
                epoch: self.capture_epoch,
                viewport_extent: (vp_w, vp_h),
                used_swapchain_mirror,
                rt_collector: crate::capture::FrameRtCollector::new(vp_w, vp_h),
                frozen_scene,
            });
        } else if self.lightweight_timing_enabled
            && let Some(pool) = &mut self.timing
        {
            pool.set_lightweight_enabled(true);
            // SAFETY: 刚开启的自有命令缓冲区，且当前槽位前序帧已退役；仅记录最小起止标记，不分配捕获资源。
            unsafe {
                pool.begin_slot(&self.gpu, cmd, frame_slot)?;
            }
        }
        // `record_frame` 内部的 `PassScope` 负责完整事件树、时间戳、Indirect 回读与混合 RT 截存。
        self.record_frame(cmd, scene, &upload, frame_slot)?;
        self.active_frame_capture_mode = crate::capture::CaptureMode::Off;

        {
            let gpu = &self.gpu;
            let fence = self.frames[frame_slot].in_flight;
            // SAFETY: 命令缓冲区刚结束录制且仅提交一次。
            unsafe {
                gpu.device.end_command_buffer(cmd)?;
                // 离屏路径无 `image_available` 等待；仅在需要呈现时才触发二值呈现信号量。
                // 使用 `vkQueueSubmit2` 以在同一提交中同时触发时间线信号量与二值呈现信号量。
                let mut signal_infos = [
                    // 时间线信号量携带本帧时间线值；二值信号量忽略 value 字段。
                    vk::SemaphoreSubmitInfo::default()
                        .semaphore(gpu.timeline.semaphore)
                        .value(timeline_value),
                    vk::SemaphoreSubmitInfo::default(),
                ];
                let signal_count = if self.external_present {
                    // 触发当前已获取交换链图像专属的信号量，避免与未完成呈现产生信号量复用冲突。
                    let signal_sem = if self.external_signal != vk::Semaphore::null() {
                        self.external_signal
                    } else {
                        self.present_semaphore
                    };
                    signal_infos[1] = vk::SemaphoreSubmitInfo::default()
                        .semaphore(signal_sem)
                        .value(0);
                    2
                } else {
                    1
                };
                // 若为借用的交换链图像，须等待呈现引擎交出所有权。等待数组置于栈上，零堆分配。
                let (wait_infos, wait_count) =
                    if let Some(wait_info) = external_ready_wait_info(self.external_ready) {
                        ([wait_info], 1)
                    } else {
                        ([vk::SemaphoreSubmitInfo::default()], 0)
                    };
                let command_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
                let submit = vk::SubmitInfo2::default()
                    .command_buffer_infos(&command_infos)
                    .wait_semaphore_infos(&wait_infos[..wait_count])
                    .signal_semaphore_infos(&signal_infos[..signal_count]);
                gpu.device.reset_fences(&[fence])?;
                if let Err(err) = gpu.submit_graphics_queue2(&[submit], fence) {
                    if matches!(err, GpuError::DeviceLost) {
                        self.purge_snapshot_recycle_pool();
                    }
                    return Err(err);
                }
            }
        }
        self.frames[frame_slot].timeline_value = timeline_value;
        // 帧已成功提交至 GPU：持久化池现已持有该版本场景，可确认提交版本号。
        self.generation.commit();
        self.offscreen_preserved_generation = None;
        self.frame_index += 1;
        self.active_render_damage = None;
        self.external_initial_layout = vk::ImageLayout::UNDEFINED;
        if self.external_color.is_none() {
            self.offscreen_rendered = true;
        }
        self.last_camera = Some(scene.camera);
        self.last_theme_generation = self.lut_generation;
        self.last_opaque_theme_generation = self.opaque_lut_generation;
        self.last_clear_color = self.clear_color;
        self.last_target_extent = Some(target_extent);
        self.external_texture_rebound = false;

        // 记录本帧瞬态上传环用量并在持续低水位时弹性缩容，旧环经 `deferred_ring_destroys` 安全回收。
        let ring_usage = u64::from(upload.bytes).saturating_mul(u64::from(frame_count));
        if ring_usage == 0 {
            if let Some(target_bytes) = self.ring_tracker.record_idle_frame(self.ring_buffer.size) {
                let _ = self.shrink_ring_buffer(target_bytes);
            }
        } else if let StagingDecision::Shrink { target_bytes } = self
            .ring_tracker
            .evaluate(self.ring_buffer.size, ring_usage)
        {
            let _ = self.shrink_ring_buffer(target_bytes);
        }

        Ok(self.stats)
    }

    /// 录制爆炸视图 3D 段「清零计数 → `cull_exploded` → 8 趟基数排序 → `indirect_single`」。
    #[expect(clippy::too_many_arguments)]
    fn record_cull_sort_indirect_exploded(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        camera: Camera,
        prim_start: u32,
        n: u32,
        frame_slot: usize,
        exploded_pipes: crate::pipeline::ExplodedPipelineSet,
        exploded_params_bda: u64,
        emit_marks: bool,
    ) -> Result<usize, GpuError> {
        let pass_index = self.frame_pass_counts.get(frame_slot).copied().unwrap_or(0) as usize;
        if let Some(slot_passes) = self.frame_pass_counts.get_mut(frame_slot) {
            *slot_passes = slot_passes.saturating_add(1);
        }
        self.stats.render_passes = self.stats.render_passes.saturating_add(1);

        let keys_offset = self.frame_slices.keys_offset(frame_slot);
        let idx_offset = self.frame_slices.idx_offset(frame_slot);
        let scratch_offset = self.frame_slices.sort_scratch_offset(frame_slot);
        let commands_offset = self.frame_slices.commands_offset(frame_slot);
        let counters_offset = self
            .frame_slices
            .counters_pass_offset(frame_slot, pass_index);

        // SAFETY: 自有命令缓冲区，清零当前 Pass 专属 64B 计数器切片。
        unsafe {
            self.gpu
                .device
                .cmd_fill_buffer(cmd, self.counters.raw, counters_offset, 64, 0);
        }
        self.clear_keys_tail(cmd, n, frame_slot)?;
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE)];
        // SAFETY: 向自有命令缓冲区录制内存屏障。
        unsafe {
            self.gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&barrier),
            );
        }

        if n > 0 {
            let pc = PushConstants {
                frame: self.frame_constants_for_pass(scene, frame_slot, camera, prim_start),
                prim_count: n,
                scratch_bda: self.keys_a.address + keys_offset,
                scratch_bda2: self.counters.address + counters_offset,
                scratch_bda3: self.idx_a.address + idx_offset,
                scratch_bda4: exploded_params_bda,
                ..Default::default()
            };
            let _ = emit_marks;
            let cull_scope = self.begin_capture_scope(
                cmd,
                frame_slot,
                Some(0),
                format!("CullExploded(pass={pass_index})"),
                crate::capture::PassEventKind::Cull {
                    pass_index: pass_index as u32,
                },
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                prim_start,
                n,
            );
            self.dispatch_raw_compute(
                cmd,
                exploded_pipes.cull_exploded,
                &pc,
                n.div_ceil(256),
                frame_slot,
            );
            self.stats.compute_dispatches += 1;
            self.end_capture_scope(cmd, frame_slot, cull_scope);

            let sort_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE)];
            // SAFETY: 同上。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&sort_barrier),
                );
            }

            let sort_scope = self.begin_capture_scope(
                cmd,
                frame_slot,
                Some(0),
                format!("SortExploded(pass={pass_index})"),
                crate::capture::PassEventKind::Sort {
                    pass_index: pass_index as u32,
                },
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                prim_start,
                n,
            );
            let blocks = n.div_ceil(RADIX_BLOCK);
            for pass in 0..RADIX_PASSES {
                let (src_keys, dst_keys, src_idx, dst_idx) = if pass % 2 == 0 {
                    (&self.keys_a, &self.keys_b, &self.idx_a, &self.idx_b)
                } else {
                    (&self.keys_b, &self.keys_a, &self.idx_b, &self.idx_a)
                };
                let shift = pass * 8;

                let mut hist = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda: src_keys.address + keys_offset,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortHist,
                    &mut hist,
                    blocks,
                    frame_slot,
                );
                self.pipeline_barrier(cmd);

                let mut scan = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortScan,
                    &mut scan,
                    1,
                    frame_slot,
                );
                self.pipeline_barrier(cmd);

                let mut scatter = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda: src_keys.address + keys_offset,
                    scratch_bda2: dst_keys.address + keys_offset,
                    scratch_bda3: src_idx.address + idx_offset,
                    scratch_bda4: dst_idx.address + idx_offset,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortScatter,
                    &mut scatter,
                    blocks,
                    frame_slot,
                );
                self.stats.sort_dispatches += 3;
                self.stats.compute_dispatches += 3;
                self.pipeline_barrier(cmd);
            }
            self.end_capture_scope(cmd, frame_slot, sort_scope);
        } else {
            let _ = emit_marks;
        }

        let indirect_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            Some(0),
            format!("IndirectExploded(pass={pass_index})"),
            crate::capture::PassEventKind::Indirect {
                pass_index: pass_index as u32,
            },
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            prim_start,
            n,
        );
        let ind_pc = PushConstants {
            prim_count: n,
            aux: 1,
            scratch_bda: self.keys_a.address + keys_offset,
            scratch_bda2: self.commands.address + commands_offset,
            scratch_bda3: self.counters.address + counters_offset,
            ..Default::default()
        };
        self.dispatch_raw_compute(cmd, exploded_pipes.indirect_single, &ind_pc, 1, frame_slot);
        self.stats.compute_dispatches += 1;
        self.end_capture_scope(cmd, frame_slot, indirect_scope);

        let draw_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(
                vk::PipelineStageFlags2::DRAW_INDIRECT | vk::PipelineStageFlags2::VERTEX_SHADER,
            )
            .dst_access_mask(
                vk::AccessFlags2::INDIRECT_COMMAND_READ | vk::AccessFlags2::SHADER_READ,
            )];
        // SAFETY: 同上。
        unsafe {
            self.gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&draw_barrier),
            );
        }

        Ok(pass_index)
    }

    /// 对当前帧槽位录制一次「清零计数 → 视口剔除（可选 Z 区间）→ 基数排序 → 间接命令压缩」。
    #[allow(clippy::too_many_arguments)]
    fn record_cull_sort_indirect(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        camera: Camera,
        key_prefix: u64,
        prim_start: u32,
        n: u32,
        frame_slot: usize,
        min_z: u32,
        max_z: u32,
        emit_marks: bool,
    ) -> Result<usize, GpuError> {
        let pass_index = self.frame_pass_counts.get(frame_slot).copied().unwrap_or(0) as usize;
        if let Some(slot_passes) = self.frame_pass_counts.get_mut(frame_slot) {
            *slot_passes = slot_passes.saturating_add(1);
        }
        self.stats.render_passes = self.stats.render_passes.saturating_add(1);

        let keys_offset = self.frame_slices.keys_offset(frame_slot);
        let idx_offset = self.frame_slices.idx_offset(frame_slot);
        let scratch_offset = self.frame_slices.sort_scratch_offset(frame_slot);
        let commands_offset = self.frame_slices.commands_offset(frame_slot);
        let counters_offset = self
            .frame_slices
            .counters_pass_offset(frame_slot, pass_index);

        // ---- 清零本 Pass 独立 64B 计数器切片（避免多 Pass 覆写前序统计） -------
        // SAFETY: 自有命令缓冲区，向当前 Pass 专属 64 字节计数器区域写入 64 字节零值。
        unsafe {
            self.gpu
                .device
                .cmd_fill_buffer(cmd, self.counters.raw, counters_offset, 64, 0);
        }

        // ---- 3. 视口剔除 -----------------------------------------------------
        // 未使用槽位预填充最大键值使其排到末尾（供 `indirect.comp` 哨兵终止）；
        // 必须在剔除 Pass 之前执行，剔除 Pass 会覆写 `[0, visible)` 槽位。
        self.clear_keys_tail(cmd, n, frame_slot)?;
        let barrier = vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE);
        let barriers = [barrier];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            self.gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&barriers),
            );
        }
        let _ = emit_marks;
        let cull_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            Some(0),
            format!("Cull(pass={pass_index})"),
            crate::capture::PassEventKind::Cull {
                pass_index: pass_index as u32,
            },
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            prim_start,
            n,
        );
        let mut pc = PushConstants {
            frame: self.frame_constants_for_pass(scene, frame_slot, camera, prim_start),
            prim_count: n,
            digit: min_z,
            aux: max_z,
            scratch_bda: self.keys_a.address + keys_offset,
            scratch_bda2: self.counters.address + counters_offset,
            scratch_bda3: self.idx_a.address + idx_offset,
            scratch_bda4: key_prefix,
            scratch_bda5: self
                .active_render_damage
                .and_then(crate::damage::DamageRect::pack_u64)
                .unwrap_or(0),
            ..Default::default()
        };
        self.dispatch(
            cmd,
            crate::pipeline::ComputeStage::Cull,
            &mut pc,
            n.div_ceil(256),
            frame_slot,
        );
        self.stats.compute_dispatches += 1;
        self.end_capture_scope(cmd, frame_slot, cull_scope);

        // ---- 4. 基数排序 -----------------------------------------------------
        let sort_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            Some(0),
            format!("Sort(pass={pass_index})"),
            crate::capture::PassEventKind::Sort {
                pass_index: pass_index as u32,
            },
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            prim_start,
            n,
        );
        if n > 0 {
            let barrier = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE);
            let barriers = [barrier];
            // SAFETY: 向自有命令缓冲区录制命令。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&barriers),
                );
            }

            let blocks = n.div_ceil(RADIX_BLOCK);
            for pass in 0..RADIX_PASSES {
                let (src_keys, dst_keys, src_idx, dst_idx) = if pass % 2 == 0 {
                    (&self.keys_a, &self.keys_b, &self.idx_a, &self.idx_b)
                } else {
                    (&self.keys_b, &self.keys_a, &self.idx_b, &self.idx_a)
                };
                let shift = pass * 8;

                let mut hist = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda: src_keys.address + keys_offset,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortHist,
                    &mut hist,
                    blocks,
                    frame_slot,
                );
                self.pipeline_barrier(cmd);

                let mut scan = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortScan,
                    &mut scan,
                    1,
                    frame_slot,
                );
                self.pipeline_barrier(cmd);

                let mut scatter = PushConstants {
                    prim_count: n,
                    digit: shift,
                    block_count: blocks,
                    scratch_bda: src_keys.address + keys_offset,
                    scratch_bda2: dst_keys.address + keys_offset,
                    scratch_bda3: src_idx.address + idx_offset,
                    scratch_bda4: dst_idx.address + idx_offset,
                    scratch_bda5: self.sort_scratch.address + scratch_offset,
                    ..Default::default()
                };
                self.dispatch(
                    cmd,
                    crate::pipeline::ComputeStage::SortScatter,
                    &mut scatter,
                    blocks,
                    frame_slot,
                );
                self.stats.sort_dispatches += 3;
                self.stats.compute_dispatches += 3;
                self.pipeline_barrier(cmd);
            }
        }

        self.end_capture_scope(cmd, frame_slot, sort_scope);

        // ---- 5. 间接命令压缩 -------------------------------------------------
        let indirect_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            Some(0),
            format!("Indirect(pass={pass_index})"),
            crate::capture::PassEventKind::Indirect {
                pass_index: pass_index as u32,
            },
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::DRAW_INDIRECT,
            prim_start,
            n,
        );
        let mut pc = PushConstants {
            prim_count: n,
            aux: MAX_DRAW_RUNS,
            scratch_bda: self.keys_a.address + keys_offset,
            scratch_bda2: self.commands.address + commands_offset,
            scratch_bda3: self.counters.address + counters_offset,
            ..Default::default()
        };
        self.dispatch(
            cmd,
            crate::pipeline::ComputeStage::Indirect,
            &mut pc,
            1,
            frame_slot,
        );
        self.stats.compute_dispatches += 1;

        // 计算阶段写入了绘制命令与批次数；必须通过屏障显式对 `DRAW_INDIRECT` 阶段可见，
        // 观测态同时合并 `TRANSFER_READ` 屏障以便紧随其后异步拷出 256B `indirect.comp` 命令。
        let record_indirect_copy = self.active_frame_capture_mode.records_timing()
            && pass_index < MAX_PASSES_PER_FRAME
            && self.indirect_readback_buffer.is_some();
        {
            let mut dst_stage =
                vk::PipelineStageFlags2::DRAW_INDIRECT | vk::PipelineStageFlags2::VERTEX_SHADER;
            let mut dst_access =
                vk::AccessFlags2::INDIRECT_COMMAND_READ | vk::AccessFlags2::SHADER_READ;
            if record_indirect_copy {
                dst_stage |= vk::PipelineStageFlags2::TRANSFER;
                dst_access |= vk::AccessFlags2::TRANSFER_READ;
            }
            let barrier = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(dst_stage)
                .dst_access_mask(dst_access);
            let barriers = [barrier];
            // SAFETY: 向自有命令缓冲区录制命令。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&barriers),
                );
            }
        }
        if record_indirect_copy && let Some(rb_buf) = &self.indirect_readback_buffer {
            let dst_offset = (frame_slot as u64)
                .saturating_mul(self.indirect_readback_slot_stride)
                .saturating_add(
                    (pass_index as u64)
                        .saturating_mul(crate::capture::INDIRECT_READBACK_BYTES_PER_PASS),
                );
            let region = [vk::BufferCopy::default()
                .src_offset(commands_offset)
                .dst_offset(dst_offset)
                .size(crate::capture::INDIRECT_READBACK_BYTES_PER_PASS)];
            // SAFETY: `self.commands` 具备 `TRANSFER_SRC` 且已通过上方屏障，拷贝 256B 至本槽位专属回读区。
            unsafe {
                self.gpu
                    .device
                    .cmd_copy_buffer(cmd, self.commands.raw, rb_buf.raw, &region);
            }
        }
        self.end_capture_scope(cmd, frame_slot, indirect_scope);
        Ok(pass_index)
    }

    fn record_frame(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        upload: &UploadPlan,
        frame_slot: usize,
    ) -> Result<(), GpuError> {
        if let Some(slot_passes) = self.frame_pass_counts.get_mut(frame_slot) {
            *slot_passes = 0;
        }
        let frames_in_flight = self.frames.len() as u32;
        let inspect_needs_mirror = self.active_frame_capture_mode.captures_rt()
            && self.external_color.is_some()
            && !self.external_supports_transfer_src;
        let roi_capture_needs_mirror = self.pending_roi_capture.is_some()
            && self.external_color.is_some()
            && !self.external_supports_transfer_src;
        let needs_resolve = self.needs_srgb_premul_resolve();
        let has_backdrops = !scene.backdrops.is_empty();
        self.backdrop_blur.begin_frame(
            &self.gpu,
            self.external_color,
            self.external_color_format,
            has_backdrops,
            has_backdrops || inspect_needs_mirror || roi_capture_needs_mirror || needs_resolve,
            needs_resolve,
            self.frame_index,
            frames_in_flight,
        )?;

        let root_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            None,
            "FrameRoot".to_string(),
            crate::capture::PassEventKind::FrameRoot,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            0,
            scene.primitives.len() as u32,
        );
        let root_event_id = root_scope.map(|(id, _)| id);
        if self.lightweight_timing_enabled
            && let Some(pool) = &mut self.timing
        {
            // SAFETY: 命令缓冲区处于录制状态且本帧已调用 `begin_slot`。
            unsafe {
                pool.write_lightweight_frame_start(&self.gpu, cmd, frame_slot);
            }
        }

        // ---- 0. 非阻塞外部纹理布局过渡、异步外部纹理/图集/BC7/瓦片批量上传与帧内纹理模糊 ---
        let upload_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            root_event_id,
            "Upload".to_string(),
            crate::capture::PassEventKind::Upload,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
            0,
            0,
        );
        self.external_textures
            .record_pending_transitions(&self.gpu, cmd);
        self.external_textures.record_pending_uploads(
            &self.gpu,
            cmd,
            frame_slot,
            self.frame_index,
            frames_in_flight,
        )?;
        if let Some(atlases) = &self.atlases {
            atlases.record_pending_uploads(
                &self.gpu,
                cmd,
                frame_slot,
                self.frame_index,
                frames_in_flight,
            )?;
            // 录制待上传队列时既有可变页可能触发阶梯扩容并递增 `binding_generation`，
            // 必须在后续绘制通道前同步描述符绑定以确保当帧采样新页（未变化时仅 O(1) 整数比较）。
            self.pipelines.sync_atlas_bindings(&self.gpu);
        }
        self.bc7_atlas.record_pending_uploads(
            &self.gpu,
            cmd,
            frame_slot,
            self.frame_index,
            frames_in_flight,
        )?;
        self.tile_atlas.record_pending_uploads(
            &self.gpu,
            cmd,
            frame_slot,
            self.frame_index,
            frames_in_flight,
        )?;
        let lw_record_blur =
            self.lightweight_timing_enabled && self.backdrop_blur.has_pending_texture_blurs();
        if lw_record_blur && let Some(pool) = &mut self.timing {
            // SAFETY: 命令缓冲区处于录制状态且本帧已调用 `begin_slot`。
            unsafe {
                pool.write_lightweight_blur_start(&self.gpu, cmd, frame_slot);
            }
        }
        self.backdrop_blur.record_pending_texture_blurs(
            &self.gpu,
            &mut self.pipelines,
            &self.external_textures,
            &self.video,
            &self.bc7_atlas,
            &mut self.stats,
            cmd,
            frame_slot,
            self.frame_index,
            frames_in_flight,
        )?;
        if lw_record_blur && let Some(pool) = &mut self.timing {
            // SAFETY: 命令缓冲区处于录制状态且本帧已调用 `begin_slot`。
            unsafe {
                pool.write_lightweight_blur_end(&self.gpu, cmd, frame_slot);
            }
        }
        self.end_capture_scope(cmd, frame_slot, upload_scope);

        let patches_offset = self.frame_slices.patches_offset(frame_slot);

        // ---- 1/2. 增量散布更新 -----------------------------------------------
        if upload.patch_count > 0 {
            let scatter_scope = self.begin_capture_scope(
                cmd,
                frame_slot,
                root_event_id,
                "Scatter".to_string(),
                crate::capture::PassEventKind::Scatter,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                0,
                upload.patch_count,
            );
            let mut pc = PushConstants {
                prim_count: upload.patch_count,
                scratch_bda: self.patches.address + patches_offset,
                scratch_bda2: self.pool_buffer.address,
                scratch_bda3: self.ring_buffer.address,
                ..Default::default()
            };
            // 写前屏障：pool_buffer 在并发在飞帧间共享，必须先等上一帧 Cull/Vertex 读取及前序 Scatter 写完成，
            // 避免连续平移更新图元时触发 Vulkan WAR/WAW 数据竞争导致单帧闪跳。
            let pre_barriers = [scatter_pre_barrier()];
            // SAFETY: 向自有命令缓冲区录制命令。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&pre_barriers),
                );
            }
            // 每个补丁一个工作组：着色器用全部 64 个通道并行拷贝。
            self.dispatch(
                cmd,
                crate::pipeline::ComputeStage::Scatter,
                &mut pc,
                upload.patch_count,
                frame_slot,
            );
            self.stats.compute_dispatches += 1;
            let barrier = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(
                    vk::PipelineStageFlags2::COMPUTE_SHADER
                        | vk::PipelineStageFlags2::VERTEX_SHADER,
                )
                .dst_access_mask(vk::AccessFlags2::SHADER_READ);
            let barriers = [barrier];
            // SAFETY: 向自有命令缓冲区录制命令。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&barriers),
                );
            }
            self.end_capture_scope(cmd, frame_slot, scatter_scope);
        }

        let active_format = if self.external_color.is_some() {
            self.external_color_format
        } else {
            COLOR_FORMAT
        };
        let has_glyph_weight = self.backdrop_blur.is_using_glyph_weight();
        if let Some(plan) = self.exploded_active_plan.take() {
            let exploded_pipes = self.pipelines.ensure_exploded_pipelines_for_target(
                &self.gpu,
                active_format,
                has_glyph_weight,
            )?;
            let overlay_graphics = self.pipelines.graphics_tier0_for_target(
                &self.gpu,
                active_format,
                has_glyph_weight,
            )?;

            if !plan.freeze_custom_viewports {
                self.custom_viewport.record_passes(
                    &self.gpu,
                    cmd,
                    self.frame_index,
                    frame_slot,
                    self.pipelines.sets[frame_slot],
                    self.pipelines.set_layout,
                    None,
                );
            }

            let mut color_cleared = self.external_color.is_some()
                && !self.external_clear_color_attachment
                && !self.backdrop_blur.is_using_scratch();

            // 可选语义舞台暗场底板（2D 平面，硬件 Scissor 严格约束在 `host_content_vp` 内）。
            if plan.stage_count > 0 {
                let stage_pass = self.record_cull_sort_indirect(
                    cmd,
                    scene,
                    scene.camera,
                    (PassLayer::Ui as u64) << 56,
                    plan.stage_start,
                    plan.stage_count,
                    frame_slot,
                    0,
                    0,
                    !color_cleared,
                )?;
                self.begin_rendering(cmd, frame_slot, !color_cleared)?;
                self.record_graphics_with_scissor(
                    cmd,
                    scene,
                    frame_slot,
                    stage_pass,
                    overlay_graphics,
                    scene.camera,
                    plan.stage_start,
                    Some(plan.host_scissor),
                );
                self.end_rendering(cmd);
                color_cleared = true;
                self.record_pass_reuse_barrier(cmd);
            }

            // 段 1（3D 爆炸段）：`cull_exploded` -> 8 趟基数排序 -> `indirect_single` -> `exploded_uber`。
            if plan.seg3d_count > 0 || !color_cleared {
                let pass_index = self.record_cull_sort_indirect_exploded(
                    cmd,
                    scene,
                    scene.camera,
                    0,
                    plan.seg3d_count,
                    frame_slot,
                    exploded_pipes,
                    plan.params_bda,
                    !color_cleared,
                )?;
                self.begin_rendering(cmd, frame_slot, !color_cleared)?;
                self.record_graphics_exploded(
                    cmd,
                    scene,
                    frame_slot,
                    pass_index,
                    exploded_pipes.exploded_uber,
                    scene.camera,
                    0,
                    plan.host_scissor,
                    plan.params_bda,
                );
                self.end_rendering(cmd);
            }

            // 段 2（2D 屏幕叠加段）：DevTools 停靠抽屉 + 爆炸视图双胶囊 HUD + 2D 投影标签。
            if plan.overlay_2d_count > 0 {
                self.record_pass_reuse_barrier(cmd);
                let overlay_pass = self.record_cull_sort_indirect(
                    cmd,
                    scene,
                    scene.camera,
                    scene.key_prefix,
                    plan.overlay_2d_start,
                    plan.overlay_2d_count,
                    frame_slot,
                    0,
                    0,
                    false,
                )?;
                self.begin_rendering(cmd, frame_slot, false)?;
                self.record_graphics(
                    cmd,
                    scene,
                    frame_slot,
                    overlay_pass,
                    overlay_graphics,
                    scene.camera,
                    plan.overlay_2d_start,
                );
                self.end_rendering(cmd);
            }

            // 帧末最终颜色目标截存与主帧后 ROI GPU Blit 降采样捕获（位于 PRESENT_SRC_KHR 转换及离屏镜像回拷之前）。
            self.capture_final_color_if_inspect(cmd, frame_slot, root_event_id)?;
            self.record_post_frame_roi_capture_if_pending(cmd, frame_slot, root_event_id)?;

            let resolve_pipe =
                if self.backdrop_blur.is_using_scratch() && self.needs_srgb_premul_resolve() {
                    Some(self.pipelines.ensure_srgb_premul_resolve_for_target(
                        &self.gpu,
                        active_format,
                        has_glyph_weight,
                    )?)
                } else {
                    None
                };
            self.finish_frame_color_output(cmd, frame_slot, root_event_id, resolve_pipe)?;
            self.backdrop_blur.release_frame_pool_handles();
            if self.lightweight_timing_enabled
                && let Some(pool) = &mut self.timing
            {
                // SAFETY: 命令缓冲区处于录制状态且本帧已调用 `begin_slot`。
                unsafe {
                    pool.write_lightweight_frame_end(&self.gpu, cmd, frame_slot);
                }
            }
            self.end_capture_scope(cmd, frame_slot, root_scope);
            return Ok(());
        }

        let mut tier1_mask = 0u8;
        if self.external_alpha_erase {
            tier1_mask |= crate::pipeline::TIER1_SLOT_UBER_ALPHA_ERASE;
        }
        if !scene.backdrops.is_empty() {
            tier1_mask |= crate::pipeline::TIER1_SLOT_BACKDROP_PAIR;
        }
        if self.needs_srgb_premul_resolve() {
            tier1_mask |= crate::pipeline::TIER1_SLOT_SRGB_PREMUL_RESOLVE;
        }
        let active_graphics = if tier1_mask != 0 {
            self.pipelines.ensure_tier1_graphics_slots_for_target(
                &self.gpu,
                active_format,
                has_glyph_weight,
                tier1_mask,
            )?
        } else {
            self.pipelines
                .graphics_tier0_for_target(&self.gpu, active_format, has_glyph_weight)?
        };
        let effective_diag = self
            .replay_diagnostic_override
            .unwrap_or(self.live_diagnostic_mode);
        self.active_diagnostic_pipelines =
            if crate::diagnostic_pipelines::mode_requires_diagnostic_pipelines(effective_diag) {
                Some(self.pipelines.ensure_diagnostic_pipelines_for_target(
                    &self.gpu,
                    active_format,
                    has_glyph_weight,
                )?)
            } else {
                None
            };

        // 在 UI 主 Pass 开启前录制全部活跃的离屏 3D 视口 Pass，确保同帧 UI 可直接采样无黑帧。
        // 关闭态传 `None` 零分配；开启态经 `CaptureSink` 自动录制 `pre_render`/`record_pass` 与按需截存。
        if self.active_frame_capture_mode.records_timing()
            && let (Some(pool), Some(pending)) = (
                self.timing.as_mut(),
                self.slot_captures[frame_slot].as_mut(),
            )
        {
            let mut sink = crate::capture::CaptureSink::new(
                &self.gpu,
                cmd,
                frame_slot,
                self.active_frame_capture_mode,
                pool,
                &mut pending.rt_collector,
                root_event_id,
            );
            self.custom_viewport.record_passes(
                &self.gpu,
                cmd,
                self.frame_index,
                frame_slot,
                self.pipelines.sets[frame_slot],
                self.pipelines.set_layout,
                Some(&mut sink),
            );
        } else {
            self.custom_viewport.record_passes(
                &self.gpu,
                cmd,
                self.frame_index,
                frame_slot,
                self.pipelines.sets[frame_slot],
                self.pipelines.set_layout,
                None,
            );
        }

        let total_prims = scene.primitives.len() as u32;
        let canvas_count = scene.canvas_primitive_count.min(total_prims);
        let ui_start = canvas_count;
        let ui_count = total_prims.saturating_sub(canvas_count);
        let mut color_cleared =
            self.external_color.is_some() && !self.external_clear_color_attachment;

        let mut last_graphics_event_id: Option<u32> = None;

        if let Some(mut lm_pc) = self.live_motion
            && lm_pc.opacity > 0.001
        {
            let (lm_w, lm_h) = self
                .external_color
                .map_or_else(|| self.size(), |(_, _, w, h)| (w, h));
            let lm_extent = vk::Extent2D {
                width: lm_w,
                height: lm_h,
            };
            if lm_extent.width > 0 && lm_extent.height > 0 {
                if lm_pc.resolution[0] <= 0.0 || lm_pc.resolution[1] <= 0.0 {
                    lm_pc.resolution = [lm_extent.width as f32, lm_extent.height as f32];
                }
                // SAFETY: 管线仅在格式/MRT 变更时重建，单线程渲染主循环无并发借用。
                unsafe {
                    self.live_motion_pipeline.ensure_pipeline(
                        &self.gpu,
                        self.gpu.pipeline_cache(),
                        active_format,
                        crate::pipeline::DEPTH_FORMAT,
                        has_glyph_weight,
                    )?;
                }
                let clear_first = !color_cleared;
                self.begin_rendering(cmd, frame_slot, clear_first)?;
                // SAFETY: 处于活跃动态渲染 Pass 内，且管线已按当前格式完成准备。
                unsafe {
                    self.live_motion_pipeline
                        .record(&self.gpu, cmd, lm_extent, &lm_pc);
                }
                self.end_rendering(cmd);
                color_cleared = true;
                if canvas_count > 0 || ui_count > 0 || !scene.backdrops.is_empty() {
                    self.record_pass_reuse_barrier(cmd);
                }
            }
        }

        if canvas_count > 0 {
            let canvas_camera = scene.canvas_camera.unwrap_or(scene.camera);
            let canvas_prefix = (PassLayer::Canvas as u64) << 56;
            let pass_index = self.record_cull_sort_indirect(
                cmd,
                scene,
                canvas_camera,
                canvas_prefix,
                0,
                canvas_count,
                frame_slot,
                0,
                0,
                true,
            )?;
            let canvas_scope = self.begin_capture_scope(
                cmd,
                frame_slot,
                root_event_id,
                format!("CanvasPass(pass={pass_index})"),
                crate::capture::PassEventKind::CanvasPass {
                    pass_index: pass_index as u32,
                },
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                0,
                canvas_count,
            );
            // 保留已由 LiveMotion 等底层 Pass 写入的颜色缓冲，避免二次清屏抹除实时动效。
            self.begin_rendering(cmd, frame_slot, !color_cleared)?;
            self.record_graphics(
                cmd,
                scene,
                frame_slot,
                pass_index,
                active_graphics,
                canvas_camera,
                0,
            );
            self.end_rendering(cmd);
            self.end_capture_scope(cmd, frame_slot, canvas_scope);
            last_graphics_event_id = canvas_scope.map(|(id, _)| id);
            color_cleared = true;

            if ui_count == 0 {
                self.capture_final_depth_if_inspect(cmd, frame_slot, last_graphics_event_id)?;
            }
            if ui_count > 0 || !scene.backdrops.is_empty() {
                self.record_pass_reuse_barrier(cmd);
            }
        }

        let roi_cutoff = self.pending_roi_capture.and_then(|req| req.max_z_cutoff);
        if roi_cutoff == Some(0) {
            if !color_cleared {
                self.begin_rendering(cmd, frame_slot, true)?;
                self.end_rendering(cmd);
                color_cleared = true;
            }
            self.record_post_frame_roi_capture_if_pending(cmd, frame_slot, root_event_id)?;
            if ui_count > 0 || !scene.backdrops.is_empty() {
                self.record_pass_reuse_barrier(cmd);
            }
        }

        if ui_count > 0 || !color_cleared {
            let clear_first = !color_cleared;
            let emit_marks = !color_cleared;
            let (tiers, tier_count) = backdrop_overlay_split_tiers(scene.backdrops);
            let active_roi_cutoff = roi_cutoff.filter(|&z| z > 0);
            let (split_points, split_count) =
                merge_z_split_points(&tiers[..tier_count], active_roi_cutoff);
            if split_count > 0 {
                // 多段后景切分（ADR-0067）与预浮层 ROI 截断切点归并（ADR-0133）：
                // 按去重升序切点逐段绘制，严格在 `z < cutoff` 的 `UiPass` 与 `split_z < cutoff` 的
                // `BackdropComposite` 完成后、且在 `BackdropComposite(split_z >= cutoff)` 与
                // `UiPass(z >= cutoff)` 执行之前插入预浮层 ROI Blit。
                let mut prev_z = 0u32;
                for (idx, &split_z) in split_points[..split_count].iter().enumerate() {
                    let is_first = idx == 0;
                    let has_backdrop_tier = tiers[..tier_count].contains(&split_z);
                    let pass_index = self.record_cull_sort_indirect(
                        cmd,
                        scene,
                        scene.camera,
                        scene.key_prefix,
                        ui_start,
                        ui_count,
                        frame_slot,
                        prev_z,
                        u32::from(split_z),
                        emit_marks && is_first,
                    )?;
                    let ui_scope = self.begin_capture_scope(
                        cmd,
                        frame_slot,
                        root_event_id,
                        format!("UiPass(pass={pass_index},z={prev_z}..{split_z})"),
                        crate::capture::PassEventKind::UiPass {
                            pass_index: pass_index as u32,
                            min_z: prev_z,
                            max_z: u32::from(split_z),
                        },
                        vk::PipelineStageFlags::TOP_OF_PIPE,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        ui_start,
                        ui_count,
                    );
                    self.begin_rendering(cmd, frame_slot, clear_first && is_first)?;
                    self.record_graphics(
                        cmd,
                        scene,
                        frame_slot,
                        pass_index,
                        active_graphics,
                        scene.camera,
                        ui_start,
                    );
                    self.end_rendering(cmd);
                    self.end_capture_scope(cmd, frame_slot, ui_scope);
                    last_graphics_event_id = ui_scope.map(|(id, _)| id);

                    if active_roi_cutoff == Some(split_z) {
                        self.record_post_frame_roi_capture_if_pending(
                            cmd,
                            frame_slot,
                            root_event_id,
                        )?;
                    }

                    if has_backdrop_tier {
                        self.capture_backdrop_pre_anchor_if_inspect(
                            cmd,
                            frame_slot,
                            split_z,
                            last_graphics_event_id,
                        )?;
                        let bd_scope = self.begin_capture_scope(
                            cmd,
                            frame_slot,
                            root_event_id,
                            format!("BackdropComposite(split_z={split_z})"),
                            crate::capture::PassEventKind::BackdropComposite { split_z },
                            vk::PipelineStageFlags::COMPUTE_SHADER,
                            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                            0,
                            0,
                        );
                        self.record_backdrop_for_tier(
                            cmd,
                            scene,
                            (active_graphics.backdrop_erase, active_graphics.backdrop),
                            frame_slot,
                            split_z,
                        )?;
                        self.end_capture_scope(cmd, frame_slot, bd_scope);
                    }
                    self.record_pass_reuse_barrier(cmd);
                    prev_z = u32::from(split_z);
                }

                // 顶层浮层 Pass（z >= 末段 split_z，叠在最高层亚克力背板之上）
                let pass_index = self.record_cull_sort_indirect(
                    cmd,
                    scene,
                    scene.camera,
                    scene.key_prefix,
                    ui_start,
                    ui_count,
                    frame_slot,
                    prev_z,
                    0,
                    false,
                )?;
                let top_scope = self.begin_capture_scope(
                    cmd,
                    frame_slot,
                    root_event_id,
                    format!("UiPass(pass={pass_index},z={prev_z}..inf)"),
                    crate::capture::PassEventKind::UiPass {
                        pass_index: pass_index as u32,
                        min_z: prev_z,
                        max_z: 0,
                    },
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    ui_start,
                    ui_count,
                );
                self.begin_rendering(cmd, frame_slot, false)?;
                self.record_graphics(
                    cmd,
                    scene,
                    frame_slot,
                    pass_index,
                    active_graphics,
                    scene.camera,
                    ui_start,
                );
                self.end_rendering(cmd);
                self.end_capture_scope(cmd, frame_slot, top_scope);
                last_graphics_event_id = top_scope.map(|(id, _)| id);

                // 末段图形 Pass 刚结束，立刻截存 D32_SFLOAT 深度以防后续清除覆写。
                self.capture_final_depth_if_inspect(cmd, frame_slot, last_graphics_event_id)?;

                // 兼容同帧混有 `split_z == 0` 的全场景后景请求。
                if scene.backdrops.iter().any(|b| b.split_z == 0) {
                    self.capture_backdrop_pre_anchor_if_inspect(
                        cmd,
                        frame_slot,
                        0,
                        last_graphics_event_id,
                    )?;
                    let bd0_scope = self.begin_capture_scope(
                        cmd,
                        frame_slot,
                        root_event_id,
                        "BackdropComposite(split_z=0)".to_string(),
                        crate::capture::PassEventKind::BackdropComposite { split_z: 0 },
                        vk::PipelineStageFlags::COMPUTE_SHADER,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        0,
                        0,
                    );
                    self.record_backdrop_for_tier(
                        cmd,
                        scene,
                        (active_graphics.backdrop_erase, active_graphics.backdrop),
                        frame_slot,
                        0,
                    )?;
                    self.end_capture_scope(cmd, frame_slot, bd0_scope);
                }
            } else {
                // 无浮层切分请求：单 Pass 绘制全部 UI 图元，再按需执行全场景毛玻璃虚化。
                let pass_index = self.record_cull_sort_indirect(
                    cmd,
                    scene,
                    scene.camera,
                    scene.key_prefix,
                    ui_start,
                    ui_count,
                    frame_slot,
                    0,
                    0,
                    emit_marks,
                )?;
                let ui_scope = self.begin_capture_scope(
                    cmd,
                    frame_slot,
                    root_event_id,
                    format!("UiPass(pass={pass_index})"),
                    crate::capture::PassEventKind::UiPass {
                        pass_index: pass_index as u32,
                        min_z: 0,
                        max_z: 0,
                    },
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    ui_start,
                    ui_count,
                );
                self.begin_rendering(cmd, frame_slot, clear_first)?;
                self.record_graphics(
                    cmd,
                    scene,
                    frame_slot,
                    pass_index,
                    active_graphics,
                    scene.camera,
                    ui_start,
                );
                self.end_rendering(cmd);
                self.end_capture_scope(cmd, frame_slot, ui_scope);
                last_graphics_event_id = ui_scope.map(|(id, _)| id);

                // 末段图形 Pass 刚结束，立刻截存 D32_SFLOAT 深度。
                self.capture_final_depth_if_inspect(cmd, frame_slot, last_graphics_event_id)?;

                if !scene.backdrops.is_empty() {
                    self.capture_backdrop_pre_anchor_if_inspect(
                        cmd,
                        frame_slot,
                        0,
                        last_graphics_event_id,
                    )?;
                    let bd_scope = self.begin_capture_scope(
                        cmd,
                        frame_slot,
                        root_event_id,
                        "BackdropComposite(split_z=0)".to_string(),
                        crate::capture::PassEventKind::BackdropComposite { split_z: 0 },
                        vk::PipelineStageFlags::COMPUTE_SHADER,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        0,
                        0,
                    );
                    self.record_backdrop(
                        cmd,
                        scene,
                        (active_graphics.backdrop_erase, active_graphics.backdrop),
                        frame_slot,
                    )?;
                    self.end_capture_scope(cmd, frame_slot, bd_scope);
                }
            }
        } else if !scene.backdrops.is_empty() {
            if roi_cutoff.is_some() {
                self.record_post_frame_roi_capture_if_pending(cmd, frame_slot, root_event_id)?;
            }
            self.capture_backdrop_pre_anchor_if_inspect(
                cmd,
                frame_slot,
                0,
                last_graphics_event_id,
            )?;
            let bd_scope = self.begin_capture_scope(
                cmd,
                frame_slot,
                root_event_id,
                "BackdropComposite(split_z=0)".to_string(),
                crate::capture::PassEventKind::BackdropComposite { split_z: 0 },
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                0,
                0,
            );
            self.record_backdrop(
                cmd,
                scene,
                (active_graphics.backdrop_erase, active_graphics.backdrop),
                frame_slot,
            )?;
            self.end_capture_scope(cmd, frame_slot, bd_scope);
        }

        // 帧末最终颜色目标截存与主帧后 ROI GPU Blit 降采样捕获（位于 PRESENT_SRC_KHR 转换及离屏镜像回拷之前）。
        self.capture_final_color_if_inspect(cmd, frame_slot, root_event_id)?;
        self.record_post_frame_roi_capture_if_pending(cmd, frame_slot, root_event_id)?;

        let resolve_pipe = if self.needs_srgb_premul_resolve() {
            Some(active_graphics.srgb_premul_resolve)
        } else {
            None
        };
        self.finish_frame_color_output(cmd, frame_slot, root_event_id, resolve_pipe)?;

        self.backdrop_blur.release_frame_pool_handles();

        if self.lightweight_timing_enabled
            && let Some(pool) = &mut self.timing
        {
            // SAFETY: 命令缓冲区处于录制状态且本帧已调用 `begin_slot`。
            unsafe {
                pool.write_lightweight_frame_end(&self.gpu, cmd, frame_slot);
            }
        }
        self.end_capture_scope(cmd, frame_slot, root_scope);

        Ok(())
    }

    /// 统一的帧末颜色附件终结路径：解除 `is_using_scratch()` 与离屏快照终结 Blit 的互斥，
    /// 根据实际最终合成 Color Attachment 精确选择 Blit 源并补齐 Vulkan 图像布局转换屏障。
    fn finish_frame_color_output(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        root_event_id: Option<u32>,
        resolve_pipeline: Option<vk::Pipeline>,
    ) -> Result<(), GpuError> {
        if self.backdrop_blur.is_using_scratch() {
            if self.needs_srgb_premul_resolve() {
                let resolve_pipe = resolve_pipeline.ok_or_else(|| {
                    GpuError::InvalidArgument(
                        "missing srgb_premul_resolve pipeline when scratch resolve is active"
                            .to_string(),
                    )
                })?;
                let resolve_scope = self.begin_capture_scope(
                    cmd,
                    frame_slot,
                    root_event_id,
                    "SrgbPremulResolve".to_string(),
                    crate::capture::PassEventKind::PresentBlit,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    0,
                    0,
                );
                // 若后续仍需执行离屏快照 Blit，暂留 `COLOR_ATTACHMENT_OPTIMAL` 供终结 Blit 读取。
                let defer_shader_read = self.external_blit_target.is_some();
                self.backdrop_blur.finish_frame_srgb_premul_resolve(
                    &self.gpu,
                    cmd,
                    &mut self.pipelines,
                    resolve_pipe,
                    frame_slot,
                    self.external_color,
                    self.external_present,
                    self.external_shader_read_only && !defer_shader_read,
                    self.surface_color,
                )?;
                self.end_capture_scope(cmd, frame_slot, resolve_scope);
                if !self.external_present
                    && defer_shader_read
                    && let Some((image, _, ext_w, ext_h)) = self.external_color
                {
                    self.record_external_snapshot_finalize(
                        cmd,
                        image,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        ext_w,
                        ext_h,
                    );
                }
            } else if !self.external_present
                && self.external_blit_target.is_some()
                && let (
                    Some((scratch_img, _, scratch_w, scratch_h, scratch_layout)),
                    Some((_, _, ext_w, ext_h)),
                ) = (
                    self.backdrop_blur.active_scratch_info(),
                    self.external_color,
                )
            {
                // `is_using_scratch()` 生效且存在离屏降采样目标时，直接以最终合成所在的
                // `backdrop_scratch` 作为 Blit 源，消除未初始化目标纹理纯黑缺陷并省去冗余全尺寸拷贝。
                self.record_external_snapshot_finalize(
                    cmd,
                    scratch_img,
                    scratch_layout,
                    ext_w.min(scratch_w),
                    ext_h.min(scratch_h),
                );
                self.backdrop_blur
                    .set_scratch_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
            } else {
                let blit_scope = self.begin_capture_scope(
                    cmd,
                    frame_slot,
                    root_event_id,
                    "PresentBlit".to_string(),
                    crate::capture::PassEventKind::PresentBlit,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::TRANSFER,
                    0,
                    0,
                );
                self.backdrop_blur.finish_frame_scratch_copy(
                    &self.gpu,
                    cmd,
                    self.external_color,
                    self.external_present,
                );
                self.end_capture_scope(cmd, frame_slot, blit_scope);
                if !self.external_present
                    && let Some((image, _, ext_w, ext_h)) = self.external_color
                {
                    self.record_external_snapshot_finalize(
                        cmd,
                        image,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        ext_w,
                        ext_h,
                    );
                }
            }
        } else if let (true, Some((image, _, _, _))) = (self.external_present, self.external_color)
        {
            // 交换链图像必须以 `PRESENT_SRC_KHR` 布局交给呈现引擎，否则 `vkQueuePresentKHR` 会报错。
            let to_present = [image_barrier(
                image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                vk::AccessFlags2::NONE,
                false,
            )];
            // SAFETY: 向自有命令缓冲区录制；图像刚绘制完成且在呈现前由本帧独占。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_present),
                );
            }
        } else if let Some((image, _, ext_w, ext_h)) = self.external_color {
            self.record_external_snapshot_finalize(
                cmd,
                image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                ext_w,
                ext_h,
            );
        }
        Ok(())
    }

    /// 按图像当前布局推导对应的同步源阶段与源访问掩码。
    #[inline]
    const fn src_stage_access_for_layout(
        layout: vk::ImageLayout,
    ) -> (vk::PipelineStageFlags2, vk::AccessFlags2) {
        match layout {
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL => (
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            ),
            vk::ImageLayout::TRANSFER_DST_OPTIMAL => (
                vk::PipelineStageFlags2::TRANSFER,
                vk::AccessFlags2::TRANSFER_WRITE,
            ),
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL => (
                vk::PipelineStageFlags2::TRANSFER,
                vk::AccessFlags2::TRANSFER_READ,
            ),
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
            ),
            _ => (
                vk::PipelineStageFlags2::ALL_COMMANDS,
                vk::AccessFlags2::from_raw(
                    vk::AccessFlags2::MEMORY_WRITE.as_raw()
                        | vk::AccessFlags2::MEMORY_READ.as_raw(),
                ),
            ),
        }
    }

    /// 在同一命令缓冲区末尾完成离屏快照的布局收敛或 `vkCmdBlitImage(LINEAR)` 降采样输出。
    fn record_external_snapshot_finalize(
        &self,
        cmd: vk::CommandBuffer,
        src_image: vk::Image,
        src_layout: vk::ImageLayout,
        src_width: u32,
        src_height: u32,
    ) {
        let (src_stage, src_access) = Self::src_stage_access_for_layout(src_layout);
        if let Some((dst_image, dst_w, dst_h)) = self.external_blit_target {
            let pre_blit = [
                image_barrier(
                    src_image,
                    src_layout,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_stage,
                    src_access,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    false,
                ),
                image_barrier(
                    dst_image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    false,
                ),
            ];
            let src_x = i32::try_from(src_width.max(1)).unwrap_or(i32::MAX);
            let src_y = i32::try_from(src_height.max(1)).unwrap_or(i32::MAX);
            let dst_x = i32::try_from(dst_w.max(1)).unwrap_or(i32::MAX);
            let dst_y = i32::try_from(dst_h.max(1)).unwrap_or(i32::MAX);
            let blit_region = [vk::ImageBlit::default()
                .src_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .src_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: src_x,
                        y: src_y,
                        z: 1,
                    },
                ])
                .dst_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: dst_x,
                        y: dst_y,
                        z: 1,
                    },
                ])];
            let post_blit = [image_barrier(
                dst_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::TRANSFER,
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            // SAFETY: `cmd` 由当前帧独占；`src_image` 刚渲染完毕，`dst_image` 具 `TRANSFER_DST` 用途，
            // 线性 Blit 后立即收敛至 `SHADER_READ_ONLY_OPTIMAL` 供跨窗口零拷贝采样。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_blit),
                );
                self.gpu.device.cmd_blit_image(
                    cmd,
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    dst_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &blit_region,
                    vk::Filter::LINEAR,
                );
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&post_blit),
                );
            }
        } else if self.external_shader_read_only {
            let to_shader_read = [image_barrier(
                src_image,
                src_layout,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_stage,
                src_access,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];
            // SAFETY: 命令缓冲区由 `self` 独占且图像刚绘制完成。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
                );
            }
        }
    }

    /// 预约在下一主帧最终合成后执行一次 ROI GPU Blit 降采样捕获（零 CPU 回读）。
    ///
    /// 捕获完成后可通过 [`Self::take_post_frame_roi_capture`] 取出 [`crate::snapshot::PostFrameRoiCaptureResult`]。
    pub fn request_post_frame_roi_capture(
        &mut self,
        request: crate::snapshot::PostFrameRoiCaptureRequest,
    ) {
        if let Some(old) = self.completed_roi_capture.take() {
            self.retire_shared_snapshot_texture(old.texture);
        }
        self.pending_roi_capture = Some(request);
    }

    /// 取消尚未执行的主帧后 ROI GPU Blit 捕获预约。
    pub fn cancel_post_frame_roi_capture(&mut self) {
        self.pending_roi_capture = None;
    }

    /// 取出最近一次主帧后 ROI GPU Blit 降采样捕获结果。
    #[must_use]
    pub fn take_post_frame_roi_capture(
        &mut self,
    ) -> Option<crate::snapshot::PostFrameRoiCaptureResult> {
        self.completed_roi_capture.take()
    }

    /// 若存在待执行的主帧后 ROI 捕获请求，在当前命令缓冲区末尾录制 GPU-to-GPU 线性 Blit 降采样。
    ///
    /// * 目标物理尺寸严格封顶 `<= 768×768` 且保持源 ROI 纵横比；
    /// * 当源 ROI 宽或高大于目标尺寸 `2×` 时自动执行两步线性 Blit 抑制细线与文字混叠，
    ///   中间过渡纹理通过持久 `roi_mid_scratch` 单队列复用（仅在尺寸变更或
    ///   [`Self::purge_snapshot_recycle_pool`] 时按 `frames_in_flight` 延迟销毁）；
    /// * 全程零 GPU→CPU 回读，并在完成后将源颜色附件恢复至原布局以便后续呈现或 Resolve。
    fn record_post_frame_roi_capture_if_pending(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        root_event_id: Option<u32>,
    ) -> Result<(), GpuError> {
        let Some(req) = self.pending_roi_capture.take() else {
            return Ok(());
        };
        let (src_image, src_w, src_h, _src_fmt, src_layout) = self.active_color_target_info();
        let Some(clamped_roi) =
            crate::snapshot::clamp_roi_physical(req.roi_physical, (src_w, src_h))
        else {
            return Ok(());
        };
        let [roi_x, roi_y, roi_w, roi_h] = clamped_roi;
        let (dst_w, dst_h) =
            crate::snapshot::compute_roi_blit_target_size((roi_w, roi_h), req.max_target_size);
        let dst_tex =
            self.acquire_or_allocate_dst_snapshot(dst_w, dst_h, req.logical_size, req.dpi_scale)?;
        let used_two_step =
            crate::snapshot::needs_two_step_roi_blit((roi_w, roi_h), (dst_w, dst_h));

        let blit_scope = self.begin_capture_scope(
            cmd,
            frame_slot,
            root_event_id,
            "PostFrameRoiBlit".to_string(),
            crate::capture::PassEventKind::PresentBlit,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::TRANSFER,
            0,
            0,
        );

        let (src_stage, src_access) = Self::src_stage_access_for_layout(src_layout);
        let src_x0 = i32::try_from(roi_x).unwrap_or(i32::MAX);
        let src_y0 = i32::try_from(roi_y).unwrap_or(i32::MAX);
        let src_x1 = i32::try_from(roi_x.saturating_add(roi_w)).unwrap_or(i32::MAX);
        let src_y1 = i32::try_from(roi_y.saturating_add(roi_h)).unwrap_or(i32::MAX);
        let dst_x1 = i32::try_from(dst_w).unwrap_or(i32::MAX);
        let dst_y1 = i32::try_from(dst_h).unwrap_or(i32::MAX);
        let color_subresource = vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        };
        let restore_dst_stage = vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
            | vk::PipelineStageFlags2::TRANSFER
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
            | vk::PipelineStageFlags2::COMPUTE_SHADER;
        let restore_dst_access = vk::AccessFlags2::COLOR_ATTACHMENT_READ
            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
            | vk::AccessFlags2::TRANSFER_READ
            | vk::AccessFlags2::SHADER_SAMPLED_READ;

        if used_two_step {
            let (mid_w, mid_h) =
                crate::snapshot::compute_two_step_intermediate_size((roi_w, roi_h), (dst_w, dst_h));
            let mid_image = self.acquire_or_allocate_mid_scratch(mid_w, mid_h)?;
            let mid_x1 = i32::try_from(mid_w).unwrap_or(i32::MAX);
            let mid_y1 = i32::try_from(mid_h).unwrap_or(i32::MAX);

            let pre_step1 = [
                image_barrier(
                    src_image,
                    src_layout,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_stage,
                    src_access,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    false,
                ),
                // 持久化 `mid_tex` 单队列复用：每次 step1 前施加显式 `TRANSFER_READ -> TRANSFER_WRITE`
                // 内存与布局屏障（`UNDEFINED -> TRANSFER_DST_OPTIMAL`），杜绝跨帧写读竞争。
                image_barrier(
                    mid_image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    false,
                ),
            ];
            let step1_region = [vk::ImageBlit::default()
                .src_subresource(color_subresource)
                .src_offsets([
                    vk::Offset3D {
                        x: src_x0,
                        y: src_y0,
                        z: 0,
                    },
                    vk::Offset3D {
                        x: src_x1,
                        y: src_y1,
                        z: 1,
                    },
                ])
                .dst_subresource(color_subresource)
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: mid_x1,
                        y: mid_y1,
                        z: 1,
                    },
                ])];
            let pre_step2 = [
                image_barrier(
                    mid_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    false,
                ),
                image_barrier(
                    dst_tex.image(),
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    false,
                ),
                image_barrier(
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_layout,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    restore_dst_stage,
                    restore_dst_access,
                    false,
                ),
            ];
            let step2_region = [vk::ImageBlit::default()
                .src_subresource(color_subresource)
                .src_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: mid_x1,
                        y: mid_y1,
                        z: 1,
                    },
                ])
                .dst_subresource(color_subresource)
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: dst_x1,
                        y: dst_y1,
                        z: 1,
                    },
                ])];
            let post_step2 = [image_barrier(
                dst_tex.image(),
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags2::TRANSFER,
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::PipelineStageFlags2::FRAGMENT_SHADER,
                vk::AccessFlags2::SHADER_SAMPLED_READ,
                false,
            )];

            // SAFETY: `cmd` 由本帧独占；`src_image` 已具备 `TRANSFER_SRC`，持久化 `mid_image` 与
            // 围栏退役复用或新分配的 `dst_tex` 均具备 `TRANSFER_SRC | TRANSFER_DST | SAMPLED`，
            // 完成后 `src_image` 恢复原布局、`dst_tex` 收敛至 `SHADER_READ_ONLY_OPTIMAL`。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_step1),
                );
                self.gpu.device.cmd_blit_image(
                    cmd,
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    mid_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &step1_region,
                    vk::Filter::LINEAR,
                );
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_step2),
                );
                self.gpu.device.cmd_blit_image(
                    cmd,
                    mid_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    dst_tex.image(),
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &step2_region,
                    vk::Filter::LINEAR,
                );
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&post_step2),
                );
            }
        } else {
            let pre_blit = [
                image_barrier(
                    src_image,
                    src_layout,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_stage,
                    src_access,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    false,
                ),
                image_barrier(
                    dst_tex.image(),
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    false,
                ),
            ];
            let blit_region = [vk::ImageBlit::default()
                .src_subresource(color_subresource)
                .src_offsets([
                    vk::Offset3D {
                        x: src_x0,
                        y: src_y0,
                        z: 0,
                    },
                    vk::Offset3D {
                        x: src_x1,
                        y: src_y1,
                        z: 1,
                    },
                ])
                .dst_subresource(color_subresource)
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: dst_x1,
                        y: dst_y1,
                        z: 1,
                    },
                ])];
            let post_blit = [
                image_barrier(
                    dst_tex.image(),
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_WRITE,
                    vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    false,
                ),
                image_barrier(
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    src_layout,
                    vk::PipelineStageFlags2::TRANSFER,
                    vk::AccessFlags2::TRANSFER_READ,
                    restore_dst_stage,
                    restore_dst_access,
                    false,
                ),
            ];
            // SAFETY: 同上，单步线性 Blit 完成后 `src_image` 恢复原布局，`dst_tex` 收敛至 `SHADER_READ_ONLY_OPTIMAL`。
            unsafe {
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&pre_blit),
                );
                self.gpu.device.cmd_blit_image(
                    cmd,
                    src_image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    dst_tex.image(),
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &blit_region,
                    vk::Filter::LINEAR,
                );
                self.gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&post_blit),
                );
            }
        }

        self.end_capture_scope(cmd, frame_slot, blit_scope);
        if let Some(old) = self.completed_roi_capture.take() {
            self.retire_shared_snapshot_texture(old.texture);
        }
        self.completed_roi_capture = Some(crate::snapshot::PostFrameRoiCaptureResult {
            texture: dst_tex,
            clamped_roi_physical: clamped_roi,
            used_two_step_blit: used_two_step,
        });
        Ok(())
    }

    /// 优先从围栏退役回收池按尺寸弹出目标快照纹理，未命中时执行新分配并递增诊断计数。
    fn acquire_or_allocate_dst_snapshot(
        &mut self,
        dst_w: u32,
        dst_h: u32,
        logical_size: [f32; 2],
        dpi_scale: f32,
    ) -> Result<crate::snapshot::SharedSnapshotTexture, GpuError> {
        if let Some(recycled) = self.recycled_snapshots.acquire(dst_w, dst_h, COLOR_FORMAT) {
            self.snapshot_recycle_hit_count = self.snapshot_recycle_hit_count.saturating_add(1);
            return Ok(
                crate::snapshot::SharedSnapshotTexture::from_recycled_resources(
                    recycled,
                    logical_size,
                    dpi_scale,
                ),
            );
        }
        let tex = crate::snapshot::SharedSnapshotTexture::allocate(
            Arc::clone(&self.gpu),
            dst_w,
            dst_h,
            logical_size,
            dpi_scale,
        )?;
        self.snapshot_gpu_alloc_count = self.snapshot_gpu_alloc_count.saturating_add(1);
        Ok(tex)
    }

    /// 获取或懒分配两步线性降采样持久化中间纹理；尺寸变更时旧纹理经延迟队列退役销毁（不回池）。
    fn acquire_or_allocate_mid_scratch(
        &mut self,
        mid_w: u32,
        mid_h: u32,
    ) -> Result<vk::Image, GpuError> {
        if let Some(existing) = &self.roi_mid_scratch
            && existing.width() == mid_w
            && existing.height() == mid_h
            && existing.format() == COLOR_FORMAT
        {
            return Ok(existing.image());
        }
        if let Some(old_mid) = self.roi_mid_scratch.take() {
            let frames_in_flight = u32::try_from(self.frames.len()).unwrap_or(2);
            self.retired_snapshots.defer(
                self.frame_index,
                frames_in_flight,
                crate::snapshot::RetiredSnapshotEntry {
                    resources: old_mid,
                    recyclable: false,
                    recycle_epoch: self.snapshot_recycle_epoch,
                },
            );
        }
        let res = crate::snapshot::SharedSnapshotGpuResources::allocate(
            Arc::clone(&self.gpu),
            mid_w,
            mid_h,
        )?;
        let image = res.image();
        self.roi_mid_scratch = Some(res);
        self.snapshot_gpu_alloc_count = self.snapshot_gpu_alloc_count.saturating_add(1);
        Ok(image)
    }

    /// 立即清空快照回收池与持久两步降采样 Scratch，并递增清理世代阻断旧在飞纹理回池（ADR-0133 1 帧归零）。
    ///
    /// * 回收池中全部已围栏退役的空闲纹理立刻销毁，驻留字节数即时归零；
    /// * 持久 `mid_tex` Scratch 立即摘除并移交 `DeferredDestroyQueue` 随当帧围栏退役销毁（不回池）；
    /// * 仍在飞的已退役快照纹理在围栏到期后直接销毁而不再进入回收池。
    pub fn purge_snapshot_recycle_pool(&mut self) {
        self.snapshot_recycle_epoch = self.snapshot_recycle_epoch.wrapping_add(1);
        self.recycled_snapshots.clear_and_destroy();
        if let Some(old_mid) = self.roi_mid_scratch.take() {
            let frames_in_flight = u32::try_from(self.frames.len()).unwrap_or(2);
            self.retired_snapshots.defer(
                self.frame_index,
                frames_in_flight,
                crate::snapshot::RetiredSnapshotEntry {
                    resources: old_mid,
                    recyclable: false,
                    recycle_epoch: self.snapshot_recycle_epoch,
                },
            );
        }
    }

    /// 累计为 ROI 快照目标与持久两步降采样 Scratch 执行的 GPU 内存分配次数（只读诊断计数）。
    #[must_use]
    pub const fn snapshot_gpu_alloc_count(&self) -> u64 {
        self.snapshot_gpu_alloc_count
    }

    /// 累计从围栏退役回收池零分配复用快照纹理的命中次数（只读诊断计数）。
    #[must_use]
    pub const fn snapshot_recycle_hit_count(&self) -> u64 {
        self.snapshot_recycle_hit_count
    }

    /// 返回当前围栏退役快照回收池驻留的总显存字节数（硬顶 `<= 6 MiB`）。
    #[must_use]
    pub const fn snapshot_recycle_pool_bytes(&self) -> u64 {
        self.recycled_snapshots.total_bytes()
    }

    /// 返回当前围栏退役快照回收池驻留的纹理条目数（硬顶 `<= 4`）。
    #[must_use]
    pub fn snapshot_recycle_pool_len(&self) -> usize {
        self.recycled_snapshots.len()
    }

    /// 返回当前持久两步降采样中间纹理 `mid_tex` 占用的显存字节数（`<= 9 MiB`）。
    #[must_use]
    pub fn snapshot_mid_scratch_bytes(&self) -> u64 {
        self.roi_mid_scratch.as_ref().map_or(
            0,
            crate::snapshot::SharedSnapshotGpuResources::allocation_bytes,
        )
    }

    /// 返回快照回收池与持久两步降采样中间纹理合计占用的显存字节数（计入 `GpuMemoryLedger`）。
    #[must_use]
    pub fn snapshot_recycle_and_scratch_bytes(&self) -> u64 {
        self.snapshot_recycle_pool_bytes()
            .saturating_add(self.snapshot_mid_scratch_bytes())
    }

    /// 背景虚化池累计创建的图像数量（稳态帧复用全部槽位，该计数不再增长）。
    #[must_use]
    pub fn blur_pool_creation_count(&self) -> u64 {
        self.backdrop_blur.pool_creation_count()
    }

    /// 最近一帧录制的确定性亚克力背景模糊统计（分段数、金字塔次数与合成次数）。
    #[must_use]
    pub const fn last_frame_backdrop_blur_stats(&self) -> BackdropBlurStats {
        self.backdrop_blur.last_frame_stats()
    }

    /// 最近一帧实际执行的全屏 Dual-Kawase 模糊金字塔总次数。
    #[must_use]
    pub const fn last_frame_kawase_pyramid_count(&self) -> u32 {
        self.backdrop_blur.last_frame_kawase_pyramid_count()
    }

    /// 配置当前帧启用的实时动效（LiveMotion）全屏程序化 Vulkan 片元着色器参数。
    ///
    /// 传入 `None` 时跳过全屏三角形 Pass；非 `None` 且 `opacity > 0.001` 时在主通道
    /// 清屏后、Canvas / UI 之前提交零顶点缓冲、零描述符集绘制。
    pub fn set_live_motion(&mut self, pc: Option<crate::live_motion::LiveMotionPushConstants>) {
        self.live_motion = pc;
    }

    /// 返回当前帧配置的实时动效 Push Constants。
    #[must_use]
    pub const fn live_motion(&self) -> Option<crate::live_motion::LiveMotionPushConstants> {
        self.live_motion
    }

    /// 为每个请求执行背景虚化链：采样、模糊、两 Pass 精确预乘合成。
    fn record_backdrop(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
        frame_slot: usize,
    ) -> Result<(), GpuError> {
        let fallback_target = match self.external_color {
            Some((image, view, w, h)) => (w, h, image, view),
            None => {
                let target = self.ensure_offscreen_target()?;
                (target.width, target.height, target.color, target.color_view)
            }
        };
        let target_layout = if self.external_color.is_none() {
            self.target.as_mut().map(|t| &mut t.layout)
        } else {
            None
        };
        if !scene.backdrops.is_empty() {
            self.pipelines.ensure_blur_pipelines(&self.gpu)?;
        }
        self.backdrop_blur.record_backdrop(
            &self.gpu,
            &mut self.pipelines,
            &mut self.stats,
            cmd,
            scene.backdrops,
            fallback_target,
            target_layout,
            backdrop_pipelines,
            frame_slot,
            self.frame_index,
            self.frames.len() as u32,
        )
    }

    /// 仅为精确匹配指定 `tier_z` 分段的背板请求执行模糊与两 Pass 合成（严禁吸收更高 `split_z` 超限请求）。
    #[allow(clippy::too_many_arguments)]
    fn record_backdrop_for_tier(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        backdrop_pipelines: (vk::Pipeline, vk::Pipeline),
        frame_slot: usize,
        tier_z: u16,
    ) -> Result<(), GpuError> {
        let fallback_target = match self.external_color {
            Some((image, view, w, h)) => (w, h, image, view),
            None => {
                let target = self.ensure_offscreen_target()?;
                (target.width, target.height, target.color, target.color_view)
            }
        };
        let target_layout = if self.external_color.is_none() {
            self.target.as_mut().map(|t| &mut t.layout)
        } else {
            None
        };
        if !scene.backdrops.is_empty() {
            self.pipelines.ensure_blur_pipelines(&self.gpu)?;
        }
        self.backdrop_blur.record_backdrop_for_tier(
            &self.gpu,
            &mut self.pipelines,
            &mut self.stats,
            cmd,
            scene.backdrops,
            fallback_target,
            target_layout,
            backdrop_pipelines,
            frame_slot,
            self.frame_index,
            self.frames.len() as u32,
            tier_z,
        )
    }

    /// 为后续渲染帧启用 GPU 时间戳计时。
    ///
    /// # Errors
    /// 创建查询池失败时返回 [`GpuError::Vulkan`]。
    /// 安装真实的 Bindless 图集。
    ///
    /// 调用前所有槽位指向 1x1 占位纹理；调用后槽位 `n` 指向图集第 `n` 层。
    ///
    /// # Errors
    /// 透传分配或描述符更新错误。
    pub fn install_atlases(
        &mut self,
        atlases: std::sync::Arc<crate::atlas::AtlasSet>,
    ) -> Result<(), GpuError> {
        atlases.enable_async_uploads(self.frames.len());
        self.pipelines.install_atlases(&self.gpu, atlases.clone())?;
        self.atlases = Some(atlases);
        Ok(())
    }

    /// 帧绘制完成时触发的信号量，供呈现引擎在显示前等待。
    #[must_use]
    pub const fn present_semaphore(&self) -> vk::Semaphore {
        self.present_semaphore
    }

    /// 返回已安装到渲染器的图集引用。
    #[must_use]
    pub fn atlases(&self) -> Option<&std::sync::Arc<crate::atlas::AtlasSet>> {
        self.atlases.as_ref()
    }

    /// 将调用方拥有的外部纹理注册到 Bindless 槽位。
    ///
    /// 返回图层 ID（存入 [`GpuPrimitiveInstance::border_token_or_tex`]）。
    /// 调用方须在调用 [`Self::release_external_texture`] 前保持 `view` 与 `sampler` 存活，
    /// 且纹理保持 `SHADER_READ_ONLY_OPTIMAL` 布局。
    ///
    /// # Errors
    /// 256 个外部槽位已满时返回 [`GpuError::InvalidArgument`]。
    pub fn register_external_texture(
        &mut self,
        view: vk::ImageView,
        sampler: vk::Sampler,
    ) -> Result<u32, GpuError> {
        let slot = self.external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {} external bindless slots are in use",
                crate::pipeline::EXTERNAL_TEXTURE_SLOTS
            ))
        })?;
        if let Err(error) = self
            .pipelines
            .bind_external_texture(&self.gpu, slot, view, sampler)
        {
            self.external_slots.release(slot);
            return Err(error);
        }
        Ok(slot)
    }

    /// 在已分配的外部 Bindless 槽位原地重新绑定新的图像视图与采样器（槽位号保持不变）。
    ///
    /// # Errors
    /// 当 `slot` 非有效外部槽位（`48..560`）时返回 [`GpuError::InvalidArgument`]。
    pub fn rebind_external_texture(
        &mut self,
        slot: u32,
        view: vk::ImageView,
        sampler: vk::Sampler,
    ) -> Result<(), GpuError> {
        self.pipelines
            .bind_external_texture(&self.gpu, slot, view, sampler)?;
        // 原位换绑保持 Bindless 槽位号与图元字节不变，必须显式使下一帧局部重绘失效。
        self.external_texture_rebound = true;
        Ok(())
    }

    /// 释放外部槽位并重绑回 1×1 占位纹理。
    ///
    /// 若该槽位属于渲染器托管的外部 RGBA8 纹理，则自动转交 [`Self::destroy_external_texture`]
    /// 以防泄漏底层 Vulkan 图像与显存。
    ///
    /// # Errors
    /// 若 `slot` 非有效外部槽位则返回 [`GpuError::InvalidArgument`]。
    pub fn release_external_texture(&mut self, slot: u32) -> Result<(), GpuError> {
        if self.external_textures.contains(slot) {
            return self.destroy_external_texture(slot);
        }
        if self.video.contains_slot(slot) {
            return self.destroy_video_surface(slot);
        }
        if self.bc7_atlas.contains_external(slot) {
            return self.destroy_external_bc7(slot);
        }
        if !self.external_slots.is_allocated(slot)
            || self
                .deferred_external_slot_unbinds
                .iter()
                .any(|&pending| pending == slot)
        {
            return Err(GpuError::InvalidArgument(format!(
                "bindless slot {slot} is not a live external texture slot"
            )));
        }
        self.deferred_external_slot_unbinds
            .defer(self.frame_index, self.frames.len() as u32, slot);
        Ok(())
    }

    /// 上传 RGBA8 像素并由渲染器全权托管该外部 Bindless 纹理槽（`48..304`）。
    ///
    /// 内部自动校验像素字节长度（`width * height * 4`）、创建 `vk::Image`/`vk::DeviceMemory`/
    /// `vk::ImageView`、经 Staging 缓冲传输并转换至 `SHADER_READ_ONLY_OPTIMAL`，随后绑定返回槽位号。
    ///
    /// # Errors
    /// 当尺寸为 0、字节长度不匹配或 256 个外部槽位已满时返回 [`GpuError::InvalidArgument`]；
    /// 底层 Vulkan 分配或上传失败时透传对应 [`GpuError`]。
    pub fn upload_external_rgba8(
        &mut self,
        desc: ManagedExternalTextureDesc,
        rgba: &[u8],
    ) -> Result<u32, GpuError> {
        self.external_textures.upload_rgba8(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            desc,
            rgba,
        )
    }

    /// 上传 BGRA8 像素（直接承接 Windows WGC / D3D11 默认格式）并由渲染器全权托管该外部 Bindless 纹理槽。
    ///
    /// # Errors
    /// 当格式非 `Bgra8Unorm`、尺寸为 0、字节长度不匹配或外部槽位已满时返回 [`GpuError::InvalidArgument`]；
    /// 底层 Vulkan 分配或上传失败时透传对应 [`GpuError`]。
    pub fn upload_external_bgra8(
        &mut self,
        desc: ManagedExternalTextureDesc,
        bgra: &[u8],
    ) -> Result<u32, GpuError> {
        self.external_textures.upload_bgra8(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            desc,
            bgra,
        )
    }

    /// 返回当前物理设备的 Windows DXGI `deviceLUID`（非 Windows 或驱动不支持时返回 `None`）。
    #[must_use]
    pub fn device_luid(&self) -> Option<crate::device::PhysicalDeviceLuid> {
        self.gpu.device_luid()
    }

    /// 返回当前设备协商后的 Win32 外部显存与跨 API 同步扩展能力快照。
    #[must_use]
    pub fn win32_external_sync_capabilities(&self) -> crate::device::Win32ExternalSyncCapabilities {
        self.gpu.win32_external_sync_capabilities()
    }

    /// 动态切换已托管外部 RGBA8 纹理槽的采样过滤与 UV 寻址模式（零像素重传）。
    ///
    /// # Errors
    /// 当 `slot` 非托管外部槽位时返回 [`GpuError::InvalidArgument`]；底层描述符更新失败时透传 [`GpuError`]。
    pub fn set_external_texture_sampler(
        &mut self,
        slot: u32,
        filter: crate::pipeline::ExternalTextureFilter,
        address_mode: crate::pipeline::TextureAddressMode,
    ) -> Result<(), GpuError> {
        self.external_textures
            .set_sampler(&self.gpu, &self.pipelines, slot, filter, address_mode)
    }

    /// 上传通用格式像素数据（支持 `Rgba8Unorm`/`Bgra8Unorm`/`Rgba16Float`/`R32Float` 与多级 Mipmap 链）并由渲染器托管槽位。
    ///
    /// # Errors
    /// 当尺寸/Mip 非法、字节长度不匹配或外部槽位已满时返回 [`GpuError::InvalidArgument`]；
    /// 底层 Vulkan 分配或上传失败时透传对应 [`GpuError`]。
    pub fn upload_external_texture(
        &mut self,
        desc: ManagedExternalTextureDesc,
        data: &[u8],
    ) -> Result<u32, GpuError> {
        self.upload_external_texture_labeled(desc, data, None)
    }

    /// 上传通用格式像素数据并附加可选语义调试标签（不破坏 [`ManagedExternalTextureDesc`] 的 `Copy` 约束）。
    ///
    /// 传入 `None` 或空字符串时行为与 [`Self::upload_external_texture`] 完全一致。
    ///
    /// # Errors
    /// 当尺寸/Mip 非法、字节长度不匹配或外部槽位已满时返回 [`GpuError::InvalidArgument`]；
    /// 底层 Vulkan 分配或上传失败时透传对应 [`GpuError`]。
    pub fn upload_external_texture_labeled(
        &mut self,
        desc: ManagedExternalTextureDesc,
        data: &[u8],
        debug_label: Option<&str>,
    ) -> Result<u32, GpuError> {
        self.external_textures.upload_texture_labeled(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            desc,
            data,
            debug_label,
        )
    }

    /// 按逐级 Mipmap 切片组上传通用格式外部纹理并由渲染器托管槽位。
    ///
    /// # Errors
    /// 当尺寸/Mip 数量或任一 Mip 字节长度不匹配时返回 [`GpuError::InvalidArgument`]。
    pub fn upload_external_texture_mips(
        &mut self,
        desc: ManagedExternalTextureDesc,
        mips: &[&[u8]],
    ) -> Result<u32, GpuError> {
        let packed = desc.pack_mip_slices(mips)?;
        self.upload_external_texture(desc, &packed)
    }

    /// 对已托管外部纹理槽执行同尺寸/同格式/同 Mip 数的原地像素覆写。
    ///
    /// # Errors
    /// 当 `slot` 非托管外部槽位或 `data.len()` 与既有描述不匹配时返回
    /// [`GpuError::InvalidArgument`]；底层传输失败时透传对应 [`GpuError`]。
    pub fn update_external_texture(&mut self, slot: u32, data: &[u8]) -> Result<(), GpuError> {
        self.external_textures.update_texture(&self.gpu, slot, data)
    }

    /// 对已托管外部纹理槽按逐级 Mipmap 切片组执行原地像素覆写。
    ///
    /// # Errors
    /// 当 `slot` 非托管外部槽位或任一 Mip 切片长度不匹配时返回 [`GpuError::InvalidArgument`]。
    pub fn update_external_texture_mips(
        &mut self,
        slot: u32,
        mips: &[&[u8]],
    ) -> Result<(), GpuError> {
        self.external_textures
            .update_texture_mips(&self.gpu, slot, mips)
    }

    /// 通过 `VK_KHR_external_memory_win32` 零拷贝导入外部共享 Win32 纹理句柄并绑定至 Bindless 槽位。
    ///
    /// 导入后的资源由渲染器托管，可通过 [`Self::release_imported_external_texture`] 或
    /// [`Self::release_external_texture`] 延迟安全回收。
    ///
    /// # Errors
    /// 非 Windows 平台或设备未启用 `VK_KHR_external_memory_win32` 时返回
    /// [`GpuError::UnsupportedFeatures`]；参数非法或句柄导入失败时返回对应 [`GpuError`]。
    #[cfg(windows)]
    pub fn import_external_image_win32(
        &mut self,
        desc: crate::inspector::ExternalImageDesc,
    ) -> Result<crate::inspector::ImportedExternalTexture, GpuError> {
        let imported_img =
            crate::inspector::ExternalMemoryImporter::import_win32_sampled_image_non_blocking(
                &self.gpu,
                &desc,
                &mut self.external_heap_cache,
            )?;
        let filter = if imported_img.support.is_depth || !imported_img.support.linear_filter {
            crate::pipeline::ExternalTextureFilter::Nearest
        } else {
            crate::pipeline::ExternalTextureFilter::Linear
        };
        let sampler = self
            .pipelines
            .sampler_for(filter, crate::pipeline::TextureAddressMode::ClampToEdge);
        let slot = match self.register_external_texture(imported_img.view, sampler) {
            Ok(slot) => slot,
            Err(err) => {
                // SAFETY: 尚未绑定至任何命令缓冲区，失败时立即销毁刚导入的句柄并归还堆租约。
                unsafe {
                    self.gpu.device.destroy_image_view(imported_img.view, None);
                    self.gpu.device.destroy_image(imported_img.image, None);
                    if let Some(lease_id) = imported_img.heap_lease {
                        if let Some(freed_mem) = self.external_heap_cache.release_lease(lease_id) {
                            self.gpu.device.free_memory(freed_mem, None);
                        }
                    } else {
                        self.gpu.device.free_memory(imported_img.memory, None);
                    }
                }
                return Err(err);
            }
        };
        let imported = crate::inspector::ImportedExternalTexture {
            bindless_slot: slot,
            image: imported_img.image,
            memory: imported_img.memory,
            view: imported_img.view,
            extent: (desc.width, desc.height),
        };
        self.external_textures.register_imported_non_blocking(
            imported,
            imported_img.heap_lease,
            imported_img.support.aspect_mask(),
            imported_img.mip_levels,
            imported_img.array_layers,
        );
        Ok(imported)
    }

    /// 非 Windows 平台不支持 Win32 零拷贝外部纹理导入，返回明确的不支持错误。
    ///
    /// # Errors
    /// 恒返回 [`GpuError::UnsupportedFeatures`]。
    #[cfg(not(windows))]
    pub fn import_external_image_win32(
        &mut self,
        _desc: crate::inspector::ExternalImageDesc,
    ) -> Result<crate::inspector::ImportedExternalTexture, GpuError> {
        Err(GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
        ]))
    }

    /// 通过 `VK_KHR_external_memory_win32` 与指定的跨 API 同步扩展
    /// （`VK_KHR_win32_keyed_mutex` 或 `VK_KHR_external_semaphore_win32`）零拷贝导入外部共享 Win32 纹理并绑定至 Bindless 槽位。
    ///
    /// 支持 `Bgra8Unorm`（`VK_FORMAT_B8G8R8A8_UNORM`）等受支持采样格式；缺失所需扩展时返回结构化
    /// [`GpuError::UnsupportedFeatures`] 以便上层平滑降级。
    ///
    /// # Errors
    /// 非 Windows 平台或缺失外部显存/同步扩展时返回 [`GpuError::UnsupportedFeatures`]；
    /// 描述符或同步参数非法时返回 [`GpuError::InvalidArgument`]；底层导入失败时透传对应 [`GpuError`]。
    #[cfg(windows)]
    pub fn import_external_image_win32_synced(
        &mut self,
        desc: crate::inspector::ExternalImageDesc,
        sync: crate::inspector::Win32ExternalSyncBinding,
    ) -> Result<crate::inspector::ImportedExternalTexture, GpuError> {
        let (image, memory, view) =
            crate::inspector::ExternalMemoryImporter::import_win32_sampled_image_synced(
                &self.gpu,
                &desc,
                Some(sync),
            )?;
        let sampler = self.pipelines.sampler_for(
            crate::pipeline::ExternalTextureFilter::Linear,
            crate::pipeline::TextureAddressMode::ClampToEdge,
        );
        let slot = match self.register_external_texture(view, sampler) {
            Ok(slot) => slot,
            Err(err) => {
                // SAFETY: 尚未绑定至任何命令缓冲区，失败时立即销毁刚导入的句柄。
                unsafe {
                    self.gpu.device.destroy_image_view(view, None);
                    self.gpu.device.destroy_image(image, None);
                    self.gpu.device.free_memory(memory, None);
                }
                return Err(err);
            }
        };
        let imported = crate::inspector::ImportedExternalTexture {
            bindless_slot: slot,
            image,
            memory,
            view,
            extent: (desc.width, desc.height),
        };
        self.external_textures.register_imported(imported);
        Ok(imported)
    }

    /// 非 Windows 平台不支持 Win32 同步外部纹理导入，返回包含缺失扩展名的结构化不支持错误。
    ///
    /// # Errors
    /// 恒返回 [`GpuError::UnsupportedFeatures`]。
    #[cfg(not(windows))]
    pub fn import_external_image_win32_synced(
        &mut self,
        _desc: crate::inspector::ExternalImageDesc,
        sync: crate::inspector::Win32ExternalSyncBinding,
    ) -> Result<crate::inspector::ImportedExternalTexture, GpuError> {
        Err(GpuError::UnsupportedFeatures(vec![
            "VK_KHR_external_memory_win32",
            sync.required_extension_name(),
        ]))
    }

    /// 通过 `VK_KHR_external_semaphore_win32` 导入外部 Win32 信号量句柄。
    ///
    /// # Errors
    /// 非 Windows 平台或设备未启用 `VK_KHR_external_semaphore_win32` 时返回 [`GpuError::UnsupportedFeatures`]。
    pub fn import_external_semaphore_win32(
        &self,
        desc: crate::inspector::ExternalSemaphoreDesc,
    ) -> Result<crate::inspector::ImportedExternalSemaphore, GpuError> {
        crate::inspector::ExternalMemoryImporter::import_win32_semaphore(&self.gpu, &desc)
    }

    /// 销毁通过 [`Self::import_external_semaphore_win32`] 导入的外部信号量句柄。
    ///
    /// # Safety
    /// 调用方须确保已无在飞队列提交等待或触发该信号量。
    pub unsafe fn destroy_external_semaphore(
        &self,
        imported: crate::inspector::ImportedExternalSemaphore,
    ) {
        // SAFETY: 调用方保证已无在飞命令引用该信号量。
        unsafe {
            self.gpu.device.destroy_semaphore(imported.semaphore, None);
        }
    }

    /// 释放通过 [`Self::import_external_image_win32`] 导入的外部共享纹理并延迟回收其底层句柄。
    ///
    /// # Errors
    /// 若该槽位已释放或非有效外部纹理槽位则返回 [`GpuError::InvalidArgument`]。
    pub fn release_imported_external_texture(
        &mut self,
        imported: crate::inspector::ImportedExternalTexture,
    ) -> Result<(), GpuError> {
        self.release_external_texture(imported.bindless_slot)
    }

    /// 对已托管外部 RGBA8 纹理槽执行同尺寸原地像素覆写。
    ///
    /// # Errors
    /// 当 `slot` 非托管外部槽位或 `rgba.len()` 与该槽位既有尺寸不匹配时返回
    /// [`GpuError::InvalidArgument`]；底层传输失败时透传对应 [`GpuError`]。
    pub fn update_external_rgba8(&mut self, slot: u32, rgba: &[u8]) -> Result<(), GpuError> {
        self.external_textures.update_rgba8(&self.gpu, slot, rgba)
    }

    /// 对已托管外部 BGRA8 纹理槽执行同尺寸原地像素覆写。
    ///
    /// # Errors
    /// 当 `slot` 非托管外部槽位、格式非 `Bgra8Unorm` 或 `bgra.len()` 与既有尺寸不匹配时返回
    /// [`GpuError::InvalidArgument`]；底层传输失败时透传对应 [`GpuError`]。
    pub fn update_external_bgra8(&mut self, slot: u32, bgra: &[u8]) -> Result<(), GpuError> {
        self.external_textures.update_bgra8(&self.gpu, slot, bgra)
    }

    /// 立即解除托管外部纹理槽的描述符绑定并归还槽位，底层 Vulkan 对象推入延迟销毁队列。
    ///
    /// 底层 `vk::Image` / `vk::ImageView` / `vk::DeviceMemory` 不会在当前帧强制调用
    /// `vkDeviceWaitIdle`，而是至少经过 `frames_in_flight` 帧提交并退役后在 [`Self::render`]
    /// 或 [`Self::destroy`] 中安全回收。
    ///
    /// # Errors
    /// 当 `slot` 不属于当前已托管外部纹理时返回 [`GpuError::InvalidArgument`]。
    pub fn destroy_external_texture(&mut self, slot: u32) -> Result<(), GpuError> {
        self.external_textures
            .destroy_texture(self.frame_index, self.frames.len() as u32, slot)
    }

    /// 查询指定外部槽位对应的托管纹理描述；若槽位未托管则返回 `None`。
    #[must_use]
    pub fn managed_external_texture_desc(&self, slot: u32) -> Option<ManagedExternalTextureDesc> {
        self.external_textures.desc(slot)
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的托管外部纹理数量。
    #[must_use]
    pub fn pending_external_texture_destroys(&self) -> usize {
        self.external_textures.pending_destroys()
    }

    /// 返回当前渲染器设备协商后的视频帧上传能力与层级画像。
    #[must_use]
    pub fn video_upload_capabilities(&self) -> crate::video::VideoUploadCapabilities {
        if self.video.is_external_zero_copy_demoted() {
            crate::video::VideoUploadCapabilities::from_device_extensions(
                false,
                self.gpu.frames_in_flight() as usize,
            )
        } else {
            self.gpu.video_upload_capabilities()
        }
    }

    /// 在设备丢失恢复后将视频上传通路安全降级为 Tier 2 异步 Staging，禁止再次尝试 Win32 外部显存导入。
    pub fn demote_video_upload_to_async_staging(&mut self) {
        self.video.demote_to_async_staging();
    }

    /// 上传一帧 YUV/HDR 视频并转换为目标 Bindless 外部 RGBA8 纹理槽。
    ///
    /// * 当 `target_slot` 为 `None` 时自动分配新的外部纹理槽位（`48..304`）；
    /// * 当 `target_slot` 为 `Some(slot)` 时原地复用该视频表面槽位（分辨率变化时自动重建并延迟销毁旧图像）；
    /// * Tier 1（Windows DXGI 零拷贝导入）不可用或失败且带有 `fallback_cpu` 时无缝回退至 Tier 2 异步 Staging 环。
    ///
    /// # Errors
    /// 当帧载荷校验失败、槽位非法/耗尽、外部句柄无法导入且无 CPU 回退或底层 Vulkan 调用失败时返回 [`GpuError`]。
    pub fn upload_video_frame(
        &mut self,
        target_slot: Option<u32>,
        frame: &unbound_asset::video::VideoFramePayload,
    ) -> Result<crate::video::VideoFrameUploadResult, GpuError> {
        self.pipelines.ensure_video_pipeline(&self.gpu)?;
        self.video.upload_video_frame(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            self.frame_index,
            self.frames.len() as u32,
            target_slot,
            frame,
        )
    }

    /// 解绑并延迟销毁指定视频表面槽位，底层图像资源将在在飞帧退役后自动回收。
    ///
    /// # Errors
    /// 当 `slot` 非有效视频表面槽位或解绑描述符失败时返回 [`GpuError`]。
    pub fn destroy_video_surface(&mut self, slot: u32) -> Result<(), GpuError> {
        self.video
            .destroy_video_surface(self.frame_index, self.frames.len() as u32, slot)
    }

    /// 当前处于视频延迟销毁队列中等待在飞帧退役的视频资源数量。
    #[must_use]
    pub fn pending_video_surface_destroys(&self) -> usize {
        self.video.pending_destroys()
    }

    /// 对任意托管外部纹理槽位或视频表面槽位执行零拷贝 GPU Dual-Kawase 高斯模糊。
    ///
    /// * 当 `params.is_passthrough()`（即 `radius <= 0.0`）时直接返回 `source_slot`（零拷贝直通，
    ///   不分配中间显存且不调度计算着色器）。
    /// * 当 `output_slot` 为 `Some(slot)` 且该槽位为同尺寸可存储外部纹理时，直接复用同一份 GPU 显存，
    ///   供视频表面逐帧更新时零拷贝同步模糊输出。
    /// * 全程在设备本地显存内完成降采样与升采样，零 CPU 回读；
    /// * 计算 Pass 入队并在当前帧命令缓冲区内通过管线屏障同步，严禁触发 `vkQueueWaitIdle` 硬阻塞。
    ///
    /// # Errors
    /// 当 `source_slot` 无效或外部纹理槽位耗尽时返回 [`GpuError`]。
    pub fn blur_external_texture_zero_copy(
        &mut self,
        source_slot: u32,
        output_slot: Option<u32>,
        params: crate::texture_blur::TextureBlurParams,
    ) -> Result<u32, GpuError> {
        self.blur_external_texture_region_zero_copy(
            source_slot,
            crate::texture_blur::TextureBlurSourceKey::FULL_UV_RECT,
            None,
            output_slot,
            params,
        )
    }

    /// 对指定外部纹理、视频表面或 BC7 图集子区域执行零拷贝 GPU 高斯模糊，返回模糊输出槽位。
    ///
    /// * `source_uv_rect` 指定源纹理中的归一化裁剪子区域 `[u, v, w, h]`（全幅为 `[0.0, 0.0, 1.0, 1.0]`）；
    /// * `logical_size` 为可选子区域逻辑像素尺寸；为 `None` 时按源图尺寸与 `source_uv_rect.zw` 推导；
    /// * 其余语义与 [`Self::blur_external_texture_zero_copy`] 保持一致。
    ///
    /// # Errors
    /// 当 `source_slot` 无效或外部纹理槽位耗尽时返回 [`GpuError`]。
    pub fn blur_external_texture_region_zero_copy(
        &mut self,
        source_slot: u32,
        source_uv_rect: [f32; 4],
        logical_size: Option<(u32, u32)>,
        output_slot: Option<u32>,
        params: crate::texture_blur::TextureBlurParams,
    ) -> Result<u32, GpuError> {
        let (atlas_w, atlas_h) = if let Some(desc) = self.external_textures.desc(source_slot) {
            (desc.width, desc.height)
        } else if let Some((_, w, h)) = self.video.slot_view_and_size(source_slot) {
            (w, h)
        } else if let Some((_, w, h)) = self.bc7_atlas.slot_view_and_size(source_slot) {
            (w, h)
        } else {
            return Err(GpuError::InvalidArgument(format!(
                "source bindless slot {source_slot} is not a managed external texture, video surface, or BC7 atlas"
            )));
        };

        let uv_rect = sanitize_blur_uv_rect(source_uv_rect);
        let (width, height) = match logical_size {
            Some((w, h)) if w > 0 && h > 0 => (w, h),
            _ => (
                (atlas_w as f32 * uv_rect[2]).round().max(1.0) as u32,
                (atlas_h as f32 * uv_rect[3]).round().max(1.0) as u32,
            ),
        };

        let (dst_w, dst_h) =
            capped_blur_output_extent_with_limit(width, height, params.max_output_extent());
        let plan = crate::texture_blur::TextureBlurPlan::compute(dst_w, dst_h, params);
        if plan.passthrough {
            return Ok(source_slot);
        }

        let (dst_slot, dst_newly_created) = self.external_textures.ensure_blur_output_slot(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            output_slot,
            dst_w,
            dst_h,
        )?;
        self.pipelines.ensure_blur_pipelines(&self.gpu)?;
        self.backdrop_blur.enqueue_texture_blur(
            source_slot,
            uv_rect,
            dst_slot,
            plan,
            dst_newly_created,
        );

        Ok(dst_slot)
    }

    /// 当前已注册的外部纹理槽位数量。
    #[must_use]
    pub const fn external_texture_count(&self) -> u32 {
        self.external_slots.used()
    }

    /// 注册自定义离屏 3D 视口渲染 Pass 并返回其分配的 Bindless 槽位。
    ///
    /// 若同一 [`ViewportId`] 已注册，则保留既有 Bindless 槽位与离屏附件，仅替换 Pass 实现并更新描述符。
    ///
    /// # Errors
    /// 当外部 Bindless 槽位耗尽或绑定占位视图失败时返回 [`GpuError`]。
    pub fn register_viewport_pass(
        &mut self,
        pass: Box<dyn CustomViewportPass>,
    ) -> Result<u32, GpuError> {
        self.custom_viewport.register_pass(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            pass,
        )
    }

    /// 注销指定 3D 视口 Pass：解绑并归还 Bindless 槽位，旧离屏附件推入延迟销毁队列。
    ///
    /// # Errors
    /// 当 `id` 未注册或解绑描述符槽位失败时返回 [`GpuError`]。
    pub fn unregister_viewport_pass(&mut self, id: ViewportId) -> Result<(), GpuError> {
        self.custom_viewport
            .unregister_pass(&self.gpu, &self.pipelines, self.frame_index, id)
    }

    /// 仅更新已注册 3D 视口的布局矩形、渲染缩放与物理尺寸，保留自定义 Pass 自身的
    /// `sample_count`、`depth_mode`、`clear_color` 与 `camera` 等渲染描述符配置。
    ///
    /// # Errors
    /// 当 `id` 未注册或底层附件同步失败时返回 [`GpuError`]。
    pub fn sync_viewport_layout(
        &mut self,
        id: ViewportId,
        bounds: unbound_math::Rect,
        render_scale: f32,
        physical_extent: Option<(u32, u32)>,
    ) -> Result<Option<u32>, GpuError> {
        self.custom_viewport
            .sync_layout(&self.gpu, id, bounds, render_scale, physical_extent)
    }

    /// 同步指定 3D 视口的渲染描述与目标物理尺寸，按需创建新附件并挂起等待安全绑定。
    ///
    /// * 当 `physical_extent` 为 `None`（或宽高含 `0`）时，仅将本帧标记为非活跃并跳过录制，
    ///   保留视口注册与既有槽位不释放；
    /// * 当尺寸、实际生效的 MSAA 采样数或深度模式变化时，先创建新附件暂存于 `pending_attachments`，
    ///   待 [`Self::render`] 完成 [`Self::wait_for_previous_frame`] 后再切换 Bindless 槽位并将旧附件
    ///   推入延迟销毁队列，彻底消除在飞帧描述符更新竞态与未初始化采样风险。
    ///
    /// # Errors
    /// 当 `id` 未注册或离屏附件创建失败时返回 [`GpuError`]。
    pub fn sync_viewport_target(
        &mut self,
        id: ViewportId,
        desc: ViewportRenderPassDesc,
        physical_extent: Option<(u32, u32)>,
    ) -> Result<Option<u32>, GpuError> {
        self.custom_viewport
            .sync_target(&self.gpu, id, desc, physical_extent)
    }

    /// 查询指定 3D 视口可供 UI 采样的 Bindless 槽位（仅在完成首帧渲染且附件就绪后返回 `Some`）。
    #[must_use]
    pub fn viewport_bindless_slot(&self, id: ViewportId) -> Option<u32> {
        self.custom_viewport.bindless_slot(id)
    }

    /// 取出并清零累计录制的自定义 3D 视口 Pass 调度次数。
    #[must_use]
    pub fn take_viewport_pass_dispatches(&mut self) -> u32 {
        self.custom_viewport.take_pass_dispatches()
    }

    /// 返回当前全部已注册 3D 视口标识（按 [`ViewportId`] 升序排列）。
    #[must_use]
    pub fn viewport_ids(&self) -> Vec<ViewportId> {
        self.custom_viewport.viewport_ids()
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的 3D 视口附件数量。
    #[must_use]
    pub fn pending_viewport_destroys(&self) -> usize {
        self.custom_viewport.pending_destroys()
    }

    /// 将指定 3D 视口的解析后离屏颜色图像回读为紧凑 RGBA8 像素数组。
    ///
    /// # Errors
    /// 当视口未注册、尚未渲染过或底层 Vulkan 传输失败时返回 [`GpuError`]。
    pub fn readback_viewport_rgba8(
        &mut self,
        id: ViewportId,
    ) -> Result<ViewportReadback, GpuError> {
        self.custom_viewport.readback_rgba8(&self.gpu, id)
    }

    /// 返回当前设备的压缩纹理（BC7）硬件能力与生效后端快照。
    #[must_use]
    pub fn compressed_texture_capabilities(&self) -> CompressedTextureCapabilities {
        self.gpu.compressed_texture_capabilities()
    }

    /// 按需创建一张 `2048×2048` 的动态 BC7 图集页并绑定到外部 Bindless 槽位（`48..304`）。
    ///
    /// 新页会自动向持久化异步 Staging 环提交整页 Mode 6 透明黑块清零任务，严禁同步阻塞等待。
    ///
    /// # Errors
    /// 当设备不支持原生 BC7、`page_id` 已存在或外部槽位已满时返回 [`GpuError::InvalidArgument`]；
    /// 底层 Vulkan 分配失败时透传对应 [`GpuError`]。
    pub fn create_bc7_atlas_page(&mut self, page_id: u32) -> Result<u32, GpuError> {
        self.bc7_atlas.create_page(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            page_id,
        )
    }

    /// 将 4×4 块对齐的 BC7 子区域压缩数据加入下一帧异步 Staging 批量上传队列。
    ///
    /// # Errors
    /// 当 `page_id` 不存在、坐标/尺寸未按 4×4 对齐、越界或字节长度不匹配时返回
    /// [`GpuError::InvalidArgument`]。
    pub fn stage_bc7_atlas_subregion(
        &mut self,
        page_id: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        bc7_bytes: &[u8],
    ) -> Result<(), GpuError> {
        self.bc7_atlas
            .stage_page_subregion(page_id, x, y, width, height, bc7_bytes)
    }

    /// 立即解除指定 BC7 图集页的 Bindless 绑定并将底层图像与槽位推入 `frames_in_flight` 延迟销毁队列。
    ///
    /// # Errors
    /// 当 `page_id` 不存在时返回 [`GpuError::InvalidArgument`]。
    pub fn destroy_bc7_atlas_page(&mut self, page_id: u32) -> Result<(), GpuError> {
        self.bc7_atlas
            .destroy_page(page_id, self.frame_index, self.frames.len() as u32)
    }

    /// 创建并经持久化异步 Staging 环上传一张独立 BC7 纹理（适用于 `> 512px` 大图），
    /// 返回绑定的外部 Bindless 槽位（`48..304`）。
    ///
    /// # Errors
    /// 当设备不支持原生 BC7、尺寸未按 4×4 对齐、字节长度不匹配或外部槽位已满时返回
    /// [`GpuError::InvalidArgument`]；底层 Vulkan 分配失败时透传对应 [`GpuError`]。
    pub fn upload_external_bc7(
        &mut self,
        width: u32,
        height: u32,
        bc7_bytes: &[u8],
    ) -> Result<u32, GpuError> {
        self.bc7_atlas.upload_external(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            width,
            height,
            bc7_bytes,
        )
    }

    /// 立即解除独立 BC7 纹理的 Bindless 绑定并将底层图像与槽位推入 `frames_in_flight` 延迟销毁队列。
    ///
    /// # Errors
    /// 当 `slot` 不属于已托管的独立 BC7 纹理时返回 [`GpuError::InvalidArgument`]。
    pub fn destroy_external_bc7(&mut self, slot: u32) -> Result<(), GpuError> {
        self.bc7_atlas
            .destroy_external(slot, self.frame_index, self.frames.len() as u32)
    }

    /// 当前活跃的动态 BC7 图集页数量。
    #[must_use]
    pub fn bc7_active_page_count(&self) -> usize {
        self.bc7_atlas.active_page_count()
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的 BC7 图像数量。
    #[must_use]
    pub fn bc7_deferred_destroy_count(&self) -> usize {
        self.bc7_atlas.deferred_destroy_count()
    }

    /// 按显式几何布局创建一张普通采样 RGBA8 瓦片图集页（不启用 `STORAGE_BIT`）并绑定到外部 Bindless 槽位。
    ///
    /// # Errors
    /// 当布局非法、`page_id` 已存在、外部槽位已满或底层 Vulkan 分配失败时返回 [`GpuError`]。
    pub fn create_tile_atlas_page(
        &mut self,
        page_id: u32,
        layout: TileAtlasLayout,
        srgb: bool,
    ) -> Result<u32, GpuError> {
        self.create_tile_atlas_page_with_storage(page_id, layout, srgb, false)
    }

    /// 按显式几何布局与存储用途创建一张固定格 RGBA8 瓦片图集页并绑定到外部 Bindless 槽位。
    ///
    /// 普通采样页传入 `enable_storage = false` 以省略 `VK_IMAGE_USAGE_STORAGE_BIT` 保留硬件 DCC；
    /// 仅计算着色器外部 Blit 目标页传入 `enable_storage = true`。
    ///
    /// # Errors
    /// 当布局非法、`page_id` 已存在、外部槽位已满或底层 Vulkan 分配失败时返回 [`GpuError`]。
    pub fn create_tile_atlas_page_with_storage(
        &mut self,
        page_id: u32,
        layout: TileAtlasLayout,
        srgb: bool,
        enable_storage: bool,
    ) -> Result<u32, GpuError> {
        self.tile_atlas.create_page_with_layout_and_storage(
            &self.gpu,
            &self.pipelines,
            &mut self.external_slots,
            page_id,
            layout,
            srgb,
            enable_storage,
        )
    }

    /// 查询指定活跃 RGBA8 瓦片图集页的驱动真实显存分配字节数（`vkGetImageMemoryRequirements::size`）。
    #[must_use]
    pub fn tile_atlas_page_allocation_bytes(&self, page_id: u32) -> Option<u64> {
        self.tile_atlas.page_allocation_bytes(page_id)
    }

    /// 查询指定活跃 RGBA8 瓦片图集页的只读显存与用途元信息。
    #[must_use]
    pub fn tile_atlas_page_info(
        &self,
        page_id: u32,
    ) -> Option<crate::tile_atlas::TileAtlasPageInfo> {
        self.tile_atlas.page_info(page_id)
    }

    /// 将固定格 RGBA8 瓦片子区域像素加入下一帧异步 Staging 上传队列（零额外拷贝）。
    ///
    /// # Errors
    /// 当 `page_id` 不存在、`cell_index` 越界、子区域越界或字节长度不匹配时返回
    /// [`GpuError::InvalidArgument`]。
    #[allow(clippy::too_many_arguments)]
    pub fn stage_tile_atlas_cell(
        &mut self,
        page_id: u32,
        cell_index: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<(), GpuError> {
        self.tile_atlas
            .stage_cell_subrect_rgba8(page_id, cell_index, x, y, width, height, rgba)
    }

    /// 将指定 RGBA8 瓦片图集页移入延迟销毁队列，待在飞帧围栏退役后再安全解绑并释放。
    ///
    /// # Errors
    /// 当 `page_id` 不存在时返回 [`GpuError::InvalidArgument`]。
    pub fn destroy_tile_atlas_page(&mut self, page_id: u32) -> Result<(), GpuError> {
        self.tile_atlas
            .destroy_page(page_id, self.frame_index, self.frames.len() as u32)
    }

    /// 暂存一次外部显存纹理到 `TileAtlas` 单元格的 GPU-to-GPU 统一采样写入任务（零 CPU 回读）。
    ///
    /// 外部源图像为不占 Bindless 槽位的瞬态对象，在下一帧初单个命令缓冲区内由轻量计算着色器
    /// 采样写入目标图集格及 2px Halo，并随帧末延迟销毁队列安全回收。
    ///
    /// # Errors
    /// 当目标页或格索引非法、当前平台/设备不支持外部显存导入或源格式不可采样时返回 [`GpuError`]。
    pub fn stage_tile_atlas_cell_blit_from_external(
        &mut self,
        page_id: u32,
        cell_index: u32,
        desc: crate::inspector::ExternalImageDesc,
    ) -> Result<(), GpuError> {
        self.tile_atlas.stage_cell_blit_from_external(
            &self.gpu,
            &mut self.external_heap_cache,
            page_id,
            cell_index,
            desc,
        )
    }

    /// 暂存一次指定内容尺寸的外部显存纹理到 `TileAtlas` 单元格的 GPU-to-GPU 采样写入任务。
    ///
    /// 源纹理仅缩放写入 `[0, content_width) × [0, content_height)` 区域并自动钳边填充 Halo，
    /// 避免非正方形缩略图被拉伸至整格后按子矩形 UV 裁切失真。
    ///
    /// # Errors
    /// 当目标页或格索引非法、当前平台/设备不支持外部显存导入或源格式不可采样时返回 [`GpuError`]。
    pub fn stage_tile_atlas_cell_blit_from_external_with_content_size(
        &mut self,
        page_id: u32,
        cell_index: u32,
        content_width: u32,
        content_height: u32,
        desc: crate::inspector::ExternalImageDesc,
    ) -> Result<(), GpuError> {
        self.tile_atlas
            .stage_cell_blit_from_external_with_content_size(
                &self.gpu,
                &mut self.external_heap_cache,
                page_id,
                cell_index,
                content_width,
                content_height,
                desc,
            )
    }

    /// 暂存一次借用 `vk::Image` / `vk::ImageView` 到 `TileAtlas` 单元格的 GPU-to-GPU 采样写入任务。
    ///
    /// 调用方须保证传入句柄在下一帧渲染提交完成前保持有效。
    ///
    /// # Errors
    /// 当目标页或格索引非法或源格式不可采样时返回 [`GpuError`]。
    pub fn stage_tile_atlas_cell_blit_from_borrowed_image(
        &mut self,
        page_id: u32,
        cell_index: u32,
        image: vk::Image,
        view: vk::ImageView,
        format: vk::Format,
        old_layout: vk::ImageLayout,
    ) -> Result<(), GpuError> {
        self.tile_atlas.stage_cell_blit_from_borrowed_image(
            &self.gpu, page_id, cell_index, image, view, format, old_layout,
        )
    }

    /// 暂存一次指定内容尺寸的借用 `vk::Image` / `vk::ImageView` 到 `TileAtlas` 单元格的采样写入任务。
    ///
    /// 调用方须保证传入句柄在下一帧渲染提交完成前保持有效。
    ///
    /// # Errors
    /// 当目标页或格索引非法或源格式不可采样时返回 [`GpuError`]。
    #[allow(clippy::too_many_arguments)]
    pub fn stage_tile_atlas_cell_blit_from_borrowed_image_with_content_size(
        &mut self,
        page_id: u32,
        cell_index: u32,
        content_width: u32,
        content_height: u32,
        image: vk::Image,
        view: vk::ImageView,
        format: vk::Format,
        old_layout: vk::ImageLayout,
    ) -> Result<(), GpuError> {
        self.tile_atlas
            .stage_cell_blit_from_borrowed_image_with_content_size(
                &self.gpu,
                page_id,
                cell_index,
                content_width,
                content_height,
                image,
                view,
                format,
                old_layout,
            )
    }

    /// 显式驱逐指定 `heap_cache_key` 对应的外部共享显存缓存条目。
    ///
    /// 引用计数已归零的条目会立即转入延迟释放队列，待在飞帧围栏退役后释放；
    /// 仍有活跃租约引用的条目将在最后一个租约释放时自动释放。返回本次转入延迟释放队列的堆数量。
    pub fn evict_external_heaps(&mut self, keys: &[u64]) -> usize {
        let ready = self.external_heap_cache.evict_heaps(keys);
        let count = ready.len();
        let frames_in_flight = self.frames.len() as u32;
        for memory in ready {
            self.deferred_evicted_heaps
                .defer(self.frame_index, frames_in_flight, memory);
        }
        count
    }

    /// 动态探测指定 `VkFormat` 在当前物理设备上的外部采样能力（`SAMPLED_IMAGE` / 线性过滤 / 深度 / sRGB）。
    #[must_use]
    pub fn probe_external_sampled_format(
        &self,
        format: vk::Format,
    ) -> crate::inspector::SampledFormatSupport {
        crate::inspector::ExternalMemoryImporter::probe_sampled_format_support(&self.gpu, format)
    }

    /// 当前活跃的 RGBA8 瓦片图集页数量。
    #[must_use]
    pub fn tile_atlas_active_page_count(&self) -> usize {
        self.tile_atlas.active_page_count()
    }

    /// 当前所有活跃 RGBA8 瓦片图集页占用的估算显存字节数。
    #[must_use]
    pub fn tile_atlas_vram_bytes(&self) -> u64 {
        self.tile_atlas.vram_bytes()
    }

    /// 当前已安装的同步字形/图像图集（`AtlasSet`）已分配页占用的估算显存字节数。
    #[must_use]
    pub fn atlas_vram_bytes(&self) -> u64 {
        self.atlases
            .as_ref()
            .map_or(0, |atlases| atlases.vram_bytes())
    }

    /// 当前渲染器各 Staging 上传环（瞬态环、通用回读 Staging、瓦片图集、BC7、视频与同步图集）持有的宿主可见缓冲总字节数。
    #[must_use]
    pub fn staging_buffer_bytes(&self) -> u64 {
        let atlas_staging = self
            .atlases
            .as_ref()
            .map_or(0, |atlases| atlases.staging_bytes());
        self.ring_buffer
            .size
            .saturating_add(self.staging.size)
            .saturating_add(self.tile_atlas.staging_bytes())
            .saturating_add(self.bc7_atlas.staging_bytes())
            .saturating_add(self.video.staging_bytes())
            .saturating_add(atlas_staging)
    }

    /// 导出当前持久化缓冲池的 TLSF 块级拓扑快照（含 Epoch 隔离态归属）。
    pub fn export_tlsf_topology(&self, out: &mut TlsfTopologySnapshot) {
        self.pool.export_topology_into(out);
    }

    /// 返回持久化缓冲池 TLSF 块级拓扑的单调代次，供按需采样端判断是否需要重新导出。
    #[must_use]
    pub const fn tlsf_topology_generation(&self) -> u64 {
        self.pool.topology_generation()
    }

    /// 返回瞬态上传环当前活跃帧槽位已使用的字节数。
    #[must_use]
    pub fn transient_ring_frame_used(&self) -> u32 {
        self.ring.frame_used()
    }

    /// 返回瞬态上传环自创建以来的峰值单帧使用字节数。
    #[must_use]
    pub fn transient_ring_high_water(&self) -> u32 {
        self.ring.high_water()
    }

    /// 返回瞬态上传环累计溢出次数。
    #[must_use]
    pub fn transient_ring_overflows(&self) -> u64 {
        self.ring.overflows()
    }

    /// 返回瞬态上传环单帧槽位容量（字节）。
    #[must_use]
    pub fn transient_ring_slot_capacity(&self) -> u32 {
        self.ring.slot_capacity()
    }

    /// 返回动态 BC7 图集与独立 BC7 纹理当前占用的显存总字节数。
    #[must_use]
    pub fn bc7_vram_bytes(&self) -> u64 {
        self.bc7_atlas.vram_bytes()
    }

    /// 返回当前活跃的独立 BC7 纹理数量。
    #[must_use]
    pub fn bc7_external_image_count(&self) -> usize {
        self.bc7_atlas.external_image_count()
    }

    /// 返回渲染器托管外部 RGBA8 纹理当前占用的显存总字节数。
    #[must_use]
    pub fn external_texture_vram_bytes(&self) -> u64 {
        self.external_textures.vram_bytes()
    }

    /// 返回当前活跃的托管外部 RGBA8 纹理数量。
    #[must_use]
    pub fn managed_external_texture_count(&self) -> usize {
        self.external_textures.active_count()
    }

    /// 返回离屏 3D 视口（含 MSAA 与深度附件）当前占用的显存总字节数。
    #[must_use]
    pub fn custom_viewport_vram_bytes(&self) -> u64 {
        self.custom_viewport.vram_bytes()
    }

    /// 返回背景亚克力模糊池与中转颜色附件当前占用的显存总字节数。
    #[must_use]
    pub fn backdrop_blur_vram_bytes(&self) -> u64 {
        self.backdrop_blur.vram_bytes()
    }

    /// 返回视频表面子系统当前占用的显存总字节数。
    #[must_use]
    pub fn video_surface_vram_bytes(&self) -> u64 {
        self.video.vram_bytes()
    }

    /// 返回当前活跃的视频表面数量。
    #[must_use]
    pub fn video_surface_count(&self) -> usize {
        self.video.active_surface_count()
    }

    /// 汇总渲染器全子系统显存与 Staging 缓冲分类账快照（`swapchain_bytes` 由外部交换链传入）。
    #[must_use]
    pub fn memory_ledger(&self, swapchain_bytes: u64) -> GpuMemoryLedger {
        let pool_stats = self.pool.stats();
        let (glyph_atlas_bytes, image_atlas_bytes, atlas_staging) =
            self.atlases.as_ref().map_or((0, 0, 0), |atlases| {
                (
                    atlases.get(AtlasKind::R8).vram_bytes(),
                    atlases.get(AtlasKind::Rgba8).vram_bytes(),
                    atlases.staging_bytes(),
                )
            });
        let staging_bytes = self
            .staging
            .size
            .saturating_add(self.external_textures.staging_bytes())
            .saturating_add(self.tile_atlas.staging_bytes())
            .saturating_add(self.bc7_atlas.staging_bytes())
            .saturating_add(self.video.staging_bytes())
            .saturating_add(atlas_staging);

        GpuMemoryLedger {
            persistent_pool_bytes: self.pool_buffer.size,
            persistent_pool_used_bytes: u64::from(pool_stats.live_bytes),
            quarantined_bytes: self.pool.quarantined_bytes(),
            transient_ring_bytes: self.ring_buffer.size,
            transient_ring_used_bytes: u64::from(self.ring.frame_used()),
            staging_bytes,
            glyph_atlas_bytes,
            image_atlas_bytes,
            tile_atlas_bytes: self.tile_atlas.vram_bytes(),
            bc7_atlas_bytes: self.bc7_atlas.vram_bytes(),
            external_texture_bytes: self
                .external_textures
                .vram_bytes()
                .saturating_add(self.snapshot_recycle_and_scratch_bytes()),
            custom_viewport_bytes: self.custom_viewport.vram_bytes(),
            backdrop_blur_bytes: self.backdrop_blur.vram_bytes(),
            video_surface_bytes: self.video.vram_bytes(),
            swapchain_bytes,
        }
    }

    /// 返回渲染管线内部辅助缓冲与共享深度附件的总字节数（未计入 12 类业务账本）。
    #[must_use]
    pub fn pipeline_internal_bytes(&self) -> u64 {
        let depths = self.depth.allocation_bytes;
        self.lut_buffer
            .size
            .saturating_add(self.keys_a.size)
            .saturating_add(self.keys_b.size)
            .saturating_add(self.idx_a.size)
            .saturating_add(self.idx_b.size)
            .saturating_add(self.sort_scratch.size)
            .saturating_add(self.commands.size)
            .saturating_add(self.counters.size)
            .saturating_add(self.patches.size)
            .saturating_add(depths)
            .saturating_add(self.offscreen_target_vram_bytes())
    }

    /// 采集 5 路 Staging 缓冲分解（含延迟退役队列）。
    #[must_use]
    pub fn staging_breakdown(&self) -> crate::vram_inventory::VramStagingBreakdown {
        let tile_deferred = self.tile_atlas.deferred_staging_bytes();
        let bc7_deferred = self.bc7_atlas.deferred_staging_bytes();
        let video_deferred = self.video.deferred_staging_bytes();
        let ext_deferred = self.external_textures.deferred_staging_bytes();
        let (atlas_staging_bytes, atlas_deferred) =
            self.atlases.as_ref().map_or((0, 0), |atlases| {
                (atlases.staging_bytes(), atlases.deferred_staging_bytes())
            });
        crate::vram_inventory::VramStagingBreakdown {
            core_staging_bytes: self
                .staging
                .size
                .saturating_add(self.external_textures.staging_bytes()),
            tile_atlas_staging_bytes: self.tile_atlas.staging_bytes(),
            bc7_atlas_staging_bytes: self.bc7_atlas.staging_bytes(),
            video_staging_bytes: self.video.staging_bytes(),
            atlas_staging_bytes,
            deferred_staging_bytes: tile_deferred
                .saturating_add(bc7_deferred)
                .saturating_add(video_deferred)
                .saturating_add(ext_deferred)
                .saturating_add(atlas_deferred),
        }
    }

    /// 采集 L1 显存资源只读盘点总览快照（零子项数组，满足按需懒加载）。
    #[must_use]
    pub fn vram_inventory_snapshot(
        &self,
        swapchain: crate::vram_inventory::SwapchainVramMeta,
    ) -> crate::vram_inventory::GpuVramInventorySnapshot {
        use crate::vram_inventory::{
            GpuVramInventorySnapshot, ReadbackTextureSource, TransientRingInventoryInfo,
            VramBudgetSummary, VramCategory, VramResourceKind, VramResourceSummary,
            VramUnsampleableReason, encode_vram_resource_id,
        };

        let ledger = self.memory_ledger(swapchain.estimated_bytes);
        let category_bytes = GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger);
        let pipeline_internal_bytes = self.pipeline_internal_bytes();
        let suballocator_slack_bytes = self.gpu.suballocator_stats().slack_bytes();
        let staging_breakdown = self.staging_breakdown();

        let accounted_total = ledger
            .total_tracked_bytes()
            .saturating_add(pipeline_internal_bytes)
            .saturating_add(suballocator_slack_bytes);
        let telemetry = self.gpu.query_vram_telemetry(accounted_total);
        let (driver_usage_bytes, driver_budget_bytes, uncategorized_delta_bytes) =
            if telemetry.availability == crate::device::VramBudgetAvailability::Available {
                let usage = telemetry.driver_usage_bytes();
                let budget = telemetry.driver_budget_bytes();
                let delta = usage.map(|u| {
                    crate::vram_inventory::compute_uncategorized_delta_with_slack(
                        u,
                        ledger.total_tracked_bytes(),
                        pipeline_internal_bytes,
                        suballocator_slack_bytes,
                    )
                });
                (usage, budget, delta)
            } else {
                (None, None, None)
            };

        let budget = VramBudgetSummary {
            tracked_total_bytes: ledger.total_tracked_bytes(),
            pipeline_internal_bytes,
            suballocator_slack_bytes,
            driver_usage_bytes,
            driver_budget_bytes,
            uncategorized_delta_bytes,
            is_software_rasterizer: telemetry.is_software_rasterizer,
            availability: telemetry.availability,
        };

        let transient_ring = TransientRingInventoryInfo {
            slot_capacity_bytes: self.ring.slot_capacity(),
            frames_in_flight: self.ring.frames_in_flight(),
            frame_used_bytes: self.ring.frame_used(),
            high_water_bytes: self.ring.high_water(),
            overflows: self.ring.overflows(),
        };

        let mut resources = Vec::new();

        // 1 & 2. AtlasSet (R8 GlyphAtlas + RGBA8 ImageAtlas)
        if let Some(atlases) = &self.atlases {
            let r8 = atlases.get(AtlasKind::R8);
            let r8_gen = r8.binding_generation();
            for page in r8.allocated_pages() {
                resources.push(VramResourceSummary {
                    id: encode_vram_resource_id(VramCategory::GlyphAtlas, 0, u64::from(page.layer)),
                    kind: VramResourceKind::GlyphAtlasPage,
                    category: VramCategory::GlyphAtlas,
                    debug_label: None,
                    format: "R8_UNORM".to_string(),
                    width: page.width,
                    height: page.height,
                    allocation_bytes: page.allocation_bytes,
                    estimated_bytes: page.estimated_bytes,
                    is_estimated_only: false,
                    bindless_slot: Some(page.layer),
                    layer_index: Some(page.layer),
                    occupancy_ratio: None,
                    sub_item_count: 0,
                    previewable: true,
                    unsampleable_reason: None,
                    generation: r8_gen,
                });
            }

            let rgba = atlases.get(AtlasKind::Rgba8);
            let rgba_gen = rgba.binding_generation();
            for page in rgba.allocated_pages() {
                resources.push(VramResourceSummary {
                    id: encode_vram_resource_id(VramCategory::ImageAtlas, 0, u64::from(page.layer)),
                    kind: VramResourceKind::ImageAtlasPage,
                    category: VramCategory::ImageAtlas,
                    debug_label: None,
                    format: "R8G8B8A8_UNORM".to_string(),
                    width: page.width,
                    height: page.height,
                    allocation_bytes: page.allocation_bytes,
                    estimated_bytes: page.estimated_bytes,
                    is_estimated_only: false,
                    bindless_slot: Some(page.layer),
                    layer_index: Some(page.layer),
                    occupancy_ratio: None,
                    sub_item_count: 0,
                    previewable: true,
                    unsampleable_reason: None,
                    generation: rgba_gen,
                });
            }
        }

        // 3. TileAtlas
        for page in self.tile_atlas.page_infos() {
            let fmt = if page.is_srgb {
                "R8G8B8A8_SRGB"
            } else {
                "R8G8B8A8_UNORM"
            };
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::TileAtlas, 0, u64::from(page.page_id)),
                kind: VramResourceKind::TileAtlasPage,
                category: VramCategory::TileAtlas,
                debug_label: None,
                format: fmt.to_string(),
                width: page.width,
                height: page.height,
                allocation_bytes: page.allocation_bytes,
                estimated_bytes: page.estimated_bytes,
                is_estimated_only: false,
                bindless_slot: Some(page.bindless_slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: true,
                unsampleable_reason: None,
                generation: self
                    .resolve_readback_source_view(ReadbackTextureSource::ExternalSlot(
                        page.bindless_slot,
                    ))
                    .map_or(0, vk::Handle::as_raw),
            });
        }
        let tile_deferred = self.tile_atlas.deferred_image_bytes();
        if tile_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::TileAtlas, 1, 0),
                kind: VramResourceKind::TileAtlasPage,
                category: VramCategory::TileAtlas,
                debug_label: Some("Deferred Retired Pages".to_string()),
                format: "R8G8B8A8_UNORM".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: tile_deferred,
                estimated_bytes: tile_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
                generation: 0,
            });
        }

        // 4. Bc7Atlas (pages + external images + deferred)
        let (bc7_pages, bc7_externals, bc7_deferred) = self.bc7_atlas.inventory();
        for page in bc7_pages {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::Bc7Atlas, 0, u64::from(page.page_id)),
                kind: VramResourceKind::Bc7AtlasPage,
                category: VramCategory::Bc7Atlas,
                debug_label: None,
                format: "BC7_UNORM_BLOCK".to_string(),
                width: page.width,
                height: page.height,
                allocation_bytes: page.allocation_bytes,
                estimated_bytes: u64::from(page.width).saturating_mul(u64::from(page.height)),
                is_estimated_only: false,
                bindless_slot: Some(page.bindless_slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: true,
                unsampleable_reason: None,
                generation: self
                    .resolve_readback_source_view(ReadbackTextureSource::ExternalSlot(
                        page.bindless_slot,
                    ))
                    .map_or(0, vk::Handle::as_raw),
            });
        }
        for ext in bc7_externals {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(
                    VramCategory::Bc7Atlas,
                    1,
                    u64::from(ext.bindless_slot),
                ),
                kind: VramResourceKind::Bc7ExternalImage,
                category: VramCategory::Bc7Atlas,
                debug_label: None,
                format: "BC7_UNORM_BLOCK".to_string(),
                width: ext.width,
                height: ext.height,
                allocation_bytes: ext.allocation_bytes,
                estimated_bytes: u64::from(ext.width).saturating_mul(u64::from(ext.height)),
                is_estimated_only: false,
                bindless_slot: Some(ext.bindless_slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 1,
                previewable: true,
                unsampleable_reason: None,
                generation: self
                    .resolve_readback_source_view(ReadbackTextureSource::ExternalSlot(
                        ext.bindless_slot,
                    ))
                    .map_or(0, vk::Handle::as_raw),
            });
        }
        if bc7_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::Bc7Atlas, 2, 0),
                kind: VramResourceKind::Bc7AtlasPage,
                category: VramCategory::Bc7Atlas,
                debug_label: Some("Deferred Retired BC7".to_string()),
                format: "BC7_UNORM_BLOCK".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: bc7_deferred,
                estimated_bytes: bc7_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
                generation: 0,
            });
        }

        // 5. ExternalTexture
        let (ext_entries, ext_deferred) = self.external_textures.entry_infos();
        for entry in ext_entries {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(
                    VramCategory::ExternalTexture,
                    if entry.storage_capable { 1 } else { 0 },
                    u64::from(entry.slot),
                ),
                kind: if entry.storage_capable {
                    VramResourceKind::ExternalBlurTexture
                } else {
                    VramResourceKind::ExternalTexture
                },
                category: VramCategory::ExternalTexture,
                debug_label: entry.debug_label,
                format: format!("{:?}", entry.desc.vk_format()),
                width: entry.desc.width,
                height: entry.desc.height,
                allocation_bytes: entry.allocation_bytes,
                estimated_bytes: entry.estimated_bytes,
                is_estimated_only: false,
                bindless_slot: Some(entry.slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: true,
                unsampleable_reason: None,
                generation: self
                    .vram_resource_generation(ReadbackTextureSource::ExternalSlot(entry.slot))
                    .unwrap_or(0),
            });
        }
        if ext_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::ExternalTexture, 2, 0),
                kind: VramResourceKind::ExternalTexture,
                category: VramCategory::ExternalTexture,
                debug_label: Some("Deferred Retired Textures".to_string()),
                format: "R8G8B8A8_UNORM".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: ext_deferred,
                estimated_bytes: ext_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
                generation: 0,
            });
        }

        // 6. VideoSurface
        let (video_infos, video_deferred) = self.video.surface_infos();
        for info in video_infos {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(
                    VramCategory::VideoSurface,
                    0,
                    u64::from(info.bindless_slot),
                ),
                kind: VramResourceKind::VideoSurface,
                category: VramCategory::VideoSurface,
                debug_label: None,
                format: format!("RGBA8 + {:?} ({} planes)", info.format, info.plane_count),
                width: info.width,
                height: info.height,
                allocation_bytes: info.total_bytes,
                estimated_bytes: info
                    .target_rgba_bytes
                    .saturating_add(info.source_planes_bytes),
                is_estimated_only: false,
                bindless_slot: Some(info.bindless_slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: info.plane_count,
                previewable: true,
                unsampleable_reason: None,
                generation: info.content_generation,
            });
        }
        if video_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::VideoSurface, 1, 0),
                kind: VramResourceKind::VideoSurface,
                category: VramCategory::VideoSurface,
                debug_label: Some("Deferred Retired Video".to_string()),
                format: "R8G8B8A8_UNORM".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: video_deferred,
                estimated_bytes: video_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::VideoYuvPlanarSource),
                generation: 0,
            });
        }

        // 7. CustomViewport
        let (vp_infos, vp_deferred) = self.custom_viewport.viewport_infos();
        for vp in vp_infos {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::CustomViewport, 0, vp.id.raw()),
                kind: VramResourceKind::CustomViewport,
                category: VramCategory::CustomViewport,
                debug_label: vp.debug_label,
                format: format!("RGBA8 + {:?} + {:?}", vp.sample_count, vp.depth_mode),
                width: vp.width,
                height: vp.height,
                allocation_bytes: vp.total_bytes,
                estimated_bytes: vp
                    .resolve_bytes
                    .saturating_add(vp.msaa_bytes)
                    .saturating_add(vp.depth_bytes)
                    .saturating_add(vp.custom_vram_bytes),
                is_estimated_only: false,
                bindless_slot: Some(vp.bindless_slot),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: vp.resolve_bytes > 0,
                unsampleable_reason: if vp.resolve_bytes == 0 {
                    Some(VramUnsampleableReason::DepthOrMsaaNoSampledUsage)
                } else {
                    None
                },
                generation: if vp.resolve_bytes > 0 {
                    self.resolve_readback_source_view(ReadbackTextureSource::ExternalSlot(
                        vp.bindless_slot,
                    ))
                    .map_or(0, vk::Handle::as_raw)
                } else {
                    0
                },
            });
        }
        if vp_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::CustomViewport, 1, 0),
                kind: VramResourceKind::CustomViewport,
                category: VramCategory::CustomViewport,
                debug_label: Some("Deferred Retired Viewports".to_string()),
                format: "RGBA8/D32".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: vp_deferred,
                estimated_bytes: vp_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::DepthOrMsaaNoSampledUsage),
                generation: 0,
            });
        }

        // 8. BackdropBlur
        let (blur_targets, backdrop_scratch, blur_deferred) = self.backdrop_blur.inventory();
        for bt in blur_targets {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::BackdropBlur, 0, bt.slot as u64),
                kind: VramResourceKind::BackdropBlurTarget,
                category: VramCategory::BackdropBlur,
                debug_label: None,
                format: format!("{:?}", bt.format),
                width: bt.width,
                height: bt.height,
                allocation_bytes: bt.allocation_bytes,
                estimated_bytes: bt.allocation_bytes,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::BlurTargetGeneralLayout),
                generation: 0,
            });
        }
        if let Some(scratch) = backdrop_scratch {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::BackdropBlur, 1, 0),
                kind: VramResourceKind::BackdropScratch,
                category: VramCategory::BackdropBlur,
                debug_label: None,
                format: format!("{:?}", scratch.format),
                width: scratch.width,
                height: scratch.height,
                allocation_bytes: scratch.allocation_bytes,
                estimated_bytes: scratch.allocation_bytes,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::BackdropScratchActiveTarget),
                generation: 0,
            });
        }
        if blur_deferred > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::BackdropBlur, 2, 0),
                kind: VramResourceKind::BackdropBlurTarget,
                category: VramCategory::BackdropBlur,
                debug_label: Some("Deferred Retired Blur".to_string()),
                format: "BlurPyramid".to_string(),
                width: 0,
                height: 0,
                allocation_bytes: blur_deferred,
                estimated_bytes: blur_deferred,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 0,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::BlurTargetGeneralLayout),
                generation: 0,
            });
        }

        // 9. Swapchain (estimated)
        if swapchain.estimated_bytes > 0 {
            resources.push(VramResourceSummary {
                id: encode_vram_resource_id(VramCategory::Swapchain, 0, 0),
                kind: VramResourceKind::Swapchain,
                category: VramCategory::Swapchain,
                debug_label: None,
                format: format!("{:?} (x{})", swapchain.format, swapchain.image_count),
                width: swapchain.width,
                height: swapchain.height,
                allocation_bytes: swapchain.estimated_bytes,
                estimated_bytes: swapchain.estimated_bytes,
                is_estimated_only: true,
                bindless_slot: None,
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: swapchain.image_count,
                previewable: false,
                unsampleable_reason: Some(VramUnsampleableReason::SwapchainPresentOnly),
                generation: 0,
            });
        }

        // 10. PersistentPool (TLSF)
        let pool_stats = self.pool.stats();
        let pool_occ = if self.pool_buffer.size > 0 {
            Some(pool_stats.live_bytes as f32 / self.pool_buffer.size as f32)
        } else {
            None
        };
        resources.push(VramResourceSummary {
            id: encode_vram_resource_id(VramCategory::PersistentPool, 0, 0),
            kind: VramResourceKind::PersistentPool,
            category: VramCategory::PersistentPool,
            debug_label: None,
            format: "StorageBuffer (TLSF)".to_string(),
            width: 0,
            height: 0,
            allocation_bytes: self.pool_buffer.size,
            estimated_bytes: u64::from(pool_stats.live_bytes),
            is_estimated_only: false,
            bindless_slot: None,
            layer_index: None,
            occupancy_ratio: pool_occ,
            sub_item_count: pool_stats.live_slots,
            previewable: false,
            unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
            generation: self.pool.topology_generation(),
        });

        // 11. TransientRing
        let ring_occ = if self.ring.slot_capacity() > 0 {
            Some(self.ring.frame_used() as f32 / self.ring.slot_capacity() as f32)
        } else {
            None
        };
        resources.push(VramResourceSummary {
            id: encode_vram_resource_id(VramCategory::TransientRing, 0, 0),
            kind: VramResourceKind::TransientRing,
            category: VramCategory::TransientRing,
            debug_label: None,
            format: format!("RingBuffer ({} slots)", self.ring.frames_in_flight()),
            width: 0,
            height: 0,
            allocation_bytes: self.ring_buffer.size,
            estimated_bytes: u64::from(self.ring.frame_used()),
            is_estimated_only: false,
            bindless_slot: None,
            layer_index: None,
            occupancy_ratio: ring_occ,
            sub_item_count: self.ring.frames_in_flight(),
            previewable: false,
            unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
            generation: 0,
        });

        // 12. Staging (5-way breakdown)
        let staging_parts = [
            (0u64, "Core Staging", staging_breakdown.core_staging_bytes),
            (
                1,
                "TileAtlas Staging",
                staging_breakdown.tile_atlas_staging_bytes,
            ),
            (
                2,
                "Bc7Atlas Staging",
                staging_breakdown.bc7_atlas_staging_bytes,
            ),
            (3, "Video Staging", staging_breakdown.video_staging_bytes),
            (4, "AtlasSet Staging", staging_breakdown.atlas_staging_bytes),
        ];
        for (idx, name, bytes) in staging_parts {
            if bytes > 0 {
                resources.push(VramResourceSummary {
                    id: encode_vram_resource_id(VramCategory::Staging, 0, idx),
                    kind: VramResourceKind::StagingBuffer,
                    category: VramCategory::Staging,
                    debug_label: Some(name.to_string()),
                    format: "HostVisible Transfer".to_string(),
                    width: 0,
                    height: 0,
                    allocation_bytes: bytes,
                    estimated_bytes: bytes,
                    is_estimated_only: false,
                    bindless_slot: None,
                    layer_index: None,
                    occupancy_ratio: None,
                    sub_item_count: 0,
                    previewable: false,
                    unsampleable_reason: Some(VramUnsampleableReason::NonTextureBuffer),
                    generation: 0,
                });
            }
        }

        GpuVramInventorySnapshot {
            ledger,
            category_bytes,
            pipeline_internal_bytes,
            staging_breakdown,
            budget,
            transient_ring,
            resources,
        }
    }

    /// 聚合本窗口与同一 `VkDevice` 下其它窗口 `Renderer`（如 DevTools 独立窗口）的显存盘点快照。
    ///
    /// - 仅纳入与本渲染器共享同一 `Arc<Gpu>`（同一 `VkDevice`）的窗口；
    /// - 若多个窗口共享同一份 `Arc<AtlasSet>`，自动按指针去重其 `glyph_atlas_bytes`、
    ///   `image_atlas_bytes`、`atlas_staging_bytes`、`deferred_staging_bytes` 与图集页头信息，
    ///   避免重复记账。
    #[must_use]
    pub fn vram_inventory_snapshot_aggregated(
        &self,
        swapchain: crate::vram_inventory::SwapchainVramMeta,
        peers: &[(&Self, crate::vram_inventory::SwapchainVramMeta)],
    ) -> crate::vram_inventory::GpuVramInventorySnapshot {
        use crate::vram_inventory::{
            VramCategory, VramResourceKind, aggregate_vram_inventory_snapshots,
        };

        let primary = self.vram_inventory_snapshot(swapchain);
        if peers.is_empty() {
            return primary;
        }

        let mut seen_atlases: Vec<*const crate::atlas::AtlasSet> = Vec::new();
        if let Some(atlases) = &self.atlases {
            seen_atlases.push(Arc::as_ptr(atlases));
        }

        let mut snapshots = Vec::with_capacity(peers.len().saturating_add(1));
        snapshots.push(primary);

        for &(peer, peer_swapchain) in peers {
            if !Arc::ptr_eq(&self.gpu, &peer.gpu) {
                continue;
            }
            let mut snap = peer.vram_inventory_snapshot(peer_swapchain);
            if let Some(peer_atlases) = &peer.atlases {
                let ptr = Arc::as_ptr(peer_atlases);
                if seen_atlases.contains(&ptr) {
                    let atlas_r8 = snap.ledger.glyph_atlas_bytes;
                    let atlas_rgba8 = snap.ledger.image_atlas_bytes;
                    let atlas_staging = snap.staging_breakdown.atlas_staging_bytes;
                    let atlas_deferred = peer_atlases.deferred_staging_bytes();

                    snap.ledger.glyph_atlas_bytes = 0;
                    snap.ledger.image_atlas_bytes = 0;
                    snap.ledger.staging_bytes =
                        snap.ledger.staging_bytes.saturating_sub(atlas_staging);
                    snap.category_bytes[VramCategory::GlyphAtlas.index()] = snap.category_bytes
                        [VramCategory::GlyphAtlas.index()]
                    .saturating_sub(atlas_r8);
                    snap.category_bytes[VramCategory::ImageAtlas.index()] = snap.category_bytes
                        [VramCategory::ImageAtlas.index()]
                    .saturating_sub(atlas_rgba8);
                    snap.category_bytes[VramCategory::Staging.index()] = snap.category_bytes
                        [VramCategory::Staging.index()]
                    .saturating_sub(atlas_staging);
                    snap.staging_breakdown.atlas_staging_bytes = 0;
                    snap.staging_breakdown.deferred_staging_bytes = snap
                        .staging_breakdown
                        .deferred_staging_bytes
                        .saturating_sub(atlas_deferred);
                    snap.budget.tracked_total_bytes = snap.ledger.total_tracked_bytes();
                    snap.resources.retain(|r| {
                        !matches!(
                            r.kind,
                            VramResourceKind::GlyphAtlasPage | VramResourceKind::ImageAtlasPage
                        )
                    });
                } else {
                    seen_atlases.push(ptr);
                }
            }
            snapshots.push(snap);
        }

        let refs: Vec<&_> = snapshots.iter().collect();
        aggregate_vram_inventory_snapshots(&refs)
            .unwrap_or_else(|| self.vram_inventory_snapshot(swapchain))
    }

    /// 主动将所有超过保底水位的 Staging 缓冲区裁剪至保底容量（旧缓冲走延迟销毁），返回计划回收的总字节数。
    pub fn trim_staging(&mut self) -> u64 {
        let frames_in_flight = self.frames.len() as u32;
        let mut reclaimed = 0u64;
        if let Some(target) = self.ring_tracker.force_trim_target(self.ring_buffer.size) {
            reclaimed = reclaimed.saturating_add(self.shrink_ring_buffer(target));
        }
        reclaimed = reclaimed.saturating_add(
            self.tile_atlas
                .trim_staging(self.frame_index, frames_in_flight),
        );
        reclaimed = reclaimed.saturating_add(
            self.bc7_atlas
                .trim_staging(self.frame_index, frames_in_flight),
        );
        reclaimed = reclaimed.saturating_add(self.video.trim_staging(&self.gpu));
        if let Some(atlases) = &self.atlases {
            reclaimed = reclaimed.saturating_add(atlases.trim_staging());
        }
        reclaimed
    }

    /// 显式将指定的零占用空瓦片图集页推入延迟销毁队列，待围栏退役后归还 `VkImage` 显存给驱动。
    pub fn reclaim_empty_tile_atlas_pages(&mut self, empty_page_ids: &[u32]) -> usize {
        let frames_in_flight = self.frames.len() as u32;
        self.tile_atlas
            .reclaim_empty_pages(empty_page_ids, self.frame_index, frames_in_flight)
    }

    /// 解析离屏采样 Blit 读回源纹理的底层 `vk::ImageView`（零改动运行时纹理 `ImageUsageFlags`）。
    fn resolve_readback_source_view(
        &self,
        source: crate::vram_inventory::ReadbackTextureSource,
    ) -> Option<vk::ImageView> {
        use crate::vram_inventory::ReadbackTextureSource;
        match source {
            ReadbackTextureSource::AtlasR8Layer(layer) => {
                self.atlases.as_ref()?.get(AtlasKind::R8).layer_view(layer)
            }
            ReadbackTextureSource::AtlasRgba8Layer(layer) => self
                .atlases
                .as_ref()?
                .get(AtlasKind::Rgba8)
                .layer_view(layer),
            ReadbackTextureSource::ExternalSlot(slot) => self
                .external_textures
                .slot_view(slot)
                .or_else(|| self.tile_atlas.slot_view(slot))
                .or_else(|| self.bc7_atlas.slot_view_and_size(slot).map(|(v, _, _)| v))
                .or_else(|| self.video.slot_view_and_size(slot).map(|(v, _, _)| v))
                .or_else(|| self.custom_viewport.slot_view(slot)),
        }
    }

    /// 解析 DevTools VRAM 检查器零拷贝预览目标的底层 `vk::ImageView`（含 R8 图集页）。
    #[must_use]
    pub fn resolve_vram_preview_view(
        &self,
        source: crate::vram_inventory::ReadbackTextureSource,
    ) -> Option<vk::ImageView> {
        self.resolve_readback_source_view(source)
    }

    /// 查询指定显存资源当前在 GPU 侧的存活代次；若底层资源已释放则立即返回 `None`。
    #[must_use]
    pub fn vram_resource_generation(
        &self,
        source: crate::vram_inventory::ReadbackTextureSource,
    ) -> Option<u64> {
        use crate::vram_inventory::ReadbackTextureSource;
        match source {
            ReadbackTextureSource::AtlasR8Layer(layer) => {
                let atlas = self.atlases.as_ref()?.get(AtlasKind::R8);
                atlas.layer_view(layer).map(|_| atlas.binding_generation())
            }
            ReadbackTextureSource::AtlasRgba8Layer(layer) => {
                let atlas = self.atlases.as_ref()?.get(AtlasKind::Rgba8);
                atlas.layer_view(layer).map(|_| atlas.binding_generation())
            }
            ReadbackTextureSource::ExternalSlot(slot) => self
                .external_textures
                .slot_generation(slot)
                .or_else(|| self.video.slot_generation(slot))
                .or_else(|| {
                    self.resolve_readback_source_view(source)
                        .map(vk::Handle::as_raw)
                }),
        }
    }

    /// 借用或复用预留的瞬态 `u_atlas_rgba` 外部槽位，将指定 `vk::ImageView` 绑定用于零拷贝预览。
    ///
    /// # Errors
    /// 当外部槽位耗尽或描述符更新失败时返回 [`GpuError`]。
    /// 绑定指定预览槽位（`0` 主槽 / `1` 副槽）至目标 `vk::ImageView`（双槽卷帘对比底座）。
    ///
    /// # Errors
    /// 当槽位下标越界、外部槽位耗尽或描述符更新失败时返回 [`GpuError`]。
    pub fn bind_preview_slot(
        &mut self,
        slot_index: usize,
        view: vk::ImageView,
    ) -> Result<u32, GpuError> {
        if slot_index >= crate::capture::PREVIEW_SLOT_COUNT {
            return Err(GpuError::InvalidArgument(format!(
                "preview slot index {slot_index} out of range (max {})",
                crate::capture::PREVIEW_SLOT_COUNT
            )));
        }
        let slot = if let Some(existing) = self.preview_slots[slot_index] {
            existing
        } else {
            let allocated = self.external_slots.allocate().ok_or_else(|| {
                GpuError::InvalidArgument(
                    "no external bindless slot available for preview".to_string(),
                )
            })?;
            self.preview_slots[slot_index] = Some(allocated);
            allocated
        };
        let sampler = self.pipelines.sampler;
        self.pipelines
            .bind_external_texture(&self.gpu, slot, view, sampler)?;
        Ok(slot)
    }

    /// 将指定预览槽位（`0` 或 `1`）重绑为 `dummy_rgba`。
    ///
    /// # Errors
    /// 当槽位下标越界或描述符更新失败时返回 [`GpuError`]。
    pub fn unbind_preview_slot(&mut self, slot_index: usize) -> Result<(), GpuError> {
        if slot_index >= crate::capture::PREVIEW_SLOT_COUNT {
            return Err(GpuError::InvalidArgument(format!(
                "preview slot index {slot_index} out of range (max {})",
                crate::capture::PREVIEW_SLOT_COUNT
            )));
        }
        if let Some(slot) = self.preview_slots[slot_index] {
            self.pipelines.unbind_external_texture(&self.gpu, slot)?;
        }
        Ok(())
    }

    /// 将全部预览槽位（槽 0 与槽 1）重绑为 `dummy_rgba`。
    ///
    /// # Errors
    /// 当描述符更新失败时返回 [`GpuError`]。
    pub fn unbind_all_preview_slots(&mut self) -> Result<(), GpuError> {
        for idx in 0..crate::capture::PREVIEW_SLOT_COUNT {
            self.unbind_preview_slot(idx)?;
        }
        Ok(())
    }

    /// 返回指定预览槽位已分配的 Bindless 槽位号。
    #[must_use]
    pub const fn preview_slot(&self, slot_index: usize) -> Option<u32> {
        if slot_index < crate::capture::PREVIEW_SLOT_COUNT {
            self.preview_slots[slot_index]
        } else {
            None
        }
    }

    /// 借用或复用预留的瞬态 `u_atlas_rgba` 外部槽位 0，将指定 `vk::ImageView` 绑定用于零拷贝预览。
    ///
    /// # Errors
    /// 当外部槽位耗尽或描述符更新失败时返回 [`GpuError`]。
    pub fn bind_vram_preview_view(&mut self, view: vk::ImageView) -> Result<u32, GpuError> {
        self.bind_preview_slot(0, view)
    }

    /// 将预留的瞬态 VRAM 预览槽位 0 重绑为 `dummy_rgba`（不释放槽位保留号，防止复用碰撞）。
    ///
    /// # Errors
    /// 当描述符更新失败时返回 [`GpuError`]。
    pub fn unbind_vram_preview(&mut self) -> Result<(), GpuError> {
        self.unbind_preview_slot(0)
    }

    /// 返回当前预留的瞬态 VRAM 预览槽位 0（若已分配）。
    #[must_use]
    pub const fn vram_preview_slot(&self) -> Option<u32> {
        self.preview_slots[0]
    }

    /// 等待当前渲染器自身全部在飞帧围栏完成后，将全部瞬态预览槽位重绑为 `dummy_rgba`（严禁调用 `vkDeviceWaitIdle`）。
    ///
    /// # Errors
    /// 当描述符更新失败时返回 [`GpuError`]。
    pub fn wait_all_in_flight_and_unbind_preview(&mut self) -> Result<(), GpuError> {
        self.wait_all_in_flight_fences();
        self.unbind_all_preview_slots()
    }

    /// 查询当前渲染器是否持有待在 `reap_retired` 中释放的延迟退役资源。
    #[must_use]
    pub fn has_retired_vram_resources(&self) -> bool {
        self.tile_atlas.deferred_image_bytes() > 0
            || self.bc7_atlas.inventory().2 > 0
            || self.external_textures.entry_infos().1 > 0
            || self.video.surface_infos().1 > 0
            || self.custom_viewport.viewport_infos().1 > 0
    }

    /// 提交一次轻量离屏采样 Blit 读回任务到临时 `RGBA8_UNORM` 目标并拷贝至 host-visible staging buffer。
    ///
    /// 本接口使用独立围栏提交，不调用 `wait_idle` 也不修改源纹理 `ImageUsageFlags`，
    /// 随后可通过 [`Self::poll_texture_readback`] 非阻塞轮询回收紧凑 `RGBA8_UNORM` 像素。
    ///
    /// # Errors
    /// 当尺寸为 0、源纹理未找到或底层 Vulkan 资源创建/提交失败时返回 [`GpuError`]。
    pub fn submit_texture_readback(
        &mut self,
        req: crate::vram_inventory::TextureReadbackRequest,
    ) -> Result<TextureReadbackJob, GpuError> {
        if req.width == 0 || req.height == 0 {
            return Err(GpuError::InvalidArgument(format!(
                "texture readback dimensions must be non-zero, got {}x{}",
                req.width, req.height
            )));
        }
        let Some(source_view) = self.resolve_readback_source_view(req.source) else {
            return Err(GpuError::InvalidArgument(format!(
                "readback source {:?} not found or not currently bound",
                req.source
            )));
        };

        let graphics_set = self
            .pipelines
            .graphics_for_format(&self.gpu, vk::Format::R8G8B8A8_UNORM)?;
        let gpu = &self.gpu;
        let device = &gpu.device;

        // SAFETY: 按顺序创建本次读回专属的临时图像、缓冲、描述符池、命令池与围栏；
        // 任何中途失败均由调用前/后显式回滚保证零泄漏。
        unsafe {
            let (color_image, color_memory, color_view, _) = RenderTarget::create_image_sized(
                gpu,
                req.width,
                req.height,
                vk::Format::R8G8B8A8_UNORM,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
                false,
            )?;

            let (depth_image, depth_memory, depth_view, _) = match RenderTarget::create_image_sized(
                gpu,
                req.width,
                req.height,
                DEPTH_FORMAT,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                true,
            ) {
                Ok(res) => res,
                Err(err) => {
                    device.destroy_image_view(color_view, None);
                    device.destroy_image(color_image, None);
                    device.free_memory(color_memory, None);
                    return Err(err);
                }
            };

            let copy_bytes = u64::from(req.width)
                .saturating_mul(u64::from(req.height))
                .saturating_mul(4);
            let staging_buffer = match gpu.create_buffer(
                copy_bytes.max(64),
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryKind::HostVisible,
                "vram-readback-staging",
            ) {
                Ok(buf) => buf,
                Err(err) => {
                    device.destroy_image_view(depth_view, None);
                    device.destroy_image(depth_image, None);
                    device.free_memory(depth_memory, None);
                    device.destroy_image_view(color_view, None);
                    device.destroy_image(color_image, None);
                    device.free_memory(color_memory, None);
                    return Err(err);
                }
            };

            let uniform_buffer = match gpu.create_buffer(
                256,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "vram-readback-bda",
            ) {
                Ok(buf) => buf,
                Err(err) => {
                    gpu.destroy_buffer(&staging_buffer);
                    device.destroy_image_view(depth_view, None);
                    device.destroy_image(depth_image, None);
                    device.free_memory(depth_memory, None);
                    device.destroy_image_view(color_view, None);
                    device.destroy_image(color_image, None);
                    device.free_memory(color_memory, None);
                    return Err(err);
                }
            };

            // 填充 1 个 `GpuPrimitiveInstance` + 1 个 `GpuTransform` + 1 个 `GpuPayload` + 1 个 `TOKEN_NONE` + `u_sorted[0] = 0`。
            let (uv0, uv1) = req.uv_bounds();
            let half_w = req.width as f32 * 0.5;
            let half_h = req.height as f32 * 0.5;
            let prim = GpuPrimitiveInstance {
                chunk_id: [0, 0],
                local_pos: [-half_w, -half_h],
                size: [req.width as f32, req.height as f32],
                corner_radii: [0; 4],
                border_width: 0,
                shadow_blur: 0,
                transform_idx: 0,
                clip_idx: CLIP_NONE,
                fill_token_or_uv: 0,    // `TOKEN_NONE`：保持纹理原色
                border_token_or_tex: 0, // 绑定到独立读回描述符集 `u_atlas_rgba[0]`
                prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                    PrimType::Image,
                    BlendMode::Normal,
                    0,
                ),
                z_and_opacity: (0xFFFF << 16) | 0xFFFF,
                extra_payload_idx: 0,
            };
            let transform = GpuTransform::from_affine(unbound_math::Affine2::IDENTITY);
            let payload = GpuPayload {
                p0: uv0,
                p1: uv1,
                p2: [0.0, 0.0],
                line_width: 0.0,
                extra: 0,
                flags: req.payload_flags(),
                _reserved: [0; 3],
            };
            let mut bda_bytes = [0u8; 256];
            bda_bytes[0..64].copy_from_slice(bytemuck::bytes_of(&prim));
            bda_bytes[64..96].copy_from_slice(bytemuck::bytes_of(&transform));
            bda_bytes[96..144].copy_from_slice(bytemuck::bytes_of(&payload));
            // offset 144..160: theme_lut `[0u16; 8]`（全零 = TOKEN_NONE）
            // offset 160..176: u_sorted `[0u32; 4]`（全零 = prim_index 0）
            if uniform_buffer.mapped.is_null() {
                gpu.destroy_buffer(&uniform_buffer);
                gpu.destroy_buffer(&staging_buffer);
                device.destroy_image_view(depth_view, None);
                device.destroy_image(depth_image, None);
                device.free_memory(depth_memory, None);
                device.destroy_image_view(color_view, None);
                device.destroy_image(color_image, None);
                device.free_memory(color_memory, None);
                return Err(GpuError::Allocation(
                    "uniform buffer is not host-mapped".into(),
                ));
            }
            core::ptr::copy_nonoverlapping(
                bda_bytes.as_ptr(),
                uniform_buffer.mapped,
                bda_bytes.len(),
            );
            if !uniform_buffer.host_coherent {
                let _ = device.flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                    .memory(uniform_buffer.memory)
                    .offset(0)
                    .size(vk::WHOLE_SIZE)]);
            }

            let pool_sizes = [
                vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(
                        crate::pipeline::MAX_ATLAS_LAYERS
                            + crate::pipeline::MAX_RGBA_BINDLESS_SLOTS,
                    ),
                vk::DescriptorPoolSize::default()
                    .ty(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(1),
            ];
            let descriptor_pool = device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(1)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(GpuError::from)?;
            let set_layouts = [self.pipelines.set_layout];
            let descriptor_set = match device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(descriptor_pool)
                    .set_layouts(&set_layouts),
            ) {
                Ok(sets) => sets[0],
                Err(err) => {
                    device.destroy_descriptor_pool(descriptor_pool, None);
                    gpu.destroy_buffer(&uniform_buffer);
                    gpu.destroy_buffer(&staging_buffer);
                    device.destroy_image_view(depth_view, None);
                    device.destroy_image(depth_image, None);
                    device.free_memory(depth_memory, None);
                    device.destroy_image_view(color_view, None);
                    device.destroy_image(color_image, None);
                    device.free_memory(color_memory, None);
                    return Err(GpuError::from(err));
                }
            };

            let r8_infos = vec![
                vk::DescriptorImageInfo::default()
                    .sampler(self.pipelines.sampler)
                    .image_view(self.pipelines.dummy_r8.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                crate::pipeline::MAX_ATLAS_LAYERS as usize
            ];
            let mut rgba_infos = vec![
                vk::DescriptorImageInfo::default()
                    .sampler(self.pipelines.sampler)
                    .image_view(self.pipelines.dummy_rgba.view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                crate::pipeline::MAX_RGBA_BINDLESS_SLOTS as usize
            ];
            let chosen_sampler = if req.nearest_filter {
                self.pipelines.sampler_nearest
            } else {
                self.pipelines.sampler
            };
            rgba_infos[0] = vk::DescriptorImageInfo::default()
                .sampler(chosen_sampler)
                .image_view(source_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let sorted_info = vk::DescriptorBufferInfo::default()
                .buffer(uniform_buffer.raw)
                .offset(160)
                .range(16);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&r8_infos),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&rgba_infos),
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(core::slice::from_ref(&sorted_info)),
            ];
            device.update_descriptor_sets(&writes, &[]);

            let command_pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(gpu.families.graphics)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(GpuError::from)?;
            let cmd = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(command_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(GpuError::from)?[0];
            let fence = device
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(GpuError::from)?;

            let mut job = TextureReadbackJob {
                lifetime: gpu.lifetime.clone(),
                width: req.width,
                height: req.height,
                color_image,
                color_memory,
                color_view,
                depth_image,
                depth_memory,
                depth_view,
                staging_buffer,
                uniform_buffer,
                descriptor_pool,
                command_pool,
                fence,
                completed: false,
            };

            device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;

            // 若调用方刚提交异步外部纹理/图集上传后立即发起读回（尚未执行主帧渲染），
            // 在本次读回命令缓冲开头以一次性延迟回收 Staging 刷入待上传像素（零 `end_single_time`）。
            let frames_in_flight = self.frames.len().max(1) as u32;
            self.external_textures
                .record_pending_transitions(&self.gpu, cmd);
            self.external_textures.record_pending_uploads_oneshot(
                &self.gpu,
                cmd,
                self.frame_index,
                frames_in_flight,
            )?;
            let atlas_bindings_changed = if let Some(atlases) = &self.atlases {
                atlases.record_pending_uploads_oneshot(
                    &self.gpu,
                    cmd,
                    self.frame_index,
                    frames_in_flight,
                )?;
                // 录制待上传队列时既有可变页可能触发阶梯扩容并递增 `binding_generation`，
                // 在绘制通道前同步主描述符绑定以消除后续及当前帧旧页采样（未变化时仅 O(1) 整数比较）。
                self.pipelines.sync_atlas_bindings(&self.gpu)
            } else {
                false
            };
            if atlas_bindings_changed
                && let Some(new_source_view) = self.resolve_readback_source_view(req.source)
                && new_source_view != source_view
            {
                let updated_source = vk::DescriptorImageInfo::default()
                    .sampler(chosen_sampler)
                    .image_view(new_source_view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                let write = vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(core::slice::from_ref(&updated_source));
                device.update_descriptor_sets(&[write], &[]);
            }

            let init_barriers = [
                image_barrier(
                    color_image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                ),
                image_barrier(
                    depth_image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::NONE,
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS,
                    vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
                    true,
                ),
            ];
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&init_barriers),
            );

            let color_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: [0.0, 0.0, 0.0, 0.0],
                    },
                });
            let depth_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                .clear_value(vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 0.0,
                        stencil: 0,
                    },
                });
            device.cmd_begin_rendering(
                cmd,
                &vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D {
                            width: req.width,
                            height: req.height,
                        },
                    })
                    .layer_count(1)
                    .color_attachments(core::slice::from_ref(&color_attachment))
                    .depth_attachment(&depth_attachment),
            );
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                graphics_set.uber_normal,
            );
            device.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: req.width as f32,
                    height: req.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            device.cmd_set_scissor(
                cmd,
                0,
                &[vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: req.width,
                        height: req.height,
                    },
                }],
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipelines.graphics_layout,
                0,
                &[descriptor_set],
                &[],
            );
            let bda_base = job.uniform_buffer.address;
            let frame_pc = FramePushConstants {
                primitives_bda: bda_base,
                transforms_bda: bda_base + 64,
                clips_bda: 0,
                payloads_bda: bda_base + 96,
                camera_chunk: [0, 0],
                camera_local: [0.0, 0.0],
                camera_zoom: 1.0,
                dpi_scale: 1.0,
                viewport_size: [req.width as f32, req.height as f32],
                theme_lut_bda: bda_base + 144,
            };
            let pc = PushConstants::from_frame_with_inspector(frame_pc, 0);
            device.cmd_push_constants(
                cmd,
                self.pipelines.graphics_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&pc),
            );
            device.cmd_draw(cmd, 4, 1, 0, 0);
            device.cmd_end_rendering(cmd);

            let copy_barrier = [image_barrier(
                color_image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_READ,
                false,
            )];
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&copy_barrier),
            );
            device.cmd_copy_image_to_buffer(
                cmd,
                color_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                job.staging_buffer.raw,
                &[vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(req.width)
                    .buffer_image_height(req.height)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width: req.width,
                        height: req.height,
                        depth: 1,
                    })],
            );
            device.end_command_buffer(cmd)?;

            let submit = vk::SubmitInfo::default().command_buffers(core::slice::from_ref(&cmd));
            if let Err(err) = gpu.submit_graphics_queue(core::slice::from_ref(&submit), fence) {
                job.destroy_resources();
                return Err(err);
            }
            Ok(job)
        }
    }

    /// 在指定超时（纳秒）内等待离屏采样 Blit 读回围栏完成并回收像素；超时仍未就绪返回 `Ok(None)`。
    ///
    /// # Errors
    /// 当围栏等待或内存映射失败时返回 [`GpuError`]。
    pub fn wait_and_poll_texture_readback(
        &self,
        job: &mut TextureReadbackJob,
        timeout_ns: u64,
    ) -> Result<Option<crate::vram_inventory::TextureReadbackResult>, GpuError> {
        if job.is_completed() {
            return Ok(None);
        }
        if timeout_ns > 0 {
            // SAFETY: `job.fence` 为本任务独占围栏且尚未销毁。
            let wait_res = unsafe {
                self.gpu
                    .device
                    .wait_for_fences(core::slice::from_ref(&job.fence), true, timeout_ns)
            };
            if let Err(err) = wait_res {
                if err == vk::Result::TIMEOUT {
                    return Ok(None);
                }
                return Err(err.into());
            }
        }
        self.poll_texture_readback(job)
    }

    /// 非阻塞轮询离屏采样 Blit 读回任务；未就绪时立即返回 `Ok(None)`，就绪后读取像素并回收全部临时资源。
    ///
    /// # Errors
    /// 当围栏查询或内存映射失败时返回 [`GpuError`]。
    pub fn poll_texture_readback(
        &self,
        job: &mut TextureReadbackJob,
    ) -> Result<Option<crate::vram_inventory::TextureReadbackResult>, GpuError> {
        if job.is_completed() {
            return Ok(None);
        }
        // SAFETY: `job.fence` 为本任务独占围栏；仅在 `get_fence_status == Ok(true)` 时映射并回收资源。
        unsafe {
            let ready = self.gpu.device.get_fence_status(job.fence)?;
            if !ready {
                return Ok(None);
            }
            let byte_len = job.byte_len();
            let mut rgba8 = vec![0u8; byte_len];
            let ptr = if !job.staging_buffer.mapped.is_null() {
                job.staging_buffer.mapped
            } else {
                self.gpu
                    .device
                    .map_memory(
                        job.staging_buffer.memory,
                        0,
                        byte_len as u64,
                        vk::MemoryMapFlags::empty(),
                    )?
                    .cast::<u8>()
            };
            if !job.staging_buffer.host_coherent {
                let mapped_range = vk::MappedMemoryRange::default()
                    .memory(job.staging_buffer.memory)
                    .offset(0)
                    .size(vk::WHOLE_SIZE);
                let _ = self
                    .gpu
                    .device
                    .invalidate_mapped_memory_ranges(&[mapped_range]);
            }
            core::ptr::copy_nonoverlapping(ptr, rgba8.as_mut_ptr(), byte_len);
            if job.staging_buffer.mapped.is_null() {
                self.gpu.device.unmap_memory(job.staging_buffer.memory);
            }

            job.destroy_resources();
            Ok(Some(crate::vram_inventory::TextureReadbackResult {
                width: job.width,
                height: job.height,
                rgba8,
            }))
        }
    }

    /// 将指定视口子矩形（`x, y, width, height`）内的离屏颜色缓冲像素回读为紧凑 BGRA8 字节数组。
    ///
    /// 供下游渲染工具的 `读取原生视口交换链区域诊断` 与像素拾取器（Pixel Picker）调用。
    pub fn read_region_pixels(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, GpuError> {
        let full = self.read_pixels()?;
        let (target_w, target_h) = self.size();
        let target_w = target_w.max(1);
        let target_h = target_h.max(1);
        let clamped_w = width.min(target_w.saturating_sub(x));
        let clamped_h = height.min(target_h.saturating_sub(y));
        if clamped_w == 0 || clamped_h == 0 {
            return Ok(Vec::new());
        }
        let mut region = Vec::with_capacity((clamped_w * clamped_h * 4) as usize);
        for row in 0..clamped_h {
            let src_y = (y + row) as usize;
            let start = (src_y * target_w as usize + x as usize) * 4;
            let end = start + (clamped_w as usize) * 4;
            if end <= full.len() {
                region.extend_from_slice(&full[start..end]);
            }
        }
        Ok(region)
    }

    /// 等待上一次使用当前帧槽位的帧退役。
    ///
    /// 窗口化路径在获取下一张交换链图像前**必须**调用此方法，以确保对应的
    /// image-available 二值信号量已被前帧消费完毕。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn wait_for_previous_frame(&mut self) -> Result<(), GpuError> {
        let frame_count = self.frames.len() as u32;
        let frame_slot = (self.frame_index % u64::from(frame_count)) as usize;
        let fence = self.frames[frame_slot].in_flight;
        // SAFETY: 围栏归本渲染器所有；等待自身围栏不会死锁。
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(GpuError::from)?;
        }
        let completed_frame = self.frame_index;
        self.backdrop_blur.reap_retired(&self.gpu, completed_frame);
        let gpu = &self.gpu;
        self.deferred_ring_destroys
            .drain_ready_with(completed_frame, |buffer| unsafe {
                gpu.destroy_buffer(&buffer);
            });
        Ok(())
    }

    /// 将单帧渲染到外部拥有的颜色附件（格式须匹配 `COLOR_FORMAT`）。
    ///
    /// 渲染器保留自有深度缓冲区并借用颜色附件；提交会等待 `image_available` 信号量。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn render_to_view(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
    ) -> Result<FrameStats, GpuError> {
        self.render_external(
            scene,
            color_image,
            color_view,
            COLOR_FORMAT,
            width,
            height,
            image_available,
            vk::Semaphore::null(),
            false,
        )
    }

    /// 渲染单帧到交换链图像并转换至 `VK_IMAGE_LAYOUT_PRESENT_SRC_KHR` 以便呈现。
    ///
    /// **建议优先使用 [`Self::render_into_swapchain`]**：本入口回退使用全局信号量，
    /// 在多缓冲呈现下可能触发 `VUID-vkQueueSubmit2-semaphore-03868`。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn render_to_swapchain(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
    ) -> Result<FrameStats, GpuError> {
        self.render_external(
            scene,
            color_image,
            color_view,
            COLOR_FORMAT,
            width,
            height,
            image_available,
            vk::Semaphore::null(),
            true,
        )
    }

    /// 将单帧渲染到已获取的交换链图像中（安全的窗口化入口）。
    ///
    /// 自动使用该图像专属的 `image_available` 与 `render_finished` 信号量，
    /// 彻底避免 `VUID-vkQueueSubmit2-semaphore-03868`。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    /// 将单帧渲染到外部颜色附件，并显式声明该目标是否支持 `TRANSFER_SRC`（便于测试无 `TRANSFER_SRC` 交换链镜像兜底）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    #[expect(
        clippy::too_many_arguments,
        reason = "渲染视图切换与捕获作用域录制需透传多组借用参数"
    )]
    pub fn render_to_view_with_transfer_src(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
        supports_transfer_src: bool,
    ) -> Result<FrameStats, GpuError> {
        self.external_supports_transfer_src = supports_transfer_src;
        let res = self.render_external(
            scene,
            color_image,
            color_view,
            COLOR_FORMAT,
            width,
            height,
            image_available,
            vk::Semaphore::null(),
            false,
        );
        self.external_supports_transfer_src = true;
        res
    }

    /// 将单帧渲染到指定像素格式与合成模式的外部颜色附件（供跨格式离屏验证 Resolve Pass 使用）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    #[expect(
        clippy::too_many_arguments,
        reason = "External color attachment entry requires image handles, format, composite alpha mode, and sync semaphore"
    )]
    pub fn render_to_view_with_format_and_composite_alpha(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        color_format: vk::Format,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
        composite_alpha: crate::swapchain::CompositeAlphaMode,
    ) -> Result<FrameStats, GpuError> {
        self.render_external_with_damage(
            scene,
            color_image,
            color_view,
            color_format,
            width,
            height,
            image_available,
            vk::Semaphore::null(),
            false,
            composite_alpha,
            None,
            false,
            false,
            vk::ImageLayout::UNDEFINED,
        )
    }

    pub fn render_into_swapchain(
        &mut self,
        scene: &SceneUpload<'_>,
        acquired: &crate::surface::AcquiredImage,
        width: u32,
        height: u32,
    ) -> Result<FrameStats, GpuError> {
        self.external_supports_transfer_src = acquired.supports_transfer_src;
        let res = self.render_external_with_damage(
            scene,
            acquired.image,
            acquired.view,
            acquired.format,
            width,
            height,
            acquired.available,
            acquired.render_finished,
            true,
            acquired.composite_alpha,
            None,
            false,
            false,
            vk::ImageLayout::UNDEFINED,
        );
        self.external_supports_transfer_src = true;
        res
    }

    /// 将单帧渲染到已获取的交换链图像，支持基于物理像素脏区的局部重绘（ADR-0107）。
    ///
    /// 当 `image_previously_rendered` 为 `false`、任一全帧安全守卫命中或 `damage` 超过
    /// 视口面积阈值时，自动确定性回退至 `VK_IMAGE_LAYOUT_UNDEFINED + AttachmentLoadOp::CLEAR`。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    #[expect(clippy::too_many_arguments)]
    pub fn render_into_swapchain_with_damage(
        &mut self,
        scene: &SceneUpload<'_>,
        acquired: &crate::surface::AcquiredImage,
        width: u32,
        height: u32,
        damage: Option<crate::damage::DamageRect>,
        image_previously_rendered: bool,
        wsi_preserves_contents: bool,
    ) -> Result<FrameStats, GpuError> {
        self.external_supports_transfer_src = acquired.supports_transfer_src;
        let res = self.render_external_with_damage(
            scene,
            acquired.image,
            acquired.view,
            acquired.format,
            width,
            height,
            acquired.available,
            acquired.render_finished,
            true,
            acquired.composite_alpha,
            damage,
            image_previously_rendered,
            wsi_preserves_contents,
            vk::ImageLayout::PRESENT_SRC_KHR,
        );
        self.external_supports_transfer_src = true;
        res
    }

    /// 结合 [`crate::surface::Swapchain`] 的每图脏区历史环执行单帧交换链渲染。
    ///
    /// 自动合并多缓冲轮转期间累积的历史脏区、应用全部全帧安全回退守卫，并在提交成功后
    /// 标记当前交换链图像已渲染；返回 `(FrameStats, Option<DamageRect>)`，其中后者可直接
    /// 透传给 [`crate::surface::Swapchain::present_outcome_with_damage`]。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn render_into_swapchain_ring(
        &mut self,
        scene: &SceneUpload<'_>,
        swapchain: &mut crate::surface::Swapchain,
        acquired: &crate::surface::AcquiredImage,
        frame_damage: Option<crate::damage::DamageRect>,
    ) -> Result<(FrameStats, Option<crate::damage::DamageRect>), GpuError> {
        let (width, height) = swapchain.extent();
        let was_rendered = swapchain.damage_ring().is_image_rendered(acquired.index);
        let ssbo_only_reupload = self.offscreen_preserved_generation == Some(scene.generation);
        let roi_capture_needs_full_redraw = self
            .pending_roi_capture
            .is_some_and(|req| !swapchain.supports_transfer_src() || req.max_z_cutoff.is_some());
        let pre_guards = crate::damage::PartialRedrawGuards {
            scene_diff_whole: (self.generation.needs_full(scene.generation) && !ssbo_only_reupload)
                || self.exploded_view.is_some()
                || roi_capture_needs_full_redraw
                || self
                    .replay_diagnostic_override
                    .unwrap_or(self.live_diagnostic_mode)
                    != crate::capture::DiagnosticViewMode::Normal
                || self.one_shot_capture_mode.is_some()
                || self.capture_mode != crate::capture::CaptureMode::Off,
            camera_changed: self.last_camera != Some(scene.camera),
            theme_changed: self.last_theme_generation != self.lut_generation
                || self.last_opaque_theme_generation != self.opaque_lut_generation
                || self.last_clear_color != self.clear_color,
            external_texture_rebound: self.external_texture_rebound,
            backdrop_active: !scene.backdrops.is_empty()
                || should_enable_srgb_premul_resolve(
                    self.clear_alpha,
                    acquired.composite_alpha,
                    self.gpu.features.independent_blend,
                ),
            custom_viewport_active: self.custom_viewport.has_active_passes(),
            canvas_layer_active: scene.canvas_primitive_count > 0,
            alpha_erase_active: self.external_alpha_erase,
            wsi_preserves_contents: swapchain.preserves_contents(),
        };
        let planned_damage =
            match swapchain.plan_image_damage(acquired.index, frame_damage, pre_guards) {
                crate::damage::PartialRedrawPlan::Partial { damage, .. } => Some(damage),
                crate::damage::PartialRedrawPlan::Full { .. } => None,
            };
        let stats = self.render_into_swapchain_with_damage(
            scene,
            acquired,
            width,
            height,
            planned_damage,
            was_rendered,
            swapchain.preserves_contents(),
        )?;
        if matches!(
            self.last_frame_full_redraw_reason,
            Some(
                crate::damage::FullRedrawReason::SceneDiffWhole
                    | crate::damage::FullRedrawReason::ExternalTextureRebound
            )
        ) {
            swapchain.damage_ring_mut().invalidate_all();
        }
        swapchain.commit_image_rendered(acquired.index);
        Ok((stats, self.last_frame_render_damage))
    }

    /// Rasterizes `scene` offscreen into a new device-local [`crate::snapshot::SharedSnapshotTexture`]
    /// with transparent `RGBA(0, 0, 0, 0)` clear and optional right/bottom alpha feathering.
    ///
    /// Runs on the shared GPU queue without `wait_idle()` or CPU readback. The returned texture is
    /// left in `SHADER_READ_ONLY_OPTIMAL` layout and can be registered in any `Renderer` sharing
    /// the same `Arc<Gpu>` via [`Self::register_external_texture`].
    ///
    /// # Errors
    /// Returns [`GpuError`] if image allocation or command submission fails.
    pub fn rasterize_primitives_offscreen(
        &mut self,
        scene: &SceneUpload<'_>,
        logical_size: [f32; 2],
        dpi_scale: f32,
        feather: crate::snapshot::SnapshotFeather,
    ) -> Result<crate::snapshot::SharedSnapshotTexture, GpuError> {
        self.rasterize_primitives_offscreen_supersampled(
            scene,
            logical_size,
            dpi_scale,
            1.0,
            feather,
        )
    }

    /// 以指定超采倍率（如 `2.0`）将 `scene` 离屏绘制至临时颜色附件，并经 `vkCmdBlitImage(LINEAR)`
    /// 在 GPU 队列原地降采样输出至目标物理尺寸 [`crate::snapshot::SharedSnapshotTexture`]。
    ///
    /// * 当 `supersample_scale <= 1.0` 时直接以 `1x` 光栅化到目标纹理，不分配临时超采附件；
    /// * 全程零 `wait_idle()`、零 CPU 回读，输出纹理保留 `SHADER_READ_ONLY_OPTIMAL` 布局；
    /// * 临时超采附件在指令录制后即刻移交 [`Self::retire_shared_snapshot_texture`] 延迟销毁。
    ///
    /// # Errors
    /// 当图像分配或命令提交失败时返回 [`GpuError`]。
    pub fn rasterize_primitives_offscreen_supersampled(
        &mut self,
        scene: &SceneUpload<'_>,
        logical_size: [f32; 2],
        dpi_scale: f32,
        supersample_scale: f32,
        feather: crate::snapshot::SnapshotFeather,
    ) -> Result<crate::snapshot::SharedSnapshotTexture, GpuError> {
        let effective_dpi = if dpi_scale.is_finite() {
            dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let (dst_w, dst_h) =
            crate::snapshot::compute_snapshot_physical_size(logical_size, effective_dpi);
        let tex = crate::snapshot::SharedSnapshotTexture::allocate(
            Arc::clone(&self.gpu),
            dst_w,
            dst_h,
            logical_size,
            effective_dpi,
        )?;

        let effective_ss = if supersample_scale.is_finite() {
            supersample_scale.clamp(1.0, 4.0)
        } else {
            1.0
        };
        let max_dim = self
            .gpu
            .properties
            .limits
            .max_image_dimension2_d
            .clamp(1, 8192);
        let src_w = ((dst_w as f32) * effective_ss)
            .round()
            .clamp(1.0, max_dim as f32) as u32;
        let src_h = ((dst_h as f32) * effective_ss)
            .round()
            .clamp(1.0, max_dim as f32) as u32;
        let use_supersample = effective_ss > 1.0 && (src_w != dst_w || src_h != dst_h);

        let ss_tex = if use_supersample {
            Some(crate::snapshot::SharedSnapshotTexture::allocate(
                Arc::clone(&self.gpu),
                src_w,
                src_h,
                logical_size,
                effective_dpi * (src_w as f32 / dst_w.max(1) as f32),
            )?)
        } else {
            None
        };

        let (render_image, render_view, render_w, render_h) = if let Some(ref ss) = ss_tex {
            (ss.image(), ss.view(), src_w, src_h)
        } else {
            (tex.image(), tex.view(), dst_w, dst_h)
        };
        let render_dpi = effective_dpi * (render_w as f32 / dst_w.max(1) as f32);

        let prev_clear = self.clear_color;
        // 保存主窗局部重绘基线与已提交代数，避免离屏快照通道的临时尺寸、相机与清屏色污染主窗下一帧的 PartialRedraw 判定。
        let prev_last_camera = self.last_camera;
        let prev_host_generation = self
            .generation
            .committed_generation()
            .or(self.offscreen_preserved_generation);
        let prev_last_theme_generation = self.last_theme_generation;
        let prev_last_opaque_theme_generation = self.last_opaque_theme_generation;
        let prev_last_clear_color = self.last_clear_color;
        let prev_last_target_extent = self.last_target_extent;
        let prev_last_frame_partial_redraw = self.last_frame_partial_redraw;
        let prev_last_frame_render_damage = self.last_frame_render_damage;
        let prev_last_frame_full_redraw_reason = self.last_frame_full_redraw_reason;
        let prev_external_texture_rebound = self.external_texture_rebound;
        let prev_pending_roi_capture = self.pending_roi_capture.take();
        let prev_completed_roi_capture = self.completed_roi_capture.take();
        self.clear_color = [0.0, 0.0, 0.0, 0.0];

        let safe_w = logical_size[0].max(1.0);
        let safe_h = logical_size[1].max(1.0);
        let mut offscreen_scene = SceneUpload {
            primitives: scene.primitives,
            transforms: scene.transforms,
            clips: scene.clips,
            payloads: scene.payloads,
            generation: self.frame_index.wrapping_add(0x1000_0000),
            camera: Camera::ui((render_w as f32, render_h as f32), render_dpi),
            key_prefix: scene.key_prefix,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        };

        let needs_feather = !feather.is_empty();
        self.external_clear_color_attachment = true;
        self.external_alpha_erase = false;
        self.external_shader_read_only = !needs_feather;
        self.external_blit_target = if !needs_feather && ss_tex.is_some() {
            Some((tex.image(), dst_w, dst_h))
        } else {
            None
        };

        let pass1_res = self.render_external(
            &offscreen_scene,
            render_image,
            render_view,
            COLOR_FORMAT,
            render_w,
            render_h,
            vk::Semaphore::null(),
            vk::Semaphore::null(),
            false,
        );

        let final_res = if pass1_res.is_ok() && needs_feather {
            let mut feather_prims = Vec::with_capacity(2);
            let mut feather_payloads = Vec::with_capacity(2);
            let flags = crate::data::PrimFlags::with_sub(
                crate::data::SubElement::Content,
                crate::data::PrimFlags::GRADIENT_LINEAR,
            )
            .bits();
            let prim_type_and_flags = crate::data::GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                flags,
            );
            let z_and_opacity = (0xFFFFu32 << 16) | 0xFFFFu32;

            if feather.right_dp > 0.0 {
                let fw = feather.right_dp.min(safe_w);
                let payload_idx = feather_payloads.len() as u32;
                feather_payloads.push(crate::data::GpuPayload::gradient_linear_rgba(
                    [0.0, 0.0],
                    [1.0, 0.0],
                    [0, 0, 0, 0],
                    [255, 255, 255, 255],
                    1.0,
                ));
                feather_prims.push(crate::data::GpuPrimitiveInstance {
                    chunk_id: [0, 0],
                    local_pos: [safe_w - fw, 0.0],
                    size: [fw, safe_h],
                    corner_radii: [0; 4],
                    border_width: 0,
                    shadow_blur: 0,
                    transform_idx: 0,
                    clip_idx: crate::data::CLIP_NONE,
                    fill_token_or_uv: 0,
                    border_token_or_tex: 0,
                    prim_type_and_flags,
                    z_and_opacity,
                    extra_payload_idx: payload_idx,
                });
            }
            if feather.bottom_dp > 0.0 {
                let fh = feather.bottom_dp.min(safe_h);
                let payload_idx = feather_payloads.len() as u32;
                feather_payloads.push(crate::data::GpuPayload::gradient_linear_rgba(
                    [0.0, 0.0],
                    [0.0, 1.0],
                    [0, 0, 0, 0],
                    [255, 255, 255, 255],
                    1.0,
                ));
                feather_prims.push(crate::data::GpuPrimitiveInstance {
                    chunk_id: [0, 0],
                    local_pos: [0.0, safe_h - fh],
                    size: [safe_w, fh],
                    corner_radii: [0; 4],
                    border_width: 0,
                    shadow_blur: 0,
                    transform_idx: 0,
                    clip_idx: crate::data::CLIP_NONE,
                    fill_token_or_uv: 0,
                    border_token_or_tex: 0,
                    prim_type_and_flags,
                    z_and_opacity,
                    extra_payload_idx: payload_idx,
                });
            }

            offscreen_scene.primitives = &feather_prims;
            offscreen_scene.transforms = &[];
            offscreen_scene.clips = &[];
            offscreen_scene.payloads = &feather_payloads;
            offscreen_scene.generation = self.frame_index.wrapping_add(0x2000_0000);

            self.external_clear_color_attachment = false;
            self.external_alpha_erase = true;
            self.external_shader_read_only = true;
            self.external_blit_target = if ss_tex.is_some() {
                Some((tex.image(), dst_w, dst_h))
            } else {
                None
            };

            self.render_external(
                &offscreen_scene,
                render_image,
                render_view,
                COLOR_FORMAT,
                render_w,
                render_h,
                vk::Semaphore::null(),
                vk::Semaphore::null(),
                false,
            )
        } else {
            pass1_res
        };

        if let Some(ss) = ss_tex {
            // 临时超采附件已录制至当前 GPU 命令流，按 `frames_in_flight` 延迟销毁。
            self.retire_shared_snapshot_texture(ss);
        }

        self.external_clear_color_attachment = true;
        self.external_alpha_erase = false;
        self.external_shader_read_only = false;
        self.external_blit_target = None;
        self.clear_color = prev_clear;
        self.last_camera = prev_last_camera;
        self.last_theme_generation = prev_last_theme_generation;
        self.last_opaque_theme_generation = prev_last_opaque_theme_generation;
        self.last_clear_color = prev_last_clear_color;
        self.last_target_extent = prev_last_target_extent;
        self.last_frame_partial_redraw = prev_last_frame_partial_redraw;
        self.last_frame_render_damage = prev_last_frame_render_damage;
        self.last_frame_full_redraw_reason = prev_last_frame_full_redraw_reason;
        self.external_texture_rebound = prev_external_texture_rebound;
        self.pending_roi_capture = prev_pending_roi_capture;
        self.completed_roi_capture = prev_completed_roi_capture;
        self.generation.invalidate();
        self.offscreen_preserved_generation = prev_host_generation;

        final_res?;
        Ok(tex)
    }

    /// Defers destruction of a [`crate::snapshot::SharedSnapshotTexture`] until `frames_in_flight`
    /// frames have retired on the GPU queue (eligible to return to the recycle pool).
    pub fn retire_shared_snapshot_texture(&mut self, tex: crate::snapshot::SharedSnapshotTexture) {
        self.retire_shared_snapshot_texture_with_recycle(tex, true);
    }

    /// Defers destruction of a [`crate::snapshot::SharedSnapshotTexture`] until `frames_in_flight`
    /// frames have retired on the GPU queue, strictly destroying it without returning to the
    /// recycle pool (used for `purge_all()` so cross-window delayed unwraps never resurrect
    /// recycled VRAM).
    pub fn retire_shared_snapshot_texture_non_recyclable(
        &mut self,
        tex: crate::snapshot::SharedSnapshotTexture,
    ) {
        self.retire_shared_snapshot_texture_with_recycle(tex, false);
    }

    /// 将共享快照纹理的 [`std::sync::Arc`] 强引用移交至渲染器延迟退役队列，
    /// 确保其在 `frames_in_flight` 帧完成且外部 Bindless 槽位解绑之前绝不提前 `Drop`。
    pub fn retire_shared_snapshot_arc(
        &mut self,
        snapshot: std::sync::Arc<crate::snapshot::SharedSnapshotTexture>,
    ) {
        let frames_in_flight = u32::try_from(self.frames.len()).unwrap_or(2);
        self.deferred_shared_snapshot_arcs
            .defer(self.frame_index, frames_in_flight, snapshot);
    }

    fn retire_shared_snapshot_texture_with_recycle(
        &mut self,
        mut tex: crate::snapshot::SharedSnapshotTexture,
        recyclable: bool,
    ) {
        if let Some(res) = tex.take_resources() {
            let frames_in_flight = u32::try_from(self.frames.len()).unwrap_or(2);
            self.retired_snapshots.defer(
                self.frame_index,
                frames_in_flight,
                crate::snapshot::RetiredSnapshotEntry {
                    resources: res,
                    recyclable,
                    recycle_epoch: self.snapshot_recycle_epoch,
                },
            );
        }
    }

    /// 返回当前仍在 `DeferredDestroyQueue` 中等待 GPU 帧栅栏退役的快照纹理数量。
    #[must_use]
    pub fn retired_snapshot_count(&self) -> usize {
        self.retired_snapshots.len()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_external(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        color_format: vk::Format,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
        render_finished: vk::Semaphore,
        present: bool,
    ) -> Result<FrameStats, GpuError> {
        self.render_external_with_damage(
            scene,
            color_image,
            color_view,
            color_format,
            width,
            height,
            image_available,
            render_finished,
            present,
            crate::swapchain::CompositeAlphaMode::Opaque,
            None,
            false,
            false,
            vk::ImageLayout::UNDEFINED,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Internal external-attachment render entry carries Vulkan handles, sync semaphores, composite alpha, and partial-redraw guard parameters"
    )]
    fn render_external_with_damage(
        &mut self,
        scene: &SceneUpload<'_>,
        color_image: vk::Image,
        color_view: vk::ImageView,
        color_format: vk::Format,
        width: u32,
        height: u32,
        image_available: vk::Semaphore,
        render_finished: vk::Semaphore,
        present: bool,
        composite_alpha: crate::swapchain::CompositeAlphaMode,
        damage: Option<crate::damage::DamageRect>,
        image_previously_rendered: bool,
        wsi_preserves_contents: bool,
        preserved_layout: vk::ImageLayout,
    ) -> Result<FrameStats, GpuError> {
        // 借用的颜色图像决定 `renderArea`，因此自建深度附件必须覆盖该范围。
        // 过去窗口在 `Renderer::new` 之后变大时，深度图像仍停留在*初始*尺寸，
        // 属于非法用法（`VUID-VkRenderingInfo-pNext-06079/06080`），在会校验
        // 边界的驱动上还可能丢失设备。此处统一扩容，不依赖每个调用方记得处理。
        self.ensure_depth_size(width, height)?;
        self.external_color = Some((color_image, color_view, width, height));
        self.external_color_format = color_format;
        self.external_composite_alpha = composite_alpha;
        self.external_ready = image_available;
        self.external_signal = render_finished;
        self.external_present = present;
        let result = self.render_with_damage_internal(
            scene,
            damage,
            image_previously_rendered,
            wsi_preserves_contents,
            preserved_layout,
        );
        self.external_color = None;
        self.external_color_format = COLOR_FORMAT;
        self.external_composite_alpha = crate::swapchain::CompositeAlphaMode::Opaque;
        self.external_ready = vk::Semaphore::null();
        self.external_signal = vk::Semaphore::null();
        self.external_present = false;
        self.external_blit_target = None;
        self.active_render_damage = None;
        self.external_initial_layout = vk::ImageLayout::UNDEFINED;
        result
    }

    /// 按需启停实时非阻塞 GPU 时间戳采集（ADR-0071）。
    ///
    /// 返回当前实际是否处于激活状态；当设备不支持时间戳（`timestamp_period <= 0`）时
    /// 优雅降级并返回 `Ok(false)`。
    ///
    /// # Errors
    /// 首次分配查询池失败时返回 [`GpuError::Vulkan`]。
    #[must_use]
    fn has_pending_slot_captures(&self) -> bool {
        self.slot_captures.iter().any(Option::is_some)
    }

    pub fn set_timing_enabled(&mut self, enabled: bool) -> Result<bool, GpuError> {
        if !enabled {
            if self.capture_mode == crate::capture::CaptureMode::TimingOnly {
                self.capture_mode = crate::capture::CaptureMode::Off;
            }
            if self.capture_mode == crate::capture::CaptureMode::Off
                && self.one_shot_capture_mode.is_none()
                && !self.has_pending_slot_captures()
                && let Some(pool) = &mut self.timing
            {
                pool.set_enabled(false);
            }
            return Ok(self.timing_enabled());
        }
        if !self.gpu.timestamp_supported() {
            return Ok(false);
        }
        if self.capture_mode == crate::capture::CaptureMode::Off {
            self.capture_mode = crate::capture::CaptureMode::TimingOnly;
        }
        self.ensure_capture_resources()?;
        if let Some(pool) = &mut self.timing {
            pool.set_enabled(true);
            return Ok(pool.is_enabled() && pool.is_timestamp_supported());
        }
        Ok(false)
    }

    /// 切换常驻 GPU 观测与捕获模式（`Off` / `TimingOnly` / `Inspect`）。
    ///
    /// # Errors
    /// 懒分配动态时间戳池或 Indirect 回读缓冲失败时返回 [`GpuError`]。
    pub fn set_capture_mode(&mut self, mode: crate::capture::CaptureMode) -> Result<(), GpuError> {
        self.capture_mode = mode;
        if mode.records_timing() {
            self.ensure_capture_resources()?;
            if let Some(pool) = &mut self.timing {
                pool.set_enabled(true);
            }
        } else if self.one_shot_capture_mode.is_none()
            && !self.has_pending_slot_captures()
            && let Some(pool) = &mut self.timing
        {
            pool.set_enabled(false);
        }
        let needs_depth_transfer_src = mode.captures_rt()
            || self
                .one_shot_capture_mode
                .is_some_and(crate::capture::CaptureMode::captures_rt);
        self.ensure_depth_transfer_src(needs_depth_transfer_src)?;
        Ok(())
    }

    /// 返回当前常驻观测模式。
    #[must_use]
    pub const fn capture_mode(&self) -> crate::capture::CaptureMode {
        self.capture_mode
    }

    /// 武装一次性单帧捕获模式（下一帧按 `mode` 录制，随后自动回退至常驻模式）。
    ///
    /// # Errors
    /// 懒分配观测资源失败时返回 [`GpuError`]。
    pub fn arm_one_shot_capture(
        &mut self,
        mode: crate::capture::CaptureMode,
    ) -> Result<(), GpuError> {
        if mode.records_timing() {
            self.ensure_capture_resources()?;
        }
        if mode.captures_rt() {
            self.ensure_depth_transfer_src(true)?;
        }
        self.one_shot_capture_mode = Some(mode);
        Ok(())
    }

    /// 更新当前窗口关联的双层 `(device_epoch, surface_epoch)` 令牌。
    pub fn set_capture_epoch(&mut self, epoch: crate::capture::DualLayerEpoch) {
        self.capture_epoch = epoch;
    }

    /// 返回当前双层代次令牌。
    #[must_use]
    pub const fn capture_epoch(&self) -> crate::capture::DualLayerEpoch {
        self.capture_epoch
    }

    /// 取出最近一次已退役并装配完成的非阻塞捕获结果（消费后置空）。
    pub fn take_completed_capture(&mut self) -> Option<crate::capture::FrameCaptureResult> {
        self.completed_capture.take()
    }

    /// 零阻塞尝试取出已完成的单帧捕获结果：若缓存为空则检查各在飞槽位围栏状态，
    /// 仅对已触发的围栏执行非阻塞收口装配，绝不调用 `wait_for_fences(..., u64::MAX)`。
    pub fn try_take_completed_capture(&mut self) -> Option<crate::capture::FrameCaptureResult> {
        if let Some(cap) = self.completed_capture.take() {
            return Some(cap);
        }
        let slot_count = self.slot_captures.len().min(self.frames.len());
        for slot in 0..slot_count {
            if self.slot_captures[slot].is_none() {
                continue;
            }
            let fence = self.frames[slot].in_flight;
            // SAFETY: 查询自有围栏完成状态，完全非阻塞。
            let signaled = unsafe { self.gpu.device.get_fence_status(fence) }.unwrap_or(false);
            if signaled {
                self.refresh_counters();
                self.finalize_retired_slot_capture(slot, false);
                if let Some(cap) = self.completed_capture.take() {
                    return Some(cap);
                }
            }
        }
        None
    }

    /// 等待上一帧围栏退役并阻塞读回完整 [`crate::capture::FrameCaptureResult`]（供离屏集成测试与同步检查使用）。
    ///
    /// # Errors
    /// 等待围栏或读回时间戳失败时返回 [`GpuError`]。
    pub fn read_last_capture_blocking(
        &mut self,
    ) -> Result<Option<crate::capture::FrameCaptureResult>, GpuError> {
        if self.frame_index == 0 {
            return Ok(None);
        }
        let frame_count = self.frames.len() as u32;
        let frame_slot = ((self.frame_index - 1) % u64::from(frame_count)) as usize;
        {
            let fence = self.frames[frame_slot].in_flight;
            // SAFETY: 等待自有围栏不会死锁。
            unsafe {
                self.gpu.device.wait_for_fences(&[fence], true, u64::MAX)?;
            }
        }
        self.refresh_counters();
        self.finalize_retired_slot_capture(frame_slot, true);
        Ok(self.completed_capture.take())
    }

    /// 当前是否已启用按需 GPU 时间戳采集。
    #[must_use]
    pub fn timing_enabled(&self) -> bool {
        self.timing
            .as_ref()
            .is_some_and(crate::timing::DynamicTimestampPool::is_enabled)
    }

    /// 启停极轻量常驻 GPU 计时模式（仅帧起止与纹理模糊 Pass 起止，不开启全量事件树采集）。
    ///
    /// 硬件不支持 `TIMESTAMP_QUERY` 时安全返回 `Ok(false)` 且不分配查询池。
    ///
    /// # Errors
    /// 当底层 Vulkan 时间戳查询池创建失败时返回 [`GpuError::Vulkan`]。
    pub fn set_lightweight_timing_enabled(&mut self, enabled: bool) -> Result<bool, GpuError> {
        if !enabled {
            self.lightweight_timing_enabled = false;
            if let Some(pool) = &mut self.timing {
                pool.set_lightweight_enabled(false);
            }
            return Ok(false);
        }
        if !self.gpu.timestamp_supported() {
            self.lightweight_timing_enabled = false;
            return Ok(false);
        }
        if self.timing.is_none() {
            let pool = crate::timing::DynamicTimestampPool::new(&self.gpu, self.frames.len())?;
            self.timing = Some(pool);
        }
        if let Some(pool) = &mut self.timing {
            pool.set_lightweight_enabled(true);
            let active = pool.is_lightweight_enabled() && pool.is_timestamp_supported();
            self.lightweight_timing_enabled = active;
            return Ok(active);
        }
        self.lightweight_timing_enabled = false;
        Ok(false)
    }

    /// 当前是否已启用极轻量常驻 GPU 计时模式。
    #[must_use]
    pub const fn lightweight_timing_enabled(&self) -> bool {
        self.lightweight_timing_enabled
    }

    /// 硬件图形队列族是否支持 `TIMESTAMP_QUERY`。
    #[must_use]
    pub fn timestamp_query_supported(&self) -> bool {
        self.gpu.timestamp_supported()
    }

    /// 获取最近一次已退役槽位非阻塞读回的极轻量 GPU 耗时快照；未启用、不支持或尚无样本时返回 `None`。
    #[must_use]
    pub fn last_lightweight_gpu_timing(&self) -> Option<crate::timing::LightweightGpuTiming> {
        self.timing
            .as_ref()
            .and_then(crate::timing::DynamicTimestampPool::last_lightweight)
    }

    /// 返回极轻量 GPU 耗时单调样本序号（仅在成功读回新鲜退役样本时递增）。
    #[must_use]
    pub fn lightweight_gpu_sample_seq(&self) -> u64 {
        self.timing.as_ref().map_or(
            0,
            crate::timing::DynamicTimestampPool::lightweight_sample_seq,
        )
    }

    /// 获取最近一次已退役槽位零阻塞读回的 GPU 阶段耗时；未启用或首轮未退役时返回 `None`。
    #[must_use]
    pub fn last_retired_gpu_timing(&self) -> Option<crate::timing::FrameTiming> {
        self.timing
            .as_ref()
            .and_then(crate::timing::DynamicTimestampPool::last_timing)
    }

    /// 返回当前 `DynamicTimestampPool` 最近一次写入的 `used_marks`（调试与测试辅助）。
    #[must_use]
    pub fn last_retired_used_marks(&self) -> u32 {
        self.timing
            .as_ref()
            .and_then(crate::timing::DynamicTimestampPool::last_retired)
            .map_or(0, |r| r.used_marks)
    }

    /// 获取最近一次已退役槽位零阻塞读回的 `(visible_primitives, draw_calls)`。
    #[must_use]
    pub const fn retired_draw_stats(&self) -> (u32, u32) {
        (self.retired_visible, self.retired_draw_calls)
    }

    /// 获取当前持久化缓冲池与 TLSF 分配器的实时内存水位快照。
    #[must_use]
    pub fn memory_watermark(&mut self) -> GpuMemoryWatermark {
        let pool = self.pool.stats();
        let tlsf = self.pool.tlsf_stats();
        GpuMemoryWatermark {
            pool_live_bytes: pool.live_bytes,
            pool_capacity_bytes: pool.capacity_bytes,
            pool_live_slots: pool.live_slots,
            tlsf_allocated_bytes: tlsf.allocated,
            tlsf_capacity_bytes: tlsf.capacity,
            tlsf_fragmentation: tlsf.fragmentation(),
            quarantined_bytes: self.pool.quarantined_bytes(),
        }
    }

    pub fn enable_timing(&mut self) -> Result<(), GpuError> {
        let _ = self.set_timing_enabled(true)?;
        Ok(())
    }

    fn ensure_capture_resources(&mut self) -> Result<(), GpuError> {
        if self.timing.is_none() {
            let pool = crate::timing::DynamicTimestampPool::new(&self.gpu, self.frames.len())?;
            self.timing = Some(pool);
        }
        if self.indirect_readback_buffer.is_none() {
            let total_bytes = self
                .indirect_readback_slot_stride
                .saturating_mul(self.frames.len().max(1) as u64);
            let buf = self.gpu.create_buffer(
                total_bytes,
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryKind::HostVisible,
                "indirect-readback",
            )?;
            self.indirect_readback_buffer = Some(buf);
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "渲染视图切换与捕获作用域录制需透传多组借用参数"
    )]
    fn begin_capture_scope(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        parent_id: Option<u32>,
        name: String,
        kind: crate::capture::PassEventKind,
        start_stage: vk::PipelineStageFlags,
        end_stage: vk::PipelineStageFlags,
        primitive_start: u32,
        primitive_count: u32,
    ) -> Option<(u32, vk::PipelineStageFlags)> {
        if !self.active_frame_capture_mode.records_timing() {
            return None;
        }
        let pool = self.timing.as_mut()?;
        // SAFETY: 属于本渲染器的命令缓冲区，且当前槽位已重置。
        let start_mark = unsafe { pool.write_mark(&self.gpu, cmd, frame_slot, start_stage) };
        let event_id = pool.push_event(
            frame_slot,
            parent_id,
            name,
            kind,
            start_mark,
            primitive_start,
            primitive_count,
        );
        Some((event_id, end_stage))
    }

    fn end_capture_scope(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        token: Option<(u32, vk::PipelineStageFlags)>,
    ) {
        let Some((event_id, end_stage)) = token else {
            return;
        };
        let Some(pool) = self.timing.as_mut() else {
            return;
        };
        // SAFETY: 属于本渲染器的命令缓冲区。
        let end_mark = unsafe { pool.write_mark(&self.gpu, cmd, frame_slot, end_stage) };
        pool.finish_event(frame_slot, event_id, end_mark);
    }

    fn active_color_target_info(&self) -> (vk::Image, u32, u32, vk::Format, vk::ImageLayout) {
        if let Some((img, _, w, h, layout)) = self.backdrop_blur.active_scratch_info() {
            return (img, w, h, self.external_color_format, layout);
        }
        if let Some((img, _, w, h)) = self.external_color {
            return (
                img,
                w,
                h,
                self.external_color_format,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            );
        }
        let target = self
            .target
            .as_ref()
            .expect("offscreen RenderTarget must be allocated before capture");
        (
            target.color,
            target.width,
            target.height,
            COLOR_FORMAT,
            target.layout,
        )
    }

    fn capture_final_depth_if_inspect(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        event_id: Option<u32>,
    ) -> Result<(), GpuError> {
        if !self.active_frame_capture_mode.captures_rt() || !self.depth.supports_transfer_src {
            return Ok(());
        }
        let depth_slot = &self.depth;
        let (vp_w, vp_h) = self
            .external_color
            .map_or(self.target_extent, |(_, _, w, h)| (w, h));
        let copy_w = vp_w.min(depth_slot.alloc.0);
        let copy_h = vp_h.min(depth_slot.alloc.1);
        let ev_id = event_id.unwrap_or(0);
        if let Some(pending) = self.slot_captures[frame_slot].as_mut() {
            // SAFETY: 末段图形 Pass 刚结束，深度附件处于 `DEPTH_ATTACHMENT_OPTIMAL` 且具备 `TRANSFER_SRC`。
            let idx = unsafe {
                pending.rt_collector.record_copy_anchor(
                    &self.gpu,
                    cmd,
                    crate::capture::RtAnchorKind::FinalDepth,
                    ev_id,
                    depth_slot.image,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    copy_w,
                    copy_h,
                    DEPTH_FORMAT,
                    true,
                )?
            };
            if let (Some(snapshot_idx), Some(pool)) = (idx, self.timing.as_mut()) {
                pool.attach_rt_snapshot(frame_slot, ev_id, snapshot_idx);
            }
        }
        Ok(())
    }

    fn capture_backdrop_pre_anchor_if_inspect(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        split_z: u16,
        event_id: Option<u32>,
    ) -> Result<(), GpuError> {
        if !self.active_frame_capture_mode.captures_rt() {
            return Ok(());
        }
        let (img, w, h, fmt, layout) = self.active_color_target_info();
        let ev_id = event_id.unwrap_or(0);
        if let Some(pending) = self.slot_captures[frame_slot].as_mut() {
            // SAFETY: 目标颜色图像刚完成上一段绘制并具备 `TRANSFER_SRC`（或经由 `backdrop_scratch`）。
            let idx = unsafe {
                pending.rt_collector.record_copy_anchor(
                    &self.gpu,
                    cmd,
                    crate::capture::RtAnchorKind::BackdropPreComposite { split_z },
                    ev_id,
                    img,
                    layout,
                    layout,
                    w,
                    h,
                    fmt,
                    false,
                )?
            };
            if let (Some(snapshot_idx), Some(pool)) = (idx, self.timing.as_mut()) {
                pool.attach_rt_snapshot(frame_slot, ev_id, snapshot_idx);
            }
        }
        Ok(())
    }

    fn capture_final_color_if_inspect(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        event_id: Option<u32>,
    ) -> Result<(), GpuError> {
        if !self.active_frame_capture_mode.captures_rt() {
            return Ok(());
        }
        let (img, w, h, fmt, layout) = self.active_color_target_info();
        let ev_id = event_id.unwrap_or(0);
        if let Some(pending) = self.slot_captures[frame_slot].as_mut() {
            // SAFETY: 所有图形与背板 Pass 均已完成；无 `TRANSFER_SRC` 外部目标已路由至 `backdrop_scratch`。
            let idx = unsafe {
                pending.rt_collector.record_copy_anchor(
                    &self.gpu,
                    cmd,
                    crate::capture::RtAnchorKind::FinalColor,
                    ev_id,
                    img,
                    layout,
                    layout,
                    w,
                    h,
                    fmt,
                    false,
                )?
            };
            if let (Some(snapshot_idx), Some(pool)) = (idx, self.timing.as_mut()) {
                pool.attach_rt_snapshot(frame_slot, ev_id, snapshot_idx);
            }
        }
        Ok(())
    }

    /// 采集当前外部纹理、视频表面与 R8/RGBA8 图集的弱代次快照（零深拷贝）。
    fn collect_current_external_resources(&self) -> Vec<crate::capture::FrozenExternalResourceRef> {
        let mut resources = Vec::new();
        for info in self.external_textures.entry_infos().0 {
            let generation = self
                .external_textures
                .slot_generation(info.slot)
                .unwrap_or(0);
            let label = info
                .debug_label
                .unwrap_or_else(|| format!("external-slot-{}", info.slot));
            resources.push(crate::capture::FrozenExternalResourceRef {
                slot: info.slot,
                label,
                generation,
                content_generation: generation,
            });
        }
        for info in self.video.surface_infos().0 {
            let generation = self
                .video
                .slot_generation(info.bindless_slot)
                .unwrap_or(info.content_generation);
            let label = format!("video-slot-{}", info.bindless_slot);
            resources.push(crate::capture::FrozenExternalResourceRef {
                slot: info.bindless_slot,
                label,
                generation,
                content_generation: info.content_generation,
            });
        }
        if let Some(atlases) = &self.pipelines.atlases {
            let r8_gen = atlases.r8.binding_generation();
            resources.push(crate::capture::FrozenExternalResourceRef {
                slot: crate::replay::ATLAS_R8_SENTINEL_SLOT,
                label: "atlas-r8".to_string(),
                generation: r8_gen,
                content_generation: r8_gen,
            });
            let rgba_gen = atlases.rgba.binding_generation();
            resources.push(crate::capture::FrozenExternalResourceRef {
                slot: crate::replay::ATLAS_RGBA_SENTINEL_SLOT,
                label: "atlas-rgba".to_string(),
                generation: rgba_gen,
                content_generation: rgba_gen,
            });
        }
        resources
    }

    fn snapshot_frozen_scene(
        &self,
        scene: &SceneUpload<'_>,
        viewport_extent: (u32, u32),
    ) -> crate::capture::FrozenSceneData {
        let external_resources = self.collect_current_external_resources();
        crate::capture::FrozenSceneData {
            primitives: scene.primitives.to_vec(),
            transforms: scene.transforms.to_vec(),
            clips: scene.clips.to_vec(),
            payloads: scene.payloads.to_vec(),
            backdrops: scene.backdrops.to_vec(),
            camera: scene.camera,
            canvas_camera: scene.canvas_camera,
            canvas_primitive_count: scene.canvas_primitive_count,
            key_prefix: scene.key_prefix,
            viewport_extent,
            external_resources,
        }
    }

    /// 从已退役槽位零阻塞直读每个 Pass 的 256B `indirect.comp` 命令与计数器。
    fn read_slot_indirect_readbacks(
        &self,
        frame_slot: usize,
    ) -> Vec<crate::capture::IndirectDrawReadback> {
        let pass_count = self.frame_pass_counts.get(frame_slot).copied().unwrap_or(0) as usize;
        let passes = pass_count.min(MAX_PASSES_PER_FRAME);
        let mut out = Vec::with_capacity(passes);
        for pass_idx in 0..passes {
            let counter_offset = self.frame_slices.counters_pass_offset(frame_slot, pass_idx);
            let (draw_count, visible_primitives) =
                self.counters
                    .host_ptr(counter_offset)
                    .map_or((0, 0), |ptr| {
                        // SAFETY: 目标槽位围栏已退役，`counters` 持久映射且每 Pass 至少 64 字节。
                        let counters = unsafe { core::slice::from_raw_parts(ptr.cast::<u32>(), 4) };
                        (counters[1], counters[2])
                    });
            let mut commands = Vec::new();
            if let Some(rb_buf) = &self.indirect_readback_buffer {
                let offset = (frame_slot as u64)
                    .saturating_mul(self.indirect_readback_slot_stride)
                    .saturating_add(
                        (pass_idx as u64)
                            .saturating_mul(crate::capture::INDIRECT_READBACK_BYTES_PER_PASS),
                    );
                if let Some(ptr) = rb_buf.host_ptr(offset) {
                    let count =
                        (draw_count as usize).min(crate::capture::MAX_INDIRECT_READBACK_COMMANDS);
                    // SAFETY: 目标槽位围栏已退役，`rb_buf` 持久映射且每 Pass 预留 256B（16 条 16B 命令）。
                    let slice = unsafe {
                        core::slice::from_raw_parts(
                            ptr.cast::<crate::data::DrawIndirectCommand>(),
                            count,
                        )
                    };
                    commands.extend_from_slice(slice);
                }
            }
            out.push(crate::capture::IndirectDrawReadback {
                pass_index: pass_idx as u32,
                draw_count,
                visible_primitives,
                commands,
            });
        }
        out
    }

    fn finalize_retired_slot_capture(&mut self, frame_slot: usize, blocking: bool) {
        let retired_timing = if let Some(pool) = &mut self.timing {
            if blocking {
                pool.read_slot_blocking(&self.gpu, frame_slot)
                    .ok()
                    .flatten()
            } else {
                pool.try_read_retired(&self.gpu, frame_slot)
            }
        } else {
            None
        };
        let Some(pending) = self.slot_captures[frame_slot].take() else {
            return;
        };
        let indirects = self.read_slot_indirect_readbacks(frame_slot);
        let (used_marks, truncated, timestamp_supported, mut events, frame_timing) =
            match retired_timing {
                Some(r) => (
                    r.used_marks,
                    r.timestamps_truncated,
                    r.timestamp_supported,
                    r.events,
                    r.frame_timing,
                ),
                None => (0, false, false, Vec::new(), None),
            };
        for ev in &mut events {
            let pass_opt = match ev.kind {
                crate::capture::PassEventKind::Indirect { pass_index }
                | crate::capture::PassEventKind::CanvasPass { pass_index }
                | crate::capture::PassEventKind::UiPass { pass_index, .. } => {
                    Some(pass_index as usize)
                }
                _ => None,
            };
            if let Some(pidx) = pass_opt
                && let Some(ind) = indirects.get(pidx)
            {
                ev.indirect = Some(ind.clone());
            }
        }

        let rt_textures = pending.rt_collector.textures;
        let rt_snapshots: Vec<crate::capture::RtSnapshotMeta> =
            rt_textures.iter().map(|t| t.meta.clone()).collect();
        let rt_snapshot_bytes = rt_snapshots
            .iter()
            .fold(0u64, |acc, m| acc.saturating_add(m.allocation_bytes));
        let total_gpu_ms = frame_timing.map(|t| t.total_ms);
        let gpu_timing_availability = if timestamp_supported && frame_timing.is_some() {
            crate::capture::GpuMetricAvailability::Available
        } else {
            crate::capture::GpuMetricAvailability::Unavailable
        };

        let capture = crate::capture::RenderFrameCapture {
            schema_version: crate::capture::CAPTURE_SCHEMA_VERSION,
            trigger: crate::capture::CaptureTrigger::Manual,
            mode: pending.mode,
            frame_index: pending.frame_index,
            epoch: pending.epoch,
            viewport_extent: pending.viewport_extent,
            gpu_timing_availability,
            timestamps_truncated: truncated,
            used_timestamp_marks: used_marks,
            viewport_resized_since_capture: false,
            stale_resources: Vec::new(),
            frame_timing,
            total_gpu_ms,
            events,
            rt_snapshots,
            rt_snapshot_bytes,
            rt_budget_truncated: pending.rt_collector.budget.is_truncated(),
            used_swapchain_mirror: pending.used_swapchain_mirror,
            frozen_scene: pending.frozen_scene,
        };

        if let Some(mut old) = self.completed_capture.take() {
            // SAFETY: 旧捕获属于已退役的前序帧，且未被外部消费。
            unsafe { old.destroy_textures(&self.gpu) };
        }
        self.completed_capture = Some(crate::capture::FrameCaptureResult {
            capture,
            rt_textures,
        });

        // 当最后一笔在飞抓帧退役且已无常驻消费者与待触发一次性抓帧时，自动将池状态回落关闭。
        if !self.capture_mode.records_timing()
            && self.one_shot_capture_mode.is_none()
            && !self.has_pending_slot_captures()
            && let Some(pool) = &mut self.timing
        {
            pool.set_enabled(false);
        }
    }

    /// 获取上一帧的 GPU 总耗时（毫秒）。会等待帧退役，勿在渲染循环热路径调用。
    ///
    /// # Errors
    /// 无法读取时间戳时返回 [`GpuError::Vulkan`]。
    pub fn read_gpu_ms(&mut self) -> Result<Option<f32>, GpuError> {
        Ok(self.read_frame_timing()?.map(|t| t.total_ms))
    }

    /// 获取上一帧按阶段拆分的 GPU 耗时（与 `PassScope` 真实事件树 100% 同源）。会等待帧退役，勿在渲染循环热路径调用。
    ///
    /// # Errors
    /// 无法读取时间戳时返回 [`GpuError::Vulkan`]。
    pub fn read_frame_timing(&mut self) -> Result<Option<crate::timing::FrameTiming>, GpuError> {
        if !self.timing_enabled() || self.frame_index == 0 {
            return Ok(None);
        }
        let frame_count = self.frames.len() as u32;
        let frame_slot = ((self.frame_index - 1) % u64::from(frame_count)) as usize;
        {
            let fence = self.frames[frame_slot].in_flight;
            // SAFETY: 等待自有围栏不会死锁。
            unsafe {
                self.gpu.device.wait_for_fences(&[fence], true, u64::MAX)?;
            }
        }
        // 帧已退役，计数器亦已最终落盘。
        self.refresh_counters();
        let Some(pool) = self.timing.as_mut() else {
            return Ok(None);
        };
        let retired = pool.read_slot_blocking(&self.gpu, frame_slot)?;
        Ok(retired.and_then(|r| r.frame_timing))
    }

    /// 上一帧的统计信息（须在帧退役并调用 [`Self::read_frame_timing`] 或 [`Self::read_pixels`] 后读取）。
    #[must_use]
    pub fn last_stats(&self) -> FrameStats {
        self.stats
    }

    /// 聚合读回指定已退役帧槽位下所有 Pass 的 `(visible_primitives, indirect_draw_runs)`。
    fn read_frame_counters(&self, frame_slot: usize) -> (u32, u32) {
        let pass_count = self.frame_pass_counts.get(frame_slot).copied().unwrap_or(0) as usize;
        let passes = pass_count.min(MAX_PASSES_PER_FRAME);
        let mut total_visible = 0u32;
        let mut total_runs = 0u32;
        for pass_idx in 0..passes {
            let offset = self.frame_slices.counters_pass_offset(frame_slot, pass_idx);
            if let Some(ptr) = self.counters.host_ptr(offset) {
                // SAFETY: 缓冲区在渲染器全生命周期内保持映射，且目标槽位帧已退役。
                let counters = unsafe { core::slice::from_raw_parts(ptr.cast::<u32>(), 4) };
                total_runs = total_runs.saturating_add(counters[1]);
                total_visible = total_visible.saturating_add(counters[2]);
            }
        }
        (total_visible, total_runs)
    }

    /// 将 GPU 写入的上一帧跨 Pass 计数器聚合拷贝到统计结构体（仅在帧退役后有效）。
    fn refresh_counters(&mut self) {
        let last_slot = if self.frame_index == 0 {
            0
        } else {
            ((self.frame_index - 1) % (self.frames.len() as u64)) as usize
        };
        let (visible, runs) = self.read_frame_counters(last_slot);
        self.stats.visible = visible;
        self.stats.indirect_draw_runs = runs;
        self.stats.draw_calls = runs;
    }

    fn pipeline_barrier(&self, cmd: vk::CommandBuffer) {
        let barrier = vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE);
        let barriers = [barrier];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            self.gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&barriers),
            );
        }
    }

    fn dispatch(
        &self,
        cmd: vk::CommandBuffer,
        stage: crate::pipeline::ComputeStage,
        pc: &mut PushConstants,
        groups: u32,
        frame_slot: usize,
    ) {
        let groups = groups.max(1);
        // SAFETY: 向自有命令缓冲区录制；`pc` 为 128B。
        unsafe {
            let device = &self.gpu.device;
            device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipelines.compute[stage as usize],
            );
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipelines.compute_layout,
                0,
                &[self.pipelines.set_for_frame(frame_slot)],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                self.pipelines.compute_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(pc),
            );
            device.cmd_dispatch(cmd, groups, 1, 1);
        }
    }

    fn dispatch_raw_compute(
        &self,
        cmd: vk::CommandBuffer,
        pipeline: vk::Pipeline,
        pc: &PushConstants,
        groups: u32,
        frame_slot: usize,
    ) {
        let device = &self.gpu.device;
        // SAFETY: 处于录制状态，计算管线与主描述符集均由本渲染器持有且有效。
        unsafe {
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipeline);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipelines.compute_layout,
                0,
                &[self.pipelines.set_for_frame(frame_slot)],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                self.pipelines.compute_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(pc),
            );
            device.cmd_dispatch(cmd, groups, 1, 1);
        }
    }

    #[allow(dead_code)]
    fn frame_constants(&self, scene: &SceneUpload<'_>, frame_slot: usize) -> FramePushConstants {
        self.frame_constants_for_pass(scene, frame_slot, scene.camera, 0)
    }

    fn frame_constants_for_pass(
        &self,
        _scene: &SceneUpload<'_>,
        frame_slot: usize,
        camera: Camera,
        prim_start: u32,
    ) -> FramePushConstants {
        let prim_byte_offset =
            u64::from(prim_start) * (core::mem::size_of::<GpuPrimitiveInstance>() as u64);
        FramePushConstants {
            primitives_bda: self.pool_buffer.address
                + u64::from(self.pool_offset(self.prim_handle))
                + prim_byte_offset,
            transforms_bda: self.pool_buffer.address
                + u64::from(self.pool_offset(self.transform_handle)),
            clips_bda: self.pool_buffer.address + u64::from(self.pool_offset(self.clip_handle)),
            theme_lut_bda: self.theme_lut_address_for_slot(frame_slot),
            payloads_bda: self.pool_buffer.address
                + u64::from(self.pool_offset(self.payload_handle)),
            camera_chunk: camera.chunk,
            camera_local: camera.local,
            // 视口尺寸跟随实际绘制的目标附件。
            viewport_size: match self.external_color {
                Some((_, _, w, h)) => [w as f32, h as f32],
                None => {
                    let (w, h) = self.size();
                    [w as f32, h as f32]
                }
            },
            camera_zoom: camera.zoom,
            dpi_scale: camera.dpi_scale,
        }
    }

    /// 在同一帧槽位复用排序/间接缓冲前，等待前一次绘制消费完毕。
    fn record_pass_reuse_barrier(&self, cmd: vk::CommandBuffer) {
        let reuse_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(
                vk::PipelineStageFlags2::DRAW_INDIRECT
                    | vk::PipelineStageFlags2::VERTEX_SHADER
                    | vk::PipelineStageFlags2::COMPUTE_SHADER,
            )
            .src_access_mask(
                vk::AccessFlags2::INDIRECT_COMMAND_READ
                    | vk::AccessFlags2::SHADER_READ
                    | vk::AccessFlags2::SHADER_WRITE,
            )
            .dst_stage_mask(
                vk::PipelineStageFlags2::TRANSFER | vk::PipelineStageFlags2::COMPUTE_SHADER,
            )
            .dst_access_mask(
                vk::AccessFlags2::TRANSFER_WRITE
                    | vk::AccessFlags2::SHADER_READ
                    | vk::AccessFlags2::SHADER_WRITE,
            )];
        // SAFETY: 向自有命令缓冲区录制命令。
        unsafe {
            self.gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().memory_barriers(&reuse_barrier),
            );
        }
    }

    fn pool_offset(&self, handle: PoolHandle) -> u32 {
        self.pool.offset_of(handle).unwrap_or(0)
    }

    fn clear_keys_tail(
        &self,
        cmd: vk::CommandBuffer,
        n: u32,
        frame_slot: usize,
    ) -> Result<(), GpuError> {
        // 键按升序排列，未用槽位须填充 `0xFFFF…` 使其排至末尾；`vkCmdFillBuffer`
        // 按 32 位模式填充，写入 `0xFFFFFFFF` 即对应最大 `u64` 键值。
        // Vulkan 规范 `VUID-vkCmdFillBuffer-size-00026` 严禁 `size == 0`，故在 `n == 0` 时直接返回。
        let n = n.min(self.capacity_primitives);
        if n == 0 {
            return Ok(());
        }
        let keys_offset = self.frame_slices.keys_offset(frame_slot);
        let idx_offset = self.frame_slices.idx_offset(frame_slot);
        let bytes = u64::from(n) * 8;
        // SAFETY: `n > 0` 且填充范围严格落在该帧槽位的切片区间内。
        unsafe {
            self.gpu
                .device
                .cmd_fill_buffer(cmd, self.keys_a.raw, keys_offset, bytes, u32::MAX);
            self.gpu
                .device
                .cmd_fill_buffer(cmd, self.idx_a.raw, idx_offset, u64::from(n) * 4, 0);
        }
        Ok(())
    }

    fn begin_rendering(
        &mut self,
        cmd: vk::CommandBuffer,
        _frame_slot: usize,
        clear_color: bool,
    ) -> Result<(), GpuError> {
        let scratch_info = self.backdrop_blur.active_scratch_info();
        let partial_damage = if clear_color && scratch_info.is_none() {
            self.active_render_damage
        } else {
            None
        };
        // 统一解析颜色附件目标（模糊中转附件 > 外部交换链图像 > 离屏目标），避免库代码 panic。
        let (target_color, color_view, target_layout, area_width, area_height) =
            if let Some((image, view, w, h, layout)) = scratch_info {
                (image, view, layout, w, h)
            } else if let Some((image, view, w, h)) = self.external_color {
                (image, view, self.external_initial_layout, w, h)
            } else {
                let target = self.target.as_ref().ok_or_else(|| {
                    GpuError::Allocation(
                        "offscreen target must be allocated before begin_rendering".into(),
                    )
                })?;
                let (w, h) = self.size();
                (target.color, target.color_view, target.layout, w, h)
            };
        let device = &self.gpu.device;
        let depth_slot = &self.depth;
        // SAFETY: 处于录制状态且目标颜色图像由本帧独占；共享深度附件通过下方屏障与前序帧序列化。
        unsafe {
            // 首 Pass 清除颜色附件；Overlay 叠加 Pass 紧随 `record_backdrop` 之后执行，
            // 颜色附件已处于 `COLOR_ATTACHMENT_OPTIMAL`，需以 `LOAD` 保留模糊背板并叠加浮层。
            let to_attachment = if let Some(_damage) = partial_damage {
                // 局部重绘路径必须保留脏区外的历史像素内容：从已渲染布局过渡至 COLOR_ATTACHMENT_OPTIMAL。
                let (src_stage, src_access) = if self.external_color.is_some() {
                    (
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::NONE,
                    )
                } else {
                    (
                        vk::PipelineStageFlags2::ALL_TRANSFER
                            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::TRANSFER_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                };
                [image_barrier(
                    target_color,
                    target_layout,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    src_stage,
                    src_access,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                )]
            } else if clear_color {
                [begin_rendering_clear_color_barrier(
                    target_color,
                    target_layout,
                    scratch_info.is_some(),
                    self.external_color.is_some(),
                )]
            } else {
                [image_barrier(
                    target_color,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                )]
            };
            // 单实例共享深度附件需等待前序帧同队列的深度读写（以及 Inspect 模式下的 TRANSFER_READ）。
            let (depth_src_stage, depth_src_access) = if depth_slot.supports_transfer_src {
                (
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::ALL_TRANSFER,
                    vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE
                        | vk::AccessFlags2::TRANSFER_READ,
                )
            } else {
                (
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                    vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
                )
            };
            let depth_ready = [image_barrier(
                depth_slot.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                depth_src_stage,
                depth_src_access,
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE
                    | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ,
                true,
            )];
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_attachment),
            );
            device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&depth_ready),
            );
            let gw_info = self.backdrop_blur.active_glyph_weight_info();
            if let Some((gw_image, _, gw_layout)) = gw_info {
                let gw_barrier = if clear_color {
                    [image_barrier(
                        gw_image,
                        gw_layout,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::NONE,
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        false,
                    )]
                } else {
                    [image_barrier(
                        gw_image,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        false,
                    )]
                };
                device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&gw_barrier),
                );
                self.backdrop_blur
                    .set_glyph_weight_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
            }
            if scratch_info.is_some() {
                self.backdrop_blur
                    .set_scratch_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
            } else if self.external_color.is_none() {
                if let Some(target) = self.target.as_mut() {
                    target.layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
                }
            }

            let clear = [vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: self.clear_color,
                },
            }];
            let gw_clear = vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 0.0],
                },
            };
            let depth_clear = vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    // 反向 Z：远平面为 0。
                    depth: 0.0,
                    stencil: 0,
                },
            };
            let color_load_op = if clear_color && partial_damage.is_none() {
                vk::AttachmentLoadOp::CLEAR
            } else {
                vk::AttachmentLoadOp::LOAD
            };
            let color_attachments = [
                vk::RenderingAttachmentInfo::default()
                    .image_view(color_view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(color_load_op)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(clear[0]),
                vk::RenderingAttachmentInfo::default()
                    .image_view(gw_info.map_or(vk::ImageView::null(), |(_, view, _)| view))
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(color_load_op)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(gw_clear),
            ];
            let attachment_count = if gw_info.is_some() { 2 } else { 1 };
            let depth_attachment = vk::RenderingAttachmentInfo::default()
                .image_view(depth_slot.view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(if partial_damage.is_some() {
                    vk::AttachmentLoadOp::DONT_CARE
                } else {
                    vk::AttachmentLoadOp::CLEAR
                })
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(depth_clear);
            let area = partial_damage.map_or(
                vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: area_width,
                        height: area_height,
                    },
                },
                crate::damage::DamageRect::to_vk_rect2d,
            );
            device.cmd_begin_rendering(
                cmd,
                &vk::RenderingInfo::default()
                    .render_area(area)
                    .layer_count(1)
                    .color_attachments(&color_attachments[..attachment_count])
                    .depth_attachment(&depth_attachment),
            );
            // 防重影局部清屏：在 LOAD_OP_LOAD 通道内仅清屏脏区颜色与深度，消除半透明与预乘 Alpha 残影。
            if let Some(damage) = partial_damage {
                let clear_attachments = [
                    vk::ClearAttachment {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        color_attachment: 0,
                        clear_value: clear[0],
                    },
                    vk::ClearAttachment {
                        aspect_mask: vk::ImageAspectFlags::DEPTH,
                        color_attachment: 0,
                        clear_value: depth_clear,
                    },
                ];
                let clear_rects = [vk::ClearRect {
                    rect: damage.to_vk_rect2d(),
                    base_array_layer: 0,
                    layer_count: 1,
                }];
                device.cmd_clear_attachments(cmd, &clear_attachments, &clear_rects);
            }
        }
        Ok(())
    }

    fn end_rendering(&mut self, cmd: vk::CommandBuffer) {
        // SAFETY: 与 `begin_rendering` 严格配对。
        unsafe {
            self.gpu.device.cmd_end_rendering(cmd);
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn record_graphics_exploded(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        frame_slot: usize,
        pass_index: usize,
        exploded_uber: vk::Pipeline,
        camera: Camera,
        prim_start: u32,
        host_scissor: vk::Rect2D,
        exploded_params_bda: u64,
    ) {
        let device = &self.gpu.device;
        let commands_offset = self.frame_slices.commands_offset(frame_slot);
        let counters_offset = self
            .frame_slices
            .counters_pass_offset(frame_slot, pass_index);
        let (width, height) = match self.external_color {
            Some((_, _, w, h)) => (w, h),
            None => self.size(),
        };
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let pc = PushConstants::from_frame_with_exploded_and_compare(
            self.frame_constants_for_pass(scene, frame_slot, camera, prim_start),
            exploded_params_bda,
            self.inspector_params_address_for_slot(frame_slot),
            self.compare_diff_params_address_for_slot(frame_slot),
        )
        .with_opaque_theme_lut(self.opaque_theme_lut_address_for_slot(frame_slot));
        // SAFETY: 处于录制状态，管线、描述符集与间接命令缓冲均由本渲染器持有且有效。
        unsafe {
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[host_scissor]);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipelines.graphics_layout,
                0,
                &[self.pipelines.set_for_frame(frame_slot)],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                self.pipelines.graphics_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&pc),
            );
            // 跳过 `opaque_core` 预 Pass，单次 `exploded_uber` 间接绘制完成 3D 透明分层混合。
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, exploded_uber);
            device.cmd_draw_indirect_count(
                cmd,
                self.commands.raw,
                commands_offset,
                self.counters.raw,
                counters_offset + 4,
                1,
                16,
            );
            self.stats.draw_calls += 1;
            self.stats.recorded_draw_calls += 1;
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn record_graphics(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        frame_slot: usize,
        pass_index: usize,
        graphics: GraphicsPipelineSet,
        camera: Camera,
        prim_start: u32,
    ) {
        self.record_graphics_with_scissor(
            cmd, scene, frame_slot, pass_index, graphics, camera, prim_start, None,
        );
    }

    #[expect(clippy::too_many_arguments)]
    fn record_graphics_with_scissor(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &SceneUpload<'_>,
        frame_slot: usize,
        pass_index: usize,
        graphics: GraphicsPipelineSet,
        camera: Camera,
        prim_start: u32,
        scissor_override: Option<vk::Rect2D>,
    ) {
        let device = &self.gpu.device;
        let commands_offset = self.frame_slices.commands_offset(frame_slot);
        let counters_offset = self
            .frame_slices
            .counters_pass_offset(frame_slot, pass_index);
        // 视口尺寸跟随实际绘制的目标附件。
        let (width, height) = match self.external_color {
            Some((_, _, w, h)) => (w, h),
            None => self.size(),
        };
        let extent = vk::Extent2D { width, height };
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = scissor_override.unwrap_or_else(|| {
            self.active_render_damage.map_or(
                vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent,
                },
                crate::damage::DamageRect::to_vk_rect2d,
            )
        });
        let pc = PushConstants::from_frame_with_inspector_and_compare(
            self.frame_constants_for_pass(scene, frame_slot, camera, prim_start),
            self.inspector_params_address_for_slot(frame_slot),
            self.compare_diff_params_address_for_slot(frame_slot),
        )
        .with_opaque_theme_lut(self.opaque_theme_lut_address_for_slot(frame_slot));

        // SAFETY: 处于录制状态；所有句柄均存活且归 `self` 所有。
        unsafe {
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[scissor]);
            device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipelines.graphics_layout,
                0,
                &[self.pipelines.set_for_frame(frame_slot)],
                &[],
            );
            device.cmd_push_constants(
                cmd,
                self.pipelines.graphics_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&pc),
            );

            let draw = |pipeline: vk::Pipeline| {
                device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
                device.cmd_draw_indirect_count(
                    cmd,
                    self.commands.raw,
                    commands_offset,
                    self.counters.raw,
                    counters_offset + 4,
                    MAX_DRAW_RUNS,
                    16,
                );
            };

            let effective_diag = self
                .replay_diagnostic_override
                .unwrap_or(self.live_diagnostic_mode);
            if let crate::capture::DiagnosticViewMode::PassIsolation {
                pass_index: target_pass,
            } = effective_diag
            {
                if pass_index as u32 != target_pass {
                    return;
                }
            }

            if self.external_alpha_erase {
                draw(graphics.uber_alpha_erase);
                self.stats.draw_calls += 1;
                self.stats.recorded_draw_calls += 1;
            } else {
                match effective_diag {
                    crate::capture::DiagnosticViewMode::Normal
                    | crate::capture::DiagnosticViewMode::PassIsolation { .. } => {
                        // Pass A：不透明核心预 Pass，纯深度写入；配合 `GREATER_OR_EQUAL` 让最近核心占领深度缓冲以触发 Early-Z 剔除。
                        draw(graphics.opaque_core);

                        // Pass B：单次带混合的 uber 绘制。
                        draw(graphics.uber_normal);

                        self.stats.draw_calls += 2;
                        self.stats.recorded_draw_calls += 2;
                    }
                    crate::capture::DiagnosticViewMode::Overdraw => {
                        if let Some(diag) = self.active_diagnostic_pipelines {
                            draw(diag.overdraw);
                            self.stats.draw_calls += 1;
                            self.stats.recorded_draw_calls += 1;
                        }
                    }
                    crate::capture::DiagnosticViewMode::Wireframe => {
                        if let Some(diag) = self.active_diagnostic_pipelines {
                            draw(diag.wireframe);
                            self.stats.draw_calls += 1;
                            self.stats.recorded_draw_calls += 1;
                        }
                    }
                    crate::capture::DiagnosticViewMode::ClipBounds => {
                        if let Some(diag) = self.active_diagnostic_pipelines {
                            draw(diag.clip_bounds);
                            self.stats.draw_calls += 1;
                            self.stats.recorded_draw_calls += 1;
                        }
                    }
                    crate::capture::DiagnosticViewMode::OpaqueCore => {
                        if let Some(diag) = self.active_diagnostic_pipelines {
                            draw(diag.opaque_core);
                            self.stats.draw_calls += 1;
                            self.stats.recorded_draw_calls += 1;
                        }
                    }
                }
            }
        }
    }

    /// 将颜色目标拷贝到宿主缓冲区并返回紧凑排列的 BGRA8 行数据（用于基准图测试与截图）。
    ///
    /// # Errors
    /// 透传 Vulkan 调用错误。
    pub fn read_pixels(&mut self) -> Result<Vec<u8>, GpuError> {
        let (width, height, target_color, target_layout) = {
            let target = self.ensure_offscreen_target()?;
            (target.width, target.height, target.color, target.layout)
        };
        let row_bytes = u64::from(width) * 4;
        let size = row_bytes * u64::from(height);
        // SAFETY: `wait_idle` 后 GPU 已空闲，扩容暂存缓冲与像素拷贝均无数据竞争。
        unsafe {
            self.gpu.wait_idle();
            if size > self.staging.size {
                let grown_size = align_up(size, 4 << 20);
                let new_staging = self.gpu.create_buffer(
                    grown_size,
                    vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
                    MemoryKind::HostVisible,
                    "staging",
                )?;
                let old_staging = core::mem::replace(&mut self.staging, new_staging);
                self.gpu.destroy_buffer(&old_staging);
            }
            let device = &self.gpu.device;
            let barrier = [image_barrier(
                target_color,
                target_layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_READ,
                false,
            )];
            let cmd = self.gpu.begin_single_time()?;
            device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barrier),
            );
            device.cmd_copy_image_to_buffer(
                *cmd,
                target_color,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.staging.raw,
                &[vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(width)
                    .buffer_image_height(height)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            self.gpu.end_single_time(cmd)?;
            if let Some(target) = self.target.as_mut() {
                target.layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            }

            let mut out = vec![0u8; size as usize];
            core::ptr::copy_nonoverlapping(self.staging.mapped, out.as_mut_ptr(), size as usize);

            // GPU 已空闲，聚合同步最近提交槽位跨 Pass 的计数器到统计结构体。
            let last_slot = if self.frame_index == 0 {
                0
            } else {
                ((self.frame_index - 1) % (self.frames.len() as u64)) as usize
            };
            let (visible, runs) = self.read_frame_counters(last_slot);
            self.stats.visible = visible;
            self.stats.indirect_draw_runs = runs;
            self.stats.draw_calls = runs;
            Ok(out)
        }
    }

    /// 仅当场景发生变化时将场景上传至持久化池（支持全量与局部补丁两条路径）。
    fn prepare_upload(
        &mut self,
        scene: &SceneUpload<'_>,
        frame_slot: usize,
    ) -> Result<UploadPlan, GpuError> {
        // 剔除与顶点着色器对*每个*图元都会读取 `transforms[0]`。静态 UI 场景
        // 完全不发射变换表；`ensure_pool_capacity` 仍会预留一个 stride，但其内容
        // 是未初始化的显存，垃圾仿射矩阵会把所有四边形移出屏幕，剔除阶段统计到
        // 0 个可见图元。为此类场景补一个单位变换。
        static IDENTITY: [GpuTransform; 1] = [GpuTransform::IDENTITY];
        let transforms: &[GpuTransform] = if scene.transforms.is_empty() {
            &IDENTITY
        } else {
            scene.transforms
        };

        let mut full = self.generation.needs_full(scene.generation);
        let partial = !full && (!scene.dirty_ranges.is_empty() || scene.aux_changed);
        if !full && !partial {
            return Ok(UploadPlan::default());
        }

        let mut plan = UploadPlan {
            full_upload: full,
            ..Default::default()
        };
        if full {
            self.ensure_pool_capacity(scene.primitives.len(), Which::Primitives)?;
            self.ensure_pool_capacity(transforms.len(), Which::Transforms)?;
            self.ensure_pool_capacity(scene.clips.len(), Which::Clips)?;
            self.ensure_pool_capacity(scene.payloads.len(), Which::Payloads)?;
            // 此处暂不提交版本号：后续录制或提交仍可能失败，待提交真正成功后才确认。
            self.generation.stage(scene.generation);
        } else if scene.aux_changed {
            // 辅助表体积较小，刷新它们时无需连带重传整个图元池；
            // 若期间触发了持久化池整池扩容重建，则自动升级为全量上传以补齐新池中的图元数组。
            self.ensure_pool_capacity(transforms.len(), Which::Transforms)?;
            self.ensure_pool_capacity(scene.clips.len(), Which::Clips)?;
            self.ensure_pool_capacity(scene.payloads.len(), Which::Payloads)?;
            if self.generation.needs_full(scene.generation) {
                self.ensure_pool_capacity(scene.primitives.len(), Which::Primitives)?;
                self.generation.stage(scene.generation);
                full = true;
                plan.full_upload = true;
            }
        }

        // 分配前先轮转瞬态环：`begin_frame` 选定本帧槽位并重置游标。
        self.ring.begin_frame(self.frame_index);

        // 暂存缓冲区跨帧复用，渲染路径每帧零堆分配。
        self.staging_bytes.clear();
        self.staging_spans.clear();
        // 在借用暂存缓冲区前先读取各池块偏移。
        let prim_dst = self.pool_offset(self.prim_handle);
        let transform_dst = self.pool_offset(self.transform_handle);
        let clip_dst = self.pool_offset(self.clip_handle);
        let payload_dst = self.pool_offset(self.payload_handle);
        let bytes = &mut self.staging_bytes;
        let spans = &mut self.staging_spans;
        let stage =
            |dst: u32, data: &[u8], bytes: &mut Vec<u8>, spans: &mut Vec<(u32, u32, u32)>| {
                if data.is_empty() {
                    return;
                }
                // `scatter.comp` 按 16 字节字拷贝；未对齐区间会静默丢失尾部字节。
                debug_assert_eq!(dst % 16, 0, "scatter destination must be 16B aligned");
                debug_assert_eq!(
                    data.len() % 16,
                    0,
                    "scatter length must be a multiple of 16B"
                );
                let src_rel = bytes.len() as u32;
                bytes.extend_from_slice(data);
                spans.push((dst, src_rel, data.len() as u32));
            };

        if full {
            stage(
                prim_dst,
                bytemuck::cast_slice(scene.primitives),
                bytes,
                spans,
            );
            stage(
                transform_dst,
                bytemuck::cast_slice(transforms),
                bytes,
                spans,
            );
            stage(clip_dst, bytemuck::cast_slice(scene.clips), bytes, spans);
            stage(
                payload_dst,
                bytemuck::cast_slice(scene.payloads),
                bytes,
                spans,
            );
        } else {
            // 仅暂存脏切片；场景其余部分已在持久化池中且未变更，保持不动。
            let stride =
                u32::try_from(core::mem::size_of::<GpuPrimitiveInstance>()).unwrap_or(u32::MAX);
            for (start, end) in scene.dirty_ranges {
                let start = *start as usize;
                let end = (*end as usize).min(scene.primitives.len());
                if start >= end {
                    continue;
                }
                let data = bytemuck::cast_slice(&scene.primitives[start..end]);
                let dst = prim_dst + u32::try_from(start).unwrap_or(u32::MAX) * stride;
                stage(dst, data, bytes, spans);
            }
            if scene.aux_changed {
                stage(
                    transform_dst,
                    bytemuck::cast_slice(transforms),
                    bytes,
                    spans,
                );
                stage(clip_dst, bytemuck::cast_slice(scene.clips), bytes, spans);
                stage(
                    payload_dst,
                    bytemuck::cast_slice(scene.payloads),
                    bytes,
                    spans,
                );
            }
        }

        if spans.is_empty() {
            return Ok(plan);
        }

        let needed_bytes = bytes.len();
        self.ensure_ring_capacity(needed_bytes)?;
        let bytes = &self.staging_bytes;
        let spans = &self.staging_spans;

        // 在宿主可见瞬态环中预留载荷空间，直接拷贝无需额外暂存缓冲区。
        let ring_slot = self.ring.allocate(bytes.len() as u32, 256).ok_or_else(|| {
            GpuError::Allocation(format!(
                "transient ring exhausted: {} bytes needed, {} available (raise GpuConfig::ring_capacity)",
                bytes.len(),
                self.ring.slot_capacity()
            ))
        })?;

        // 补丁列表同样跨帧复用。将大区间拆分为 64 KiB 切片，
        // 使 `scatter.comp` 能调度多个工作组并行拷贝而非集中在单个 SM 上。
        const SCATTER_SLICE: u32 = 64 * 1024;
        self.staging_patches.clear();
        for (dst, src_rel, len) in spans.iter().copied() {
            let mut offset = 0u32;
            while offset < len {
                let slice = (len - offset).min(SCATTER_SLICE);
                self.staging_patches.push(GpuScatterPatch {
                    dst_offset: dst + offset,
                    src_offset: ring_slot + src_rel + offset,
                    len: slice,
                    _pad: 0,
                });
                offset += slice;
            }
        }

        // SAFETY: 两个缓冲区均宿主可见且全生命周期映射，范围刚刚预留完毕。
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.ring_buffer
                    .host_ptr(u64::from(ring_slot))
                    .ok_or_else(|| GpuError::Allocation("ring not mapped".into()))?,
                bytes.len(),
            );
            let patches = &self.staging_patches;
            let patches_offset = self.frame_slices.patches_offset(frame_slot);
            let max_patches = (self.frame_slices.patches_stride as usize) / 16;
            let patch_count = patches.len().min(max_patches);
            let patch_bytes = patch_count * 16;
            if patch_bytes > 0 {
                core::ptr::copy_nonoverlapping(
                    patches.as_ptr().cast::<u8>(),
                    self.patches
                        .host_ptr(patches_offset)
                        .ok_or_else(|| GpuError::Allocation("patches not mapped".into()))?,
                    patch_bytes,
                );
            }
            plan.patch_count = patch_count as u32;
            // 缓冲区可能位于非一致性内存中，必须按当前槽位偏移刷写，避免污染其他在飞帧。
            if !bytes.is_empty() {
                self.gpu
                    .flush(&self.ring_buffer, u64::from(ring_slot), bytes.len() as u64);
            }
            if patch_bytes > 0 {
                self.gpu
                    .flush(&self.patches, patches_offset, patch_bytes as u64);
            }
        }

        plan.bytes = bytes.len() as u32;
        plan.ring_offset = ring_slot;
        Ok(plan)
    }

    /// Waits for all non-null in-flight frame fences owned by this renderer without stalling other windows on the shared device.
    pub fn wait_all_in_flight_fences(&self) {
        let fences: Vec<vk::Fence> = self
            .frames
            .iter()
            .map(|frame| frame.in_flight)
            .filter(|fence| *fence != vk::Fence::null())
            .collect();
        if !fences.is_empty() {
            let _ = self.gpu.wait_for_fences(&fences);
        }
    }

    /// 热切实时主视口的诊断视图模式（`Normal` 恢复零开销常规渲染）。
    pub fn set_live_diagnostic_mode(&mut self, mode: crate::capture::DiagnosticViewMode) {
        self.live_diagnostic_mode = mode;
    }

    /// 读取当前实时主视口的诊断视图模式。
    #[must_use]
    pub const fn live_diagnostic_mode(&self) -> crate::capture::DiagnosticViewMode {
        self.live_diagnostic_mode
    }

    /// 检查 4 条独立诊断管线是否已触发过懒编译（常态启动与 `Normal` 模式应始终为 `false`）。
    #[must_use]
    pub fn is_diagnostic_pipelines_compiled(&self) -> bool {
        self.pipelines.is_diagnostic_compiled()
    }

    /// 对冻结场景中的外部纹理、视频表面与 R8/RGBA8 图集执行弱代次对账，返回漂移告警列表。
    #[must_use]
    pub fn reconcile_frozen_resources(
        &self,
        frozen: &crate::capture::FrozenSceneData,
    ) -> Vec<crate::capture::StaleResourceWarning> {
        let current = self.collect_current_external_resources();
        crate::replay::reconcile_external_resources(&frozen.external_resources, &current)
    }

    /// 清空并销毁离屏重放 LRU 缓存中的所有 GPU 纹理。
    pub fn clear_replay_cache(&mut self) {
        self.wait_all_in_flight_fences();
        // SAFETY: 在飞帧围栏均已等待完成，缓存纹理不再被 GPU 引用。
        unsafe { self.replay_cache.clear(&self.gpu) };
    }

    /// 基于冻结的 `SceneUpload` 四数组离屏按需重放指定粒度与诊断视图，返回独立 RT 纹理与弱代次告警。
    ///
    /// # Errors
    /// 透传 Vulkan 纹理创建或离屏渲染错误。
    pub fn replay_frozen_scene(
        &mut self,
        frozen: &crate::capture::FrozenSceneData,
        req: crate::replay::ReplayRequest,
    ) -> Result<crate::replay::ReplayOutput, GpuError> {
        let stale_resources = self.reconcile_frozen_resources(frozen);
        let (base_w, base_h) = req.extent_override.unwrap_or(frozen.viewport_extent);
        let (out_w, out_h) = match req.target {
            crate::replay::ReplayTarget::BackdropPyramidLevel { level, .. } => {
                let shift = level.min(4);
                ((base_w >> shift).max(1), (base_h >> shift).max(1))
            }
            _ => (base_w.max(1), base_h.max(1)),
        };

        let texture =
            crate::replay::create_offscreen_replay_texture(&self.gpu, out_w, out_h, COLOR_FORMAT)?;

        let (selected_prims, selected_backdrops, canvas_count): (
            Vec<GpuPrimitiveInstance>,
            Vec<BackdropRequest>,
            u32,
        ) = match req.target {
            crate::replay::ReplayTarget::FullFrame => (
                frozen.primitives.clone(),
                frozen.backdrops.clone(),
                frozen.canvas_primitive_count,
            ),
            crate::replay::ReplayTarget::UiSegment { min_z, max_z } => (
                crate::replay::select_segment_primitives(
                    &frozen.primitives,
                    crate::replay::ReplayTarget::UiSegment { min_z, max_z },
                ),
                Vec::new(),
                0,
            ),
            crate::replay::ReplayTarget::PrimitiveStep { up_to_index } => {
                let sub = crate::replay::select_segment_primitives(
                    &frozen.primitives,
                    crate::replay::ReplayTarget::PrimitiveStep { up_to_index },
                );
                let c = frozen.canvas_primitive_count.min(sub.len() as u32);
                (sub, Vec::new(), c)
            }
            crate::replay::ReplayTarget::BackdropPyramidLevel { backdrop_index, .. } => {
                let bd = frozen
                    .backdrops
                    .get(backdrop_index as usize)
                    .cloned()
                    .into_iter()
                    .collect::<Vec<_>>();
                let split_z = bd.first().map_or(u16::MAX, |b| b.split_z);
                let sub = if split_z == 0 {
                    frozen.primitives.clone()
                } else {
                    crate::replay::select_segment_primitives(
                        &frozen.primitives,
                        crate::replay::ReplayTarget::UiSegment {
                            min_z: 0,
                            max_z: split_z.saturating_sub(1),
                        },
                    )
                };
                (sub, bd, 0)
            }
        };

        let mut texture = texture;
        let drawn_primitives = selected_prims.len() as u32;
        let replay_gen = self.frame_index.wrapping_add(0x4000_0000);
        let replay_scene = SceneUpload {
            primitives: &selected_prims,
            transforms: &frozen.transforms,
            clips: &frozen.clips,
            payloads: &frozen.payloads,
            generation: replay_gen,
            camera: frozen.camera,
            key_prefix: frozen.key_prefix,
            dirty_ranges: &[],
            aux_changed: true,
            backdrops: &selected_backdrops,
            canvas_camera: frozen.canvas_camera,
            canvas_primitive_count: canvas_count,
        };

        // 暂停常驻抓帧与单次抓帧武装，避免离屏重放污染实时抓帧状态；
        // 同时将离屏结果直接过渡至 `SHADER_READ_ONLY_OPTIMAL` 供零拷贝采样与回读。
        let saved_capture_mode = self.capture_mode;
        let saved_one_shot = self.one_shot_capture_mode.take();
        let saved_override = self.replay_diagnostic_override;
        let saved_shader_read_only = self.external_shader_read_only;
        self.capture_mode = crate::capture::CaptureMode::Off;
        self.replay_diagnostic_override = Some(req.diagnostic_mode);
        self.external_shader_read_only = true;
        // 强制本次离屏重放执行全量上传，避免沿用主视口或上一次重放的场景池。
        self.generation.invalidate();

        let render_res = self.render_to_view(
            &replay_scene,
            texture.image,
            texture.view,
            out_w,
            out_h,
            vk::Semaphore::null(),
        );
        self.wait_all_in_flight_fences();

        self.external_shader_read_only = saved_shader_read_only;
        self.replay_diagnostic_override = saved_override;
        self.capture_mode = saved_capture_mode;
        self.one_shot_capture_mode = saved_one_shot;
        // 使主视口下一帧强制重新上传真实场景，避免被离屏重放污染。
        self.generation.invalidate();

        if let Err(err) = render_res {
            // SAFETY: 已等待在飞围栏，安全释放失败的重放纹理。
            unsafe { texture.destroy(&self.gpu) };
            return Err(err);
        }
        texture.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

        Ok(crate::replay::ReplayOutput {
            texture,
            stale_resources,
            drawn_primitives,
            diagnostic_mode: req.diagnostic_mode,
        })
    }

    /// 只读查询离屏重放 LRU 缓存条目（不推进 LRU 顺序，便于与 `&self.gpu` 共享借用）。
    #[must_use]
    pub fn peek_replay_cache(
        &self,
        key: &crate::replay::ReplayCacheKey,
    ) -> Option<&crate::replay::CachedReplayEntry> {
        self.replay_cache.peek(key)
    }

    /// 带 LRU 缓存的冻结场景离屏重放：命中直接返回缓存纹理引用，未命中则执行重放并写入缓存。
    ///
    /// # Errors
    /// 透传离屏重放错误。
    pub fn replay_frozen_scene_cached(
        &mut self,
        frame_index: u64,
        frozen: &crate::capture::FrozenSceneData,
        req: crate::replay::ReplayRequest,
    ) -> Result<&crate::replay::CachedReplayEntry, GpuError> {
        let (base_w, base_h) = req.extent_override.unwrap_or(frozen.viewport_extent);
        let extent = match req.target {
            crate::replay::ReplayTarget::BackdropPyramidLevel { level, .. } => {
                let shift = level.min(4);
                ((base_w >> shift).max(1), (base_h >> shift).max(1))
            }
            _ => (base_w.max(1), base_h.max(1)),
        };
        let key = crate::replay::ReplayCacheKey {
            frame_index,
            target: req.target,
            diagnostic_mode: req.diagnostic_mode,
            extent,
        };
        if self.replay_cache.get(&key).is_some() {
            if let Some(entry) = self.replay_cache.get(&key) {
                return Ok(entry);
            }
        }
        let output = self.replay_frozen_scene(frozen, req)?;
        let entry = crate::replay::CachedReplayEntry {
            key,
            texture: output.texture,
            stale_resources: output.stale_resources,
            drawn_primitives: output.drawn_primitives,
        };
        self.wait_all_in_flight_fences();
        // SAFETY: 已等待在飞围栏，淘汰旧纹理安全。
        Ok(unsafe { self.replay_cache.insert(&self.gpu, entry) })
    }

    /// 对已捕获的 [`crate::capture::FrameCaptureResult`] 执行像素历史查询。
    ///
    /// # Errors
    /// 当捕获不包含冻结场景或 GPU 2×2 Scissor 重放/回读失败时返回错误。
    pub fn query_pixel_history(
        &mut self,
        capture: &crate::capture::FrameCaptureResult,
        query: &crate::pixel_history::PixelHistoryQuery,
    ) -> Result<crate::pixel_history::PixelHistoryResult, GpuError> {
        let Some(frozen) = capture.capture.frozen_scene.as_ref() else {
            return Err(GpuError::InvalidArgument(
                "capture does not contain a frozen scene snapshot".to_string(),
            ));
        };
        let rt_refs: Vec<(
            crate::capture::RtAnchorKind,
            &crate::capture::CapturedRtTexture,
        )> = capture
            .capture
            .rt_snapshots
            .iter()
            .zip(capture.rt_textures.iter())
            .map(|(meta, tex)| (meta.anchor.clone(), tex))
            .collect();
        self.query_pixel_history_from_scene_with_events(
            frozen,
            query,
            &rt_refs,
            &capture.capture.events,
        )
    }

    /// 直接针对冻结场景与可选锚点 RT 列表执行统一三类确定性像素历史查询：
    /// `CustomViewportOpaque` + `UiPrimitive`（单 CB 偶对齐 `2×2` Scissor）+ `BackdropComposite`。
    ///
    /// # Errors
    /// 透传 Vulkan 缓冲区创建、单 CB 重放或像素回读错误。
    pub fn query_pixel_history_from_scene(
        &mut self,
        frozen: &crate::capture::FrozenSceneData,
        query: &crate::pixel_history::PixelHistoryQuery,
        captured_rts: &[(
            crate::capture::RtAnchorKind,
            &crate::capture::CapturedRtTexture,
        )],
    ) -> Result<crate::pixel_history::PixelHistoryResult, GpuError> {
        self.query_pixel_history_from_scene_with_events(frozen, query, captured_rts, &[])
    }

    /// 带真实 [`crate::capture::PassEventNode`] 事件树上下文的像素历史查询（反查真实 `event_id` 与 Early-Z 归因）。
    ///
    /// # Errors
    /// 透传 Vulkan 缓冲区创建、单 CB 重放或像素回读错误。
    pub fn query_pixel_history_from_scene_with_events(
        &mut self,
        frozen: &crate::capture::FrozenSceneData,
        query: &crate::pixel_history::PixelHistoryQuery,
        captured_rts: &[(
            crate::capture::RtAnchorKind,
            &crate::capture::CapturedRtTexture,
        )],
        events: &[crate::capture::PassEventNode],
    ) -> Result<crate::pixel_history::PixelHistoryResult, GpuError> {
        let stale_resources = self.reconcile_frozen_resources(frozen);
        let extent = (
            frozen.viewport_extent.0.max(1),
            frozen.viewport_extent.1.max(1),
        );
        let scissor = crate::pixel_history::even_aligned_2x2_scissor(query.x, query.y, extent);
        let px = query.x as f32 + 0.5;
        let py = query.y as f32 + 0.5;

        let mut entries = Vec::new();

        // 1. CustomViewportOpaque：采样自定义 3D 视口 resolve_image，黑盒止步不穿透内部 3D DrawCall。
        for vp in &query.custom_viewports {
            let [rx, ry, rw, rh] = vp.screen_rect;
            if rw <= 0.0 || rh <= 0.0 || px < rx || px > rx + rw || py < ry || py > ry + rh {
                continue;
            }
            let u = ((px - rx) / rw).clamp(0.0, 1.0);
            let v = ((py - ry) / rh).clamp(0.0, 1.0);
            let after_rgba = captured_rts
                .iter()
                .find(|(anchor, _)| {
                    matches!(
                        anchor,
                        crate::capture::RtAnchorKind::CustomViewportColor { viewport_id, .. }
                            if *viewport_id == vp.viewport_id
                    )
                })
                .map(|(_, tex)| {
                    let sx = ((u * tex.meta.width as f32).floor() as u32)
                        .min(tex.meta.width.saturating_sub(1));
                    let sy = ((v * tex.meta.height as f32).floor() as u32)
                        .min(tex.meta.height.saturating_sub(1));
                    crate::pixel_history::readback_single_pixel_rgba(&self.gpu, tex, sx, sy)
                })
                .transpose()?
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            entries.push(crate::capture::PixelHistoryEntry {
                event_id: vp.event_id,
                kind: crate::capture::PixelHistoryKind::CustomViewportOpaque {
                    viewport_id: vp.viewport_id,
                    debug_label: vp.debug_label.clone(),
                    uv: [u, v],
                },
                before_rgba: [0.0, 0.0, 0.0, 1.0],
                after_rgba,
            });
        }

        // 2. UiPrimitive：CPU 粗筛 + Early-Z 遮挡标记 + 单 CB 偶对齐 2×2 Scissor 精确读回每步前后 RGBA。
        let mut candidates = crate::pixel_history::filter_candidates_at_pixel(
            &frozen.primitives,
            &frozen.transforms,
            &frozen.clips,
            &frozen.camera,
            frozen.canvas_camera.as_ref(),
            frozen.canvas_primitive_count,
            extent,
            &query.node_spans,
            query.x,
            query.y,
        );
        crate::pixel_history::mark_early_z_occluders(
            &mut candidates,
            &frozen.primitives,
            &frozen.transforms,
            &frozen.camera,
            frozen.canvas_camera.as_ref(),
            frozen.canvas_primitive_count,
            extent,
            &self.lut_entries,
            events,
            query.x,
            query.y,
        );
        let mut last_ui_rgba = [
            self.surface_color[0],
            self.surface_color[1],
            self.surface_color[2],
            self.surface_color[3],
        ];
        if !candidates.is_empty() {
            let steps = self.run_pixel_history_2x2_single_cb(
                frozen,
                &candidates,
                events,
                query.x,
                query.y,
                scissor,
            )?;
            for (cand, (before_rgba, after_rgba)) in candidates.iter().zip(steps) {
                last_ui_rgba = after_rgba;
                let event_id = crate::pixel_history::resolve_primitive_event_id(
                    events,
                    cand.primitive_index,
                    cand.z,
                );
                entries.push(crate::pixel_history::build_ui_primitive_entry(
                    event_id,
                    cand,
                    before_rgba,
                    after_rgba,
                ));
            }
        }

        // 3. BackdropComposite：命中毛玻璃矩形时采样 BackdropPreComposite 与 FinalColor 产出前后 RGBA。
        let final_color_tex = captured_rts
            .iter()
            .find(|(anchor, _)| *anchor == crate::capture::RtAnchorKind::FinalColor)
            .map(|(_, tex)| *tex);
        for (bd_idx, bd) in frozen.backdrops.iter().enumerate() {
            let [rx, ry, rw, rh] = bd.rect;
            if px < rx || px > rx + rw || py < ry || py > ry + rh {
                continue;
            }
            let pre_tex = captured_rts
                .iter()
                .find(|(anchor, _)| {
                    *anchor
                        == crate::capture::RtAnchorKind::BackdropPreComposite {
                            split_z: bd.split_z,
                        }
                })
                .map(|(_, tex)| *tex);
            let before_rgba = match pre_tex {
                Some(tex) => crate::pixel_history::readback_single_pixel_rgba(
                    &self.gpu, tex, query.x, query.y,
                )?,
                None => last_ui_rgba,
            };
            let after_rgba = match final_color_tex {
                Some(tex) => crate::pixel_history::readback_single_pixel_rgba(
                    &self.gpu, tex, query.x, query.y,
                )?,
                None => before_rgba,
            };
            let event_id = crate::pixel_history::resolve_backdrop_event_id(events, bd.split_z);
            entries.push(crate::capture::PixelHistoryEntry {
                event_id,
                kind: crate::capture::PixelHistoryKind::BackdropComposite {
                    split_z: bd.split_z,
                    backdrop_index: bd_idx as u32,
                },
                before_rgba,
                after_rgba,
            });
        }

        Ok(crate::pixel_history::PixelHistoryResult {
            pixel: (query.x, query.y),
            scissor_rect: (
                scissor.offset.x,
                scissor.offset.y,
                scissor.extent.width,
                scissor.extent.height,
            ),
            entries,
            stale_resources,
        })
    }

    /// 在单个离屏 Command Buffer 内执行偶对齐 `2×2` Scissor 重放，复用 `uber_normal` 逐候选图元绘制并
    /// 连续拷贝单像素到 `HostVisible` 暂存缓冲，单次提交完成所有候选的前后 RGBA 读回。
    fn run_pixel_history_2x2_single_cb(
        &mut self,
        frozen: &crate::capture::FrozenSceneData,
        candidates: &[crate::pixel_history::CpuPixelCandidate],
        events: &[crate::capture::PassEventNode],
        target_x: u32,
        target_y: u32,
        scissor: vk::Rect2D,
    ) -> Result<Vec<crate::pixel_history::PixelStepRgba>, GpuError> {
        let (w, h) = (
            frozen.viewport_extent.0.max(1),
            frozen.viewport_extent.1.max(1),
        );
        let px_x = target_x.min(w - 1);
        let px_y = target_y.min(h - 1);

        // 等待在飞帧，确保共享主描述符集 slot 0 与主题 LUT 处于稳定可读状态。
        self.wait_all_in_flight_fences();

        /// 局部 RAII 守卫：确保 `run_pixel_history_2x2_single_cb` 任意 `?` 提前返回时
        /// 100% 释放已创建的临时 Vulkan 图像、显存与缓冲区，杜绝句柄与 VRAM 泄漏。
        struct PixelHistoryScratchGuard {
            gpu: Arc<Gpu>,
            temp_color: Option<crate::capture::CapturedRtTexture>,
            temp_depth_image: Option<vk::Image>,
            temp_depth_mem: Option<vk::DeviceMemory>,
            temp_depth_view: Option<vk::ImageView>,
            prim_buf: Option<Buffer>,
            tf_buf: Option<Buffer>,
            clip_buf: Option<Buffer>,
            payload_buf: Option<Buffer>,
            sorted_buf: Option<Buffer>,
            readback_buf: Option<Buffer>,
        }

        impl Drop for PixelHistoryScratchGuard {
            fn drop(&mut self) {
                // SAFETY: 全部临时 Vulkan 句柄均归本守卫独占；若单次命令缓冲已提交，
                // `end_single_time` 已同步等待其执行完毕。
                unsafe {
                    if let Some(view) = self.temp_depth_view.take() {
                        self.gpu.device.destroy_image_view(view, None);
                    }
                    if let Some(img) = self.temp_depth_image.take() {
                        self.gpu.device.destroy_image(img, None);
                    }
                    if let Some(mem) = self.temp_depth_mem.take() {
                        self.gpu.device.free_memory(mem, None);
                    }
                    if let Some(color) = self.temp_color.take() {
                        color.destroy(&self.gpu);
                    }
                    for buf in [
                        self.readback_buf.take(),
                        self.sorted_buf.take(),
                        self.payload_buf.take(),
                        self.clip_buf.take(),
                        self.tf_buf.take(),
                        self.prim_buf.take(),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        self.gpu.destroy_buffer(&buf);
                    }
                }
            }
        }

        let mut scratch = PixelHistoryScratchGuard {
            gpu: self.shared_gpu(),
            temp_color: None,
            temp_depth_image: None,
            temp_depth_mem: None,
            temp_depth_view: None,
            prim_buf: None,
            tf_buf: None,
            clip_buf: None,
            payload_buf: None,
            sorted_buf: None,
            readback_buf: None,
        };

        let graphics = self
            .pipelines
            .graphics_tier0_for_format(&self.gpu, COLOR_FORMAT)?;
        scratch.temp_color = Some(crate::replay::create_offscreen_replay_texture(
            &self.gpu,
            w,
            h,
            COLOR_FORMAT,
        )?);
        {
            let d_info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(crate::pipeline::DEPTH_FORMAT)
                .extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            let d_img =
                unsafe { self.gpu.device.create_image(&d_info, None) }.map_err(GpuError::from)?;
            scratch.temp_depth_image = Some(d_img);
            let d_req = unsafe { self.gpu.device.get_image_memory_requirements(d_img) };
            let d_mem_type = self
                .gpu
                .memory_type_index_for_bits(d_req.memory_type_bits, MemoryKind::DeviceLocal)
                .ok_or_else(|| GpuError::Allocation("no device-local memory".into()))?;
            let d_alloc = vk::MemoryAllocateInfo::default()
                .allocation_size(d_req.size)
                .memory_type_index(d_mem_type);
            let d_mem = unsafe { self.gpu.device.allocate_memory(&d_alloc, None) }
                .map_err(GpuError::from)?;
            scratch.temp_depth_mem = Some(d_mem);
            unsafe { self.gpu.device.bind_image_memory(d_img, d_mem, 0) }
                .map_err(GpuError::from)?;
            let d_view = unsafe {
                self.gpu.device.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(d_img)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(crate::pipeline::DEPTH_FORMAT)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::DEPTH,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                    None,
                )
            }
            .map_err(GpuError::from)?;
            scratch.temp_depth_view = Some(d_view);
        }

        // 构造临时 HostVisible BDA 缓冲区，避免干扰主池/主环状态。
        let prim_bytes: &[u8] = bytemuck::cast_slice(&frozen.primitives);
        let prim_buf_size = (prim_bytes.len() as u64).max(64);
        let prim_buf_val = self.gpu.create_buffer(
            prim_buf_size,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "pixel-history-prims",
        )?;
        if !prim_bytes.is_empty() {
            // SAFETY: 临时独占宿主可见缓冲，`prim_bytes` 不超出分配尺寸。
            unsafe {
                self.gpu.write_host(&prim_buf_val, 0, prim_bytes);
            }
        }
        scratch.prim_buf = Some(prim_buf_val);

        let tf_fallback = [GpuTransform::default()];
        let tf_slice = if frozen.transforms.is_empty() {
            &tf_fallback[..]
        } else {
            &frozen.transforms[..]
        };
        let tf_bytes: &[u8] = bytemuck::cast_slice(tf_slice);
        let tf_buf_val = self.gpu.create_buffer(
            (tf_bytes.len() as u64).max(32),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "pixel-history-transforms",
        )?;
        // SAFETY: 临时独占宿主可见缓冲，`tf_bytes` 不超出分配尺寸。
        unsafe {
            self.gpu.write_host(&tf_buf_val, 0, tf_bytes);
        }
        scratch.tf_buf = Some(tf_buf_val);

        let clip_fallback = [GpuClipNode::default()];
        let clip_slice = if frozen.clips.is_empty() {
            &clip_fallback[..]
        } else {
            &frozen.clips[..]
        };
        let clip_bytes: &[u8] = bytemuck::cast_slice(clip_slice);
        let clip_buf_val = self.gpu.create_buffer(
            (clip_bytes.len() as u64).max(80),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "pixel-history-clips",
        )?;
        // SAFETY: 临时独占宿主可见缓冲，`clip_bytes` 不超出分配尺寸。
        unsafe {
            self.gpu.write_host(&clip_buf_val, 0, clip_bytes);
        }
        scratch.clip_buf = Some(clip_buf_val);

        let payload_fallback = [GpuPayload::default()];
        let payload_slice = if frozen.payloads.is_empty() {
            &payload_fallback[..]
        } else {
            &frozen.payloads[..]
        };
        let payload_bytes: &[u8] = bytemuck::cast_slice(payload_slice);
        let payload_buf_val = self.gpu.create_buffer(
            (payload_bytes.len() as u64).max(48),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            MemoryKind::HostVisible,
            "pixel-history-payloads",
        )?;
        // SAFETY: 临时独占宿主可见缓冲，`payload_bytes` 不超出分配尺寸。
        unsafe {
            self.gpu.write_host(&payload_buf_val, 0, payload_bytes);
        }
        scratch.payload_buf = Some(payload_buf_val);

        let sorted_indices: Vec<u32> = candidates.iter().map(|c| c.primitive_index).collect();
        let sorted_bytes: &[u8] = bytemuck::cast_slice(&sorted_indices);
        let sorted_buf_val = self.gpu.create_buffer(
            (sorted_bytes.len() as u64).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER,
            MemoryKind::HostVisible,
            "pixel-history-sorted-indices",
        )?;
        // SAFETY: 临时独占宿主可见缓冲，`sorted_bytes` 不超出分配尺寸。
        unsafe {
            self.gpu.write_host(&sorted_buf_val, 0, sorted_bytes);
        }
        scratch.sorted_buf = Some(sorted_buf_val);

        // 每步拷贝 4 字节（初始清屏 + N 个候选图元绘制后）。
        let sample_count = candidates.len() + 1;
        let readback_buf_val = self.gpu.create_buffer(
            (sample_count as u64) * 4,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryKind::HostVisible,
            "pixel-history-readback",
        )?;
        scratch.readback_buf = Some(readback_buf_val);

        let temp_color = scratch.temp_color.as_ref().expect("temp_color allocated");
        let temp_depth = (
            scratch
                .temp_depth_image
                .expect("temp_depth_image allocated"),
            scratch.temp_depth_mem.expect("temp_depth_mem allocated"),
            scratch.temp_depth_view.expect("temp_depth_view allocated"),
        );
        let prim_buf = scratch.prim_buf.as_ref().expect("prim_buf allocated");
        let tf_buf = scratch.tf_buf.as_ref().expect("tf_buf allocated");
        let clip_buf = scratch.clip_buf.as_ref().expect("clip_buf allocated");
        let payload_buf = scratch.payload_buf.as_ref().expect("payload_buf allocated");
        let sorted_buf = scratch.sorted_buf.as_ref().expect("sorted_buf allocated");
        let readback_buf = scratch
            .readback_buf
            .as_ref()
            .expect("readback_buf allocated");

        let slot = 0usize;
        let prev_sorted_offset = self.frame_slices.idx_offset(slot);
        let prev_sorted_range = self.frame_slices.idx_stride;

        let record_result: Result<(), GpuError> = (|| {
            // SAFETY: 所有在飞围栏已完成，临时将 slot 0 binding 2 指向 `sorted_buf`，执行完毕后立即恢复。
            unsafe {
                self.pipelines.bind_sorted_indices_range(
                    &self.gpu,
                    slot,
                    sorted_buf,
                    0,
                    vk::WHOLE_SIZE,
                );
            }

            let device = &self.gpu.device;
            let cmd = self.gpu.begin_single_time()?;
            let viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: w as f32,
                height: h as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };

            let copy_pixel_at = |cmd: vk::CommandBuffer, sample_idx: usize| unsafe {
                let to_src = [image_barrier(
                    temp_color.image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::COPY,
                    vk::AccessFlags2::TRANSFER_READ,
                    false,
                )];
                device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_src),
                );
                device.cmd_copy_image_to_buffer(
                    cmd,
                    temp_color.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    readback_buf.raw,
                    &[vk::BufferImageCopy::default()
                        .buffer_offset((sample_idx as u64) * 4)
                        .image_subresource(vk::ImageSubresourceLayers {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            mip_level: 0,
                            base_array_layer: 0,
                            layer_count: 1,
                        })
                        .image_offset(vk::Offset3D {
                            x: px_x as i32,
                            y: px_y as i32,
                            z: 0,
                        })
                        .image_extent(vk::Extent3D {
                            width: 1,
                            height: 1,
                            depth: 1,
                        })],
                );
                let to_color = [image_barrier(
                    temp_color.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::PipelineStageFlags2::COPY,
                    vk::AccessFlags2::TRANSFER_READ,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    false,
                )];
                device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&to_color),
                );
            };

            // SAFETY: 全部句柄存活，单 CB 内完成初始清屏 + N 步 2×2 Scissor 绘制与单像素拷贝。
            unsafe {
                let init_barrier = [
                    image_barrier(
                        temp_color.image,
                        vk::ImageLayout::UNDEFINED,
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::PipelineStageFlags2::TOP_OF_PIPE,
                        vk::AccessFlags2::NONE,
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        false,
                    ),
                    image_barrier(
                        temp_depth.0,
                        vk::ImageLayout::UNDEFINED,
                        vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
                        vk::PipelineStageFlags2::TOP_OF_PIPE,
                        vk::AccessFlags2::NONE,
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                        vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
                        true,
                    ),
                ];
                device.cmd_pipeline_barrier2(
                    *cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&init_barrier),
                );

                // Step 0：按当前 surface_color 清屏并初始化反向 Z 深度为 0.0，随后采样初始像素。
                let clear_att = [vk::RenderingAttachmentInfo::default()
                    .image_view(temp_color.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        color: vk::ClearColorValue {
                            float32: self.surface_color,
                        },
                    })];
                let clear_depth = vk::RenderingAttachmentInfo::default()
                    .image_view(temp_depth.2)
                    .image_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        depth_stencil: vk::ClearDepthStencilValue {
                            depth: 0.0,
                            stencil: 0,
                        },
                    });
                let clear_info = vk::RenderingInfo::default()
                    .render_area(scissor)
                    .layer_count(1)
                    .color_attachments(&clear_att)
                    .depth_attachment(&clear_depth);
                device.cmd_begin_rendering(*cmd, &clear_info);
                device.cmd_end_rendering(*cmd);
                copy_pixel_at(*cmd, 0);

                // Step 1..=N：按所属 Pass 分段先跑 opaque_core 写入反向 Z 深度，再以 uber_normal 逐候选图元绘制并读回。
                let mut current_pass_event: Option<u32> = None;
                for (idx, cand) in candidates.iter().enumerate() {
                    let active_cam = if cand.primitive_index < frozen.canvas_primitive_count {
                        frozen.canvas_camera.unwrap_or(frozen.camera)
                    } else {
                        frozen.camera
                    };
                    let pc = PushConstants::from_frame_with_inspector_and_compare(
                        FramePushConstants {
                            primitives_bda: prim_buf.address,
                            transforms_bda: tf_buf.address,
                            clips_bda: clip_buf.address,
                            theme_lut_bda: self.theme_lut_address_for_slot(slot),
                            payloads_bda: payload_buf.address,
                            camera_chunk: active_cam.chunk,
                            camera_local: active_cam.local,
                            viewport_size: [w as f32, h as f32],
                            camera_zoom: active_cam.zoom,
                            dpi_scale: active_cam.dpi_scale,
                        },
                        self.inspector_params_address_for_slot(slot),
                        self.compare_diff_params_address_for_slot(slot),
                    )
                    .with_opaque_theme_lut(self.opaque_theme_lut_address_for_slot(slot));

                    let load_att = [vk::RenderingAttachmentInfo::default()
                        .image_view(temp_color.view)
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::LOAD)
                        .store_op(vk::AttachmentStoreOp::STORE)];
                    let load_depth = vk::RenderingAttachmentInfo::default()
                        .image_view(temp_depth.2)
                        .image_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::LOAD)
                        .store_op(vk::AttachmentStoreOp::STORE);
                    let cand_event = crate::pixel_history::resolve_primitive_event_id(
                        events,
                        cand.primitive_index,
                        cand.z,
                    );
                    let render_info = vk::RenderingInfo::default()
                        .render_area(scissor)
                        .layer_count(1)
                        .color_attachments(&load_att)
                        .depth_attachment(&load_depth);
                    if current_pass_event != Some(cand_event) {
                        current_pass_event = Some(cand_event);
                        let mut end = idx + 1;
                        while end < candidates.len()
                            && crate::pixel_history::resolve_primitive_event_id(
                                events,
                                candidates[end].primitive_index,
                                candidates[end].z,
                            ) == cand_event
                        {
                            end += 1;
                        }
                        device.cmd_begin_rendering(*cmd, &render_info);
                        device.cmd_set_viewport(*cmd, 0, &[viewport]);
                        device.cmd_set_scissor(*cmd, 0, &[scissor]);
                        device.cmd_bind_descriptor_sets(
                            *cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.pipelines.graphics_layout,
                            0,
                            &[self.pipelines.set_for_frame(slot)],
                            &[],
                        );
                        device.cmd_push_constants(
                            *cmd,
                            self.pipelines.graphics_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&pc),
                        );
                        device.cmd_bind_pipeline(
                            *cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            graphics.opaque_core,
                        );
                        device.cmd_draw(*cmd, 4, (end - idx) as u32, 0, idx as u32);
                        device.cmd_end_rendering(*cmd);
                    }
                    device.cmd_begin_rendering(*cmd, &render_info);
                    device.cmd_set_viewport(*cmd, 0, &[viewport]);
                    device.cmd_set_scissor(*cmd, 0, &[scissor]);
                    device.cmd_bind_descriptor_sets(
                        *cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipelines.graphics_layout,
                        0,
                        &[self.pipelines.set_for_frame(slot)],
                        &[],
                    );
                    device.cmd_push_constants(
                        *cmd,
                        self.pipelines.graphics_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&pc),
                    );
                    device.cmd_bind_pipeline(
                        *cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        graphics.uber_normal,
                    );
                    // uber.vert 使用 TRIANGLE_STRIP（4 顶点）与 gl_InstanceIndex 读取 u_sorted.indices[idx]。
                    device.cmd_draw(*cmd, 4, 1, 0, idx as u32);
                    device.cmd_end_rendering(*cmd);

                    copy_pixel_at(*cmd, idx + 1);
                }
            }

            self.gpu.end_single_time(cmd)?;
            Ok(())
        })();

        // 恢复主描述符集 slot 0 binding 2 并销毁临时缓冲与纹理。
        // SAFETY: `end_single_time` 已同步等待命令完成，全部临时资源均可安全释放。
        unsafe {
            self.pipelines.bind_sorted_indices_range(
                &self.gpu,
                slot,
                &self.idx_a,
                prev_sorted_offset,
                prev_sorted_range,
            );
        }

        let mut samples = Vec::with_capacity(sample_count);
        if record_result.is_ok() {
            if let Some(ptr) = readback_buf.host_ptr(0) {
                // SAFETY: `readback_buf` 持久映射且至少包含 `sample_count * 4` 字节。
                let bytes = unsafe { core::slice::from_raw_parts(ptr, sample_count * 4) };
                for i in 0..sample_count {
                    let off = i * 4;
                    samples.push(crate::pixel_history::decode_pixel_rgba_f32(
                        COLOR_FORMAT,
                        [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]],
                    ));
                }
            }
        }

        // GPU 单次命令缓冲已执行完毕，显式释放 RAII 守卫回收全部临时 Vulkan 资源。
        drop(scratch);

        record_result?;

        let mut pairs = Vec::with_capacity(candidates.len());
        for i in 0..candidates.len() {
            let before = samples.get(i).copied().unwrap_or([0.0; 4]);
            let after = samples.get(i + 1).copied().unwrap_or(before);
            pairs.push((before, after));
        }
        Ok(pairs)
    }

    /// 释放全部 GPU 资源并消费渲染器实例。
    pub fn destroy(self) {
        // 仅等待当前渲染器在途帧围栏，避免共享逻辑设备上阻塞其他存活窗口的呈现队列。
        self.wait_all_in_flight_fences();
        // SAFETY: 设备已空闲且本渲染器拥有该信号量。
        unsafe {
            self.gpu
                .device
                .destroy_semaphore(self.present_semaphore, None);
        }
        if let Some(scope) = &self.timing {
            scope.destroy(&self.gpu);
        }
        let mut this = self;
        for slot_opt in &mut this.preview_slots {
            if let Some(slot) = slot_opt.take() {
                let _ = this.external_slots.release(slot);
            }
        }
        this.deferred_external_slot_unbinds.drain_all_with(|slot| {
            let _ = this.external_slots.release(slot);
        });
        // SAFETY: 所有在飞帧围栏均已等待完成。
        unsafe { this.replay_cache.clear(&this.gpu) };
        if let Some(mut cap) = this.completed_capture.take() {
            // SAFETY: 所有在飞帧围栏均已等待完成。
            unsafe { cap.destroy_textures(&this.gpu) };
        }
        for pending in this.slot_captures.drain(..).flatten() {
            for tex in pending.rt_collector.textures {
                // SAFETY: 所有在飞帧围栏均已等待完成。
                unsafe { tex.destroy(&this.gpu) };
            }
        }
        // 在管线布局销毁前确定性触发全部自定义 3D 视口 Pass 的 `on_detach`，
        // 确保外部持有的 Vulkan 管线/缓冲在有效 `bindless_set_layout` 下安全释放。
        this.custom_viewport
            .detach_all(&this.gpu, this.pipelines.set_layout);
        // 管线描述符集引用了外部纹理与 3D 视口视图；先销毁管线与描述符池，再释放底层图像与视图。
        // SAFETY: 设备处于空闲状态。
        unsafe {
            this.pipelines.destroy(&this.gpu);
        }
        // 销毁全部活跃与延迟销毁的视频表面以及异步 Staging 环，避免任何显存或句柄泄漏。
        // SAFETY: 设备已空闲，且管线描述符集已销毁。
        unsafe {
            this.video.destroy(&this.gpu);
        }
        // 清空全部存活、挂起及延迟销毁队列中的 3D 视口附件，避免任何显存或句柄泄漏。
        // SAFETY: 设备已空闲且管线描述符集已销毁。
        unsafe {
            this.custom_viewport
                .destroy(&this.gpu, vk::DescriptorSetLayout::null());
        }
        // 清空全部存活及延迟销毁队列中的托管外部纹理，避免任何显存或句柄泄漏。
        // SAFETY: 设备已空闲且管线描述符集已销毁。
        unsafe {
            this.external_textures
                .destroy(&this.gpu, &mut this.external_heap_cache);
        }
        {
            let gpu = &this.gpu;
            // SAFETY: 设备已空闲，排空并释放全部 BC7 与 RGBA8 瓦片图集页、独立纹理、延迟队列与 Staging 环缓冲。
            unsafe {
                this.bc7_atlas.destroy_all(gpu);
                this.tile_atlas
                    .destroy_all(gpu, &mut this.external_heap_cache);
            }
        }
        // 排空所有已驱逐与仍驻留缓存中的外部共享显存句柄。
        // SAFETY: 设备已空闲，且所有引用这些堆的外部图像已销毁。
        unsafe {
            this.deferred_evicted_heaps.drain_all_with(|memory| {
                this.gpu.device.free_memory(memory, None);
            });
            for memory in this.external_heap_cache.drain_all() {
                this.gpu.device.free_memory(memory, None);
            }
        }
        // SAFETY: 设备已空闲且 `self` 正在被消费。
        unsafe {
            this.depth.destroy(&this.gpu);
            this.deferred_depth_destroys.drain_all_with(|depth| {
                depth.destroy(&this.gpu);
            });
            this.backdrop_blur.destroy_scratch(&this.gpu);
            if let Some(old) = this.completed_roi_capture.take() {
                this.retire_shared_snapshot_texture(old.texture);
            }
            this.recycled_snapshots.clear_and_destroy();
            if let Some(mid) = this.roi_mid_scratch.take() {
                mid.destroy_now();
            }
            this.retired_snapshots.drain_all_with(|entry| {
                entry.resources.destroy_now();
            });
            this.deferred_shared_snapshot_arcs.drain_all_with(drop);
            this.deferred_ring_destroys.drain_all_with(|buffer| {
                this.gpu.destroy_buffer(&buffer);
            });
            if let Some(target) = &this.target {
                target.destroy(&this.gpu);
            }
            this.backdrop_blur.destroy_blur_targets(&this.gpu);
            this.live_motion_pipeline.destroy(&this.gpu);
            if let Some(buf) = &this.opaque_lut_buffer {
                this.gpu.destroy_buffer(buf);
            }
            if let Some(buf) = &this.inspector_params_buffer {
                this.gpu.destroy_buffer(buf);
            }
            if let Some(buf) = &this.compare_diff_params_buffer {
                this.gpu.destroy_buffer(buf);
            }
            if let Some(buf) = &this.indirect_readback_buffer {
                this.gpu.destroy_buffer(buf);
            }
            if let Some(buf) = &this.exploded_params_buffer {
                this.gpu.destroy_buffer(buf);
            }
            if let Some(buf) = &this.exploded_layer_buffer {
                this.gpu.destroy_buffer(buf);
            }
            for b in [
                &this.pool_buffer,
                &this.ring_buffer,
                &this.lut_buffer,
                &this.keys_a,
                &this.keys_b,
                &this.idx_a,
                &this.idx_b,
                &this.sort_scratch,
                &this.commands,
                &this.counters,
                &this.patches,
                &this.staging,
            ] {
                this.gpu.destroy_buffer(b);
            }
            for frame in &this.frames {
                this.gpu.device.destroy_fence(frame.in_flight, None);
            }
            this.gpu
                .device
                .destroy_command_pool(this.command_pool, None);
        }
        // 仅当本渲染器持有最后一份 `Arc<Gpu>` 时释放共享图集并销毁设备；
        // 多窗口共享设备场景下其余存活渲染器继续安全使用共享图集与设备。
        let atlases = this.atlases.take();
        if let Ok(gpu) = Arc::try_unwrap(this.gpu) {
            if let Some(atlases) = atlases {
                atlases.free();
            }
            gpu.destroy();
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum Which {
    Primitives,
    Transforms,
    Clips,
    Payloads,
}

impl Which {
    /// 返回该池块所支撑数组单个元素的字节步长（统一元素数到字节数的换算）。
    const fn stride(self) -> usize {
        match self {
            Self::Primitives => crate::data::PRIMITIVE_STRIDE,
            Self::Transforms => core::mem::size_of::<GpuTransform>(),
            Self::Clips => core::mem::size_of::<GpuClipNode>(),
            Self::Payloads => core::mem::size_of::<GpuPayload>(),
        }
    }
}

/// 构造 Scatter 计算着色器写前内存屏障。
///
/// `self.pool_buffer` 在并发在飞帧（`FRAMES_IN_FLIGHT = 2`）之间共享，
/// Scatter 覆盖写入图元/变换/裁剪/载荷数据前必须等待上一帧 Cull/Vertex 读取与前序 Scatter 写入完成，
/// 防止视频播放叠加连续平移时上一帧着色器读到撕裂或下一帧的图元变换导致单帧闪跳。
#[inline]
fn scatter_pre_barrier() -> vk::MemoryBarrier2<'static> {
    vk::MemoryBarrier2::default()
        .src_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::VERTEX_SHADER,
        )
        .src_access_mask(vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
        .dst_access_mask(vk::AccessFlags2::SHADER_WRITE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom_pass::{ViewportDepthMode, ViewportMsaa, ViewportPassContext};
    use crate::data::{PrimFlags, SubElement};
    use unbound_math::Vec2;

    fn quad(x: f32, y: f32, w: f32, h: f32, token: u32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: unbound_math::f16::pack_radii([4.0; 4]),
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: token,
            border_token_or_tex: token,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }
    }

    fn scene<'a>(
        prims: &'a [GpuPrimitiveInstance],
        transforms: &'a [GpuTransform],
        generation: u64,
    ) -> SceneUpload<'a> {
        SceneUpload {
            primitives: prims,
            transforms,
            clips: &[],
            payloads: &[],
            generation,
            camera: Camera::ui((128.0, 128.0), 1.0),
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges: &[],
            aux_changed: false,
            backdrops: &[],
            canvas_camera: None,
            canvas_primitive_count: 0,
        }
    }

    fn scene_at<'a>(
        prims: &'a [GpuPrimitiveInstance],
        transforms: &'a [GpuTransform],
        generation: u64,
        viewport: (f32, f32),
    ) -> SceneUpload<'a> {
        SceneUpload {
            camera: Camera::ui(viewport, 1.0),
            ..scene(prims, transforms, generation)
        }
    }

    #[test]
    fn renders_a_single_quad_to_the_expected_pixels() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        // 令牌 5 为填充色；令牌 2 为清屏表面色，两者错开以便区分矩形内外。
        let prims = vec![quad(16.0, 16.0, 96.0, 96.0, 5)];
        let transforms = vec![GpuTransform::IDENTITY];
        renderer
            .write_theme(&{
                let mut c = vec![[0u16; 4]; 512];
                c[1] = unbound_math::Color::from_srgb8(0, 0, 0, 40).to_rgba16f();
                c[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                c[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                c
            })
            .unwrap();

        renderer
            .render(&scene(&prims, &transforms, 1))
            .expect("render");
        let pixels = renderer.read_pixels().expect("readback");
        assert_eq!(pixels.len(), 128 * 128 * 4);

        // 四边形中心必须为填充色（白色）。
        let idx = (64 * 128 + 64) * 4;
        assert!(
            pixels[idx] > 200 && pixels[idx + 1] > 200 && pixels[idx + 2] > 200,
            "centre pixel was {:?}",
            &pixels[idx..idx + 4]
        );
        // 四边形外部像素必须为清屏色。
        let outside = (2 * 128 + 2) * 4;
        let clear = pixels[outside];
        assert!(
            (10..=30).contains(&clear),
            "corner pixel was {:?}",
            &pixels[outside..outside + 4]
        );

        assert_eq!(renderer.stats.visible, 1, "the quad must survive culling");
        assert_eq!(renderer.stats.draw_calls, 1);
        renderer.destroy();
    }

    /// alpha 为 0 时清屏输出全零像素，根背景才能完全透明。
    #[test]
    fn a_zero_clear_alpha_produces_transparent_pixels() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        renderer
            .write_theme(&{
                let mut c = vec![[0u16; 4]; 512];
                c[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                c
            })
            .unwrap();
        renderer.set_clear_alpha(0.0);
        renderer.render(&scene(&[], &[], 1)).expect("render");
        let pixels = renderer.read_pixels().expect("readback");
        assert!(
            pixels.iter().all(|byte| *byte == 0),
            "an alpha of zero must clear the attachment to all zeros: {:?}",
            &pixels[..pixels.len().min(8)]
        );
        renderer.destroy();
    }

    /// alpha 为 1 时清屏保持主题表面色，现有不透明路径不受影响。
    #[test]
    fn an_opaque_clear_alpha_matches_the_theme_surface() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        renderer
            .write_theme(&{
                let mut c = vec![[0u16; 4]; 512];
                c[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                c
            })
            .unwrap();
        renderer.set_clear_alpha(1.0);
        renderer.render(&scene(&[], &[], 1)).expect("render");
        let pixels = renderer.read_pixels().expect("readback");
        // 回读格式为 BGRA。
        let pixel = &pixels[..4];
        assert!(
            pixel[0].abs_diff(20) <= 2
                && pixel[1].abs_diff(18) <= 2
                && pixel[2].abs_diff(18) <= 2
                && pixel[3] == 255,
            "the opaque clear must keep the theme surface colour: {pixel:?}"
        );
        renderer.destroy();
    }

    /// 切换主题后透明根背景必须保持透明，不能被新主题恢复为不透明。
    #[test]
    fn transparency_survives_a_theme_switch() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let mut theme = unbound_theme::ThemeState::default();
        renderer.set_clear_alpha(0.0);
        renderer.write_theme_lut(theme.lut()).unwrap();
        renderer.render(&scene(&[], &[], 1)).expect("render");
        let light = renderer.read_pixels().expect("readback");
        assert!(
            light.iter().all(|byte| *byte == 0),
            "the first transparent theme must clear to zeros"
        );

        theme.switch(unbound_theme::ThemeKind::Dark);
        renderer.write_theme_lut(theme.lut()).unwrap();
        renderer.render(&scene(&[], &[], 1)).expect("render");
        let dark = renderer.read_pixels().expect("readback");
        assert!(
            dark.iter().all(|byte| *byte == 0),
            "switching the theme must not resurrect an opaque background"
        );
        renderer.destroy();
    }

    /// 静态 UI 场景完全没有动画变换表，但剔除与顶点着色器仍会读取
    /// `transforms[0]`。空表必须按单位变换处理，否则所有图元都会被剔除，
    /// 窗口只剩清屏色。
    #[test]
    fn a_scene_without_transforms_still_draws() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        let prims = vec![quad(16.0, 16.0, 96.0, 96.0, 5)];
        renderer
            .write_theme(&{
                let mut c = vec![[0u16; 4]; 512];
                c[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                c[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                c
            })
            .unwrap();

        renderer.render(&scene(&prims, &[], 1)).expect("render");
        let pixels = renderer.read_pixels().expect("readback");
        let idx = (64 * 128 + 64) * 4;
        assert!(
            pixels[idx] > 200 && pixels[idx + 1] > 200 && pixels[idx + 2] > 200,
            "the quad must survive culling with no transform table: {:?}",
            &pixels[idx..idx + 4]
        );
        assert_eq!(renderer.stats.visible, 1);
        renderer.destroy();
    }

    /// 计算矩形区域内红色通道的标准差（用于验证模糊是否有效消除棋盘格高频对比度）。
    fn region_stddev(pixels: &[u8], width: u32, rect: (u32, u32, u32, u32)) -> f32 {
        let (x0, y0, x1, y1) = rect;
        let mut sum = 0.0;
        let mut sum_sq = 0.0;
        let mut count = 0.0;
        for y in y0..y1 {
            for x in x0..x1 {
                let value = f32::from(pixels[((y * width + x) * 4) as usize]);
                sum += value;
                sum_sq += value * value;
                count += 1.0;
            }
        }
        if count == 0.0 {
            return 0.0;
        }
        let mean = sum / count;
        (sum_sq / count - mean * mean).max(0.0).sqrt()
    }

    /// P1.4：模态毛玻璃背景必须真正模糊其下方的棋盘格，且第二帧不得重复分配暂存图像。
    #[test]
    fn modal_backdrop_blur_smooths_underlying_checkerboard() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        theme[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
        theme[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
        theme[6] = unbound_math::Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        let mut prims = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                let token = if (x + y) % 2 == 0 { 5 } else { 6 };
                let mut tile = quad(x as f32 * 8.0, y as f32 * 8.0, 8.0, 8.0, token);
                tile.corner_radii = unbound_math::f16::pack_radii([0.0; 4]);
                prims.push(tile);
            }
        }
        let transforms = vec![GpuTransform::IDENTITY];
        let base = scene(&prims, &transforms, 1);

        renderer.render(&base).expect("baseline render");
        let baseline = renderer.read_pixels().expect("baseline readback");
        let before = region_stddev(&baseline, 128, (16, 16, 112, 112));
        assert!(before > 100.0, "the checkerboard must be sharp: {before}");

        let backdrops = [BackdropRequest {
            rect: [0.0, 0.0, 128.0, 128.0],
            radius: 0.0,
            corner_radii: [0.0; 4],
            layer_key_prefix: (PassLayer::Overlay as u64) << 56,
            split_z: 0,
            ..Default::default()
        }];
        let blurred_scene = SceneUpload {
            backdrops: &backdrops,
            ..scene(&prims, &transforms, 1)
        };
        renderer.render(&blurred_scene).expect("blurred render");
        let blurred = renderer.read_pixels().expect("blurred readback");
        let after = region_stddev(&blurred, 128, (16, 16, 112, 112));
        assert!(
            after <= before * 0.2,
            "the backdrop must smooth the checkerboard: before={before}, after={after}"
        );

        let created = renderer.blur_pool_creation_count();
        renderer
            .render(&blurred_scene)
            .expect("steady-state render");
        let _ = renderer.read_pixels().expect("steady-state readback");
        assert_eq!(
            renderer.blur_pool_creation_count(),
            created,
            "a steady-state frame must recycle the offscreen pool"
        );
        renderer.destroy();
    }

    /// 同 `tier_z` 多请求共享模糊金字塔的端到端 GPU 确定性计数器门禁。
    #[test]
    fn same_tier_backdrop_requests_reuse_kawase_pyramid_and_update_stats() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        theme[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
        theme[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
        theme[6] = unbound_math::Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        let mut prims = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                let token = if (x + y) % 2 == 0 { 5 } else { 6 };
                let mut tile = quad(x as f32 * 8.0, y as f32 * 8.0, 8.0, 8.0, token);
                tile.corner_radii = unbound_math::f16::pack_radii([0.0; 4]);
                prims.push(tile);
            }
        }
        let transforms = vec![GpuTransform::IDENTITY];
        let base = scene(&prims, &transforms, 1);

        // 1. 空背板请求帧：计数器全归零。
        renderer.render(&base).expect("empty backdrop render");
        assert_eq!(
            renderer.last_frame_backdrop_blur_stats(),
            BackdropBlurStats::default()
        );
        assert_eq!(renderer.last_frame_kawase_pyramid_count(), 0);
        let baseline = renderer.read_pixels().expect("baseline readback");
        let before = region_stddev(&baseline, 128, (8, 8, 56, 56));
        assert!(before > 100.0, "the checkerboard must be sharp: {before}");

        // 2. 同 tier_z 4 个同半径背板：仅执行 1 次金字塔 + 4 次裁剪合成，且四个象限均被模糊。
        let same_tier_same_radius = [
            BackdropRequest {
                rect: [0.0, 0.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 0.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [0.0, 64.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 64.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
        ];
        let same_tier_scene = SceneUpload {
            backdrops: &same_tier_same_radius,
            ..scene(&prims, &transforms, 1)
        };
        renderer
            .render(&same_tier_scene)
            .expect("shared pyramid render");
        assert_eq!(
            renderer.last_frame_backdrop_blur_stats(),
            BackdropBlurStats {
                tier_count: 1,
                kawase_pyramid_count: 1,
                composite_count: 4,
            }
        );
        assert_eq!(renderer.last_frame_kawase_pyramid_count(), 1);
        let shared_pixels = renderer.read_pixels().expect("shared pyramid readback");
        for region in [
            (8, 8, 56, 56),
            (72, 8, 120, 56),
            (8, 72, 56, 120),
            (72, 72, 120, 120),
        ] {
            let after = region_stddev(&shared_pixels, 128, region);
            assert!(
                after <= before * 0.35,
                "every shared-pyramid quadrant must be blurred: region={region:?}, before={before}, after={after}"
            );
        }

        // 3. 同 tier_z 两种不同半径：拆为 2 次金字塔 + 4 次合成。
        let mixed_radius = [
            BackdropRequest {
                rect: [0.0, 0.0, 64.0, 64.0],
                radius: 6.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 0.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [0.0, 64.0, 64.0, 64.0],
                radius: 6.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 64.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
        ];
        let mixed_scene = SceneUpload {
            backdrops: &mixed_radius,
            ..scene(&prims, &transforms, 1)
        };
        renderer.render(&mixed_scene).expect("mixed radius render");
        assert_eq!(
            renderer.last_frame_backdrop_blur_stats(),
            BackdropBlurStats {
                tier_count: 1,
                kawase_pyramid_count: 2,
                composite_count: 4,
            }
        );

        // 4. 跨 tier_z 同半径请求：各自独立计算金字塔（2 分段、2 金字塔、4 合成）。
        let cross_tier = [
            BackdropRequest {
                rect: [0.0, 0.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 0.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1100,
                ..Default::default()
            },
            BackdropRequest {
                rect: [0.0, 64.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1200,
                ..Default::default()
            },
            BackdropRequest {
                rect: [64.0, 64.0, 64.0, 64.0],
                radius: 20.0,
                split_z: 1200,
                ..Default::default()
            },
        ];
        let cross_tier_scene = SceneUpload {
            backdrops: &cross_tier,
            ..scene(&prims, &transforms, 1)
        };
        renderer
            .render(&cross_tier_scene)
            .expect("cross tier render");
        assert_eq!(
            renderer.last_frame_backdrop_blur_stats(),
            BackdropBlurStats {
                tier_count: 2,
                kawase_pyramid_count: 2,
                composite_count: 4,
            }
        );
        renderer.destroy();
    }

    /// 切换主题时仅上传 4 KiB 颜色查找表即可重绘全帧。
    #[test]
    fn a_theme_switch_recolours_without_re_uploading_instances() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        // 令牌 5 在语义调色板中对应 `PRIMARY`。
        let prims = vec![quad(16.0, 16.0, 96.0, 96.0, 5)];
        let transforms = vec![GpuTransform::IDENTITY];

        let mut theme = unbound_theme::ThemeState::default();
        renderer.write_theme_lut(theme.lut()).unwrap();
        renderer
            .render(&scene(&prims, &transforms, 1))
            .expect("render");
        let light = renderer.read_pixels().expect("readback");
        let centre = (64 * 128 + 64) * 4;

        let outcome = theme.switch(unbound_theme::ThemeKind::Dark);
        assert_eq!(outcome.bytes_uploaded, 4096);
        assert!(
            !outcome.relayout_required,
            "a theme switch must not re-layout"
        );
        assert!(
            !outcome.instance_reupload_required,
            "a theme switch must not re-upload instances"
        );
        renderer.write_theme_lut(theme.lut()).unwrap();

        // 版本号不变：仅颜色查找表发生变化。
        renderer
            .render(&scene(&prims, &transforms, 1))
            .expect("render");
        let dark = renderer.read_pixels().expect("readback");

        let light_px = &light[centre..centre + 4];
        let dark_px = &dark[centre..centre + 4];
        assert_ne!(light_px, dark_px, "the theme switch changed nothing");
        // 回读格式为 BGRA，因此红色通道位于索引 2。
        assert!(
            dark_px[2] > light_px[2] + 20,
            "the dark primary must be lighter in red: {light_px:?} vs {dark_px:?}"
        );
        renderer.destroy();
    }

    /// 曲线通过二次 Bézier 解析距离光栅化而非折线近似。
    #[test]
    fn a_curve_is_rasterised_analytically() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        // 从 (10, 10) 到 (100, 10)、向上拱起至 y = 45 的二次弧线。
        let segment = unbound_vector::QuadSegment::new(
            Vec2::new(10.0, 10.0),
            Vec2::new(50.0, 80.0),
            Vec2::new(100.0, 10.0),
        );
        let instance = unbound_vector::CurveInstance::from_quad(&segment, 4.0);
        let draw = crate::curve::CurveDraw::new([0, 0], &instance, 5, 4.0, 100);
        let prims = vec![draw.primitive];
        let payloads = vec![draw.payload];
        let transforms = vec![draw.transform];
        renderer
            .write_theme(&{
                let mut colors = vec![[0u16; 4]; 512];
                colors[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                colors[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                colors
            })
            .unwrap();

        let mut upload = scene(&prims, &transforms, 1);
        upload.payloads = &payloads;
        renderer.render(&upload).expect("render");
        let pixels = renderer.read_pixels().expect("readback");
        assert_eq!(pixels.len(), 128 * 128 * 4);

        // t = 0.5 时曲线经过 (55, 45)。
        let on_curve = (45 * 128 + 55) * 4;
        // 曲线上方 15 像素处应为空白背景。
        let off_curve = (30 * 128 + 55) * 4;
        assert!(
            pixels[on_curve] > 200,
            "the curve must be lit at its midpoint: {:?}",
            &pixels[on_curve..on_curve + 4]
        );
        assert!(
            pixels[off_curve] < 120,
            "nothing may be drawn above the curve: {:?}",
            &pixels[off_curve..off_curve + 4]
        );
        assert_eq!(renderer.stats.visible, 1);
        renderer.destroy();
    }

    /// 屏幕上绘制一万条长连接线的 GPU 性能预算测试（0.8 ms）。
    #[test]
    fn ten_thousand_cubic_connectors_stay_inside_the_budget() {
        let _guard = crate::device::gpu_test_guard();
        // 一万条连接线需要比默认测试设备更大的瞬态环。
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 512, 512).expect("renderer");
        renderer.enable_timing().expect("timing");

        const CURVES: u32 = 10_000;
        let mut prims = Vec::with_capacity(CURVES as usize);
        let mut payloads = Vec::with_capacity(CURVES as usize);
        let mut transforms = Vec::with_capacity(CURVES as usize);
        for index in 0..CURVES {
            // 分布于超大画布上的长斜向连接线，视口仅覆盖其中一小部分，主要开销在剔除阶段。
            let x = (index % 100) as f32 * 500.0;
            let y = (index / 100) as f32 * 500.0;
            let sag = 40.0 + (index % 17) as f32;
            // 先将三次曲线拆分为二次曲线段，使每段拥有紧凑 OBB。
            let draws = crate::curve::cubic_to_draws(
                Vec2::new(x, y),
                Vec2::new(x + 50.0, y - sag),
                Vec2::new(x + 100.0, y),
                Vec2::new(x + 150.0, y + sag * 0.5),
                0.5,
                2,
                1.5,
                100,
            );
            for draw in draws {
                let mut primitive = draw.primitive;
                primitive.transform_idx = transforms.len() as u32;
                primitive.extra_payload_idx = payloads.len() as u32;
                payloads.push(draw.payload);
                transforms.push(draw.transform);
                prims.push(primitive);
            }
        }
        renderer
            .write_theme(&{
                let mut colors = vec![[0u16; 4]; 512];
                colors[2] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                colors
            })
            .unwrap();

        let mut upload = scene_at(&prims, &transforms, 1, (512.0, 512.0));
        upload.payloads = &payloads;
        // 相机对准画布角落：一万条连接线中仅少数处于屏幕内。
        upload.camera = Camera::canvas([0, 0], [256.0, 256.0], 1.0, 1.0);
        renderer.render(&upload).expect("render");
        renderer.render(&upload).expect("render");
        // GPU 时间戳存在波动：先预热，再取三帧稳态样本中的最佳值与预算比较。
        let mut best_ms = f32::MAX;
        let mut timing = None;
        for _ in 0..3 {
            renderer.render(&upload).expect("render");
            if let Some(sample) = renderer.read_frame_timing().expect("read timing") {
                if sample.total_ms <= best_ms {
                    best_ms = sample.total_ms;
                    timing = Some(sample);
                }
            }
        }
        let timing = timing.expect("timing is enabled");
        let average: f32 =
            prims.iter().map(|p| p.size[0] * p.size[1]).sum::<f32>() / prims.len().max(1) as f32;
        eprintln!(
            "{CURVES} curves -> {} primitives, avg box {average:.1} px², {:.3} ms on the GPU              (cull {:.3}, sort {:.3}, indirect {:.3}, graphics {:.3})",
            prims.len(),
            timing.total_ms,
            timing.cull_ms,
            timing.sort_ms,
            timing.indirect_ms,
            timing.graphics_ms
        );
        // 参考桌面 GPU 设计预算为 0.8 ms；
        // 允许 1.5 倍余量以兼容较慢的测试硬件同时捕获真实性能退化。
        if !renderer.gpu.is_software_rasterizer() {
            const DESIGN_BUDGET_MS: f32 = 0.8;
            const HARDWARE_ALLOWANCE: f32 = 1.5;
            assert!(
                timing.total_ms <= DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE,
                "the curve frame took {:.3} ms, the guard is {:.2} ms (design {:.1} ms)",
                timing.total_ms,
                DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE,
                DESIGN_BUDGET_MS
            );
        }
        renderer.destroy();
    }

    /// 验证字形从真实 Bindless 图集而非 1x1 占位纹理采样。
    #[test]
    fn a_glyph_is_drawn_from_the_real_atlas() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");

        // 在单层图集原点上传一块白色图块。
        let atlases =
            std::sync::Arc::new(crate::atlas::AtlasSet::new(&renderer.gpu, 1).expect("atlas set"));
        let upload = crate::atlas::AtlasUpload {
            kind: crate::atlas::AtlasKind::R8,
            layer: 0,
            x: 0,
            y: 0,
            width: 32,
            height: 32,
            data: vec![255u8; 32 * 32],
        };
        atlases.upload(&renderer.gpu, &upload).expect("upload");
        // 验证像素已实际落地到 GPU 图集。
        let readback = atlases
            .read_layer(&renderer.gpu, crate::atlas::AtlasKind::R8, 0, 0, 0, 4, 4)
            .expect("readback");
        assert!(
            readback.iter().all(|b| *b == 255),
            "the atlas layer must contain the uploaded texels: {readback:?}"
        );
        renderer.install_atlases(atlases).expect("install");

        // 覆盖目标中心的字形图元；载荷携带图集 UV 范围，`border_or_tex` 指定图集图层。
        let prim = crate::data::GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [32.0, 32.0],
            size: [64.0, 64.0],
            prim_type_and_flags: crate::data::GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Glyph,
                crate::data::BlendMode::Normal,
                crate::data::SubElement::Content as u16,
            ),
            fill_token_or_uv: 5,
            // 着色器从 `border_or_tex` 读取图集图层。
            border_token_or_tex: 0,
            extra_payload_idx: 0, // `CLIP_NONE` 为 `u32::MAX` 而非 0，默认值 0 会指向不存在的裁剪节点并误剔除字形。
            clip_idx: crate::data::CLIP_NONE,
            // 必须显式设置不透明度：默认值为 0，零不透明度图元会在进入片元着色器前被剔除。
            z_and_opacity: crate::data::GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            ..Default::default()
        };
        let mut payload = crate::data::GpuPayload::default();
        // UV 范围指向 2048x2048 页内原点处的 32x32 纹素图块，即 `[0, 32/2048]`。
        let extent = 32.0 / crate::atlas::PAGE_SIZE as f32;
        payload.p0 = [0.0, 0.0];
        payload.p1 = [extent, extent];

        // 参考矩形位于左半侧，字形位于右半侧。
        let reference = quad(16.0, 16.0, 48.0, 96.0, 5);
        let prims = vec![reference, prim];
        let payloads = vec![payload];
        let transforms = vec![GpuTransform::IDENTITY];
        let mut upload = scene(&prims, &transforms, 1);
        upload.payloads = &payloads;

        renderer
            .write_theme(&{
                let mut colors = vec![[0u16; 4]; 512];
                colors[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                colors[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                colors
            })
            .unwrap();

        renderer.render(&upload).expect("render");
        let pixels = renderer.read_pixels().expect("readback");

        // 参考矩形（左半侧）必须被点亮。
        let reference_px = (64 * 128 + 40) * 4;
        // 字形中心必须被点亮。
        let centre = (64 * 128 + 64) * 4;
        assert!(
            pixels[reference_px] > 200,
            "the reference quad must be lit: {:?}",
            &pixels[reference_px..reference_px + 4]
        );
        assert!(
            pixels[centre] > 200,
            "the glyph must be drawn from the atlas: {:?}",
            &pixels[centre..centre + 4]
        );
        // 两个图元上方的像素必须保持暗色。
        let outside = (4 * 128 + 100) * 4;
        // 清屏色在线性空间为 0.07，经 sRGB 编码后约 80；被点亮的像素远高于此值。
        assert!(
            pixels[outside] < 120,
            "nothing may be drawn above the glyph: {:?}",
            &pixels[outside..outside + 4]
        );
        renderer.destroy();
    }

    /// 验证图集页在帧初 `record_pending_uploads` 触发阶梯扩容（512→1024）递增
    /// `binding_generation` 后，当帧描述符绑定立即同步至新代次且采样新页像素而非旧页。
    #[test]
    fn atlas_tiered_expansion_syncs_descriptor_binding_same_frame() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");

        let atlases =
            std::sync::Arc::new(crate::atlas::AtlasSet::new(&renderer.gpu, 1).expect("atlas set"));
        // 仅在原点上传 32×32 白色块以懒分配 512×512 第 0 页，右半区保持全零。
        let init_upload = crate::atlas::AtlasUpload {
            kind: crate::atlas::AtlasKind::R8,
            layer: 0,
            x: 0,
            y: 0,
            width: 32,
            height: 32,
            data: vec![255u8; 32 * 32],
        };
        atlases
            .upload(&renderer.gpu, &init_upload)
            .expect("init upload");
        assert_eq!(atlases.page_size(crate::atlas::AtlasKind::R8, 0), Some(512));
        renderer
            .install_atlases(std::sync::Arc::clone(&atlases))
            .expect("install");

        renderer
            .write_theme(&{
                let mut colors = vec![[0u16; 4]; 512];
                colors[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                colors[5] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
                colors
            })
            .expect("theme");

        // 先渲染一帧使管线绑定代次与初始 512×512 页对齐。
        let empty_transforms = vec![GpuTransform::IDENTITY];
        let empty_scene = scene(&[], &empty_transforms, 0);
        renderer.render(&empty_scene).expect("warmup render");
        let gen_before = atlases.binding_generation();
        assert_eq!(renderer.pipelines.synced_atlas_generation(), gen_before);

        // 异步排入超出 512 边界的 32×32 白色块，强制扩容延后至本帧 `record_pending_uploads`。
        let expand_upload = crate::atlas::AtlasUpload {
            kind: crate::atlas::AtlasKind::R8,
            layer: 0,
            x: 512,
            y: 0,
            width: 32,
            height: 32,
            data: vec![255u8; 32 * 32],
        };
        atlases
            .enqueue_upload_batch(&renderer.gpu, &[expand_upload])
            .expect("enqueue expand upload");
        assert_eq!(
            atlases.page_size(crate::atlas::AtlasKind::R8, 0),
            Some(512),
            "expansion must stay deferred until record_pending_uploads"
        );
        assert_eq!(atlases.binding_generation(), gen_before);

        // 构造采样新页 (512, 0)..(544, 32) 的字形；若误采样旧 512×512 页，该归一化 UV 区域全为 0。
        let prim = crate::data::GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [32.0, 32.0],
            size: [64.0, 64.0],
            prim_type_and_flags: crate::data::GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Glyph,
                crate::data::BlendMode::Normal,
                crate::data::SubElement::Content as u16,
            ),
            fill_token_or_uv: 5,
            border_token_or_tex: 0,
            extra_payload_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            z_and_opacity: crate::data::GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            ..Default::default()
        };
        let payload = crate::data::GpuPayload {
            p0: [512.0 / 1024.0, 0.0],
            p1: [544.0 / 1024.0, 32.0 / 1024.0],
            ..Default::default()
        };

        let prims = vec![prim];
        let payloads = vec![payload];
        let transforms = vec![GpuTransform::IDENTITY];
        let mut expand_scene = scene(&prims, &transforms, 1);
        expand_scene.payloads = &payloads;

        renderer
            .render(&expand_scene)
            .expect("render expanded frame");

        assert_eq!(
            atlases.page_size(crate::atlas::AtlasKind::R8, 0),
            Some(1024)
        );
        let gen_after = atlases.binding_generation();
        assert!(
            gen_after > gen_before,
            "binding_generation must advance on expansion"
        );
        assert_eq!(
            renderer.pipelines.synced_atlas_generation(),
            gen_after,
            "pipeline descriptor bindings must sync in the same frame after upload expansion"
        );

        let pixels = renderer.read_pixels().expect("readback");
        let centre = (64 * 128 + 64) * 4;
        assert!(
            pixels[centre] > 200,
            "expanded glyph must sample from the new 1024x1024 page in the same frame: {:?}",
            &pixels[centre..centre + 4]
        );
        renderer.destroy();
    }

    /// 验证带边框圆角矩形内部保持填充色、外环保持边框色。
    #[test]
    fn a_bordered_rectangle_keeps_its_fill_colour() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");

        // 令牌 2 为白色，令牌 1 为半透明黑色。
        let mut theme = vec![[0u16; 4]; 512];
        // 使用不透明边框以清晰区分外环与内部填充。
        theme[1] = unbound_math::Color::from_srgb8(0, 0, 0, 255).to_rgba16f();
        theme[2] = unbound_math::Color::from_srgb8(255, 255, 255, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        // 左侧：无边框；右侧：4 px 边框。
        let plain = crate::data::GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [8.0, 8.0],
            size: [48.0, 48.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: 2,
            border_token_or_tex: 1,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                crate::data::SubElement::Background as u16,
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            extra_payload_idx: 0,
        };
        let bordered = crate::data::GpuPrimitiveInstance {
            local_pos: [72.0, 8.0],
            size: [48.0, 48.0],
            border_width: unbound_math::f16::f32_to_f16(4.0),
            ..plain
        };
        let prims = vec![plain, bordered];
        let transforms = vec![GpuTransform::IDENTITY];

        renderer
            .render(&scene(&prims, &transforms, 1))
            .expect("render");
        let pixels = renderer.read_pixels().expect("readback");

        // 普通矩形的内部区域。
        let plain_px = (32 * 128 + 32) * 4;
        assert!(
            pixels[plain_px] > 200,
            "the plain rectangle must be white: {:?}",
            &pixels[plain_px..plain_px + 4]
        );
        // 带边框矩形的内部：仍显示填充色。
        let bordered_px = (32 * 128 + 96) * 4;
        assert!(
            pixels[bordered_px] > 200,
            "the bordered rectangle must keep its fill: {:?}",
            &pixels[bordered_px..bordered_px + 4]
        );
        // 带边框矩形的外环区域：应为边框色（采样外环中点 x = 74）。
        for x in 72..76usize {
            let ring_px = (32 * 128 + x) * 4;
            assert!(
                pixels[ring_px] < 120,
                "the border ring at x = {x} must use the border token: {:?}",
                &pixels[ring_px..ring_px + 4]
            );
        }
        // 紧贴边框内侧恢复为填充色。
        let inner_edge_px = (32 * 128 + 76) * 4;
        assert!(
            pixels[inner_edge_px] > 200,
            "the fill must resume right after the ring: {:?}",
            &pixels[inner_edge_px..inner_edge_px + 4]
        );
        renderer.destroy();
    }

    /// 验证窗口化借用附件路径与离屏渲染路径逐字节输出一致。
    #[test]
    fn the_borrowed_attachment_path_matches_the_offscreen_path() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 256, 256).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        theme[1] = unbound_math::Color::from_srgb8(20, 20, 30, 255).to_rgba16f();
        theme[2] = unbound_math::Color::from_srgb8(52, 100, 220, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        let background = quad(0.0, 0.0, 256.0, 256.0, 1);
        let mut rounded = quad(60.0, 60.0, 120.0, 64.0, 2);
        rounded.corner_radii = unbound_math::f16::pack_radii([12.0; 4]);
        rounded.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(2000, 1.0);
        let transforms = vec![GpuTransform::IDENTITY];
        let prims = [background, rounded];

        // 参考基准：渲染器自有的离屏目标。
        renderer
            .render(&scene_at(&prims, &transforms, 1, (256.0, 256.0)))
            .expect("render");
        let reference = renderer.read_pixels().expect("readback");

        // 具备交换链图像相同用途标志的借用附件。
        let (image, memory, view) = borrowed_attachment(&renderer, 256, 256);
        renderer
            .render_to_view(
                &scene_at(&prims, &transforms, 2, (256.0, 256.0)),
                image,
                view,
                256,
                256,
                // 测试中无呈现引擎：图像已归本测试所有，无需等待信号量。
                vk::Semaphore::null(),
            )
            .expect("render");
        let borrowed = read_back(&mut renderer, image, 256, 256).expect("readback");

        assert_eq!(
            borrowed.len(),
            reference.len(),
            "the borrowed path must produce a full frame"
        );
        assert_eq!(
            borrowed, reference,
            "the windowed path must draw the same picture as the offscreen path"
        );

        // 防止“两者皆空”通过上方比对；回读为 BGRA，RGB(52, 100, 220) 对应蓝色通道在前。
        let lit = borrowed
            .chunks(4)
            .filter(|pixel| pixel[0] > 180 && pixel[2] < 120)
            .count();
        assert!(
            lit > 1000,
            "the borrowed frame must actually contain the rectangle: {lit} pixels"
        );

        // SAFETY: 图像、视图与内存均归本测试所有。
        unsafe {
            renderer.gpu.device.destroy_image_view(view, None);
            renderer.gpu.device.destroy_image(image, None);
            renderer.gpu.device.free_memory(memory, None);
        }
        renderer.destroy();
    }

    /// 创建行为与交换链图像一致的颜色附件。
    fn borrowed_attachment(
        renderer: &Renderer,
        width: u32,
        height: u32,
    ) -> (vk::Image, vk::DeviceMemory, vk::ImageView) {
        // SAFETY: 图像所有权移交调用方并由其销毁。
        unsafe {
            RenderTarget::create_image(
                &renderer.gpu,
                width,
                height,
                COLOR_FORMAT,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
                false,
            )
            .expect("borrowed attachment")
        }
    }

    /// 将任意颜色图像拷贝到渲染器暂存缓冲区。
    fn read_back(
        renderer: &mut Renderer,
        image: vk::Image,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, GpuError> {
        let size = u64::from(width) * u64::from(height) * 4;
        // 暂存缓冲区大小固定，禁止超出映射范围拷贝。
        if size > renderer.staging.size {
            return Err(GpuError::Allocation(format!(
                "readback of {width}x{height} needs {size} bytes, the staging buffer holds {}",
                renderer.staging.size
            )));
        }
        let device = &renderer.gpu.device;
        // SAFETY: `wait_idle` 后 GPU 已空闲，拷贝无数据竞争。
        unsafe {
            renderer.gpu.wait_idle();
            let barrier = [image_barrier(
                image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                vk::PipelineStageFlags2::COPY,
                vk::AccessFlags2::TRANSFER_READ,
                false,
            )];
            let cmd = renderer.gpu.begin_single_time()?;
            device.cmd_pipeline_barrier2(
                *cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barrier),
            );
            device.cmd_copy_image_to_buffer(
                *cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                renderer.staging.raw,
                &[vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(width)
                    .buffer_image_height(height)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width,
                        height,
                        depth: 1,
                    })],
            );
            renderer.gpu.end_single_time(cmd)?;
            let mut out = vec![0u8; size as usize];
            core::ptr::copy_nonoverlapping(
                renderer.staging.mapped,
                out.as_mut_ptr(),
                size as usize,
            );
            Ok(out)
        }
    }

    /// 验证圆角矩形从边到边完整填充，内部采样网格均呈现填充色。
    #[test]
    fn a_rounded_rectangle_is_filled_edge_to_edge() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 256, 256).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        theme[1] = unbound_math::Color::from_srgb8(20, 20, 30, 255).to_rgba16f();
        theme[2] = unbound_math::Color::from_srgb8(52, 100, 220, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        // 背景铺满整个目标；圆角矩形叠放在上方。
        let background = quad(0.0, 0.0, 256.0, 256.0, 1);
        let mut rounded = quad(60.0, 60.0, 120.0, 64.0, 2);
        rounded.corner_radii = unbound_math::f16::pack_radii([12.0; 4]);
        // 反向 Z：更大的深度值更近且后绘制，故矩形深度大于背景。
        rounded.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(2000, 1.0);
        let transforms = vec![GpuTransform::IDENTITY];

        renderer
            .render(&scene_at(
                &[background, rounded],
                &transforms,
                1,
                (256.0, 256.0),
            ))
            .expect("render");
        let pixels = renderer.read_pixels().expect("readback");

        // 矩形内部所有采样点（避开圆角）均必须为填充色。
        let mut wrong = 0;
        let mut first_wrong = None;
        for y in 70..115u32 {
            for x in 70..170u32 {
                let idx = ((y * 256 + x) * 4) as usize;
                let pixel = &pixels[idx..idx + 4];
                // 回读格式为 BGRA：蓝色通道在前。
                if pixel[0] < 180 || pixel[2] > 120 {
                    wrong += 1;
                    first_wrong.get_or_insert((x, y, pixel.to_vec()));
                }
            }
        }
        assert_eq!(
            wrong, 0,
            "{wrong} pixels inside the rectangle are not the fill colour; \
             first offender {first_wrong:?}"
        );
        renderer.destroy();
    }

    /// 屏幕上 10 万个带阴影圆角画布节点必须合并为不超过 4 次 `vkCmdDrawIndirectCount` 调用。
    #[test]
    fn a_hundred_thousand_primitives_need_at_most_four_draw_calls() {
        let _guard = crate::device::gpu_test_guard();
        // 首次上传需在单个环槽位内暂存 10 万 × 64B 图元，故调大瞬态环容量。
        let Some(gpu) = crate::device::try_headless_gpu(32 << 20, 16 << 20) else {
            return;
        };
        const COUNT: u32 = 99_840; // 320 x 312 网格
        let mut renderer = Renderer::new(gpu, 512, 512).expect("renderer");
        // 320 x 312 个 1.6 px 单元恰好铺满 512 x 512 视口。
        let prims: Vec<_> = (0..COUNT)
            .map(|i| {
                let x = (i % 320) as f32 * 1.6;
                let y = (i / 320) as f32 * 1.64;
                quad(x, y, 2.0, 2.0, 2)
            })
            .collect();
        let transforms = vec![GpuTransform::IDENTITY];

        // 相机须覆盖整个网格，否则剔除 Pass 会合理丢弃视口外图元。
        renderer.enable_timing().expect("timing");
        let stats = renderer
            .render(&scene_at(&prims, &transforms, 1, (512.0, 512.0)))
            .expect("render");
        assert_eq!(stats.submitted, COUNT);

        // 后续帧场景完全不变，进入零上传稳态；取三帧稳态样本的最佳耗时与预算对比。
        let mut best_ms = f32::MAX;
        let mut timing = None;
        for _ in 0..3 {
            renderer
                .render(&scene_at(&prims, &transforms, 1, (512.0, 512.0)))
                .expect("render");
            if let Some(sample) = renderer.read_frame_timing().expect("read timing") {
                if sample.total_ms <= best_ms {
                    best_ms = sample.total_ms;
                    timing = Some(sample);
                }
            }
        }
        let timing = timing.expect("timing is enabled");
        eprintln!(
            "100k primitives: {:.3} ms total (cull {:.3}, sort {:.3}, indirect {:.3}, graphics {:.3})",
            timing.total_ms, timing.cull_ms, timing.sort_ms, timing.indirect_ms, timing.graphics_ms
        );

        let pixels = renderer.read_pixels().expect("readback");
        assert_eq!(pixels.len(), 512 * 512 * 4);
        assert!(
            renderer.stats.visible > COUNT - 1000,
            "culling dropped too many: {} of {COUNT}",
            renderer.stats.visible
        );
        // 10 万节点参考 GPU 预算为 1.5 ms 且 MDI 批次数 <= 4；
        // 允许 1.5 倍硬件余量。
        if !renderer.gpu.is_software_rasterizer() {
            const DESIGN_BUDGET_MS: f32 = 1.5;
            const HARDWARE_ALLOWANCE: f32 = 1.5;
            assert!(
                timing.total_ms <= DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE,
                "the frame took {:.3} ms, the guard is {:.2} ms (design {:.1} ms)",
                timing.total_ms,
                DESIGN_BUDGET_MS * HARDWARE_ALLOWANCE,
                DESIGN_BUDGET_MS
            );
        }
        assert!(
            renderer.stats.draw_calls <= 4,
            "MDI collapsed {} primitives into {} draw calls",
            renderer.stats.visible,
            renderer.stats.draw_calls
        );

        // 第二帧版本号相同：持久化池上传必须为 0 字节。
        let again = renderer
            .render(&scene(&prims, &transforms, 1))
            .expect("render");
        assert_eq!(again.bytes_uploaded, 0);
        renderer.destroy();
    }

    #[test]
    fn camera_only_frame_uploads_nothing() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let prims: Vec<_> = (0..64)
            .map(|i| quad((i % 8) as f32 * 8.0, (i / 8) as f32 * 8.0, 6.0, 6.0, 2))
            .collect();
        let transforms = vec![GpuTransform::IDENTITY];

        let first = renderer
            .render(&scene_at(&prims, &transforms, 1, (64.0, 64.0)))
            .unwrap();
        assert!(first.bytes_uploaded > 0, "first frame uploads the pool");

        // 同一版本号仅移动相机：上传字节数必须为零。
        let mut moved = scene_at(&prims, &transforms, 1, (64.0, 64.0));
        moved.camera = Camera::canvas([0, 0], [32.0, 32.0], 1.5, 1.0);
        let second = renderer.render(&moved).unwrap();
        assert_eq!(second.bytes_uploaded, 0, "camera pan must be free");
        assert_eq!(second.patches, 0);
        renderer.destroy();
    }

    #[test]
    fn offscreen_viewport_culls_everything_outside() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        // 深色背景使“已剔除”状态一目了然。
        renderer
            .write_theme(&{
                let mut colors = vec![[0u16; 4]; 512];
                colors[2] = unbound_math::Color::from_srgb8(18, 18, 20, 255).to_rgba16f();
                colors
            })
            .unwrap();
        let prims = vec![quad(10_000.0, 10_000.0, 10.0, 10.0, 2)];
        let transforms = vec![GpuTransform::IDENTITY];
        renderer
            .render(&scene_at(&prims, &transforms, 1, (64.0, 64.0)))
            .unwrap();
        // 剔除着色器拒绝该图元；绘制命令数降至零。
        assert_eq!(renderer.stats.submitted, 1);
        let pixels = renderer.read_pixels().unwrap();
        let idx = (32 * 64 + 32) * 4;
        // 仅剩清屏色：图元在光栅化前已被剔除。
        assert!(
            (10..=30).contains(&pixels[idx]),
            "culled primitive painted: {:?}",
            &pixels[idx..idx + 4]
        );
        assert_eq!(renderer.stats.visible, 0, "culling must report 0 visible");
        renderer.destroy();
    }

    /// 校验托管外部 RGBA8 纹理描述的尺寸、字节长度、溢出保护与 sRGB 格式映射。
    /// 验证外部纹理槽位边界（48..304）与 256 槽耗尽后的复用契约。
    #[test]
    fn external_slot_bounds_and_exhaustion_match_managed_contract() {
        let mut slots = ExternalTextureSlots::default();
        assert!(!ExternalTextureSlots::owns(0));
        assert!(!ExternalTextureSlots::owns(
            crate::pipeline::EXTERNAL_TEXTURE_BASE - 1
        ));
        assert!(ExternalTextureSlots::owns(
            crate::pipeline::EXTERNAL_TEXTURE_BASE
        ));
        assert!(ExternalTextureSlots::owns(
            crate::pipeline::MAX_RGBA_BINDLESS_SLOTS - 1
        ));
        assert!(!ExternalTextureSlots::owns(
            crate::pipeline::MAX_RGBA_BINDLESS_SLOTS
        ));

        let mut allocated = Vec::new();
        while let Some(slot) = slots.allocate() {
            assert!(ExternalTextureSlots::owns(slot));
            allocated.push(slot);
        }
        assert_eq!(
            allocated.len(),
            crate::pipeline::EXTERNAL_TEXTURE_SLOTS as usize
        );
        assert_eq!(slots.allocate(), None);

        let reused_target = allocated[17];
        assert!(slots.release(reused_target));
        assert_eq!(slots.allocate(), Some(reused_target));
    }

    /// 验证延迟销毁队列严格按 `frames_in_flight` 代次推进并在到期前保留对象。
    #[test]
    /// 验证主题 LUT 环形槽按 `frames_in_flight` 分配互不重叠的物理地址且代次同步无串色。
    fn theme_lut_ring_slots_are_isolated_across_frames_in_flight() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let frames = gpu.frames_in_flight().max(1) as usize;
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        if frames >= 2 {
            let addr0 = renderer.theme_lut_address_for_slot(0);
            let addr1 = renderer.theme_lut_address_for_slot(1);
            assert!(
                addr1 >= addr0 + 4096,
                "LUT ring slots must be separated by at least 4096 bytes: addr0={addr0}, addr1={addr1}"
            );
            assert_eq!(
                renderer.theme_lut_address_for_slot(frames),
                addr0,
                "LUT ring slot addressing must wrap around frames_in_flight"
            );
        }

        // 连续多帧逐帧写入不同主题颜色，验证清屏色与渲染读回均与当帧主题一致。
        let mut theme = unbound_theme::ThemeState::default();
        let kinds = [
            unbound_theme::ThemeKind::Light,
            unbound_theme::ThemeKind::Dark,
            unbound_theme::ThemeKind::Light,
        ];
        for (idx, kind) in kinds.iter().enumerate() {
            if idx > 0 {
                theme.switch(*kind);
            }
            renderer.write_theme_lut(theme.lut()).expect("write lut");
            renderer
                .render(&scene(&[], &[], (idx + 1) as u64))
                .expect("render frame");
            let expected_surface = theme.lut().color(unbound_theme::Token::SURFACE);
            assert!((renderer.surface_color[0] - expected_surface.r).abs() < 1e-2);
            assert!((renderer.surface_color[1] - expected_surface.g).abs() < 1e-2);
            assert!((renderer.surface_color[2] - expected_surface.b).abs() < 1e-2);
        }
    }

    #[test]
    fn transient_ring_growth_computes_power_of_two_slots_and_enforces_cap() {
        // 典型大文本/密集图元场景：当前槽位 2 MiB，单帧需要 5,959,008 B，应扩容至每槽位 8 MiB（总计 16 MiB）。
        let total = compute_grown_ring_total_bytes(2 << 20, 5_959_008, 2)
            .expect("5.96 MiB upload must fit within 256 MiB ceiling");
        assert_eq!(total, 16 << 20);
        let ring = TransientRing::new(total, 2);
        assert_eq!(ring.slot_capacity(), 8 << 20);
        assert!(ring.slot_capacity() as usize >= 5_959_008);

        // 超过安全总上限（256 MiB / 2 = 128 MiB 单槽位）时必须拒绝并返回 None。
        assert_eq!(
            compute_grown_ring_total_bytes(2 << 20, (128 << 20) + 1, 2),
            None
        );
        assert_eq!(compute_grown_ring_total_bytes(2 << 20, 1024, 0), None);
    }

    /// 验证 `Renderer::new_shared` 可基于同一 `Arc<Gpu>` 创建多个独立渲染器并互不干扰地渲染与销毁。
    #[test]
    fn shared_gpu_supports_multiple_independent_renderers() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut first = Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("first renderer");
        let mut second =
            Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("second renderer");
        assert!(Arc::ptr_eq(&first.shared_gpu(), &second.shared_gpu()));
        assert!(Arc::ptr_eq(&first.shared_gpu(), &shared));

        first.render(&scene(&[], &[], 1)).expect("first render");
        second.render(&scene(&[], &[], 1)).expect("second render");

        // 销毁首个渲染器不得破坏共享设备，第二个渲染器必须继续正常渲染。
        first.destroy();
        second
            .render(&scene(&[], &[], 2))
            .expect("second render after first destroy");
        second.destroy();
        drop(shared);
    }

    /// 验证托管外部 RGBA8 纹理的上传、原地更新、参数校验与按 `frames_in_flight` 延迟回收全流程。
    #[test]
    fn managed_external_rgba8_lifecycle_uploads_updates_and_defers_destroy() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let frames_in_flight = gpu.frames_in_flight();
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");

        // 非法参数检查。
        assert!(matches!(
            renderer.upload_external_rgba8(ManagedExternalTextureDesc::new(0, 4, false), &[]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            renderer
                .upload_external_rgba8(ManagedExternalTextureDesc::new(2, 2, false), &[0u8; 12]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            renderer.update_external_rgba8(0, &[0u8; 16]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            renderer.update_external_rgba8(crate::pipeline::EXTERNAL_TEXTURE_BASE, &[0u8; 16]),
            Err(GpuError::InvalidArgument(_))
        ));
        assert!(matches!(
            renderer.destroy_external_texture(crate::pipeline::EXTERNAL_TEXTURE_BASE),
            Err(GpuError::InvalidArgument(_))
        ));

        // 正常上传与原地更新。
        let desc = ManagedExternalTextureDesc::new(4, 4, true);
        let initial = vec![255u8; 4 * 4 * 4];
        let slot = renderer
            .upload_external_rgba8(desc, &initial)
            .expect("upload external rgba8");
        assert!(ExternalTextureSlots::owns(slot));
        assert_eq!(renderer.managed_external_texture_desc(slot), Some(desc));
        assert_eq!(renderer.external_texture_count(), 1);

        // 更新字节数不匹配时拒绝。
        assert!(matches!(
            renderer.update_external_rgba8(slot, &[0u8; 8]),
            Err(GpuError::InvalidArgument(_))
        ));

        let updated = vec![128u8; 4 * 4 * 4];
        renderer
            .update_external_rgba8(slot, &updated)
            .expect("update external rgba8");

        // 先提交一帧，再释放外部纹理：槽位与底层对象一并进入延迟销毁队列，围栏退役前不提前归还槽位。
        renderer.render(&scene(&[], &[], 1)).expect("frame 0");
        renderer
            .destroy_external_texture(slot)
            .expect("destroy external texture");
        assert_eq!(renderer.managed_external_texture_desc(slot), None);
        assert_eq!(renderer.external_texture_count(), 1);
        assert_eq!(renderer.pending_external_texture_destroys(), 1);

        // 经过 frames_in_flight 帧提交后延迟队列应自动排空并归还槽位。
        for step in 0..frames_in_flight {
            renderer
                .render(&scene(&[], &[], u64::from(step) + 2))
                .expect("advance frame");
        }
        assert_eq!(renderer.pending_external_texture_destroys(), 0);
        assert_eq!(renderer.external_texture_count(), 0);
        renderer.destroy();
    }

    #[test]
    fn frame_buffer_slices_isolate_all_buffers_for_double_buffering() {
        let slices = FrameBufferSlices::new(2, 4096, 16, MAX_DRAW_RUNS, 256, 128);
        assert_eq!(slices.frame_count, 2);

        // 槽位 0 与槽位 1 的所有缓冲偏移严格互不重叠，且满足 256B 存储对齐。
        assert_eq!(slices.keys_offset(0), 0);
        assert!(slices.keys_offset(1) >= 4096 * 8);
        assert_eq!(slices.keys_offset(1) % 256, 0);
        assert_eq!(slices.total_keys(), slices.keys_stride * 2);

        assert_eq!(slices.idx_offset(0), 0);
        assert!(slices.idx_offset(1) >= 4096 * 4);
        assert_eq!(slices.idx_offset(1) % 256, 0);

        assert_eq!(slices.sort_scratch_offset(0), 0);
        assert!(slices.sort_scratch_offset(1) >= 16 * u64::from(RADIX_BLOCK) * 8);
        assert_eq!(slices.sort_scratch_offset(1) % 256, 0);

        assert_eq!(slices.commands_offset(0), 0);
        assert!(slices.commands_offset(1) >= u64::from(MAX_DRAW_RUNS) * 16);
        assert_eq!(slices.commands_offset(1) % 256, 0);

        assert_eq!(slices.counters_offset(0), 0);
        assert!(slices.counters_offset(1) >= 64);
        assert_eq!(slices.counters_offset(1) % 256, 0);

        assert_eq!(slices.patches_offset(0), 0);
        assert!(slices.patches_offset(1) >= 64 * 1024 * 16);
        assert_eq!(slices.patches_offset(1) % 256, 0);

        // 槽位索引按帧数回环。
        assert_eq!(slices.patches_offset(2), slices.patches_offset(0));
        assert_eq!(slices.counters_offset(3), slices.counters_offset(1));

        // 同一帧槽位下不同 Pass 拥有互不重叠且满足对齐的独立计数器切片。
        assert_eq!(slices.counters_pass_offset(0, 0), slices.counters_offset(0));
        assert!(slices.counters_pass_offset(0, 1) >= slices.counters_pass_offset(0, 0) + 64);
        assert_eq!(slices.counters_pass_offset(0, 1) % 256, 0);
        assert!(
            slices.counters_pass_offset(0, MAX_PASSES_PER_FRAME - 1) < slices.counters_offset(1)
        );
        assert_eq!(
            slices.counters_pass_offset(0, MAX_PASSES_PER_FRAME + 4),
            slices.counters_pass_offset(0, MAX_PASSES_PER_FRAME - 1)
        );
    }

    /// ADR-0069 验收：单轮高精度 Dual-Kawase 应用内亚克力必须保留局部透色光晕，
    /// 不得将紧贴弹窗后方的亮色图标过度糊成整窗均匀灰汤，且计算调度次数受控。
    #[test]
    fn in_app_acrylic_preserves_local_color_bleed_and_limits_dispatches() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let (w, h) = (256u32, 128u32);
        let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        // 令牌 2：深色背景 #1C1C1C；令牌 5：亮黄色文件夹 #F5C542。
        theme[2] = unbound_math::Color::from_srgb8(28, 28, 28, 255).to_rgba16f();
        theme[5] = unbound_math::Color::from_srgb8(245, 197, 66, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        let prims = vec![
            quad(0.0, 0.0, w as f32, h as f32, 2),
            quad(16.0, 16.0, 88.0, 96.0, 5),
        ];
        let transforms = vec![GpuTransform::IDENTITY];
        let tint_srgb = 44.0 / 255.0;
        let backdrops = [BackdropRequest {
            rect: [24.0, 12.0, 208.0, 104.0],
            radius: 20.0,
            corner_radii: [8.0; 4],
            layer_key_prefix: (PassLayer::Overlay as u64) << 56,
            split_z: 0,
            tint_color: [tint_srgb, tint_srgb, tint_srgb, 0.18],
            luminosity_opacity: 0.74,
            noise_opacity: 0.016,
            saturation: 1.25,
            corner_n: unbound_math::corner::CORNER_N_ROUND,
            fade_opacity: 1.0,
        }];
        let mut baseline_upload = scene(&prims, &transforms, 1);
        baseline_upload.camera = Camera::ui((w as f32, h as f32), 1.0);
        let baseline_stats = renderer.render(&baseline_upload).expect("baseline render");

        let mut upload = scene(&prims, &transforms, 1);
        upload.camera = Camera::ui((w as f32, h as f32), 1.0);
        upload.backdrops = &backdrops;

        let stats = renderer.render(&upload).expect("acrylic render");
        let pixels = renderer.read_pixels().expect("acrylic readback");

        // `RenderTarget` 为 `B8G8R8A8_SRGB`，回读字节序为 `[b, g, r, a]`，转换为 `[r, g, b, a]` 断言。
        let px = |x: u32, y: u32| -> [u8; 4] {
            let idx = ((y * w + x) * 4) as usize;
            [
                pixels[idx + 2],
                pixels[idx + 1],
                pixels[idx],
                pixels[idx + 3],
            ]
        };
        // 黄色图标正上方 (60, 64) 应透出明显暖色光晕；远离图标的深色区 (196, 64) 应保持中性暗色。
        let over_yellow = px(60, 64);
        let over_dark = px(196, 64);
        assert!(
            over_yellow[0] > over_dark[0].saturating_add(15),
            "yellow glow must remain localized over icon: over_yellow={over_yellow:?}, over_dark={over_dark:?}"
        );
        assert!(
            over_yellow[0] > over_yellow[2].saturating_add(15),
            "yellow hue must survive luminosity blend: over_yellow={over_yellow:?}"
        );
        assert!(
            (i16::from(over_dark[0]) - i16::from(over_dark[2])).abs() <= 8,
            "far dark region must stay neutral without full-screen bleed: over_dark={over_dark:?}"
        );
        // 单轮 4 级金字塔新增模糊 dispatch 严格等于 8（远低于旧 3 轮 18 次模糊）。
        let blur_dispatches = stats
            .compute_dispatches
            .saturating_sub(baseline_stats.compute_dispatches);
        assert!(
            (6..=10).contains(&blur_dispatches),
            "single-round pyramid must keep blur compute dispatches bounded: blur_dispatches={blur_dispatches}, total={}, baseline={}",
            stats.compute_dispatches,
            baseline_stats.compute_dispatches
        );
        renderer.destroy();
    }

    /// ADR-0069 验收：深色微渐变经过 `R16G16B16A16_SFLOAT` 模糊后应保持单调可分辨阶梯，
    /// 不得因 8-bit 线性量化而塌陷成同一亮度块。
    #[test]
    fn in_app_acrylic_dark_gradient_avoids_8bit_linear_quantization_collapse() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let (w, h) = (256u32, 64u32);
        let mut renderer = Renderer::new(gpu, w, h).expect("renderer");
        let mut theme = vec![[0u16; 4]; 512];
        theme[2] = unbound_math::Color::from_srgb8(18, 18, 18, 255).to_rgba16f();
        theme[5] = unbound_math::Color::from_srgb8(42, 42, 42, 255).to_rgba16f();
        theme[6] = unbound_math::Color::from_srgb8(72, 72, 72, 255).to_rgba16f();
        renderer.write_theme(&theme).unwrap();

        let prims = vec![
            quad(0.0, 0.0, 86.0, h as f32, 2),
            quad(86.0, 0.0, 84.0, h as f32, 5),
            quad(170.0, 0.0, 86.0, h as f32, 6),
        ];
        let transforms = vec![GpuTransform::IDENTITY];
        let backdrops = [BackdropRequest {
            rect: [0.0, 0.0, w as f32, h as f32],
            radius: 12.0,
            corner_radii: [0.0; 4],
            layer_key_prefix: (PassLayer::Overlay as u64) << 56,
            split_z: 0,
            ..Default::default()
        }];
        let mut upload = scene(&prims, &transforms, 1);
        upload.camera = Camera::ui((w as f32, h as f32), 1.0);
        upload.backdrops = &backdrops;

        renderer.render(&upload).expect("dark gradient render");
        let pixels = renderer.read_pixels().expect("dark gradient readback");
        let luma_at = |x: u32| -> u8 {
            let idx = ((32 * w + x) * 4) as usize;
            pixels[idx]
        };
        let left = luma_at(32);
        let mid = luma_at(128);
        let right = luma_at(224);
        assert!(
            left < mid && mid < right,
            "dark bands must stay strictly ordered in rgba16f blur: left={left}, mid={mid}, right={right}"
        );
        renderer.destroy();
    }

    /// 供无头 Vulkan 单测使用的最小 3D 视口 Pass（依赖 Dynamic Rendering 清屏并计数回调次数）。
    #[derive(Debug)]
    struct TestClearViewportPass {
        id: ViewportId,
        calls: Arc<std::sync::atomic::AtomicU32>,
    }

    impl CustomViewportPass for TestClearViewportPass {
        fn viewport_id(&self) -> ViewportId {
            self.id
        }

        fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {
            self.calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// 构造采样指定 Bindless 槽位的全尺寸 `PrimType::Image` 图元。
    fn image_quad(x: f32, y: f32, w: f32, h: f32, slot: u32, z: u16) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [x, y],
            size: [w, h],
            corner_radii: [0, 0, 0, 0],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            extra_payload_idx: 0,
        }
    }

    /// 验证单采样与 4x MSAA 离屏清屏、RGBA8 回读以及 `alpha = 0.0` 透明合成叠加 UI 背景。
    #[test]
    fn viewport_3d_offscreen_clear_msaa_and_transparent_composite_work() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let id = ViewportId::new(10);
        let slot = renderer
            .register_viewport_pass(Box::new(TestClearViewportPass {
                id,
                calls: Arc::clone(&calls),
            }))
            .expect("register viewport pass");
        assert!(ExternalTextureSlots::owns(slot));
        assert_eq!(renderer.viewport_bindless_slot(id), None);

        // 1. 单采样清屏并验证像素回读。
        let mut desc = ViewportRenderPassDesc::new(id);
        desc.sample_count = ViewportMsaa::X1;
        desc.depth_mode = ViewportDepthMode::Standard;
        desc.clear_color = [1.0, 0.25, 0.0, 1.0];
        let synced_slot = renderer
            .sync_viewport_target(id, desc, Some((32, 24)))
            .expect("sync x1 viewport");
        assert_eq!(synced_slot, Some(slot));
        // 首帧离屏渲染完成前不得向 UI 暴露 Bindless 槽位，避免采样 UNDEFINED 图像。
        assert_eq!(renderer.viewport_bindless_slot(id), None);

        renderer
            .render(&scene_at(&[], &[], 1, (64.0, 64.0)))
            .expect("render x1");
        assert_eq!(renderer.viewport_bindless_slot(id), Some(slot));
        assert_eq!(renderer.take_viewport_pass_dispatches(), 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);

        let rb_x1 = renderer.readback_viewport_rgba8(id).expect("readback x1");
        assert_eq!(rb_x1.width, 32);
        assert_eq!(rb_x1.height, 24);
        assert_eq!(rb_x1.stride, 32 * 4);
        assert_eq!(rb_x1.rgba8.len(), (32 * 24 * 4) as usize);
        let px1 = &rb_x1.rgba8[0..4];
        assert!(px1[0] >= 250 && px1[1].abs_diff(64) <= 2 && px1[2] <= 2 && px1[3] >= 250);

        // 2. 切换为 4x MSAA + Reverse-Z 深度并验证解析后像素。
        desc.sample_count = ViewportMsaa::X4;
        desc.depth_mode = ViewportDepthMode::ReverseZ;
        desc.clear_color = [0.0, 1.0, 0.5, 1.0];
        renderer
            .sync_viewport_target(id, desc, Some((32, 24)))
            .expect("sync x4 viewport");
        renderer
            .render(&scene_at(&[], &[], 2, (64.0, 64.0)))
            .expect("render x4");
        assert_eq!(renderer.take_viewport_pass_dispatches(), 1);

        let rb_x4 = renderer.readback_viewport_rgba8(id).expect("readback x4");
        let px4 = &rb_x4.rgba8[0..4];
        assert!(px4[0] <= 2 && px4[1] >= 250 && px4[2].abs_diff(128) <= 2 && px4[3] >= 250);

        // 3. 透明 `alpha = 0.0` 清屏叠加在 UI 背景矩形之上，背景颜色必须透出。
        let bg = quad(
            0.0,
            0.0,
            64.0,
            64.0,
            u32::from(unbound_theme::Token::ACCENT.raw()),
        );
        let bg_only = [bg];
        renderer
            .render(&scene_at(&bg_only, &[], 3, (64.0, 64.0)))
            .expect("render ui background baseline");
        let baseline_pixels = renderer.read_pixels().expect("read baseline");
        let center_idx = ((32 * 64 + 32) * 4) as usize;
        let baseline_center = baseline_pixels[center_idx..center_idx + 4].to_vec();

        desc.clear_color = [0.0, 0.0, 0.0, 0.0];
        renderer
            .sync_viewport_target(id, desc, Some((32, 32)))
            .expect("sync transparent viewport");
        let img = image_quad(0.0, 0.0, 64.0, 64.0, slot, 1100);
        let prims = [bg, img];
        let payloads = [GpuPayload {
            p0: [0.0, 0.0],
            p1: [1.0, 1.0],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }];
        let composite_scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 4, (64.0, 64.0))
        };
        renderer
            .render(&composite_scene)
            .expect("render transparent composite");

        let rb_alpha = renderer
            .readback_viewport_rgba8(id)
            .expect("readback transparent viewport");
        assert_eq!(&rb_alpha.rgba8[0..4], &[0, 0, 0, 0]);

        let composite_pixels = renderer.read_pixels().expect("read composite");
        let composite_center = &composite_pixels[center_idx..center_idx + 4];
        for c in 0..4 {
            assert!(
                composite_center[c].abs_diff(baseline_center[c]) <= 2,
                "transparent viewport should preserve UI background at channel {c}: got {:?}, expected {:?}",
                composite_center,
                baseline_center
            );
        }
        renderer.destroy();
    }

    /// 验证连续调整视口尺寸与 `render_scale` 时旧附件按 `frames_in_flight` 延迟回收且回读尺寸一致。
    #[test]
    fn viewport_3d_resize_and_render_scale_defer_old_attachments() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let frames_in_flight = gpu.frames_in_flight();
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let id = ViewportId::new(20);
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        renderer
            .register_viewport_pass(Box::new(TestClearViewportPass {
                id,
                calls: Arc::clone(&calls),
            }))
            .expect("register viewport");

        let steps = [
            (64.0_f32, 48.0_f32, 1.0_f32),
            (80.0, 60.0, 0.5),
            (60.0, 40.0, 0.75),
        ];
        for (idx, (lw, lh, rs)) in steps.into_iter().enumerate() {
            let extent = crate::custom_pass::compute_viewport_physical_extent(lw, lh, 1.0, rs)
                .expect("valid extent");
            let mut desc = ViewportRenderPassDesc::new(id);
            desc.render_scale = rs;
            desc.clear_color = [0.2, 0.4, 0.8, 1.0];
            renderer
                .sync_viewport_target(id, desc, Some(extent))
                .expect("sync resized viewport");
            renderer
                .render(&scene_at(&[], &[], (idx as u64) + 1, (64.0, 64.0)))
                .expect("render resized step");
            // 旧附件在 `render` 等待前帧围栏退役并切换新绑定时进入延迟销毁队列。
            if idx > 0 {
                assert!(renderer.pending_viewport_destroys() >= 1);
            }
            let rb = renderer
                .readback_viewport_rgba8(id)
                .expect("readback resized viewport");
            assert_eq!((rb.width, rb.height), extent);
            assert_eq!(rb.stride, extent.0 * 4);
        }

        // 推进足够多稳态帧后，延迟销毁队列必须自动排空。
        for step in 0..=frames_in_flight {
            renderer
                .render(&scene_at(&[], &[], 10 + u64::from(step), (64.0, 64.0)))
                .expect("steady frame");
        }
        assert_eq!(renderer.pending_viewport_destroys(), 0);

        // 将本帧目标尺寸置为 None 时跳过录制，但保持视口注册。
        let _ = renderer.take_viewport_pass_dispatches();
        renderer
            .sync_viewport_target(id, ViewportRenderPassDesc::new(id), None)
            .expect("pause viewport");
        renderer
            .render(&scene_at(&[], &[], 100, (64.0, 64.0)))
            .expect("render paused frame");
        assert_eq!(renderer.take_viewport_pass_dispatches(), 0);
        assert_eq!(renderer.viewport_ids(), vec![id]);

        renderer
            .unregister_viewport_pass(id)
            .expect("unregister viewport");
        assert!(renderer.viewport_ids().is_empty());
        assert_eq!(renderer.pending_viewport_destroys(), 1);
        renderer.destroy();
    }

    /// 验证多实例 3D 视口拥有独立 Bindless 槽位、独立附件尺寸与互不串扰的 RGBA8 回读结果。
    #[test]
    fn viewport_3d_multi_instance_have_independent_slots_and_readbacks() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let id1 = ViewportId::new(1);
        let id2 = ViewportId::new(2);
        let calls1 = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let calls2 = Arc::new(std::sync::atomic::AtomicU32::new(0));

        let slot2 = renderer
            .register_viewport_pass(Box::new(TestClearViewportPass {
                id: id2,
                calls: Arc::clone(&calls2),
            }))
            .expect("register viewport 2");
        let slot1 = renderer
            .register_viewport_pass(Box::new(TestClearViewportPass {
                id: id1,
                calls: Arc::clone(&calls1),
            }))
            .expect("register viewport 1");
        assert_ne!(slot1, slot2);
        assert_eq!(renderer.viewport_ids(), vec![id1, id2]);

        let mut desc1 = ViewportRenderPassDesc::new(id1);
        desc1.clear_color = [1.0, 0.0, 0.0, 1.0];
        let mut desc2 = ViewportRenderPassDesc::new(id2);
        desc2.clear_color = [0.0, 0.0, 1.0, 1.0];

        assert_eq!(
            renderer
                .sync_viewport_target(id1, desc1, Some((32, 32)))
                .expect("sync id1"),
            Some(slot1)
        );
        assert_eq!(
            renderer
                .sync_viewport_target(id2, desc2, Some((48, 24)))
                .expect("sync id2"),
            Some(slot2)
        );

        renderer
            .render(&scene_at(&[], &[], 1, (64.0, 64.0)))
            .expect("render multi viewport");
        assert_eq!(renderer.take_viewport_pass_dispatches(), 2);
        assert_eq!(calls1.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(calls2.load(std::sync::atomic::Ordering::Relaxed), 1);

        let rb1 = renderer.readback_viewport_rgba8(id1).expect("readback id1");
        let rb2 = renderer.readback_viewport_rgba8(id2).expect("readback id2");
        assert_eq!((rb1.width, rb1.height), (32, 32));
        assert_eq!((rb2.width, rb2.height), (48, 24));
        assert!(rb1.rgba8[0] >= 250 && rb1.rgba8[2] <= 2 && rb1.rgba8[3] >= 250);
        assert!(rb2.rgba8[0] <= 2 && rb2.rgba8[2] >= 250 && rb2.rgba8[3] >= 250);

        renderer.destroy();
    }

    /// 验证 `PrimType::Image` 的单通道 R/G/B/A/Luma 隔离与 `enable_alpha = false` 离屏回读。
    #[test]
    fn image_channel_mask_and_disable_alpha_render_readback() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        let mut tex_rgba = Vec::with_capacity(4 * 4 * 4);
        for _ in 0..16 {
            tex_rgba.extend_from_slice(&[200, 100, 40, 64]);
        }
        let slot = renderer
            .upload_external_rgba8(ManagedExternalTextureDesc::new(4, 4, true), &tex_rgba)
            .expect("upload external rgba8");

        let center = ((32 * 64 + 32) * 4) as usize;
        let mut render_mode =
            |generation: u64, mask: crate::data::ImageChannelMask, enable_alpha: bool| {
                let prims = [image_quad(0.0, 0.0, 64.0, 64.0, slot, 1000)];
                let payloads = [GpuPayload::image_with_channel(
                    [0.0, 0.0],
                    [1.0, 1.0],
                    mask,
                    enable_alpha,
                )];
                let scene = SceneUpload {
                    payloads: &payloads,
                    ..scene_at(&prims, &[], generation, (64.0, 64.0))
                };
                renderer.render(&scene).expect("render image mask");
                let px = renderer.read_pixels().expect("read pixels");
                // 离屏颜色附件为 `B8G8R8A8_SRGB`：字节序为 `[B, G, R, A]`。
                [px[center], px[center + 1], px[center + 2], px[center + 3]]
            };

        let r_px = render_mode(1, crate::data::ImageChannelMask::Red, true);
        assert!(
            r_px[0].abs_diff(200) <= 3 && r_px[1].abs_diff(200) <= 3 && r_px[2].abs_diff(200) <= 3
        );

        let g_px = render_mode(2, crate::data::ImageChannelMask::Green, true);
        assert!(
            g_px[0].abs_diff(100) <= 3 && g_px[1].abs_diff(100) <= 3 && g_px[2].abs_diff(100) <= 3
        );

        let b_px = render_mode(3, crate::data::ImageChannelMask::Blue, true);
        assert!(
            b_px[0].abs_diff(40) <= 3 && b_px[1].abs_diff(40) <= 3 && b_px[2].abs_diff(40) <= 3
        );

        let a_px = render_mode(4, crate::data::ImageChannelMask::Alpha, true);
        assert!(
            a_px[0].abs_diff(64) <= 3 && a_px[1].abs_diff(64) <= 3 && a_px[2].abs_diff(64) <= 3
        );

        let luma_px = render_mode(5, crate::data::ImageChannelMask::Luma, false);
        assert!(luma_px[0].abs_diff(luma_px[1]) <= 2 && luma_px[1].abs_diff(luma_px[2]) <= 2);
        assert!((110..=165).contains(&luma_px[2]));

        let opaque_rgba = render_mode(6, crate::data::ImageChannelMask::Rgba, false);
        assert!(
            opaque_rgba[2].abs_diff(200) <= 3
                && opaque_rgba[1].abs_diff(100) <= 3
                && opaque_rgba[0].abs_diff(40) <= 3
        );

        let blended_rgba = render_mode(7, crate::data::ImageChannelMask::Rgba, true);
        assert!(blended_rgba[0].abs_diff(opaque_rgba[0]) >= 30);

        renderer.destroy();
    }

    /// 验证图集子区在单四边重复/镜像平铺（含 `pre_rotated_cw90`）与 `ClampToEdge` 双线性采样下零黑边接缝。
    #[test]
    fn subrect_atlas_tiling_and_clamped_bilinear_produce_zero_black_seams() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");
        // 构造 16×16 模拟图集：周围全部为透明黑 (0,0,0,0)，仅 (4..8, 4..8) 为纯亮色内容子区。
        let mut atlas_rgba = vec![0u8; 16 * 16 * 4];
        for y in 4..8 {
            for x in 4..8 {
                let off = (y * 16 + x) * 4;
                atlas_rgba[off..off + 4].copy_from_slice(&[220, 180, 140, 255]);
            }
        }
        let slot = renderer
            .upload_external_rgba8(ManagedExternalTextureDesc::new(16, 16, true), &atlas_rgba)
            .expect("upload atlas rgba8");

        let cases = [
            (
                1u64,
                "repeat_subrect",
                GpuPayload::image_sampled(
                    [0.25, 0.25],
                    [0.5, 0.5],
                    crate::data::ImageChannelMask::Rgba,
                    true,
                    crate::data::ExternalTextureFilter::Bilinear,
                    false,
                )
                .with_image_address_mode(crate::pipeline::TextureAddressMode::Repeat)
                .with_image_subrect_tiling([-1.0, -1.0], [2.0, 2.0]),
            ),
            (
                2u64,
                "mirror_subrect_prerotated",
                GpuPayload::image_sampled(
                    [0.25, 0.25],
                    [0.5, 0.5],
                    crate::data::ImageChannelMask::Rgba,
                    true,
                    crate::data::ExternalTextureFilter::Bilinear,
                    false,
                )
                .with_image_address_mode(crate::pipeline::TextureAddressMode::MirroredRepeat)
                .with_image_rotate_ccw90(true)
                .with_image_subrect_tiling([-1.0, -1.0], [2.0, 2.0]),
            ),
            (
                3u64,
                "clamped_subrect_bilinear",
                GpuPayload::image_sampled(
                    [0.25, 0.25],
                    [0.5, 0.5],
                    crate::data::ImageChannelMask::Rgba,
                    true,
                    crate::data::ExternalTextureFilter::Bilinear,
                    false,
                )
                .with_image_address_mode(crate::pipeline::TextureAddressMode::ClampToEdge),
            ),
        ];

        for (generation, label, payload) in cases {
            let prims = [image_quad(0.0, 0.0, 64.0, 64.0, slot, 1000)];
            let payloads = [payload];
            let scene = SceneUpload {
                payloads: &payloads,
                ..scene_at(&prims, &[], generation, (64.0, 64.0))
            };
            renderer.render(&scene).expect("render subrect tiling");
            let px = renderer.read_pixels().expect("read pixels");
            for y in 0..64usize {
                for x in 0..64usize {
                    let off = (y * 64 + x) * 4;
                    let (b, g, r, a) = (px[off], px[off + 1], px[off + 2], px[off + 3]);
                    assert!(
                        r.abs_diff(220) <= 4
                            && g.abs_diff(180) <= 4
                            && b.abs_diff(140) <= 4
                            && a >= 250,
                        "{label}: pixel ({x},{y}) expected ~RGBA(220,180,140,255), got RGBA({r},{g},{b},{a})"
                    );
                }
            }
        }

        renderer.destroy();
    }

    /// 验证 `PrimType::ProceduralGrid` 单图元渲染次/主两级解析抗锯齿网格线。
    #[test]
    fn procedural_grid_renders_minor_and_major_lines_in_single_primitive() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::test_device() else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 64, 64).expect("renderer");

        renderer
            .render(&scene_at(&[], &[], 1, (64.0, 64.0)))
            .expect("render empty baseline");
        let baseline = renderer.read_pixels().expect("read baseline");

        let grid_prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0, 0, 0, 0],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::ProceduralGrid,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let payloads = [GpuPayload::procedural_grid(
            [0.0, 0.0],
            16.0,
            32.0,
            2.0,
            2.0,
            [0, 220, 0, 255],
            [220, 0, 0, 255],
        )];
        let prims = [grid_prim];
        let scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 2, (64.0, 64.0))
        };
        renderer.render(&scene).expect("render procedural grid");
        let px = renderer.read_pixels().expect("read grid pixels");

        let sample = |buf: &[u8], x: usize, y: usize| {
            let i = (y * 64 + x) * 4;
            [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
        };

        // 主网格交叉点 (32, 32) 应呈现红色主线（BGRA 中索引 2 为 R）。
        let major_px = sample(&px, 32, 32);
        assert!(major_px[2] >= 180 && major_px[1] <= 40 && major_px[0] <= 40);

        // 次网格竖线 (16, 8) 应呈现绿色次线（BGRA 中索引 1 为 G）。
        let minor_px = sample(&px, 16, 8);
        assert!(minor_px[1] >= 180 && minor_px[2] <= 40 && minor_px[0] <= 40);

        // 网格单元内部 (8, 8) 不应受网格线影响，与空背景基准一致。
        let empty_px = sample(&px, 8, 8);
        let base_px = sample(&baseline, 8, 8);
        for c in 0..4 {
            assert!(empty_px[c].abs_diff(base_px[c]) <= 2);
        }

        renderer.destroy();
    }

    #[test]
    fn vram_inventory_snapshot_matches_memory_ledger_and_reads_back_external_texture() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        let atlases =
            std::sync::Arc::new(crate::atlas::AtlasSet::new(&renderer.gpu, 16).expect("atlas set"));
        let _ = renderer.install_atlases(std::sync::Arc::clone(&atlases));

        // 上传 4×4 外部 RGBA8 纹理（左上 2×2 设为 [200, 40, 20, 255]，其余 [10, 20, 30, 255]）。
        let mut rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4u32 {
            for x in 0..4u32 {
                let idx = ((y * 4 + x) * 4) as usize;
                if x < 2 && y < 2 {
                    rgba[idx..idx + 4].copy_from_slice(&[200, 40, 20, 255]);
                } else {
                    rgba[idx..idx + 4].copy_from_slice(&[10, 20, 30, 255]);
                }
            }
        }
        let slot = renderer
            .upload_external_rgba8(ManagedExternalTextureDesc::new(4, 4, true), &rgba)
            .expect("upload external rgba8");

        let swapchain = crate::vram_inventory::SwapchainVramMeta {
            width: 128,
            height: 128,
            image_count: 2,
            format: vk::Format::B8G8R8A8_SRGB,
            estimated_bytes: 128 * 128 * 4 * 2,
        };
        let snap = renderer.vram_inventory_snapshot(swapchain);
        let ledger = renderer.memory_ledger(swapchain.estimated_bytes);

        assert_eq!(snap.ledger, ledger);
        assert_eq!(snap.category_sum(), ledger.total_tracked_bytes());
        assert_eq!(snap.staging_breakdown.total_bytes(), ledger.staging_bytes);
        assert!(snap.pipeline_internal_bytes > 0);
        let sub_stats = renderer.gpu.suballocator_stats();
        assert_eq!(
            snap.budget.suballocator_slack_bytes,
            sub_stats.slack_bytes()
        );
        assert!(snap.resources.iter().any(|r| r.bindless_slot == Some(slot)
            && r.category == crate::vram_inventory::VramCategory::ExternalTexture));

        // 校验 L1 快照中资源按类目聚合之和（不含 Swapchain 等未拆分子项）与账本匹配。
        let ext_sum: u64 = snap
            .resources
            .iter()
            .filter(|r| r.category == crate::vram_inventory::VramCategory::ExternalTexture)
            .map(|r| r.allocation_bytes)
            .sum();
        assert_eq!(ext_sum, ledger.external_texture_bytes);

        // 测试离屏采样 Blit 裁切读回（含 IMAGE_FLAG_LINEAR_SOURCE 与 Red 通道隔离）。
        let mut req = crate::vram_inventory::TextureReadbackRequest::full(
            crate::vram_inventory::ReadbackTextureSource::ExternalSlot(slot),
            2,
            2,
        );
        req.src_x = 0;
        req.src_y = 0;
        req.source_width = 4;
        req.source_height = 4;
        req.channel_mask = crate::data::ImageChannelMask::Red;
        req.linear_source = true;

        let mut job = renderer
            .submit_texture_readback(req)
            .expect("submit readback");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut result = None;
        while std::time::Instant::now() < deadline {
            if let Some(res) = renderer.poll_texture_readback(&mut job).expect("poll") {
                result = Some(res);
                break;
            }
            if let Some(res) = renderer
                .wait_and_poll_texture_readback(&mut job, 50_000_000)
                .expect("wait_and_poll")
            {
                result = Some(res);
                break;
            }
        }
        let res = result.expect("readback timed out");
        assert_eq!(res.width, 2);
        assert_eq!(res.height, 2);
        assert_eq!(res.rgba8.len(), 2 * 2 * 4);
        // Red 通道灰度广播：[200, 200, 200, 255]（允许 ±1 舍入误差）。
        for px in res.rgba8.chunks_exact(4) {
            assert!((i16::from(px[0]) - 200).abs() <= 1, "px={px:?}");
            assert!((i16::from(px[1]) - 200).abs() <= 1, "px={px:?}");
            assert!((i16::from(px[2]) - 200).abs() <= 1, "px={px:?}");
            assert_eq!(px[3], 255);
        }

        atlases.free();
    }
    #[test]
    fn offscreen_snapshot_rasterizes_transparent_feathered_and_samples_across_shared_renderers() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut source =
            Renderer::new_shared(Arc::clone(&shared), 128, 128).expect("source renderer");
        let mut theme_colors = vec![[0u16; 4]; 512];
        theme_colors[usize::from(unbound_theme::Token::ACCENT.raw())] =
            unbound_math::Color::from_srgb8(0, 120, 212, 255).to_rgba16f();
        source.write_theme(&theme_colors).expect("source theme");
        let mut target =
            Renderer::new_shared(Arc::clone(&shared), 128, 128).expect("target renderer");
        target.write_theme(&theme_colors).expect("target theme");
        target.set_clear_alpha(0.0);

        let rect_prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [unbound_math::f32_to_f16(12.0); 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::ACCENT.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let prims = [rect_prim];
        let scene = scene_at(&prims, &[], 1, (64.0, 64.0));
        let tex = source
            .rasterize_primitives_offscreen(
                &scene,
                [64.0, 64.0],
                1.0,
                crate::snapshot::SnapshotFeather {
                    right_dp: 24.0,
                    bottom_dp: 20.0,
                },
            )
            .expect("offscreen snapshot");

        assert_eq!(tex.physical_size(), (64, 64));
        let slot = target
            .register_external_texture(tex.view(), tex.sampler())
            .expect("register external snapshot");

        let mut payload = GpuPayload {
            p0: [0.0, 0.0],
            p1: [1.0, 1.0],
            ..GpuPayload::default()
        };
        payload.flags |= crate::data::IMAGE_FLAG_LINEAR_SOURCE;
        let payloads = [payload];
        let image_prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let target_prims = [image_prim];
        let target_scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&target_prims, &[], 1, (128.0, 128.0))
        };
        target
            .render(&target_scene)
            .expect("render sampled snapshot");
        let px = target.read_pixels().expect("read sampled snapshot");

        let alpha_at = |x: usize, y: usize| -> u8 { px[(y * 128 + x) * 4 + 3] };

        // Top-left corner (0, 0) outside 12dp rounded rect must be transparent.
        assert_eq!(alpha_at(0, 0), 0);
        // Interior pixel (20, 20) outside feathering bands must be fully opaque.
        assert!(
            alpha_at(20, 20) >= 250,
            "interior alpha={}",
            alpha_at(20, 20)
        );
        // Right feathering band [40..64): alpha decays monotonically toward right edge.
        assert!(
            alpha_at(44, 20) > alpha_at(58, 20),
            "right feather {} vs {}",
            alpha_at(44, 20),
            alpha_at(58, 20)
        );
        assert!(
            alpha_at(63, 20) <= 32,
            "right edge alpha={}",
            alpha_at(63, 20)
        );
        // Bottom feathering band [44..64): alpha decays monotonically toward bottom edge.
        assert!(
            alpha_at(20, 48) > alpha_at(20, 60),
            "bottom feather {} vs {}",
            alpha_at(20, 48),
            alpha_at(20, 60)
        );
        assert!(
            alpha_at(20, 63) <= 32,
            "bottom edge alpha={}",
            alpha_at(20, 63)
        );

        target
            .release_external_texture(slot)
            .expect("release external slot");
        source.retire_shared_snapshot_texture(tex);
        target.destroy();
        source.destroy();
    }

    #[test]
    fn offscreen_snapshot_2x_supersample_linear_blit_renders_feathered_and_retires_safely() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut source =
            Renderer::new_shared(Arc::clone(&shared), 128, 128).expect("source renderer");
        let mut theme_colors = vec![[0u16; 4]; 512];
        theme_colors[usize::from(unbound_theme::Token::ACCENT.raw())] =
            unbound_math::Color::from_srgb8(0, 120, 212, 255).to_rgba16f();
        source.write_theme(&theme_colors).expect("source theme");
        let mut target =
            Renderer::new_shared(Arc::clone(&shared), 128, 128).expect("target renderer");
        target.write_theme(&theme_colors).expect("target theme");
        target.set_clear_alpha(0.0);

        let rect_prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [unbound_math::f32_to_f16(12.0); 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::ACCENT.raw()),
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let prims = [rect_prim];
        let scene = scene_at(&prims, &[], 1, (64.0, 64.0));

        // 以 1.5x DPI + 2.0x 超采光栅化，目标物理尺寸应精确为 (96, 96)。
        let mut prev_tex = source
            .rasterize_primitives_offscreen_supersampled(
                &scene,
                [64.0, 64.0],
                1.5,
                2.0,
                crate::snapshot::SnapshotFeather {
                    right_dp: 20.0,
                    bottom_dp: 16.0,
                },
            )
            .expect("2x supersampled offscreen snapshot");
        assert_eq!(prev_tex.physical_size(), (96, 96));

        // 连续多次覆写并经 retire_shared_snapshot_texture 延迟销毁旧快照，验证无泄漏或竞争。
        for _ in 0..4 {
            let next_tex = source
                .rasterize_primitives_offscreen_supersampled(
                    &scene,
                    [64.0, 64.0],
                    1.5,
                    2.0,
                    crate::snapshot::SnapshotFeather {
                        right_dp: 20.0,
                        bottom_dp: 16.0,
                    },
                )
                .expect("repeated 2x supersampled snapshot");
            assert_eq!(next_tex.physical_size(), (96, 96));
            source.retire_shared_snapshot_texture(prev_tex);
            prev_tex = next_tex;
        }

        let slot = target
            .register_external_texture(prev_tex.view(), prev_tex.sampler())
            .expect("register supersampled snapshot");
        let mut payload = GpuPayload {
            p0: [0.0, 0.0],
            p1: [1.0, 1.0],
            ..GpuPayload::default()
        };
        payload.flags |= crate::data::IMAGE_FLAG_LINEAR_SOURCE;
        let payloads = [payload];
        let image_prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let target_prims = [image_prim];
        let target_scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&target_prims, &[], 1, (128.0, 128.0))
        };
        target
            .render(&target_scene)
            .expect("render 2x supersampled snapshot");
        let px = target.read_pixels().expect("read 2x supersampled snapshot");

        let alpha_at = |x: usize, y: usize| -> u8 { px[(y * 128 + x) * 4 + 3] };
        assert_eq!(alpha_at(0, 0), 0);
        assert!(
            alpha_at(20, 20) >= 250,
            "interior alpha={}",
            alpha_at(20, 20)
        );
        assert!(
            alpha_at(48, 20) > alpha_at(60, 20),
            "right feather {} vs {}",
            alpha_at(48, 20),
            alpha_at(60, 20)
        );
        assert!(
            alpha_at(20, 50) > alpha_at(20, 61),
            "bottom feather {} vs {}",
            alpha_at(20, 50),
            alpha_at(20, 61)
        );

        target
            .release_external_texture(slot)
            .expect("release external slot");
        source.retire_shared_snapshot_texture(prev_tex);
        target.destroy();
        source.destroy();
    }
    #[test]
    fn window_mode_lazy_offscreen_target_saves_vram_at_1080p_and_materializes_on_headless_render() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut renderer =
            Renderer::new_shared_with_format(Arc::clone(&shared), 1920, 1080, Some(COLOR_FORMAT))
                .expect("window-mode renderer");
        let atlases =
            std::sync::Arc::new(crate::atlas::AtlasSet::new(&renderer.gpu, 16).expect("atlas set"));
        renderer
            .install_atlases(std::sync::Arc::clone(&atlases))
            .expect("install atlases");

        // 窗口模式初始化时 `target` 必须保持 `None`，且不产生离屏颜色/深度显存占用。
        assert!(renderer.target.is_none());
        assert_eq!(renderer.size(), (1920, 1080));
        assert_eq!(renderer.offscreen_target_vram_bytes(), 0);

        let ledger_before = renderer.memory_ledger(0);
        let internal_before = renderer.pipeline_internal_bytes();
        assert_eq!(ledger_before.glyph_atlas_bytes, 0);
        assert_eq!(ledger_before.image_atlas_bytes, 0);

        // 无头路径首次 `render()` 应按需懒分配 1080p `RenderTarget` 并正常回读像素。
        let empty = scene_at(&[], &[], 1, (1920.0, 1080.0));
        renderer.render(&empty).expect("lazy headless render");
        assert!(renderer.target.is_some());

        let offscreen_bytes = renderer.offscreen_target_vram_bytes();
        let internal_after = renderer.pipeline_internal_bytes();
        assert!(
            offscreen_bytes >= 15 << 20,
            "1080p offscreen target should be >= 15 MiB, got {offscreen_bytes}"
        );
        assert_eq!(internal_after, internal_before + offscreen_bytes);

        // 较治理前基线（热启预分配 1080p 离屏目标 + 20 MiB 懒分配前图集首焦页）立省 >= 18 MiB。
        let baseline_eager_atlas_bytes: u64 = (4 + 16) << 20;
        let saved_bytes = offscreen_bytes.saturating_add(baseline_eager_atlas_bytes);
        assert!(
            saved_bytes >= 18 << 20,
            "1080p init savings should be >= 18 MiB, got {saved_bytes} bytes"
        );

        let px = renderer.read_pixels().expect("lazy target read_pixels");
        assert_eq!(px.len(), 1920 * 1080 * 4);

        atlases.free();
        renderer.destroy();
    }

    #[test]
    fn ensure_depth_size_grows_and_shrinks_with_deferred_destroy_and_zero_wait_idle() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 640, 480).expect("renderer");
        let frames_in_flight = renderer.frames.len();

        // 1. 窗口扩大至 2560×1440：按 256 px 分桶扩容，旧深度附件推入延迟销毁队列且零 `wait_idle`。
        renderer
            .ensure_depth_size(2560, 1440)
            .expect("grow depth attachment");
        assert_eq!(renderer.depth_attachment_extent(), (2560, 1536));
        assert_eq!(renderer.pending_deferred_depth_destroys(), 1);
        assert_eq!(renderer.depth_wait_idle_count(), 0);

        // 2. 窗口缩回 640×480：面积触发 2× 滞后缩容，同样零 `wait_idle` 且旧附件异步延迟销毁。
        renderer
            .ensure_depth_size(640, 480)
            .expect("shrink depth attachment");
        assert_eq!(renderer.depth_attachment_extent(), (768, 512));
        assert_eq!(renderer.pending_deferred_depth_destroys(), 2);
        assert_eq!(renderer.depth_wait_idle_count(), 0);

        // 3. 连续推进 `frames_in_flight + 1` 帧渲染后，所有退役深度附件必须全部安全回收归零。
        let empty = scene_at(&[], &[], 1, (640.0, 480.0));
        for i in 0..=(frames_in_flight + 1) {
            let s = scene_at(&[], &[], (i as u64) + 1, (640.0, 480.0));
            renderer
                .render(&s)
                .expect("advance frame for depth reclaim");
        }
        let _ = empty;
        assert_eq!(renderer.pending_deferred_depth_destroys(), 0);
        assert_eq!(renderer.depth_wait_idle_count(), 0);

        renderer.destroy();
    }

    #[test]
    fn single_frame_32_external_textures_and_atlas_batch_use_async_ring_with_zero_sync_uploads() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 128, 128).expect("renderer");
        let atlases =
            std::sync::Arc::new(crate::atlas::AtlasSet::new(&renderer.gpu, 16).expect("atlas set"));
        renderer
            .install_atlases(std::sync::Arc::clone(&atlases))
            .expect("install atlases");
        assert!(atlases.is_async_uploads_enabled());

        // 单帧批量提交 32 张 16×16 外部 RGBA8 纹理。
        let mut slots = Vec::with_capacity(32);
        for i in 0..32u8 {
            let mut rgba = vec![0u8; 16 * 16 * 4];
            for px in rgba.chunks_exact_mut(4) {
                if i == 31 {
                    px.copy_from_slice(&[20, 220, 40, 255]);
                } else {
                    px.copy_from_slice(&[i.saturating_mul(7), 64, 180, 255]);
                }
            }
            let slot = renderer
                .upload_external_rgba8(ManagedExternalTextureDesc::new(16, 16, true), &rgba)
                .expect("upload external rgba8");
            slots.push(slot);
        }

        // 同帧批量提交 8 个图集更新矩形（4 个 R8 + 4 个 RGBA8）。
        let r8_pixels = vec![200u8; 8 * 8];
        let rgba_pixels = vec![255u8; 8 * 8 * 4];
        let mut batch = Vec::with_capacity(8);
        for idx in 0..4u32 {
            batch.push(crate::atlas::AtlasUpload {
                kind: AtlasKind::R8,
                layer: 0,
                x: idx * 8,
                y: 0,
                width: 8,
                height: 8,
                data: r8_pixels.clone(),
            });
            batch.push(crate::atlas::AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: 0,
                x: idx * 8,
                y: 0,
                width: 8,
                height: 8,
                data: rgba_pixels.clone(),
            });
        }
        atlases
            .upload_batch(&renderer.gpu, &batch)
            .expect("enqueue async atlas batch");

        // 录制前均进入帧初异步队列，零 `end_single_time` 同步等待。
        assert_eq!(renderer.external_texture_sync_upload_count(), 0);
        assert_eq!(renderer.external_texture_pending_upload_count(), 32);
        assert_eq!(atlases.sync_upload_count(), 0);
        assert_eq!(atlases.pending_upload_count(), 8);

        // 采样第 32 张外部纹理绘制 64×64 矩形，验证帧初异步上传 + 屏障在光栅化前生效。
        let payload = GpuPayload {
            p0: [0.0, 0.0],
            p1: [1.0, 1.0],
            ..GpuPayload::default()
        };
        let payloads = [payload];
        let prim = GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [32.0, 32.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slots[31],
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        };
        let prims = [prim];
        let scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 1, (128.0, 128.0))
        };
        renderer.render(&scene).expect("render async uploads");

        // 帧初主命令缓冲区完成全部 32 张外部纹理 + 8 块图集异步录制，同步计数恒为 0。
        assert_eq!(renderer.external_texture_sync_upload_count(), 0);
        assert_eq!(renderer.external_texture_async_upload_count(), 32);
        assert_eq!(renderer.external_texture_pending_upload_count(), 0);
        assert_eq!(atlases.sync_upload_count(), 0);
        assert_eq!(atlases.async_upload_count(), 8);
        assert_eq!(atlases.pending_upload_count(), 0);

        // Staging 分类账与分项分解严格对齐。
        let ledger = renderer.memory_ledger(0);
        let breakdown = renderer.staging_breakdown();
        assert_eq!(breakdown.total_bytes(), ledger.staging_bytes);
        assert!(breakdown.core_staging_bytes > 0);
        assert!(breakdown.atlas_staging_bytes > 0);

        // 中心像素 (64, 64) 必须正确呈现第 32 张纹理的绿色（BGRA 布局：G=px[1]）。
        let px = renderer.read_pixels().expect("read async textured pixels");
        let center = &px[(64 * 128 + 64) * 4..(64 * 128 + 64) * 4 + 4];
        assert!(
            center[1] >= 180 && center[2] <= 60 && center[0] <= 70 && center[3] >= 250,
            "expected green sampled pixel, got BGRA={center:?}"
        );

        atlases.free();
        renderer.destroy();
    }

    #[test]
    fn shared_snapshot_linear_source_preserves_dark_gray_2b2b2b() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut source = Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("source");
        let mut target = Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("target");
        target.clear_color = [0.0, 0.0, 0.0, 1.0];

        // 使用显式 sRGB 标定色 #2B2B2B (43, 43, 43) 绘制至离屏 SharedSnapshotTexture。
        let payloads = [GpuPayload::gradient_linear_rgba(
            [0.0, 0.0],
            [1.0, 0.0],
            [0x2B, 0x2B, 0x2B, 0xFF],
            [0x2B, 0x2B, 0x2B, 0xFF],
            1.0,
        )];
        let prims = [GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::GRADIENT_LINEAR).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }];
        let scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 1, (64.0, 64.0))
        };
        let tex = source
            .rasterize_primitives_offscreen(
                &scene,
                [64.0, 64.0],
                1.0,
                crate::snapshot::SnapshotFeather::NONE,
            )
            .expect("offscreen snapshot");

        let slot = target
            .register_external_texture(tex.view(), tex.sampler())
            .expect("register snapshot");
        let img_payloads = [GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            crate::data::ImageChannelMask::Rgba,
            true,
            crate::pipeline::ExternalTextureFilter::Linear,
            false,
        )
        .with_image_linear_source(true)];
        let img_prims = [GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }];
        let sample_scene = SceneUpload {
            payloads: &img_payloads,
            ..scene_at(&img_prims, &[], 1, (64.0, 64.0))
        };
        target.render(&sample_scene).expect("render sampled 2B2B2B");
        let px = target.read_pixels().expect("read sampled 2B2B2B");
        let center = &px[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        // RenderTarget 为 B8G8R8A8_SRGB，字节序为 [B, G, R, A]。
        for ch in 0..3 {
            let diff = i32::from(center[ch]).abs_diff(0x2B);
            assert!(
                diff <= 2,
                "expected #2B2B2B within |ΔRGB| <= 2/255, got BGRA={center:?} (channel {ch} diff={diff})"
            );
        }
        assert!(center[3] >= 253, "expected opaque alpha, got {}", center[3]);

        target.retire_shared_snapshot_texture(tex);
        source.destroy();
        target.destroy();
    }

    #[test]
    fn supersampled_offscreen_snapshot_succeeds_when_using_scratch() {
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut source = Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("source");
        let mut target = Renderer::new_shared(Arc::clone(&shared), 64, 64).expect("target");
        target.clear_color = [0.0, 0.0, 0.0, 1.0];

        // 启用 RT 捕获以触发 `is_using_scratch() == true`，验证 2x 超采 Blit 不再被互斥跳过导致纯黑。
        source
            .set_capture_mode(crate::capture::CaptureMode::Inspect)
            .expect("inspect capture mode");

        let payloads = [GpuPayload::gradient_linear_rgba(
            [0.0, 0.0],
            [1.0, 0.0],
            [0x40, 0x80, 0xC0, 0xFF],
            [0x40, 0x80, 0xC0, 0xFF],
            1.0,
        )];
        let prims = [GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: 0,
            border_token_or_tex: 0,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::RoundedRect,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::GRADIENT_LINEAR).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }];
        let scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 1, (64.0, 64.0))
        };
        let tex = source
            .rasterize_primitives_offscreen_supersampled(
                &scene,
                [64.0, 64.0],
                1.0,
                2.0,
                crate::snapshot::SnapshotFeather::NONE,
            )
            .expect("2x supersampled snapshot under scratch");

        let slot = target
            .register_external_texture(tex.view(), tex.sampler())
            .expect("register supersampled snapshot");
        let img_payloads = [GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            crate::data::ImageChannelMask::Rgba,
            true,
            crate::pipeline::ExternalTextureFilter::Linear,
            false,
        )
        .with_image_linear_source(true)];
        let img_prims = [GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [64.0, 64.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }];
        let sample_scene = SceneUpload {
            payloads: &img_payloads,
            ..scene_at(&img_prims, &[], 1, (64.0, 64.0))
        };
        target
            .render(&sample_scene)
            .expect("render sampled supersampled snapshot");
        let px = target
            .read_pixels()
            .expect("read sampled supersampled snapshot");
        let center = &px[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        // BGRA 字节序：预期 B=0xC0, G=0x80, R=0x40。
        assert!(
            i32::from(center[0]).abs_diff(0xC0) <= 2
                && i32::from(center[1]).abs_diff(0x80) <= 2
                && i32::from(center[2]).abs_diff(0x40) <= 2,
            "expected BGRA=(192,128,64) within 2/255 under scratch, got {center:?}"
        );

        target.retire_shared_snapshot_texture(tex);
        source.destroy();
        target.destroy();
    }

    #[test]
    fn post_frame_roi_gpu_blit_captures_roi_caps_768x768_and_triggers_two_step() {
        let _guard = crate::device::gpu_test_guard();
        let Some(gpu) = crate::device::try_headless_gpu(64 << 20, 64 << 20) else {
            return;
        };
        let shared = Arc::new(gpu);
        let mut main_r = Renderer::new_shared(Arc::clone(&shared), 1680, 1050).expect("main");
        let mut sample_r = Renderer::new_shared(Arc::clone(&shared), 768, 480).expect("sample");
        main_r.clear_color = [0.0, 0.0, 0.0, 1.0];
        sample_r.clear_color = [0.0, 0.0, 0.0, 1.0];

        // 主帧右侧 ROI [80, 50, 1600, 1000] 绘制深灰标定色 #2B2B2B，左侧留红以检验裁切边界。
        let payloads = [
            GpuPayload::gradient_linear_rgba(
                [0.0, 0.0],
                [1.0, 0.0],
                [0xE0, 0x20, 0x20, 0xFF],
                [0xE0, 0x20, 0x20, 0xFF],
                1.0,
            ),
            GpuPayload::gradient_linear_rgba(
                [0.0, 0.0],
                [1.0, 0.0],
                [0x2B, 0x2B, 0x2B, 0xFF],
                [0x2B, 0x2B, 0x2B, 0xFF],
                1.0,
            ),
        ];
        let prims = [
            GpuPrimitiveInstance {
                chunk_id: [0, 0],
                local_pos: [0.0, 0.0],
                size: [80.0, 1050.0],
                corner_radii: [0; 4],
                border_width: 0,
                shadow_blur: 0,
                transform_idx: 0,
                clip_idx: crate::data::CLIP_NONE,
                fill_token_or_uv: 0,
                border_token_or_tex: 0,
                prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                    crate::data::PrimType::RoundedRect,
                    crate::data::BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Content, PrimFlags::GRADIENT_LINEAR).bits(),
                ),
                // 主帧业务内容须位于预浮层截断阈值（DEFAULT_PRE_OVERLAY_Z_CUTOFF = 1000）之下（ADR-0133）。
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(100, 1.0),
                extra_payload_idx: 0,
            },
            GpuPrimitiveInstance {
                chunk_id: [0, 0],
                local_pos: [80.0, 50.0],
                size: [1600.0, 1000.0],
                corner_radii: [0; 4],
                border_width: 0,
                shadow_blur: 0,
                transform_idx: 0,
                clip_idx: crate::data::CLIP_NONE,
                fill_token_or_uv: 0,
                border_token_or_tex: 0,
                prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                    crate::data::PrimType::RoundedRect,
                    crate::data::BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Content, PrimFlags::GRADIENT_LINEAR).bits(),
                ),
                z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(100, 1.0),
                extra_payload_idx: 1,
            },
        ];
        let main_scene = SceneUpload {
            payloads: &payloads,
            ..scene_at(&prims, &[], 1, (1680.0, 1050.0))
        };

        // 1. 大于 2x 目标尺寸：必须封顶 768x480（768x768 包络内保比）且启用两步线性 Blit。
        main_r.request_post_frame_roi_capture(
            crate::snapshot::PostFrameRoiCaptureRequest::from_physical_rect(
                [80, 50, 1600, 1000],
                1.0,
            ),
        );
        main_r.render(&main_scene).expect("render main frame");
        let captured = main_r
            .take_post_frame_roi_capture()
            .expect("post-frame ROI capture must complete");
        assert!(captured.used_two_step_blit);
        assert_eq!(captured.texture.physical_size(), (768, 480));
        assert_eq!(captured.clamped_roi_physical, [80, 50, 1600, 1000]);

        // 等待主帧与两步 Blit 在共享队列上彻底完成，避免跨 Renderer 并发改写 Bindless 描述符集。
        shared.wait_idle();
        let slot = sample_r
            .register_external_texture(captured.texture.view(), captured.texture.sampler())
            .expect("register ROI snapshot");
        let sample_payloads = [GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            crate::data::ImageChannelMask::Rgba,
            true,
            crate::pipeline::ExternalTextureFilter::Linear,
            false,
        )
        .with_image_linear_source(true)];
        let sample_prims = [GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [0.0, 0.0],
            size: [768.0, 480.0],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            transform_idx: 0,
            clip_idx: crate::data::CLIP_NONE,
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: slot,
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                crate::data::PrimType::Image,
                crate::data::BlendMode::Normal,
                PrimFlags::with_sub(SubElement::Content, PrimFlags::EMPTY).bits(),
            ),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1000, 1.0),
            extra_payload_idx: 0,
        }];
        let sample_scene = SceneUpload {
            payloads: &sample_payloads,
            ..scene_at(&sample_prims, &[], 1, (768.0, 480.0))
        };
        sample_r.render(&sample_scene).expect("render ROI sample");
        let px = sample_r.read_pixels().expect("read ROI sample");
        let center = &px[(240 * 768 + 384) * 4..(240 * 768 + 384) * 4 + 4];
        for ch in 0..3 {
            let diff = i32::from(center[ch]).abs_diff(0x2B);
            assert!(
                diff <= 2,
                "expected ROI #2B2B2B within |ΔRGB| <= 2/255, got BGRA={center:?}"
            );
        }

        // 2. 小于等于 2x 目标尺寸：单步线性 Blit，保持原尺寸不放大。
        main_r.request_post_frame_roi_capture(
            crate::snapshot::PostFrameRoiCaptureRequest::from_physical_rect(
                [80, 50, 320, 200],
                1.0,
            ),
        );
        let main_scene_2 = SceneUpload {
            generation: 2,
            ..main_scene
        };
        main_r.render(&main_scene_2).expect("render main frame 2");
        let small = main_r
            .take_post_frame_roi_capture()
            .expect("small ROI capture");
        assert!(!small.used_two_step_blit);
        assert_eq!(small.texture.physical_size(), (320, 200));

        sample_r.retire_shared_snapshot_texture(captured.texture);
        main_r.retire_shared_snapshot_texture(small.texture);
        main_r.destroy();
        sample_r.destroy();
    }

    #[test]
    fn external_ready_wait_info_covers_color_attachment_and_transfer_stages() {
        assert!(external_ready_wait_info(vk::Semaphore::null()).is_none());

        let sem = <vk::Semaphore as vk::Handle>::from_raw(0x1960);
        let wait = external_ready_wait_info(sem)
            .expect("non-null external_ready semaphore must build wait info");
        assert_eq!(wait.semaphore, sem);
        assert_eq!(wait.value, 0);
        assert_eq!(
            wait.stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags2::TRANSFER
        );
    }

    #[test]
    fn merge_z_split_points_deduplicates_sorts_and_respects_pass_budget() {
        // 无毛玻璃背板时仅插入预浮层截断切点 1000。
        let (pts, count) = super::merge_z_split_points(&[], Some(1000));
        assert_eq!(&pts[..count], &[1000]);

        // 与同值 BackdropRequest.split_z=1000 自动去重合并，不增加额外 Pass。
        let (pts, count) = super::merge_z_split_points(&[200, 1000, 50_000], Some(1000));
        assert_eq!(&pts[..count], &[200, 1000, 50_000]);

        // 最坏 4 段毛玻璃 + 1 个不重合截断点 = 5 个切点，单帧总 Pass 数 Canvas(1)+5+Top(1)=7 <= 8。
        let (pts, count) = super::merge_z_split_points(&[200, 1200, 10_000, 50_000], Some(1000));
        assert_eq!(&pts[..count], &[200, 1000, 1200, 10_000, 50_000]);
        assert!(count + 2 <= super::MAX_PASSES_PER_FRAME);

        // `None` 与 `Some(0)` 不引入额外正切点。
        let (pts, count) = super::merge_z_split_points(&[500], None);
        assert_eq!(&pts[..count], &[500]);
        let (pts, count) = super::merge_z_split_points(&[500], Some(0));
        assert_eq!(&pts[..count], &[500]);
    }

    #[test]
    fn begin_rendering_clear_color_barrier_aligns_external_swapchain_src_stage() {
        let img = <vk::Image as vk::Handle>::from_raw(0x1961);

        // 直绘外部交换链图像：src_stage 须对齐信号量等待的 COLOR_ATTACHMENT_OUTPUT，旧布局为 UNDEFINED。
        let direct_external =
            begin_rendering_clear_color_barrier(img, vk::ImageLayout::PRESENT_SRC_KHR, false, true);
        assert_eq!(direct_external.image, img);
        assert_eq!(direct_external.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(
            direct_external.new_layout,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
        );
        assert_eq!(
            direct_external.src_stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(direct_external.src_access_mask, vk::AccessFlags2::NONE);
        assert_eq!(
            direct_external.dst_stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(
            direct_external.dst_access_mask,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
        );

        // 离屏中转附件：保留既有 FRAGMENT_SHADER | TRANSFER 的 WAR 同步屏障。
        let scratch = begin_rendering_clear_color_barrier(
            img,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            true,
            true,
        );
        assert_eq!(
            scratch.old_layout,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
        );
        assert_eq!(
            scratch.src_stage_mask,
            vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::TRANSFER
        );

        // 内部离屏目标：维持 TOP_OF_PIPE 与 target_layout。
        let offscreen = begin_rendering_clear_color_barrier(
            img,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            false,
            false,
        );
        assert_eq!(offscreen.old_layout, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        assert_eq!(
            offscreen.src_stage_mask,
            vk::PipelineStageFlags2::TOP_OF_PIPE
        );
    }

    #[test]
    fn compare_diff_params_slot_bda_lifecycle_and_zero_on_empty() {
        let Some(gpu) = crate::device::try_headless_gpu(32 << 20, 16 << 20) else {
            return;
        };
        let Ok(mut renderer) = Renderer::new(gpu, 64, 64) else {
            return;
        };

        // 初始空列表时图形 Pass 的 scratch_bda4 必须为 0。
        assert_eq!(renderer.compare_diff_params_address_for_slot(0), 0);
        assert_eq!(renderer.compare_diff_params_address_for_slot(1), 0);

        // 追加条目并刷入槽位后应返回非零 16B 对齐 BDA。
        let p0 = crate::compare_diff::CompareDiffParams::default().to_gpu_params(48);
        let p1 = crate::compare_diff::CompareDiffParams {
            gain_ev: 2.0,
            ..Default::default()
        }
        .to_gpu_params(49);
        assert_eq!(renderer.push_compare_diff_params(p0), 0);
        assert_eq!(renderer.push_compare_diff_params(p1), 1);
        renderer
            .sync_compare_diff_params_slot(0)
            .expect("sync compare diff slot 0");
        let bda0 = renderer.compare_diff_params_address_for_slot(0);
        assert_ne!(bda0, 0);
        assert_eq!(bda0 % 16, 0);

        // 整体写入覆盖后，不同在飞帧槽位地址按步长隔离且非零。
        renderer.write_compare_diff_params(&[p1]);
        renderer
            .sync_compare_diff_params_slot(1)
            .expect("sync compare diff slot 1");
        let bda1 = renderer.compare_diff_params_address_for_slot(1);
        assert_ne!(bda1, 0);
        assert_eq!(bda1 % 16, 0);
        if renderer.compare_diff_params_slot_generations.len() > 1 {
            assert_ne!(bda0, bda1);
        }

        // 清空后图形 Pass 的 scratch_bda4 立即回归 0。
        renderer.clear_compare_diff_params();
        assert_eq!(renderer.compare_diff_params_address_for_slot(0), 0);
        assert_eq!(renderer.compare_diff_params_address_for_slot(1), 0);

        // 传入空切片同样等价于清空。
        renderer.write_compare_diff_params(&[p0]);
        renderer
            .sync_compare_diff_params_slot(0)
            .expect("sync after re-write");
        assert_ne!(renderer.compare_diff_params_address_for_slot(0), 0);
        renderer.write_compare_diff_params(&[]);
        assert_eq!(renderer.compare_diff_params_address_for_slot(0), 0);

        renderer.destroy();
    }

    #[test]
    fn scatter_pre_barrier_guards_shared_pool_buffer_war_and_waw() {
        let barrier = scatter_pre_barrier();
        assert!(
            barrier
                .src_stage_mask
                .contains(vk::PipelineStageFlags2::COMPUTE_SHADER)
        );
        assert!(
            barrier
                .src_stage_mask
                .contains(vk::PipelineStageFlags2::VERTEX_SHADER)
        );
        assert!(
            barrier
                .src_access_mask
                .contains(vk::AccessFlags2::SHADER_READ)
        );
        assert!(
            barrier
                .src_access_mask
                .contains(vk::AccessFlags2::SHADER_WRITE)
        );
        assert_eq!(
            barrier.dst_stage_mask,
            vk::PipelineStageFlags2::COMPUTE_SHADER
        );
        assert_eq!(barrier.dst_access_mask, vk::AccessFlags2::SHADER_WRITE);
    }

    #[test]
    fn lightweight_default_budget_and_depth_usage_flags() {
        let cfg = crate::device::GpuConfig::default();
        assert_eq!(cfg.pool_capacity, 2 << 20);
        assert_eq!(cfg.ring_capacity, 1 << 20);
        assert_eq!(INITIAL_CAPACITY_PRIMITIVES, 32_768);
        assert_eq!(
            (cfg.pool_capacity / 64),
            u64::from(INITIAL_CAPACITY_PRIMITIVES)
        );

        let default_usage = depth_attachment_usage(false);
        assert!(default_usage.contains(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT));
        assert!(default_usage.contains(vk::ImageUsageFlags::TRANSFER_DST));
        assert!(!default_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC));

        let inspect_usage = depth_attachment_usage(true);
        assert!(inspect_usage.contains(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT));
        assert!(inspect_usage.contains(vk::ImageUsageFlags::TRANSFER_DST));
        assert!(inspect_usage.contains(vk::ImageUsageFlags::TRANSFER_SRC));
    }

    #[test]
    fn single_instance_depth_toggles_transfer_src_for_inspect_and_keeps_ledger_identity() {
        let cfg = crate::device::GpuConfig::default();
        let Some(gpu) = crate::device::try_headless_gpu(cfg.pool_capacity, cfg.ring_capacity)
        else {
            return;
        };
        let mut renderer = Renderer::new(gpu, 320, 240).expect("renderer");

        assert_eq!(renderer.pool_capacity_bytes(), 2 << 20);
        assert_eq!(renderer.capacity_primitives(), 32_768);
        assert_eq!(renderer.depth_attachment_count(), 1);
        assert!(!renderer.depth_attachment_supports_transfer_src());

        let ledger = renderer.memory_ledger(0);
        let breakdown = renderer.staging_breakdown();
        assert_eq!(breakdown.total_bytes(), ledger.staging_bytes);

        // 进入 Inspect 态：按需重建带 TRANSFER_SRC 的单实例深度附件。
        renderer
            .set_capture_mode(crate::capture::CaptureMode::Inspect)
            .expect("enter inspect mode");
        assert_eq!(renderer.depth_attachment_count(), 1);
        assert!(renderer.depth_attachment_supports_transfer_src());
        assert_eq!(renderer.pending_deferred_depth_destroys(), 1);

        // 退出 Inspect 态：恢复默认无 TRANSFER_SRC 的轻量深度附件。
        renderer
            .set_capture_mode(crate::capture::CaptureMode::Off)
            .expect("exit inspect mode");
        assert_eq!(renderer.depth_attachment_count(), 1);
        assert!(!renderer.depth_attachment_supports_transfer_src());
        assert_eq!(renderer.pending_deferred_depth_destroys(), 2);

        // 推进足够帧数后延迟销毁队列清零，账本恒等式持续成立。
        let frames_in_flight = renderer.frames.len();
        for i in 0..=(frames_in_flight + 1) {
            let s = scene_at(&[], &[], (i as u64) + 1, (320.0, 240.0));
            renderer
                .render(&s)
                .expect("advance frame for depth toggle reclaim");
        }
        assert_eq!(renderer.pending_deferred_depth_destroys(), 0);
        assert_eq!(
            renderer.staging_breakdown().total_bytes(),
            renderer.memory_ledger(0).staging_bytes
        );

        renderer.destroy();
    }

    #[test]
    fn trim_staging_shrinks_grown_ring_buffer_to_min_resident() {
        let Some(gpu) = crate::device::try_headless_gpu(4 << 20, 4 << 20) else {
            return;
        };
        let Ok(mut renderer) = Renderer::new(gpu, 128, 128) else {
            panic!("renderer creation should succeed");
        };

        let min_resident = renderer.ring_tracker.policy().min_resident_bytes;
        let grown_bytes = min_resident.saturating_mul(4).max(4 << 20);
        if renderer.ring_buffer.size <= min_resident {
            let Ok(grown) = renderer.gpu.create_buffer(
                grown_bytes,
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_SRC
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                MemoryKind::HostVisible,
                "transient-ring-test-grown",
            ) else {
                panic!("create grown transient ring buffer");
            };
            let frames_in_flight = renderer.frames.len().max(1) as u32;
            let old = core::mem::replace(&mut renderer.ring_buffer, grown);
            renderer
                .deferred_ring_destroys
                .defer(renderer.frame_index, frames_in_flight, old);
            if let Ok(grown_u32) = u32::try_from(grown_bytes) {
                renderer.ring = TransientRing::new(grown_u32, frames_in_flight);
            }
        }

        let before = renderer.ring_buffer.size;
        assert!(before > min_resident);

        let reclaimed = renderer.trim_staging();
        assert!(reclaimed > 0);
        assert_eq!(renderer.ring_buffer.size, min_resident);
        assert_eq!(reclaimed, before.saturating_sub(min_resident));

        // 已处于保底水位后再次调用 trim_staging 应为幂等零回收。
        assert_eq!(renderer.trim_staging(), 0);

        renderer.destroy();
    }

    #[test]
    fn camera_ui_and_align_up_handle_non_finite_and_overflow_bounds() {
        let cam_inf = Camera::ui((800.0, 600.0), f32::INFINITY);
        assert_eq!(cam_inf.dpi_scale, 1.0);
        assert_eq!(cam_inf.local, [400.0, 300.0]);

        let cam_nan = Camera::ui((f32::NAN, f32::NEG_INFINITY), f32::NAN);
        assert_eq!(cam_nan.dpi_scale, 1.0);
        assert_eq!(cam_nan.local, [0.0, 0.0]);

        assert_eq!(align_up(u64::MAX, 16), u64::MAX);
        assert_eq!(align_up(u64::MAX - 3, 16), u64::MAX);
        assert_eq!(align_up(17, 16), 32);
    }
}
