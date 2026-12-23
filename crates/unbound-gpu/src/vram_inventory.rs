//! GPU 显存资源只读盘点（L1/L2 快照）与非阻塞离屏采样读回契约（ADR-0083）。
//!
//! 本模块提供：
//! - 12 类与 [`GpuMemoryLedger`](crate::GpuMemoryLedger) 严格 1-to-1 对齐的 [`VramCategory`]；
//! - L1 总览快照 [`GpuVramInventorySnapshot`]（12 类分类账 + `pipeline_internal_bytes` + 5 路
//!   [`VramStagingBreakdown`] + 逐页/逐资源头信息 [`VramResourceSummary`]，零子项数组）；
//! - L2 按需子项结构 [`VramSubItem`] / [`VramSubItemRect`]；
//! - 离屏采样 Blit 读回参数与状态 [`TextureReadbackRequest`] / [`TextureReadbackResult`]。

use crate::data::{ExternalTextureFilter, ImageChannelMask};
use crate::device::VramBudgetAvailability;
use crate::frame::GpuMemoryLedger;

/// 12 类互不重叠的显存资源分类（与 `GpuMemoryLedger` 12 核心字段严格 1-to-1 对齐）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VramCategory {
    /// R8 字形与图标图集页。
    GlyphAtlas = 0,
    /// RGBA8 图像、图标与彩色字形图集页。
    ImageAtlas = 1,
    /// 动态 RGBA8 瓦片图集页。
    TileAtlas = 2,
    /// 动态 BC7 压缩图集页与独立 BC7 纹理。
    Bc7Atlas = 3,
    /// 渲染器托管外部 RGBA8 纹理（含计算模糊输出）。
    ExternalTexture = 4,
    /// 视频表面目标 RGBA8 纹理与 YUV 源平面。
    VideoSurface = 5,
    /// 离屏 3D 视口（Resolve + MSAA + Depth）。
    CustomViewport = 6,
    /// 背景亚克力模糊池与中转附件。
    BackdropBlur = 7,
    /// 窗口交换链后备缓冲（估算值）。
    Swapchain = 8,
    /// TLSF 持久化场景显存池。
    PersistentPool = 9,
    /// 逐帧环形瞬态上传缓冲。
    TransientRing = 10,
    /// 5 路宿主可见 Staging 缓冲聚合。
    Staging = 11,
}

impl VramCategory {
    /// 全部 12 类显存分类，按 `GpuMemoryLedger` 对应顺序排列。
    pub const ALL: [Self; 12] = [
        Self::GlyphAtlas,
        Self::ImageAtlas,
        Self::TileAtlas,
        Self::Bc7Atlas,
        Self::ExternalTexture,
        Self::VideoSurface,
        Self::CustomViewport,
        Self::BackdropBlur,
        Self::Swapchain,
        Self::PersistentPool,
        Self::TransientRing,
        Self::Staging,
    ];

    /// 返回对应的枚举下标（`0..12`）。
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// 显存资源物理条目细分类别。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramResourceKind {
    /// R8 字形/图标图集单页。
    GlyphAtlasPage,
    /// RGBA8 图像/图标/彩色字形图集单页。
    ImageAtlasPage,
    /// RGBA8 瓦片图集单页。
    TileAtlasPage,
    /// BC7 块压缩图集单页。
    Bc7AtlasPage,
    /// 独立大尺寸 BC7 外部纹理。
    Bc7ExternalImage,
    /// 常规托管外部 RGBA8 纹理。
    ExternalTexture,
    /// 计算模糊输出外部 RGBA8 纹理（含 `STORAGE` 用途）。
    ExternalBlurTexture,
    /// 视频表面（含 `target_rgba` 与 YUV 原始平面）。
    VideoSurface,
    /// 离屏 3D 视口附件集合（Resolve + MSAA + Depth）。
    CustomViewport,
    /// 背景模糊金字塔桶纹理。
    BackdropBlurTarget,
    /// 交换链无 `SAMPLED` 用途时的离屏中转附件。
    BackdropScratch,
    /// 窗口交换链后备缓冲。
    Swapchain,
    /// TLSF 持久化场景池设备缓冲。
    PersistentPool,
    /// 逐帧环形瞬态上传缓冲。
    TransientRing,
    /// 宿主可见 Staging 缓冲分项。
    StagingBuffer,
}

/// 不可直接在主通道零拷贝采样预览或导出的技术原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramUnsampleableReason {
    /// 深度缓冲或 MSAA 附件未启用 `SAMPLED` 用途位。
    DepthOrMsaaNoSampledUsage,
    /// 交换链后备缓冲仅用于呈现，不保证具备 `SAMPLED` 用途。
    SwapchainPresentOnly,
    /// `BackdropScratch` 为本帧活跃颜色附件，主通道采样将导致读写冒险。
    BackdropScratchActiveTarget,
    /// `BlurTargets` 常驻 `GENERAL` 布局，未绑定到只读 Bindless 槽位。
    BlurTargetGeneralLayout,
    /// 视频原始 YUV 平面为多平面非 RGBA 格式，仅 `target_rgba` 可采样。
    VideoYuvPlanarSource,
    /// 线性存储或传输缓冲，非纹理图像。
    NonTextureBuffer,
}

/// 图集子项像素矩形（单位：像素）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct VramSubItemRect {
    /// 左上角 X 坐标（像素）。
    pub x: u32,
    /// 左上角 Y 坐标（像素）。
    pub y: u32,
    /// 宽度（像素）。
    pub width: u32,
    /// 高度（像素）。
    pub height: u32,
}

