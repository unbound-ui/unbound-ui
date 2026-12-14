//! GPU 真实观测内核与混合 RT 截存领域契约（ADR-0116）。
//!
//! 本模块同时提供：
//! 1. 供 `unbound-gpu`、`unbound-devtools`、`unbound-app` 与 `unbound-mcp` 共享的纯数据契约
//!    （`RenderFrameCapture`、`PassEventNode`、`DiagnosticViewMode`、`PixelHistoryEntry`、
//!    `DualLayerEpoch`、`PreviewSlotBinding`）；
//! 2. 供 `Renderer` 与 `CustomViewportManager` 使用的零分配 `CaptureSink` 与 RAII `PassScope`；
//! 3. `Inspect` 模式下的单帧显存硬预算执行器（1080p <= 64 MiB / 4K <= 96 MiB 且 <= 3 张全分辨率锚点）
//!    与离屏 `CapturedRtTexture` 拷贝及精确回读工具。

use ash::vk;

use crate::custom_pass::ViewportId;
use crate::data::{
    DrawIndirectCommand, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform,
};
use crate::device::{Gpu, GpuError, MemoryKind};
use crate::frame::{BackdropRequest, Camera, RenderTarget};
use crate::timing::{DynamicTimestampPool, FrameTiming};

/// `RenderFrameCapture` 领域模型版本号（供 P1 `.ubcap` 离线序列化预留）。
pub const CAPTURE_SCHEMA_VERSION: u32 = 1;

/// 1080p 及以下分辨率单帧 RT 截存显存硬上限（64 MiB）。
pub const SINGLE_FRAME_RT_BUDGET_1080P_BYTES: u64 = 64 * 1024 * 1024;

/// 超过 1080p（含 4K）分辨率单帧 RT 截存显存硬上限（96 MiB）。
pub const SINGLE_FRAME_RT_BUDGET_4K_BYTES: u64 = 96 * 1024 * 1024;

/// 超过 1080p（含 4K）分辨率单帧允许截存的全分辨率锚点 RT 上限（严禁在抓帧热路径跑半分辨率 Blit）。
pub const SINGLE_FRAME_4K_MAX_FULL_RES_ANCHORS: usize = 3;

/// 触发 4K 显存策略的像素总数阈值（严格大于 `1920 * 1080`）。
pub const SINGLE_FRAME_4K_PIXEL_THRESHOLD: u64 = 1920 * 1080 + 1;

/// 单窗 `RenderCaptureStore` 的 LRU 显存硬预算（128 MiB）。
pub const CAPTURE_STORE_MAX_BYTES: u64 = 128 * 1024 * 1024;

/// 单个 Pass 异步回读 `indirect.comp` 缓冲的固定字节数（256B，可容纳 16 条 `DrawIndirectCommand`）。
pub const INDIRECT_READBACK_BYTES_PER_PASS: u64 = 256;

/// 单个 Pass 异步回读的最大 `DrawIndirectCommand` 条数（`256 / 16 = 16`）。
pub const MAX_INDIRECT_READBACK_COMMANDS: usize = 16;

/// 渲染器预留的零拷贝预览 Bindless 槽位数量（双槽卷帘对比底座）。
pub const PREVIEW_SLOT_COUNT: usize = 2;

/// GPU 观测与抓帧三态契约（严守 ADR-0103）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CaptureMode {
    /// 关闭态：零查询、零重置、零拷贝、零空闲自激重绘。
    #[default]
    Off,
    /// 纯计时态：仅开启 `DynamicTimestampPool` 与 256B `indirect.comp` 计数/参数回读，严禁任何 RT 拷贝。
    TimingOnly,
    /// 单帧深度截存态：在 `TimingOnly` 基础上按硬预算截存高价值锚点 RT 并冻结 `SceneUpload`。
    Inspect,
}