/// L2 按需采集的图集装箱子项明细。
#[derive(Clone, Debug, PartialEq)]
pub struct VramSubItem {
    /// 子项显示标签（优先 `debug_label`，缺省为框架语义描述）。
    pub label: String,
    /// 物理纹理中的像素矩形。
    pub pixel_rect: VramSubItemRect,
    /// 归一化 UV 矩形 `[u_min, v_min, u_max, v_max]`。
    pub uv_rect: [f32; 4],
    /// 子项估算占用字节数。
    pub bytes: u64,
    /// 补充元信息（如格式、码点、图集档位或预旋转标记）。
    pub meta: String,
}

/// L1 显存资源头信息摘要（不包含子项数组，满足懒加载要求）。
#[derive(Clone, Debug, PartialEq)]
pub struct VramResourceSummary {
    /// 快照内确定性唯一资源 ID。
    pub id: u64,
    /// 物理资源细分类别。
    pub kind: VramResourceKind,
    /// 归属的 12 类显存分类。
    pub category: VramCategory,
    /// 宿主可选注入的语义调试标签（未注入时为 `None`）。
    pub debug_label: Option<String>,
    /// 像素格式或缓冲类型描述（英文稳定标识符）。
    pub format: String,
    /// 逻辑/物理宽度（像素；线性缓冲时为 `0`）。
    pub width: u32,
    /// 逻辑/物理高度（像素；线性缓冲时为 `0`）。
    pub height: u32,
    /// 驱动实际分配或计账的显存/缓冲字节数（`requirements.size` 或缓冲容量）。
    pub allocation_bytes: u64,
    /// 理论像素/载荷估算字节数。
    pub estimated_bytes: u64,
    /// 是否仅基于理论估算（例如 Swapchain）。
    pub is_estimated_only: bool,
    /// 绑定的外部或内部 Bindless 槽位（若适用）。
    pub bindless_slot: Option<u32>,
    /// 图集层索引（若为 `AtlasSet` 分页资源）。
    pub layer_index: Option<u32>,
    /// 图集装箱或显存池占用率（`0.0..=1.0`，不适用时为 `None`）。
    pub occupancy_ratio: Option<f32>,
    /// 装箱子项计数（仅头计数，L1 不附带子项数组）。
    pub sub_item_count: u32,
    /// 是否支持零拷贝主通道采样预览及离屏 Blit PNG 导出。
    pub previewable: bool,
    /// 若不可采样，标注具体技术原因。
    pub unsampleable_reason: Option<VramUnsampleableReason>,
    /// 资源绑定或分配代次（用于跨帧/冻结态校验）。
    pub generation: u64,
}

/// 5 路宿主可见 Staging 缓冲分解（含延迟退役队列中的 Staging 缓冲）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VramStagingBreakdown {
    /// 核心渲染器通用回读 Staging 与 `ExternalTextureManager` 帧初异步 Staging 环总字节数。
    pub core_staging_bytes: u64,
    /// `TileAtlasManager` Staging 环与延迟销毁队列总字节数。
    pub tile_atlas_staging_bytes: u64,
    /// `Bc7AtlasManager` Staging 环与延迟销毁队列总字节数。
    pub bc7_atlas_staging_bytes: u64,
    /// `VideoSurfaceManager` Staging 环与延迟销毁队列总字节数。
    pub video_staging_bytes: u64,
    /// `AtlasSet` 帧初异步 Staging 环与持久化回退 Staging 总字节数。
    pub atlas_staging_bytes: u64,
    /// 上述各子系统中处于延迟销毁队列等待围栏退役的 Staging 字节数汇总。
    pub deferred_staging_bytes: u64,
}

impl VramStagingBreakdown {
    /// 返回 5 路 Staging 缓冲字节总和（应与 `GpuMemoryLedger::staging_bytes` 严格一致）。
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.core_staging_bytes
            .saturating_add(self.tile_atlas_staging_bytes)
            .saturating_add(self.bc7_atlas_staging_bytes)
            .saturating_add(self.video_staging_bytes)
            .saturating_add(self.atlas_staging_bytes)
    }
}

/// 显存预算与追踪差额摘要。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VramBudgetSummary {
    /// 12 类已追踪显存总字节数。
    pub tracked_total_bytes: u64,
    /// 渲染管线内部辅助缓冲与每帧深度附件总字节数（未计入 12 类业务账本）。
    pub pipeline_internal_bytes: u64,
    /// 块式子分配器活跃块总容量扣除已分配子区间字节后的内部冗余/空闲字节数。
    pub suballocator_slack_bytes: u64,
    /// `VK_EXT_memory_budget` 上报的驱动实际设备本地显存占用（若可用）。
    pub driver_usage_bytes: Option<u64>,
    /// `VK_EXT_memory_budget` 上报的驱动显存预算（若可用）。
    pub driver_budget_bytes: Option<u64>,
    /// 驱动实际占用扣除已追踪总量、管线内部字节与子分配器冗余字节后的差值。
    pub uncategorized_delta_bytes: Option<u64>,
    /// 当前是否运行在 CPU 软光栅化驱动（如 Lavapipe / SwiftShader）。
    pub is_software_rasterizer: bool,
    /// 硬件预算遥测可用性状态。
    pub availability: VramBudgetAvailability,
}

/// 计算驱动显存实际占用扣除 12 类已追踪总量与管线内部字节后的未分类差值。
#[inline]
#[must_use]
pub const fn compute_uncategorized_delta_bytes(
    driver_usage_bytes: u64,
    tracked_total_bytes: u64,
    pipeline_internal_bytes: u64,
) -> u64 {
    driver_usage_bytes.saturating_sub(tracked_total_bytes.saturating_add(pipeline_internal_bytes))
}

/// 计算驱动显存实际占用扣除已追踪总量、管线内部字节及子分配器冗余字节后的未分类差值。
#[inline]
#[must_use]
pub const fn compute_uncategorized_delta_with_slack(
    driver_usage_bytes: u64,
    tracked_total_bytes: u64,
    pipeline_internal_bytes: u64,
    suballocator_slack_bytes: u64,
) -> u64 {
    driver_usage_bytes.saturating_sub(
        tracked_total_bytes
            .saturating_add(pipeline_internal_bytes)
            .saturating_add(suballocator_slack_bytes),
    )
}

/// 聚合同一 `VkDevice` 下多个窗口 `Renderer` 的显存盘点快照。
///
/// - `ledger`、`category_bytes`、`pipeline_internal_bytes`、`staging_breakdown` 与
///   `transient_ring` 的容量/占用/峰值/溢出次数按各窗口饱和求和；
/// - `suballocator_slack_bytes`、`driver_usage_bytes` 与 `driver_budget_bytes` 来自同一物理设备/子分配器，
///   取最大值/首个可用值以避免跨窗口重复计入；
/// - `uncategorized_delta_bytes` 基于聚合后的 `tracked_total_bytes`、`pipeline_internal_bytes`
///   与去重后的 `suballocator_slack_bytes` 重新计算。
///
/// 若 `snapshots` 为空则返回 `None`。
#[must_use]
pub fn aggregate_vram_inventory_snapshots(
    snapshots: &[&GpuVramInventorySnapshot],
) -> Option<GpuVramInventorySnapshot> {
    let first = *snapshots.first()?;
    if snapshots.len() == 1 {
        let mut single = first.clone();
        if let Some(usage) = single.budget.driver_usage_bytes {
            single.budget.uncategorized_delta_bytes = Some(compute_uncategorized_delta_with_slack(
                usage,
                single.budget.tracked_total_bytes,
                single.budget.pipeline_internal_bytes,
                single.budget.suballocator_slack_bytes,
            ));
        }
        return Some(single);
    }

    let mut ledger = GpuMemoryLedger::default();
    let mut pipeline_internal_bytes = 0u64;
    let mut suballocator_slack_bytes = 0u64;
    let mut staging_breakdown = VramStagingBreakdown::default();
    let mut transient_ring = TransientRingInventoryInfo::default();
    let mut driver_usage_bytes: Option<u64> = None;
    let mut driver_budget_bytes: Option<u64> = None;
    let mut is_software_rasterizer = false;
    let mut availability = first.budget.availability;
    let total_resources: usize = snapshots.iter().map(|s| s.resources.len()).sum();
    let mut resources = Vec::with_capacity(total_resources);

    for snap in snapshots {
        ledger.persistent_pool_bytes = ledger
            .persistent_pool_bytes
            .saturating_add(snap.ledger.persistent_pool_bytes);
        ledger.persistent_pool_used_bytes = ledger
            .persistent_pool_used_bytes
            .saturating_add(snap.ledger.persistent_pool_used_bytes);
        ledger.quarantined_bytes = ledger
            .quarantined_bytes
            .saturating_add(snap.ledger.quarantined_bytes);
        ledger.transient_ring_bytes = ledger
            .transient_ring_bytes
            .saturating_add(snap.ledger.transient_ring_bytes);
        ledger.transient_ring_used_bytes = ledger
            .transient_ring_used_bytes
            .saturating_add(snap.ledger.transient_ring_used_bytes);
        ledger.staging_bytes = ledger
            .staging_bytes
            .saturating_add(snap.ledger.staging_bytes);
        ledger.glyph_atlas_bytes = ledger
            .glyph_atlas_bytes
            .saturating_add(snap.ledger.glyph_atlas_bytes);
        ledger.image_atlas_bytes = ledger
            .image_atlas_bytes
            .saturating_add(snap.ledger.image_atlas_bytes);
        ledger.tile_atlas_bytes = ledger
            .tile_atlas_bytes
            .saturating_add(snap.ledger.tile_atlas_bytes);
        ledger.bc7_atlas_bytes = ledger
            .bc7_atlas_bytes
            .saturating_add(snap.ledger.bc7_atlas_bytes);
        ledger.external_texture_bytes = ledger
            .external_texture_bytes
            .saturating_add(snap.ledger.external_texture_bytes);
        ledger.custom_viewport_bytes = ledger
            .custom_viewport_bytes
            .saturating_add(snap.ledger.custom_viewport_bytes);
        ledger.backdrop_blur_bytes = ledger
            .backdrop_blur_bytes
            .saturating_add(snap.ledger.backdrop_blur_bytes);
        ledger.video_surface_bytes = ledger
            .video_surface_bytes
            .saturating_add(snap.ledger.video_surface_bytes);
        ledger.swapchain_bytes = ledger
            .swapchain_bytes
            .saturating_add(snap.ledger.swapchain_bytes);

        pipeline_internal_bytes =
            pipeline_internal_bytes.saturating_add(snap.pipeline_internal_bytes);
        // 同一 `VkDevice` 共享同一个 `SubAllocator`，取最大值避免跨窗口重复计数。
        suballocator_slack_bytes =
            suballocator_slack_bytes.max(snap.budget.suballocator_slack_bytes);

        staging_breakdown.core_staging_bytes = staging_breakdown
            .core_staging_bytes
            .saturating_add(snap.staging_breakdown.core_staging_bytes);
        staging_breakdown.tile_atlas_staging_bytes = staging_breakdown
            .tile_atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.tile_atlas_staging_bytes);
        staging_breakdown.bc7_atlas_staging_bytes = staging_breakdown
            .bc7_atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.bc7_atlas_staging_bytes);
        staging_breakdown.video_staging_bytes = staging_breakdown
            .video_staging_bytes
            .saturating_add(snap.staging_breakdown.video_staging_bytes);
        staging_breakdown.atlas_staging_bytes = staging_breakdown
            .atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.atlas_staging_bytes);
        staging_breakdown.deferred_staging_bytes = staging_breakdown
            .deferred_staging_bytes
            .saturating_add(snap.staging_breakdown.deferred_staging_bytes);

        transient_ring.slot_capacity_bytes = transient_ring
            .slot_capacity_bytes
            .saturating_add(snap.transient_ring.slot_capacity_bytes);
        transient_ring.frames_in_flight = transient_ring
            .frames_in_flight
            .max(snap.transient_ring.frames_in_flight);
        transient_ring.frame_used_bytes = transient_ring
            .frame_used_bytes
            .saturating_add(snap.transient_ring.frame_used_bytes);
        transient_ring.high_water_bytes = transient_ring
            .high_water_bytes
            .saturating_add(snap.transient_ring.high_water_bytes);
        transient_ring.overflows = transient_ring
            .overflows
            .saturating_add(snap.transient_ring.overflows);

        if snap.budget.availability == VramBudgetAvailability::Available {
            availability = VramBudgetAvailability::Available;
            if driver_usage_bytes.is_none() {
                driver_usage_bytes = snap.budget.driver_usage_bytes;
            }
            if driver_budget_bytes.is_none() {
                driver_budget_bytes = snap.budget.driver_budget_bytes;
            }
        }
        is_software_rasterizer |= snap.budget.is_software_rasterizer;
        resources.extend(snap.resources.iter().cloned());
    }

    let tracked_total_bytes = ledger.total_tracked_bytes();
    let category_bytes = GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger);
    let uncategorized_delta_bytes = driver_usage_bytes.map(|usage| {
        compute_uncategorized_delta_with_slack(
            usage,
            tracked_total_bytes,
            pipeline_internal_bytes,
            suballocator_slack_bytes,
        )
    });

    Some(GpuVramInventorySnapshot {
        ledger,
        category_bytes,
        pipeline_internal_bytes,
        staging_breakdown,
        budget: VramBudgetSummary {
            tracked_total_bytes,
            pipeline_internal_bytes,
            suballocator_slack_bytes,
            driver_usage_bytes,
            driver_budget_bytes,
            uncategorized_delta_bytes,
            is_software_rasterizer,
            availability,
        },
        transient_ring,
        resources,
    })
}