impl CaptureMode {
    /// 是否需要开启 GPU 时间戳与事件树录制。
    #[must_use]
    pub const fn records_timing(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// 是否需要截存锚点 RT 与冻结场景数据。
    #[must_use]
    pub const fn captures_rt(self) -> bool {
        matches!(self, Self::Inspect)
    }
}

/// 抓帧触发来源（P1 扩展预留位）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CaptureTrigger {
    /// 开发者或 Agent 显式手动触发。
    #[default]
    Manual,
}

/// GPU 观测指标可用性状态（无 GPU 的 L2 环境或硬件不支持时间戳时诚实降级）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuMetricAvailability {
    /// 指标来自真实 GPU 硬件/驱动观测。
    Available,
    /// 指标不可用（无 GPU、不支持时间戳或当前槽位已截断）。
    #[default]
    Unavailable,
}

/// 双层代次令牌：区分设备级强作废（`device_epoch`）与表面级软降级（`surface_epoch`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DualLayerEpoch {
    /// 设备丢失/重建代次；递增时必须强作废全部历史 GPU 快照与预览绑定。
    pub device_epoch: u64,
    /// 交换链重建/窗口缩放代次；递增时仅取消在飞任务，保留已落库离屏快照并标注尺寸变更告警。
    pub surface_epoch: u64,
}

impl DualLayerEpoch {
    /// 构造双层代次令牌。
    #[must_use]
    pub const fn new(device_epoch: u64, surface_epoch: u64) -> Self {
        Self {
            device_epoch,
            surface_epoch,
        }
    }

    /// 对比当前代次，判断是否发生设备级强作废。
    #[must_use]
    pub const fn is_device_invalidated(self, current: Self) -> bool {
        self.device_epoch != current.device_epoch
    }

    /// 对比当前代次，判断是否仅发生表面级缩放（同设备且 `surface_epoch` 变更）。
    #[must_use]
    pub const fn is_surface_resized(self, current: Self) -> bool {
        self.device_epoch == current.device_epoch && self.surface_epoch != current.surface_epoch
    }
}

/// 6 种独立懒加载诊断视图模式（供冻结画布离屏重放与实时主视口热切叠层共享）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiagnosticViewMode {
    /// 常规渲染输出（零额外开销）。
    #[default]
    Normal,
    /// Overdraw 加法片元热度图（`ONE / ONE` 混合）。
    Overdraw,
    /// 片元 `v_local` / `fwidth` 线框描边（无需 `fill_mode_non_solid`）。
    Wireframe,
    /// 读取 `pc.clips_bda` 的裁剪边界可视化。
    ClipBounds,
    /// 复用 `opaque_core.vert` 解锁颜色写掩码的不透明核可视化。
    OpaqueCore,
    /// 仅录制指定 `pass_index` 的单 Pass 隔离视图。
    PassIsolation {
        /// 目标渲染 Pass 序号。
        pass_index: u32,
    },
}

/// 诊断视图作用面。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiagnosticSurface {
    /// 仅作用于 F12 `Frame` 冻结帧离屏重放画布。
    #[default]
    FrozenCanvas,
    /// 热切叠加至实时主视口。
    LiveViewport,
}

/// 像素历史中图元被剔除或未改变目标像素的原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PixelRejectReason {
    /// 被反向 Z Early-Z 深度测试剔除。
    EarlyZ,
    /// 被 `ClipNode` 裁剪区域丢弃。
    Clipped,
    /// 在 `cull.comp` 视口剔除阶段被过滤。
    Culled,
    /// 源片元 Alpha 为零，混合后像素未变化。
    ZeroAlpha,
    /// 落在当前 Scissor 区域之外。
    Scissor,
}