/// 外部交换链传入快照的几何与显存估算元数据。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SwapchainVramMeta {
    /// 交换链图像宽度（像素）。
    pub width: u32,
    /// 交换链图像高度（像素）。
    pub height: u32,
    /// 交换链后备缓冲图像张数。
    pub image_count: u32,
    /// 交换链像素格式。
    pub format: ash::vk::Format,
    /// 理论估算显存字节数（`width * height * bpp * image_count`）。
    pub estimated_bytes: u64,
}

impl Default for SwapchainVramMeta {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            image_count: 0,
            format: ash::vk::Format::UNDEFINED,
            estimated_bytes: 0,
        }
    }
}

/// `TransientRing` 瞬态环运行期诊断摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TransientRingInventoryInfo {
    /// 单帧槽位容量（字节）。
    pub slot_capacity_bytes: u32,
    /// 在飞帧数（槽位总数）。
    pub frames_in_flight: u32,
    /// 当前活跃槽位已用字节数。
    pub frame_used_bytes: u32,
    /// 历史峰值已用字节数。
    pub high_water_bytes: u32,
    /// 累计溢出/扩容次数。
    pub overflows: u64,
}

/// L1 显存资源只读盘点总览快照。
#[derive(Clone, Debug, PartialEq)]
pub struct GpuVramInventorySnapshot {
    /// 12 类核心显存分类账（保持向后兼容）。
    pub ledger: GpuMemoryLedger,
    /// 按 [`VramCategory::ALL`] 顺序对齐的 12 类精确字节数组。
    pub category_bytes: [u64; 12],
    /// 管线内部缓冲（LUT、排序键/索引、命令/计数器、散布补丁及每帧深度附件）总字节数。
    pub pipeline_internal_bytes: u64,
    /// 5 路宿主可见 Staging 缓冲细分（含延迟退役队列）。
    pub staging_breakdown: VramStagingBreakdown,
    /// 硬件显存预算与追踪差额摘要。
    pub budget: VramBudgetSummary,
    /// `TransientRing` 诊断摘要。
    pub transient_ring: TransientRingInventoryInfo,
    /// 逐页/逐资源 L1 头信息列表（零子项数组）。
    pub resources: Vec<VramResourceSummary>,
}

impl GpuVramInventorySnapshot {
    /// 返回 12 类显存字节配列求和。
    #[must_use]
    pub fn category_sum(&self) -> u64 {
        self.category_bytes
            .iter()
            .fold(0u64, |acc, &bytes| acc.saturating_add(bytes))
    }

    /// 返回指定分类的字节数。
    #[must_use]
    pub const fn bytes_for(&self, category: VramCategory) -> u64 {
        self.category_bytes[category.index()]
    }

    /// 构造与 `GpuMemoryLedger` 严格对齐的 12 类字节数组。
    #[must_use]
    pub const fn category_bytes_from_ledger(ledger: &GpuMemoryLedger) -> [u64; 12] {
        [
            ledger.glyph_atlas_bytes,
            ledger.image_atlas_bytes,
            ledger.tile_atlas_bytes,
            ledger.bc7_atlas_bytes,
            ledger.external_texture_bytes,
            ledger.video_surface_bytes,
            ledger.custom_viewport_bytes,
            ledger.backdrop_blur_bytes,
            ledger.swapchain_bytes,
            ledger.persistent_pool_bytes,
            ledger.transient_ring_bytes,
            ledger.staging_bytes,
        ]
    }
}

/// 离屏采样 Blit 读回源纹理目标定位。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReadbackTextureSource {
    /// 内部 `AtlasSet` R8 图集页（层索引 `0..64`）。
    AtlasR8Layer(u32),
    /// 内部 `AtlasSet` RGBA8 图集页（层索引 `0..48`）。
    AtlasRgba8Layer(u32),
    /// 外部 Bindless 槽位（`48..560`，覆盖 ExternalTexture / TileAtlas / BC7 / Video / CustomViewport Resolve）。
    ExternalSlot(u32),
}

/// 离屏采样 Blit 读回请求参数（支持整页或裁切区域及着色器通道/线性标志）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TextureReadbackRequest {
    /// 源纹理定位。
    pub source: ReadbackTextureSource,
    /// 源纹理裁切矩形左上角 X（像素）。
    pub src_x: u32,
    /// 源纹理裁切矩形左上角 Y（像素）。
    pub src_y: u32,
    /// 裁切宽度（像素，必须大于 0）。
    pub width: u32,
    /// 裁切高度（像素，必须大于 0）。
    pub height: u32,
    /// 源纹理总宽度（像素，用于计算 UV 裁切比例）。
    pub source_width: u32,
    /// 源纹理总高度（像素，用于计算 UV 裁切比例）。
    pub source_height: u32,
    /// 通道检视掩码。
    pub channel_mask: ImageChannelMask,
    /// 是否禁用源 Alpha 通道（强制输出不透明）。
    pub disable_alpha: bool,
    /// 是否跳过 `srgb_to_linear` 软件解码（推荐 `UNORM` 存 sRGB 直通导出或线性数据源开启）。
    pub linear_source: bool,
    /// 是否逆时针旋转 90° 还原（用于顺时针预旋转 BC7 缩略图）。
    pub rotate_ccw90: bool,
    /// 是否使用最近邻采样（默认精确像素 1:1 采样）。
    pub nearest_filter: bool,
}

impl TextureReadbackRequest {
    /// 构造整张纹理直通导出请求。
    #[must_use]
    pub const fn full(source: ReadbackTextureSource, width: u32, height: u32) -> Self {
        Self {
            source,
            src_x: 0,
            src_y: 0,
            width,
            height,
            source_width: width,
            source_height: height,
            channel_mask: ImageChannelMask::Rgba,
            disable_alpha: false,
            linear_source: true,
            rotate_ccw90: false,
            nearest_filter: true,
        }
    }

    /// 构造 `GpuPayload::flags` 位掩码。
    #[must_use]
    pub const fn payload_flags(&self) -> u32 {
        let mut flags = (self.channel_mask as u32) & crate::data::IMAGE_CHANNEL_MASK;
        if self.disable_alpha {
            flags |= crate::data::IMAGE_FLAG_DISABLE_ALPHA;
        }
        if self.nearest_filter {
            flags |= (ExternalTextureFilter::Nearest as u32) << crate::data::IMAGE_FILTER_SHIFT;
        }
        if self.rotate_ccw90 {
            flags |= crate::data::IMAGE_FLAG_ROTATE_CCW90;
        }
        if self.linear_source {
            flags |= crate::data::IMAGE_FLAG_LINEAR_SOURCE;
        }
        flags
    }

    /// 计算归一化 UV 裁切范围 `(uv_min, uv_max)`。
    #[must_use]
    pub fn uv_bounds(&self) -> ([f32; 2], [f32; 2]) {
        let sw = self.source_width.max(1) as f32;
        let sh = self.source_height.max(1) as f32;
        let u0 = (self.src_x as f32 / sw).clamp(0.0, 1.0);
        let v0 = (self.src_y as f32 / sh).clamp(0.0, 1.0);
        let u1 = ((self.src_x.saturating_add(self.width)) as f32 / sw).clamp(0.0, 1.0);
        let v1 = ((self.src_y.saturating_add(self.height)) as f32 / sh).clamp(0.0, 1.0);
        ([u0, v0], [u1, v1])
    }
}

/// 离屏采样 Blit 读回完成结果（紧凑 `RGBA8_UNORM` 像素数组）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureReadbackResult {
    /// 输出图像宽度（像素）。
    pub width: u32,
    /// 输出图像高度（像素）。
    pub height: u32,
    /// 紧凑排列的 `RGBA8_UNORM` 像素字节（长度 `width * height * 4`）。
    pub rgba8: Vec<u8>,
}

/// 提取显存格式字符串中的主格式标识符（去除首尾空白、尾随附注与可选 `VK_FORMAT_` 前缀）。
#[inline]
fn normalize_vram_format_token(fmt: &str) -> &str {
    let token = fmt.split_whitespace().next().unwrap_or("");
    let bytes = token.as_bytes();
    if bytes.len() >= 10 && bytes[..10].eq_ignore_ascii_case(b"VK_FORMAT_") {
        token.get(10..).unwrap_or(token)
    } else {
        token
    }
}