/// 像素历史三类确定性命中条目分类。
#[derive(Clone, Debug, PartialEq)]
pub enum PixelHistoryKind {
    /// UI 图元（经 CPU 粗筛与单 CB 偶对齐 `2x2` Scissor 重放确认）。
    UiPrimitive {
        /// 在 `SceneUpload::primitives` 中的索引。
        primitive_index: u32,
        /// 对应的 `UiWorld` 节点 ID（反查可得时填充）。
        node_id: Option<u64>,
        /// 图元类型编码（对应 `PrimType`）。
        prim_type: u8,
        /// 混合模式编码（对应 `BlendMode`）。
        blend_mode: u8,
        /// 是否通过裁剪/深度测试并对颜色缓冲产生有效写入。
        passed: bool,
        /// 未产生有效写入时的剔除/丢弃原因。
        reject_reason: Option<PixelRejectReason>,
    },
    /// 毛玻璃/亚克力背景合成阶段。
    BackdropComposite {
        /// 对应的后景切分层级 `split_z`。
        split_z: u16,
        /// 在 `SceneUpload::backdrops` 中的索引。
        backdrop_index: u32,
    },
    /// 外部自定义 3D 视口黑盒采样（显式不穿透外部 3D DrawCall）。
    CustomViewportOpaque {
        /// 自定义视口唯一标识。
        viewport_id: ViewportId,
        /// 视口调试标签。
        debug_label: String,
        /// 在 `resolve_image` 上的归一化采样坐标 `(u, v)`。
        uv: [f32; 2],
    },
}

/// 指定物理像素 `(x, y)` 按绘制顺序回溯的单条确定性像素历史记录。
#[derive(Clone, Debug, PartialEq)]
pub struct PixelHistoryEntry {
    /// 所属 `PassEventNode::event_id`。
    pub event_id: u32,
    /// 命中条目分类与语义元数据。
    pub kind: PixelHistoryKind,
    /// 本次绘制前的线性/sRGB RGBA 像素值。
    pub before_rgba: [f32; 4],
    /// 本次绘制后的线性/sRGB RGBA 像素值。
    pub after_rgba: [f32; 4],
}

/// 零拷贝双预览槽位来源描述（纯数据契约）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PreviewSlotSource {
    /// 来自 VRAM 检查器的现有资源 ID。
    VramResource {
        /// 资源唯一 ID。
        resource_id: u64,
    },
    /// 来自 `RenderFrameCapture` 截存的锚点 RT 快照。
    CapturedRt {
        /// 所属抓帧 ID。
        capture_id: u64,
        /// 在 `rt_snapshots` 中的索引。
        snapshot_index: usize,
    },
    /// 来自冻结帧离屏重放缓存的输出纹理。
    ReplayedTarget {
        /// 所属抓帧 ID。
        capture_id: u64,
        /// 目标事件 ID。
        event_id: u32,
    },
}

/// 单个预览槽位的绑定状态契约（供双槽卷帘对比 `[Option<PreviewSlotBinding>; 2]` 复用）。
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSlotBinding {
    /// 槽位索引（`0` 为主槽/左槽，`1` 为副槽/右槽）。
    pub slot_index: u8,
    /// 预览来源标识。
    pub source: PreviewSlotSource,
    /// 渲染器实际分配的外部 Bindless 槽位号（未绑定时为 `None`）。
    pub bindless_slot: Option<u32>,
    /// 纹理物理尺寸 `(width, height)`。
    pub extent: (u32, u32),
    /// 是否为 `D32_SFLOAT` 深度目标（决定是否启用深度值域重映射）。
    pub is_depth: bool,
    /// 可视区域归一化 UV 起点。
    pub uv_min: [f32; 2],
    /// 可视区域归一化 UV 终点。
    pub uv_max: [f32; 2],
}

/// `PassScope` 真实 GPU 事件树节点分类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PassEventKind {
    /// 整帧根节点。
    FrameRoot,
    /// 帧首异步纹理/图集上传与零拷贝纹理模糊。
    Upload,
    /// `scatter.comp` 增量散布上传。
    Scatter,
    /// 自定义离屏 3D 视口父节点。
    CustomViewport {
        /// 视口 ID。
        viewport_id: ViewportId,
        /// 调试标签。
        debug_label: String,
    },
    /// 自定义视口前置多 Pass / Compute 钩子（`pre_render`）。
    CustomViewportPreRender {
        /// 视口 ID。
        viewport_id: ViewportId,
    },
    /// 自定义视口主渲染录制（`record_pass`）。
    CustomViewportRecordPass {
        /// 视口 ID。
        viewport_id: ViewportId,
    },
    /// `cull.comp` 视口剔除阶段。
    Cull {
        /// Pass 序号。
        pass_index: u32,
    },
    /// 8 趟基数排序阶段。
    Sort {
        /// Pass 序号。
        pass_index: u32,
    },
    /// `indirect.comp` 间接绘制命令压缩阶段。
    Indirect {
        /// Pass 序号。
        pass_index: u32,
    },
    /// 画布图层图形渲染 Pass。
    CanvasPass {
        /// Pass 序号。
        pass_index: u32,
    },
    /// UI 图层图形渲染 Pass（含多段 `split_z` 区间）。
    UiPass {
        /// Pass 序号。
        pass_index: u32,
        /// 最小 Z 边界（含）。
        min_z: u32,
        /// 最大 Z 边界（`0` 表示无上界）。
        max_z: u32,
    },
    /// Dual-Kawase 背景模糊阶段。
    BackdropBlur {
        /// 对应切分层级 `split_z`。
        split_z: u16,
    },
    /// 2-Pass 亚克力/毛玻璃合成阶段。
    BackdropComposite {
        /// 对应切分层级 `split_z`。
        split_z: u16,
    },
    /// 帧末离屏镜像回拷/Blit 至外部交换链阶段。
    PresentBlit,
}

/// `indirect.comp` 256B 异步回读结果（围栏退役后零阻塞直读）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndirectDrawReadback {
    /// 对应的 `cull -> sort -> indirect` Pass 序号。
    pub pass_index: u32,
    /// GPU 真实发出的间接绘制批次数量（来自 `counters[1]`）。
    pub draw_count: u32,
    /// GPU 剔除后实际可见图元数量（来自 `counters[2]`）。
    pub visible_primitives: u32,
    /// 从 `self.commands` 回读出的前 `draw_count.min(16)` 条 `DrawIndirectCommand`。
    pub commands: Vec<DrawIndirectCommand>,
}

/// `PassScope` 产出的单个真实事件树节点。
#[derive(Clone, Debug, PartialEq)]
pub struct PassEventNode {
    /// 单帧内严格单调递增的录制序事件 ID（从 `0` 开始）。
    pub event_id: u32,
    /// 父事件 ID（根节点为 `None`）。
    pub parent_id: Option<u32>,
    /// 人类可读的英文事件名。
    pub name: String,
    /// 事件分类与结构化参数。
    pub kind: PassEventKind,
    /// 起始时间戳查询槽位（`Off`、不支持时间戳或超 128 槽截断时为 `None`）。
    pub start_mark: Option<u32>,
    /// 结束时间戳查询槽位（`Off`、不支持时间戳或超 128 槽截断时为 `None`）。
    pub end_mark: Option<u32>,
    /// 该节点 GPU 实测耗时（毫秒）；不可用或截断时为 `None`。
    pub gpu_ms: Option<f32>,
    /// 关联的起始图元索引。
    pub primitive_start: u32,
    /// 关联的图元数量。
    pub primitive_count: u32,
    /// 若该事件关联 `indirect.comp` 或图形绘制，携带真实异步回读的 Indirect 统计与参数。
    pub indirect: Option<IndirectDrawReadback>,
    /// 该事件关联的锚点 RT 快照索引列表（索引到 `RenderFrameCapture::rt_snapshots`）。
    pub rt_snapshot_indices: Vec<usize>,
}

/// 混合 RT 截存锚点分类（仅截存不可重放或高价值锚点）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RtAnchorKind {
    /// 活跃 `CustomViewport` 离屏解析颜色结果。
    CustomViewportColor {
        /// 视口 ID。
        viewport_id: ViewportId,
        /// 调试标签。
        debug_label: String,
    },
    /// 活跃 `CustomViewport` 离屏深度结果（仅 MSAA 1x 时截存）。
    CustomViewportDepth {
        /// 视口 ID。
        viewport_id: ViewportId,
        /// 调试标签。
        debug_label: String,
    },
    /// 存在 `Backdrop` 时的关键合成前颜色锚点。
    BackdropPreComposite {
        /// 对应的 `split_z` 层级。
        split_z: u16,
    },
    /// 帧末最终合成颜色目标。
    FinalColor,
    /// 末段图形 Pass 结束后的 `D32_SFLOAT` 深度目标。
    FinalDepth,
}