/// 检查 `haystack` 中是否以 ASCII 大小写不敏感方式包含 `needle`。
#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// 判定显存资源格式字符串是否为单通道 `R8` / `R8_*` 格式（单一真源）。
///
/// 精确匹配单通道 `R8` 与 `R8_*`（如 `R8_UNORM`、`R8_SRGB`、`R8_UINT`），
/// 严格排除 `R8G8*`、`R8G8B8A8_*` 等多通道格式。
#[must_use]
pub fn vram_format_is_single_channel_r8(fmt: &str) -> bool {
    let token = normalize_vram_format_token(fmt);
    let bytes = token.as_bytes();
    bytes.eq_ignore_ascii_case(b"R8")
        || (bytes.len() > 3 && bytes[..3].eq_ignore_ascii_case(b"R8_"))
}

/// 判定显存资源在零拷贝预览或离屏读回时是否需要开启 `IMAGE_FLAG_LINEAR_SOURCE`（单一真源）。
///
/// 返回 `true` 的情形（采样器读出即线性数据，着色器须跳过软件 `srgb_to_linear`）：
/// - 单通道 `R8` / `R8_*` 掩码与覆盖率纹理；
/// - 浮点 / HDR 格式（含 `*SFLOAT` / `*UFLOAT`，如 `R16G16B16A16_SFLOAT`、`R32_SFLOAT`）；
/// - 硬件采样时已自动完成 sRGB 到线性转换的 `*_SRGB` 格式（如 `R8G8B8A8_SRGB`、`BC7_SRGB_BLOCK`）。
///
/// 返回 `false` 的情形：承载 sRGB 编码色彩的 `UNORM` 纹理（如 `R8G8B8A8_UNORM`、
/// `B8G8R8A8_UNORM`、`BC7_UNORM_BLOCK`）及非纹理缓冲。
#[must_use]
pub fn vram_format_needs_linear_source(fmt: &str) -> bool {
    if vram_format_is_single_channel_r8(fmt) {
        return true;
    }
    let token = normalize_vram_format_token(fmt);
    if token.is_empty() {
        return false;
    }
    if contains_ascii_case_insensitive(token, "SFLOAT")
        || contains_ascii_case_insensitive(token, "UFLOAT")
    {
        return true;
    }
    let bytes = token.as_bytes();
    let ends_with_srgb = bytes.len() > 5 && bytes[bytes.len() - 5..].eq_ignore_ascii_case(b"_SRGB");
    ends_with_srgb || contains_ascii_case_insensitive(token, "_SRGB_")
}