/// 单张截存锚点 RT 的纯数据元信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtSnapshotMeta {
    /// 锚点分类。
    pub anchor: RtAnchorKind,
    /// 关联的 `PassEventNode::event_id`。
    pub event_id: u32,
    /// 物理宽度（像素）。
    pub width: u32,
    /// 物理高度（像素）。
    pub height: u32,
    /// Vulkan 像素格式。
    pub format: vk::Format,
    /// 是否为深度附件（`D32_SFLOAT`）。
    pub is_depth: bool,
    /// 驱动实际分配显存字节数。
    pub allocation_bytes: u64,
}

/// 单帧截存所拥有的独立离屏 GPU 纹理快照。
#[derive(Debug)]
pub struct CapturedRtTexture {
    /// 纯数据元信息。
    pub meta: RtSnapshotMeta,
    /// 独立离屏图像句柄。
    pub image: vk::Image,
    /// 独立显存句柄。
    pub memory: vk::DeviceMemory,
    /// 供零拷贝预览或重放采样的图像视图。
    pub view: vk::ImageView,
    /// 截存拷贝完成后的当前 Vulkan 图像布局。
    pub layout: vk::ImageLayout,
}

impl CapturedRtTexture {
    /// 销毁该截存快照持有的 Vulkan 图像、视图与显存。
    ///
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区引用本图像（且已从预览槽位解绑）。
    pub unsafe fn destroy(&self, gpu: &Gpu) {
        // SAFETY: 调用方保证已无在飞 GPU 引用。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }

    /// 阻塞回读 `D32_SFLOAT` 深度快照为紧密排列的 `f32` 数组（行主序，`width * height`）。
    ///
    /// # Errors
    /// 当本快照非深度格式或 Vulkan 回读提交失败时返回 [`GpuError`]。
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

    /// 阻塞回读 4 字节/像素颜色快照为原始字节数组（`BGRA8` 或 `RGBA8`，取决于 `meta.format`）。
    ///
    /// # Errors
    /// 当本快照为深度格式或 Vulkan 回读提交失败时返回 [`GpuError`]。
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

    /// 将离屏快照图像拷贝至临时 `HostVisible` 暂存缓冲并同步读回原始字节。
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

/// 外部资源跨帧代次变更告警（重放不深拷贝整套图集，仅显式返回告警）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleResourceWarning {
    /// 资源可读标签。
    pub resource_label: String,
    /// 抓帧时刻记录的代次。
    pub captured_generation: u64,
    /// 重放时刻观察到的最新代次（已释放时为 `None`）。
    pub current_generation: Option<u64>,
}

/// 冻结 `SceneUpload` 时同步记录的外部纹理弱代次快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenExternalResourceRef {
    /// 外部 Bindless 槽位号。
    pub slot: u32,
    /// 资源调试标签。
    pub label: String,
    /// 槽位绑定代次。
    pub generation: u64,
    /// 内容更新代次。
    pub content_generation: u64,
}

/// 冻结的 `SceneUpload` 四数组与相机/外部纹理代次快照（供 Wave 2 离屏按需重放与像素历史消费）。
#[derive(Clone, Debug, PartialEq)]
pub struct FrozenSceneData {
    /// 冻结图元数组。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 冻结变换数组。
    pub transforms: Vec<GpuTransform>,
    /// 冻结裁剪节点数组。
    pub clips: Vec<GpuClipNode>,
    /// 冻结扩展载荷数组。
    pub payloads: Vec<GpuPayload>,
    /// 冻结毛玻璃背景请求数组。
    pub backdrops: Vec<BackdropRequest>,
    /// 主 UI 相机。
    pub camera: Camera,
    /// 可选画布通道相机。
    pub canvas_camera: Option<Camera>,
    /// 前导画布图元数。
    pub canvas_primitive_count: u32,
    /// 排序键前缀。
    pub key_prefix: u64,
    /// 抓帧时的物理视口尺寸 `(width, height)`。
    pub viewport_extent: (u32, u32),
    /// 外部纹理/视频表面弱代次快照。
    pub external_resources: Vec<FrozenExternalResourceRef>,
}

/// 单帧真实 GPU 观测与捕获领域模型（F12 `Frame` 与 MCP `render_*` 的单一事实源）。
#[derive(Clone, Debug, PartialEq)]
pub struct RenderFrameCapture {
    /// 领域契约版本号（固定为 `CAPTURE_SCHEMA_VERSION = 1`）。
    pub schema_version: u32,
    /// 抓帧触发来源（本期固定为 `CaptureTrigger::Manual`）。
    pub trigger: CaptureTrigger,
    /// 本帧采集模式。
    pub mode: CaptureMode,
    /// 渲染器帧序号。
    pub frame_index: u64,
    /// 抓帧时刻的双层代次令牌。
    pub epoch: DualLayerEpoch,
    /// 抓帧时刻的物理视口尺寸 `(width, height)`。
    pub viewport_extent: (u32, u32),
    /// GPU 计时能力可用性。
    pub gpu_timing_availability: GpuMetricAvailability,
    /// 是否因超过 `MAX_QUERIES_PER_FRAME = 128` 槽位而安全截断部分时间戳。
    pub timestamps_truncated: bool,
    /// 本帧实际写入的 GPU 时间戳槽位数（`0..=128`）。
    pub used_timestamp_marks: u32,
    /// 抓帧之后视口是否发生过 `surface_epoch` 变更（Resize）。
    pub viewport_resized_since_capture: bool,
    /// 按需重放检测到的外部图集/视频表面代次漂移告警列表。
    pub stale_resources: Vec<StaleResourceWarning>,
    /// 从同一棵 `PassScope` 事件树同源派生的 F9 `FrameTiming`。
    pub frame_timing: Option<FrameTiming>,
    /// 整帧 GPU 实测总耗时（毫秒）；不可用时为 `None`。
    pub total_gpu_ms: Option<f32>,
    /// 真实 GPU Pass / Dispatch 事件树（按录制序排列）。
    pub events: Vec<PassEventNode>,
    /// 截存锚点 RT 纯数据元信息列表。
    pub rt_snapshots: Vec<RtSnapshotMeta>,
    /// 本帧截存锚点 RT 占用的总显存字节数。
    pub rt_snapshot_bytes: u64,
    /// 是否因触达单帧显存硬顶（1080p 64 MiB / 4K 96 MiB 或 4K 3 张上限）而跳过部分次要锚点。
    pub rt_budget_truncated: bool,
    /// 是否在无 `TRANSFER_SRC` 的外部交换链上启用了 Inspect 单帧离屏 Color 镜像兜底。
    pub used_swapchain_mirror: bool,
    /// `Inspect` 模式下冻结的场景快照（`TimingOnly` 下为 `None`）。
    pub frozen_scene: Option<FrozenSceneData>,
}

impl RenderFrameCapture {
    /// 创建无 GPU / 未观测时的诚实降级空捕获模型。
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

    /// 汇总本帧所有 Pass 的真实 Indirect 绘制批次总数；无 Indirect 回读时返回 `None`。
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

/// 完整的单帧捕获交付物：纯数据领域模型 + 可选的离屏 GPU 纹理快照所有权。
#[derive(Debug)]
pub struct FrameCaptureResult {
    /// 纯数据领域模型。
    pub capture: RenderFrameCapture,
    /// 本帧 `Inspect` 截存的独立离屏 GPU 纹理（与 `capture.rt_snapshots` 索引一一对应）。
    pub rt_textures: Vec<CapturedRtTexture>,
}

impl FrameCaptureResult {
    /// 释放本帧截存的全部离屏 GPU 纹理。
    ///
    /// # Safety
    /// 调用方须确保已无在飞命令缓冲区或预览槽位引用这些纹理。
    pub unsafe fn destroy_textures(&mut self, gpu: &Gpu) {
        for tex in self.rt_textures.drain(..) {
            // SAFETY: 调用方保证已无在飞引用。
            unsafe { tex.destroy(gpu) };
        }
    }
}

/// 单帧混合 RT 截存硬预算执行器（1080p <= 64 MiB；4K <= 96 MiB 且 <= 3 张全分辨率锚点）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RtCaptureBudget {
    max_bytes: u64,
    max_anchors: Option<usize>,
    used_bytes: u64,
    used_anchors: usize,
    truncated: bool,
}