/// 稳定分配确定性资源 ID（高 8 位编码分类，低 56 位为页/槽位/句柄序号）。
#[inline]
#[must_use]
pub const fn encode_vram_resource_id(category: VramCategory, sub_kind: u8, local_id: u64) -> u64 {
    ((category as u64) << 56) | ((sub_kind as u64) << 48) | (local_id & 0x0000_FFFF_FFFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::IMAGE_FLAG_LINEAR_SOURCE;

    #[test]
    fn category_bytes_match_ledger_12_fields_exactly() {
        let ledger = GpuMemoryLedger {
            persistent_pool_bytes: 100,
            persistent_pool_used_bytes: 40,
            quarantined_bytes: 10,
            transient_ring_bytes: 200,
            transient_ring_used_bytes: 50,
            staging_bytes: 300,
            glyph_atlas_bytes: 400,
            image_atlas_bytes: 500,
            tile_atlas_bytes: 600,
            bc7_atlas_bytes: 700,
            external_texture_bytes: 800,
            custom_viewport_bytes: 900,
            backdrop_blur_bytes: 1000,
            video_surface_bytes: 1100,
            swapchain_bytes: 1200,
        };
        let cats = GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger);
        let sum: u64 = cats.iter().sum();
        assert_eq!(sum, ledger.total_tracked_bytes());
        assert_eq!(cats[VramCategory::GlyphAtlas.index()], 400);
        assert_eq!(cats[VramCategory::Staging.index()], 300);
        assert_eq!(cats[VramCategory::Swapchain.index()], 1200);
    }

    #[test]
    fn readback_request_payload_flags_and_uv_bounds() {
        let mut req = TextureReadbackRequest::full(ReadbackTextureSource::ExternalSlot(48), 64, 32);
        req.src_x = 16;
        req.src_y = 8;
        req.source_width = 128;
        req.source_height = 64;
        req.channel_mask = ImageChannelMask::Red;
        req.disable_alpha = true;
        req.rotate_ccw90 = true;

        let flags = req.payload_flags();
        assert_eq!(flags & crate::data::IMAGE_CHANNEL_MASK, 1);
        assert_ne!(flags & crate::data::IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_ne!(flags & crate::data::IMAGE_FLAG_ROTATE_CCW90, 0);
        assert_ne!(flags & IMAGE_FLAG_LINEAR_SOURCE, 0);

        let (uv0, uv1) = req.uv_bounds();
        assert!((uv0[0] - 0.125).abs() < 1e-6);
        assert!((uv0[1] - 0.125).abs() < 1e-6);
        assert!((uv1[0] - 0.625).abs() < 1e-6);
        assert!((uv1[1] - 0.625).abs() < 1e-6);
    }

    #[test]
    fn vram_format_single_channel_r8_matches_only_single_channel_variants() {
        for matched in [
            "R8",
            "R8_UNORM",
            "R8_SRGB",
            "R8_SNORM",
            "R8_UINT",
            "r8_unorm",
            "  R8_UNORM  ",
            "VK_FORMAT_R8_UNORM",
            "R8_UNORM (x2)",
        ] {
            assert!(
                vram_format_is_single_channel_r8(matched),
                "expected single-channel R8 for {matched:?}"
            );
        }

        for rejected in [
            "",
            "R8_",
            "R8G8",
            "R8G8_UNORM",
            "R8G8B8_UNORM",
            "R8G8B8A8_UNORM",
            "R8G8B8A8_SRGB",
            "B8G8R8A8_UNORM",
            "R16_UNORM",
            "R32_SFLOAT",
            "BC7_UNORM_BLOCK",
            "RGBA8 + Nv12 (2 planes)",
        ] {
            assert!(
                !vram_format_is_single_channel_r8(rejected),
                "expected non-R8 for {rejected:?}"
            );
        }
    }

    #[test]
    fn vram_format_needs_linear_source_truth_table() {
        for linear in [
            "R8",
            "R8_UNORM",
            "R8_SRGB",
            "VK_FORMAT_R8_UNORM",
            "R16G16B16A16_SFLOAT",
            "R32_SFLOAT",
            "R16_SFLOAT",
            "B10G11R11_UFLOAT_PACK32",
            "R8G8B8A8_SRGB",
            "B8G8R8A8_SRGB",
            "B8G8R8A8_SRGB (x3)",
            "BC7_SRGB_BLOCK",
            "r16g16b16a16_sfloat",
        ] {
            assert!(
                vram_format_needs_linear_source(linear),
                "expected linear_source=true for {linear:?}"
            );
        }

        for srgb_encoded_unorm_or_non_texture in [
            "",
            "R8G8B8A8_UNORM",
            "B8G8R8A8_UNORM",
            "BC7_UNORM_BLOCK",
            "R8G8_UNORM",
            "RGBA8 + Nv12 (2 planes)",
            "RGBA8 + TYPE_4 + ReversedZ",
            "StorageBuffer (TLSF)",
            "HostVisible Transfer",
        ] {
            assert!(
                !vram_format_needs_linear_source(srgb_encoded_unorm_or_non_texture),
                "expected linear_source=false for {srgb_encoded_unorm_or_non_texture:?}"
            );
        }
    }

    #[test]
    fn vram_format_helpers_handle_multibyte_utf8_without_panic() {
        let zh_fmt = "\u{4E2D}\u{6587}\u{683C}\u{5F0F}\u{7EB9}\u{7406}";
        let emoji_fmt = "\u{1F3A8}\u{1F680}\u{7EB9}\u{7406}";
        let vk_zh = "VK_FORMAT_\u{4E2D}\u{6587}";
        let zh_srgb = "\u{4E2D}_SRGB";
        let emoji_r8 = "\u{1F680}R8_UNORM";
        let r8_zh = "R8_\u{4E2D}\u{6587}";
        let zh_srgb_block = "\u{7EB9}\u{7406}_SRGB_BLOCK";
        for fmt in [
            zh_fmt,
            emoji_fmt,
            vk_zh,
            zh_srgb,
            emoji_r8,
            r8_zh,
            zh_srgb_block,
        ] {
            let _ = vram_format_is_single_channel_r8(fmt);
            let _ = vram_format_needs_linear_source(fmt);
        }
        assert!(vram_format_is_single_channel_r8(r8_zh));
        assert!(vram_format_needs_linear_source(r8_zh));
        assert!(vram_format_needs_linear_source(zh_srgb));
        assert!(vram_format_needs_linear_source(zh_srgb_block));
        assert!(!vram_format_is_single_channel_r8(zh_fmt));
        assert!(!vram_format_needs_linear_source(emoji_fmt));
    }

    #[test]
    fn uncategorized_delta_bytes_subtracts_pipeline_internal_bytes() {
        // 常规场景：driver_usage = 100 MiB, tracked = 40 MiB, pipeline_internal = 7 MiB => 53 MiB。
        assert_eq!(
            compute_uncategorized_delta_bytes(100 << 20, 40 << 20, 7 << 20),
            53 << 20
        );
        // 精确抵消：delta = 0。
        assert_eq!(compute_uncategorized_delta_bytes(47, 40, 7), 0);
        // 驱动上报低于账本总和：饱和截断为 0，不出现下溢回绕。
        assert_eq!(compute_uncategorized_delta_bytes(30, 40, 7), 0);
        // 溢出保护：tracked + pipeline_internal 超过 u64::MAX 时饱和处理。
        assert_eq!(compute_uncategorized_delta_bytes(100, u64::MAX, 10), 0);
    }

    #[test]
    fn aggregate_vram_inventory_snapshots_merges_multi_window_ledgers() {
        assert_eq!(aggregate_vram_inventory_snapshots(&[]), None);

        let main_ledger = GpuMemoryLedger {
            persistent_pool_bytes: 2 << 20,
            persistent_pool_used_bytes: 1 << 20,
            quarantined_bytes: 0,
            transient_ring_bytes: 512 << 10,
            transient_ring_used_bytes: 64 << 10,
            staging_bytes: 1 << 20,
            glyph_atlas_bytes: 4 << 20,
            image_atlas_bytes: 8 << 20,
            tile_atlas_bytes: 0,
            bc7_atlas_bytes: 0,
            external_texture_bytes: 2 << 20,
            custom_viewport_bytes: 0,
            backdrop_blur_bytes: 2 << 20,
            video_surface_bytes: 0,
            swapchain_bytes: 16 << 20,
        };
        let main_internal = 7 << 20;
        let shared_slack = 4 << 20;
        let driver_usage = 80 << 20;
        let driver_budget = 4096 << 20;
        let main_snap = GpuVramInventorySnapshot {
            ledger: main_ledger,
            category_bytes: GpuVramInventorySnapshot::category_bytes_from_ledger(&main_ledger),
            pipeline_internal_bytes: main_internal,
            staging_breakdown: VramStagingBreakdown {
                core_staging_bytes: 512 << 10,
                atlas_staging_bytes: 512 << 10,
                ..VramStagingBreakdown::default()
            },
            budget: VramBudgetSummary {
                tracked_total_bytes: main_ledger.total_tracked_bytes(),
                pipeline_internal_bytes: main_internal,
                suballocator_slack_bytes: shared_slack,
                driver_usage_bytes: Some(driver_usage),
                driver_budget_bytes: Some(driver_budget),
                // 刻意填入旧口径未扣除 pipeline_internal_bytes 与 suballocator_slack_bytes 的值，验证聚合时会重算。
                uncategorized_delta_bytes: Some(
                    driver_usage.saturating_sub(main_ledger.total_tracked_bytes()),
                ),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo {
                slot_capacity_bytes: 256 << 10,
                frames_in_flight: 2,
                frame_used_bytes: 64 << 10,
                high_water_bytes: 128 << 10,
                overflows: 1,
            },
            resources: Vec::new(),
        };

        // 单窗口聚合也应按新口径重算 uncategorized_delta_bytes（扣除 pipeline_internal_bytes 与 suballocator_slack_bytes）。
        let Some(single) = aggregate_vram_inventory_snapshots(&[&main_snap]) else {
            panic!("single snapshot aggregation should return Some");
        };
        assert_eq!(
            single.budget.uncategorized_delta_bytes,
            Some(driver_usage - main_ledger.total_tracked_bytes() - main_internal - shared_slack)
        );

        let devtools_ledger = GpuMemoryLedger {
            persistent_pool_bytes: 2 << 20,
            persistent_pool_used_bytes: 256 << 10,
            quarantined_bytes: 0,
            transient_ring_bytes: 512 << 10,
            transient_ring_used_bytes: 32 << 10,
            staging_bytes: 512 << 10,
            glyph_atlas_bytes: 4 << 20,
            image_atlas_bytes: 0,
            tile_atlas_bytes: 0,
            bc7_atlas_bytes: 0,
            external_texture_bytes: 1 << 20,
            custom_viewport_bytes: 0,
            backdrop_blur_bytes: 0,
            video_surface_bytes: 0,
            swapchain_bytes: 8 << 20,
        };
        let devtools_internal = 5 << 20;
        let devtools_snap = GpuVramInventorySnapshot {
            ledger: devtools_ledger,
            category_bytes: GpuVramInventorySnapshot::category_bytes_from_ledger(&devtools_ledger),
            pipeline_internal_bytes: devtools_internal,
            staging_breakdown: VramStagingBreakdown {
                core_staging_bytes: 256 << 10,
                atlas_staging_bytes: 256 << 10,
                ..VramStagingBreakdown::default()
            },
            budget: VramBudgetSummary {
                tracked_total_bytes: devtools_ledger.total_tracked_bytes(),
                pipeline_internal_bytes: devtools_internal,
                suballocator_slack_bytes: shared_slack,
                driver_usage_bytes: Some(driver_usage),
                driver_budget_bytes: Some(driver_budget),
                uncategorized_delta_bytes: Some(0),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo {
                slot_capacity_bytes: 256 << 10,
                frames_in_flight: 2,
                frame_used_bytes: 32 << 10,
                high_water_bytes: 64 << 10,
                overflows: 0,
            },
            resources: Vec::new(),
        };

        let Some(merged) = aggregate_vram_inventory_snapshots(&[&main_snap, &devtools_snap]) else {
            panic!("multi-window snapshot aggregation should return Some");
        };

        let expected_tracked =
            main_ledger.total_tracked_bytes() + devtools_ledger.total_tracked_bytes();
        let expected_internal = main_internal + devtools_internal;
        assert_eq!(merged.ledger.total_tracked_bytes(), expected_tracked);
        assert_eq!(merged.category_sum(), expected_tracked);
        assert_eq!(merged.pipeline_internal_bytes, expected_internal);
        assert_eq!(merged.budget.tracked_total_bytes, expected_tracked);
        assert_eq!(merged.budget.pipeline_internal_bytes, expected_internal);
        // 共享 SubAllocator 的冗余字节不得跨窗口翻倍。
        assert_eq!(merged.budget.suballocator_slack_bytes, shared_slack);
        assert_eq!(merged.ledger.swapchain_bytes, 24 << 20);
        assert_eq!(merged.staging_breakdown.total_bytes(), 1536 << 10);
        assert_eq!(merged.transient_ring.slot_capacity_bytes, 512 << 10);
        assert_eq!(merged.transient_ring.frames_in_flight, 2);
        assert_eq!(merged.transient_ring.overflows, 1);
        // driver_usage 与 driver_budget 来自同一物理设备，不得翻倍。
        assert_eq!(merged.budget.driver_usage_bytes, Some(driver_usage));
        assert_eq!(merged.budget.driver_budget_bytes, Some(driver_budget));
        // 聚合后的未分类差值同时扣除两窗口的 tracked、pipeline_internal 与去重后的 suballocator_slack。
        assert_eq!(
            merged.budget.uncategorized_delta_bytes,
            Some(driver_usage - expected_tracked - expected_internal - shared_slack)
        );
    }
}