impl RtCaptureBudget {
    /// 根据主视口物理尺寸构建单帧显存硬预算。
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

    /// 尝试预扣一张锚点 RT 的显存字节数；超限时返回 `false` 并置 `truncated = true`。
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

/// 估算单张 RT 图像所需字节数（用于预算预检，实际占用以 `vkGetImageMemoryRequirements` 为准）。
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

/// 从同一棵 `PassScope` 真实事件树同源派生 F9 `FrameTiming`（保证 F9 与 F12 100% 同源）。
///
/// 当事件树为空或没有任何有效 GPU 耗时时返回 `None`（诚实降级）。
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
            // `CustomViewportPreRender` 与 `CustomViewportRecordPass` 为 `CustomViewport` 的子节点，
            // 不重复计入顶层图形阶段耗时。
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

/// 单帧录制期间的 RT 截存收集器（归 `Renderer` 槽位持有，帧退役后交付给 `FrameCaptureResult`）。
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

    /// 录制将源图像拷贝至独立离屏快照纹理的 Vulkan 命令（仅在 `Inspect` 模式且预算允许时执行）。
    ///
    /// # Safety
    /// 调用方须保证 `cmd` 处于录制状态、`src_image` 处于 `src_layout` 且拥有 `TRANSFER_SRC` 用途。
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

/// 闭合 `CaptureSink::begin_scope` 时返回的轻量作用域令牌。
#[derive(Copy, Clone, Debug)]
pub(crate) struct PassScopeToken {
    pub(crate) event_id: u32,
    prev_parent: Option<u32>,
    end_stage: vk::PipelineStageFlags,
}

/// 帧录制期向子模块（如 `CustomViewportManager`）传入的零分配捕获汇聚器。
///
/// 当处于 `CaptureMode::Off` 时，调用方传入 `None` 以实现零分配、零分支开销。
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

    /// 开启一个嵌套事件节点并写入起始 GPU 时间戳（若已启用且未超 128 槽）。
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

    /// 闭合对应事件节点并写入结束 GPU 时间戳。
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

    /// 仅在 `Inspect` 模式下录制锚点 RT 拷贝并将其关联至 `event_id`。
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

/// RAII 通道作用域守卫：进入时写入起始时间戳并入栈事件节点，离开作用域时自动闭合。
///
/// 当 `sink` 为 `None`（`CaptureMode::Off`）时单分支零开销短路。
#[derive(Debug)]
pub(crate) struct PassScope<'a, 'b> {
    sink: Option<&'a mut CaptureSink<'b>>,
    token: Option<PassScopeToken>,
}

impl<'a, 'b> PassScope<'a, 'b> {
    /// 进入 RAII 通道作用域；`sink` 为 `None` 时零开销短路。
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
        // 1080p 单张 BGRA8 约 7.91 MiB（8,294,400 B），8 张总计 63.28 MiB <= 64 MiB，第 9 张必须被截断。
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

        // 4K 单张 BGRA8 约 31.64 MiB（33,177,600 B），3 张总计 94.92 MiB <= 96 MiB，第 4 张即便字节很小也受 3 张上限拦阻。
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

        // Resize：仅 surface_epoch 递增，不触发设备级强作废。
        let resized = DualLayerEpoch::new(3, 11);
        assert!(!captured.is_device_invalidated(resized));
        assert!(captured.is_surface_resized(resized));

        // DeviceLost：device_epoch 递增，触发强作废。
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
            // 子节点不得被重复累加。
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
