//! 应用侧 Bindless 固定格 RGBA8 瓦片图集池与操作队列管理。
//!
//! 封装 [`unbound_gpu::tile_atlas::TileAtlasAllocator`]，为画布/视口瓦片流式缓存提供：
//!
//! * 逻辑瓦片句柄 [`TileAtlasHandle`] 与生命周期状态 [`TileAtlasEntryState`]；
//! * 供窗口运行器在帧初消费的 GPU 操作队列 [`TileAtlasOp`]（创建页、子区域上传/原地覆写、
//!   冷页销毁）；
//! * 基于 `vram_budget_bytes` 自动推导的最大页数上限、满页 LRU 原地淘汰与冷页按帧回收；
//! * `vram_bytes()` / `page_count()` 实时显存与页数统计，以及扣除 `halo_px` 边距的精确
//!   UV 解析 [`ResolvedTile`]。

use std::sync::Arc;

use rustc_hash::FxHashMap;
use unbound_gpu::data::ExternalTextureFilter;
use unbound_gpu::device::GpuError;
use unbound_gpu::inspector::ExternalImageDesc;
use unbound_gpu::pipeline::{EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS};
use unbound_gpu::tile_atlas::{
    DEFAULT_COLD_PAGE_RETAIN_FRAMES, TileAtlasAllocator, TileAtlasLayout, TileAtlasPagePreset,
    validate_tile_rgba8_bytes,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ResolvedImage;

use crate::assets::{ContentHash128, ContentHasher128};

fn hash_tile_rgba8(
    srgb: bool,
    tile_px: u32,
    halo_px: u32,
    content_width: u32,
    content_height: u32,
    rgba: &[u8],
) -> ContentHash128 {
    let mut h = ContentHasher128::new(b"tile-atlas-rgba8-v1");
    h.write_bool(srgb);
    h.write_u32(tile_px);
    h.write_u32(halo_px);
    h.write_u32(content_width);
    h.write_u32(content_height);
    h.write_bytes(rgba);
    h.finish()
}

/// 默认固定格 RGBA8 瓦片图集显存预算上限（256 MiB）。
pub const DEFAULT_TILE_ATLAS_VRAM_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

/// 瓦片图集池中单个瓦片的逻辑句柄。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileAtlasHandle(pub u64);

impl TileAtlasHandle {
    /// 返回底层原始编号。
    #[inline]
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 单个瓦片句柄的驻留生命周期状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TileAtlasEntryState {
    /// 已分配到指定页与格，但该页尚在等待 GPU 回写 Bindless 槽位。
    PendingPage {
        /// 所属逻辑图集页编号。
        page_id: u32,
        /// 页内固定格索引。
        cell_index: u32,
    },
    /// 所属页已绑定有效外部 Bindless 槽位，可直接用于绘制采样。
    Ready {
        /// 所属逻辑图集页编号。
        page_id: u32,
        /// 页内固定格索引。
        cell_index: u32,
        /// 绑定的外部 Bindless 槽位索引（`EXTERNAL_TEXTURE_BASE..`）。
        bindless_slot: u32,
    },
    /// 因满页 LRU 淘汰或设备丢失恢复而失效（需重新上传）。
    Evicted,
    /// 已由调用方主动释放。
    Released,
    /// 所属图集页在 GPU 侧创建或绑定失败。
    Failed,
}

/// 供窗口运行器在每帧渲染前消费的瓦片图集 GPU 操作队列项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileAtlasOp {
    /// 在 GPU 侧按给定布局创建一张新的固定格 RGBA8 瓦片图集页并绑定 1 个外部 Bindless 槽位。
    CreatePage {
        /// 逻辑图集页编号。
        page_id: u32,
        /// 图集页几何布局参数。
        layout: TileAtlasLayout,
        /// 是否采用 sRGB 格式。
        srgb: bool,
        /// 是否启用 `VK_IMAGE_USAGE_STORAGE_BIT` 以支持计算着色器外部 Blit 写入（普通采样页为 `false` 以保留 DCC）。
        enable_storage: bool,
    },
    /// 向指定图集页的固定格写入或原地覆写 RGBA8 像素数据（零 `VkImage` 建删）。
    UploadCell {
        /// 目标逻辑图集页编号。
        page_id: u32,
        /// 页内固定格索引。
        cell_index: u32,
        /// 物理格左上角 X 坐标（像素）。
        x: u32,
        /// 物理格左上角 Y 坐标（像素）。
        y: u32,
        /// 物理格宽度（像素，等于 `layout.cell_px()`）。
        width: u32,
        /// 物理格高度（像素，等于 `layout.cell_px()`）。
        height: u32,
        /// 紧凑 RGBA8 像素字节（长度精确等于 `width * height * 4`）。
        rgba: Vec<u8>,
    },
    /// 通过统一轻量化采样着色器将外部显存纹理 GPU-to-GPU 直接写入指定图集格及 Halo（零 CPU 回读）。
    BlitCellFromExternal {
        /// 目标逻辑图集页编号。
        page_id: u32,
        /// 页内固定格索引。
        cell_index: u32,
        /// 格内有效内容宽度（像素，钳制在 `1..=layout.tile_px`）。
        content_width: u32,
        /// 格内有效内容高度（像素，钳制在 `1..=layout.tile_px`）。
        content_height: u32,
        /// 外部共享显存图像描述。
        source: ExternalImageDesc,
    },
    /// 显式驱逐指定 `heap_cache_key` 对应的外部共享显存缓存条目。
    EvictExternalHeaps {
        /// 待驱逐的外部堆缓存键列表。
        keys: Vec<u64>,
    },
    /// 销毁已超龄空置的冷图集页并延迟释放其外部 Bindless 槽位。
    DestroyPage {
        /// 待销毁的逻辑图集页编号。
        page_id: u32,
    },
}

/// 已就绪瓦片的渲染采样解析结果（UV 已扣除 `halo_px` 内缩边距）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedTile {
    /// 所属逻辑图集页编号。
    pub page_id: u32,
    /// 页内固定格索引。
    pub cell_index: u32,
    /// 所属页绑定的外部 Bindless 槽位索引。
    pub bindless_slot: u32,
    /// 扣除 `halo_px` 后的归一化 UV 矩形。
    pub uv: Rect,
    /// 扣除 `halo_px` 后的归一化 UV 边界 `[u0, v0, u1, v1]`。
    pub uv_bounds: [f32; 4],
    /// 瓦片有效内容逻辑尺寸（像素）。
    pub content_size: Vec2,
    /// 当前瓦片布局默认是否启用 `halo_uv`（`halo_px > 0` 为 `true`，零 Halo 路线 C 为 `false` 走半纹素内缩）。
    pub halo_uv: bool,
}

impl ResolvedTile {
    /// 转换为通用 [`ResolvedImage`] 供图元发射接口直接消费。
    #[inline]
    #[must_use]
    pub const fn to_resolved_image(self) -> ResolvedImage {
        ResolvedImage {
            layer: self.bindless_slot,
            uv: self.uv,
            size: self.content_size,
            rotate_ccw90: false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TilePageSlotState {
    Pending,
    Ready(u32),
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TileRecordStatus {
    Resident,
    Evicted,
    Released,
    Failed,
}

#[derive(Copy, Clone, Debug)]
struct TileRecord {
    content_width: u32,
    content_height: u32,
    status: TileRecordStatus,
    /// 指向 `TileAtlasAllocator` 内物理格的归属句柄（内容去重共享时多个逻辑句柄共享同一物理格句柄）。
    owner_handle: TileAtlasHandle,
    /// 内容寻址去重哈希键（外部 Blit 瓦片无 CPU 像素时为 `None`）。
    content_key: Option<ContentHash128>,
}

/// 瓦片图集内容寻址去重物理槽项（引用计数 + 0-ref 延迟 LRU 时间戳）。
#[derive(Clone, Debug)]
struct TileContentEntry {
    owner_handle: TileAtlasHandle,
    ref_count: usize,
    zero_ref_since: Option<u64>,
    handles: Vec<TileAtlasHandle>,
}

/// 瓦片图集页内的只读 L2 装箱子项描述。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TileAtlasPackingItem<'a> {
    /// 瓦片逻辑句柄。
    pub handle: TileAtlasHandle,
    /// 可选调试标签。
    pub label: Option<&'a str>,
    /// 页内固定格索引。
    pub cell_index: u32,
    /// 有效内容区左上角 X（像素）。
    pub x: u32,
    /// 有效内容区左上角 Y（像素）。
    pub y: u32,
    /// 有效内容宽度（像素）。
    pub content_width: u32,
    /// 有效内容高度（像素）。
    pub content_height: u32,
    /// 归一化 UV 边界 `[u0, v0, u1, v1]`。
    pub uv_bounds: [f32; 4],
}

/// 根据显存预算与单页字节数推导最大允许活跃页数（至少保留 1 页）。
///
/// 优先使用驱动回写的真实物理分配字节数（`driver_page_bytes`）；
/// 无头模式或尚无驱动回写时安全回退至逻辑页字节估算 `layout.page_vram_bytes()`。
#[inline]
fn max_pages_for_budget(
    layout: TileAtlasLayout,
    budget_bytes: u64,
    driver_page_bytes: Option<u64>,
) -> usize {
    let page_bytes = driver_page_bytes
        .filter(|&bytes| bytes > 0)
        .unwrap_or_else(|| layout.page_vram_bytes())
        .max(1);
    let count = budget_bytes / page_bytes;
    usize::try_from(count).unwrap_or(usize::MAX).max(1)
}

/// 应用侧 Bindless 固定格 RGBA8 瓦片图集池。
///
/// 统一管理逻辑句柄 [`TileAtlasHandle`]、操作队列 [`TileAtlasOp`]、显存预算与
/// `vram_bytes()` / `page_count()` 统计。
#[derive(Debug)]
pub struct TileAtlasPool {
    allocator: TileAtlasAllocator<TileAtlasHandle>,
    vram_budget_bytes: u64,
    srgb: bool,
    /// 是否已挂载真实 GPU 渲染器；无头模式下为 `false`，使用确定性模拟槽位。
    gpu_backed: bool,
    next_handle_id: u64,
    entries: FxHashMap<TileAtlasHandle, TileRecord>,
    labels: FxHashMap<TileAtlasHandle, Arc<str>>,
    page_slots: FxHashMap<u32, TilePageSlotState>,
    /// 每页由 GPU 驱动回写的真实物理分配字节数（`vkGetImageMemoryRequirements::size`）。
    page_allocation_bytes: FxHashMap<u32, u64>,
    /// 当前布局观测到的驱动真实单页分配字节上限（用于按真实显存推导 `max_pages_for_budget`）。
    observed_page_allocation_bytes: Option<u64>,
    /// 每页创建时是否启用了 `VK_IMAGE_USAGE_STORAGE_BIT`（仅 Blit 目标页为 `true`）。
    page_storage_enabled: FxHashMap<u32, bool>,
    /// CPU 上传路径新建页时默认是否附加 `STORAGE_BIT`（默认 `false` 以保留硬件 DCC）。
    default_storage_pages: bool,
    zero_ref_retain_frames: u64,
    content_cache: FxHashMap<ContentHash128, TileContentEntry>,
    owner_to_content: FxHashMap<TileAtlasHandle, ContentHash128>,
    pending_ops: Vec<TileAtlasOp>,
    evicted_handles: Vec<TileAtlasHandle>,
    eviction_count: u64,
    /// 本池独立的单帧 CPU 字节上传预算节流器（默认 8 格/帧）。
    upload_budget: TileUploadBudgetThrottler,
    /// 本池独立的单帧 GPU-to-GPU Blit 预算节流器（默认 64 格/帧）。
    gpu_blit_budget: TileUploadBudgetThrottler,
    dirty: bool,
}

impl Default for TileAtlasPool {
    fn default() -> Self {
        Self::new(TileAtlasPagePreset::Standard2080)
    }
}

impl TileAtlasPool {
    /// 以指定预设页规格与默认显存预算（256 MiB）创建瓦片图集池。
    #[must_use]
    pub fn new(preset: TileAtlasPagePreset) -> Self {
        Self::with_layout(
            preset.to_layout(),
            DEFAULT_TILE_ATLAS_VRAM_BUDGET_BYTES,
            DEFAULT_COLD_PAGE_RETAIN_FRAMES,
        )
    }

    /// 以自定义布局、显存预算（字节）与冷页保留帧数阈值创建瓦片图集池。
    #[must_use]
    pub fn with_layout(
        layout: TileAtlasLayout,
        vram_budget_bytes: u64,
        cold_page_retain_frames: u64,
    ) -> Self {
        let max_pages = max_pages_for_budget(layout, vram_budget_bytes, None);
        Self {
            allocator: TileAtlasAllocator::new(layout, max_pages, cold_page_retain_frames),
            vram_budget_bytes,
            srgb: false,
            gpu_backed: false,
            next_handle_id: 1,
            entries: FxHashMap::default(),
            labels: FxHashMap::default(),
            page_slots: FxHashMap::default(),
            page_allocation_bytes: FxHashMap::default(),
            observed_page_allocation_bytes: None,
            page_storage_enabled: FxHashMap::default(),
            default_storage_pages: false,
            zero_ref_retain_frames: cold_page_retain_frames,
            content_cache: FxHashMap::default(),
            owner_to_content: FxHashMap::default(),
            pending_ops: Vec::new(),
            evicted_handles: Vec::new(),
            eviction_count: 0,
            upload_budget: TileUploadBudgetThrottler::new(DEFAULT_TILE_UPLOAD_BUDGET_PER_FRAME),
            gpu_blit_budget: TileUploadBudgetThrottler::new(DEFAULT_TILE_GPU_BLIT_BUDGET_PER_FRAME),
            dirty: false,
        }
    }

    /// 构造期配置本池单帧 CPU 字节上传预算上限（下限自动钳制为 `1`）。
    #[must_use]
    pub fn with_upload_budget_per_frame(mut self, budget: usize) -> Self {
        self.upload_budget.set_budget_per_frame(budget);
        self
    }

    /// 构造期配置本池单帧 GPU-to-GPU 采样写入预算上限（下限自动钳制为 `1`）。
    #[must_use]
    pub fn with_gpu_blit_budget_per_frame(mut self, budget: usize) -> Self {
        self.gpu_blit_budget.set_budget_per_frame(budget);
        self
    }

    /// 动态调整本池单帧 CPU 字节上传预算上限（下限自动钳制为 `1`）。
    pub fn set_upload_budget_per_frame(&mut self, budget: usize) {
        self.upload_budget.set_budget_per_frame(budget);
    }

    /// 动态调整本池单帧 GPU-to-GPU 采样写入预算上限（下限自动钳制为 `1`）。
    pub fn set_gpu_blit_budget_per_frame(&mut self, budget: usize) {
        self.gpu_blit_budget.set_budget_per_frame(budget);
    }

    /// 只读访问本池的 CPU 字节上传预算节流器。
    #[inline]
    #[must_use]
    pub const fn upload_budget(&self) -> &TileUploadBudgetThrottler {
        &self.upload_budget
    }

    /// 可变访问本池的 CPU 字节上传预算节流器。
    #[inline]
    pub fn upload_budget_mut(&mut self) -> &mut TileUploadBudgetThrottler {
        &mut self.upload_budget
    }

    /// 只读访问本池的 GPU-to-GPU 采样写入预算节流器。
    #[inline]
    #[must_use]
    pub const fn gpu_blit_budget(&self) -> &TileUploadBudgetThrottler {
        &self.gpu_blit_budget
    }

    /// 可变访问本池的 GPU-to-GPU 采样写入预算节流器。
    #[inline]
    pub fn gpu_blit_budget_mut(&mut self) -> &mut TileUploadBudgetThrottler {
        &mut self.gpu_blit_budget
    }

    /// 在帧初重置本池 CPU 上传与 GPU Blit 两路预算计数器。
    pub fn begin_frame_budgets(&mut self) {
        self.upload_budget.begin_frame();
        self.gpu_blit_budget.begin_frame();
    }

    /// 按指定页预设重新配置本图集池几何规格（如切换至 [`TileAtlasPagePreset::Thumbnail128`]）。
    ///
    /// 若新布局与当前布局相同则无操作；若布局变更，会发出既有活跃页的 [`TileAtlasOp::DestroyPage`]
    /// 并将既有驻留句柄回退为 `Evicted`，按新规格重新推导最大活跃页数上限。
    pub fn reconfigure_preset(&mut self, preset: TileAtlasPagePreset) {
        let new_layout = preset.to_layout();
        if self.allocator.layout() == new_layout {
            return;
        }
        let mut page_ids: Vec<u32> = self.page_slots.keys().copied().collect();
        page_ids.sort_unstable();
        self.pending_ops
            .retain(|op| matches!(op, TileAtlasOp::EvictExternalHeaps { .. }));
        for page_id in page_ids {
            self.pending_ops.push(TileAtlasOp::DestroyPage { page_id });
        }
        self.page_slots.clear();
        self.page_allocation_bytes.clear();
        self.observed_page_allocation_bytes = None;
        self.page_storage_enabled.clear();
        self.content_cache.clear();
        self.owner_to_content.clear();
        for (&handle, record) in &mut self.entries {
            if record.status == TileRecordStatus::Resident {
                record.status = TileRecordStatus::Evicted;
                self.evicted_handles.push(handle);
            }
        }
        let max_pages = max_pages_for_budget(new_layout, self.vram_budget_bytes, None);
        let retain_frames = self.allocator.cold_page_retain_frames();
        self.allocator = TileAtlasAllocator::new(new_layout, max_pages, retain_frames);
        self.dirty = true;
    }

    /// 标记当前瓦片图集池是否已挂载真实 GPU 渲染器。
    ///
    /// 挂载真实 GPU 时新页在 [`Self::commit_page_slot`] 回写前保持 `PendingPage` 态；
    /// 纯无头模式自动分配确定性模拟 Bindless 槽位。
    pub fn set_gpu_backed(&mut self, gpu_backed: bool) {
        self.gpu_backed = gpu_backed;
    }

    /// 设置后续新建图集页是否使用 sRGB 格式。
    pub fn set_srgb(&mut self, srgb: bool) {
        self.srgb = srgb;
    }

    /// 设置 CPU 字节上传路径新建图集页时默认是否附加 `VK_IMAGE_USAGE_STORAGE_BIT`（默认 `false`）。
    pub fn set_default_storage_pages(&mut self, enable_storage: bool) {
        self.default_storage_pages = enable_storage;
    }

    /// 校验当前瓦片图集池布局搭配给定 `halo_uv` 与重建滤波模式是否满足零渗色采样契约。
    ///
    /// # Errors
    /// 当 `halo_uv == true`、`filter == ExternalTextureFilter::Lanczos3` 且当前布局 `halo_px < 3` 时
    /// 返回 [`GpuError::InvalidArgument`]。
    pub fn validate_sampling_filter(
        &self,
        halo_uv: bool,
        filter: ExternalTextureFilter,
    ) -> Result<(), GpuError> {
        self.allocator
            .layout()
            .validate_sampling_filter(halo_uv, filter)
    }

    /// 查询当前新建图集页是否使用 sRGB 格式。
    #[inline]
    #[must_use]
    pub const fn is_srgb(&self) -> bool {
        self.srgb
    }

    /// 返回当前图集页几何布局。
    #[inline]
    #[must_use]
    pub fn layout(&self) -> TileAtlasLayout {
        self.allocator.layout()
    }

    /// 返回当前显存预算上限（字节）。
    #[inline]
    #[must_use]
    pub const fn vram_budget_bytes(&self) -> u64 {
        self.vram_budget_bytes
    }

    fn sync_max_pages_for_current_budget(&mut self) {
        let max_pages = max_pages_for_budget(
            self.allocator.layout(),
            self.vram_budget_bytes,
            self.observed_page_allocation_bytes,
        );
        let outcome = self.allocator.set_max_pages_and_evict(max_pages);
        if !outcome.evicted_pages.is_empty() || !outcome.evicted_keys.is_empty() {
            for page_id in outcome.evicted_pages {
                self.page_slots.remove(&page_id);
                self.page_allocation_bytes.remove(&page_id);
                self.page_storage_enabled.remove(&page_id);
                self.pending_ops.push(TileAtlasOp::DestroyPage { page_id });
            }
            for owner in outcome.evicted_keys {
                self.mark_owner_evicted(owner);
            }
            self.dirty = true;
        }
    }

    /// 动态调整显存预算上限（字节）并同步更新最大允许活跃页数；
    /// 若当前活跃页数超出新上限，立即按 LRU 主动驱逐多余页并生成 [`TileAtlasOp::DestroyPage`]。
    pub fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.vram_budget_bytes = budget_bytes;
        self.sync_max_pages_for_current_budget();
    }

    /// 动态调整冷页保留帧数阈值。
    pub fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.allocator.set_cold_page_retain_frames(frames);
    }

    /// 动态调整去重瓦片 0-ref 延迟 LRU 保留帧数阈值（`0` 表示引用归零当即释放物理格）。
    pub fn set_zero_ref_retain_frames(&mut self, frames: u64) {
        self.zero_ref_retain_frames = frames;
        if frames == 0 {
            let _ = self.reclaim_zero_ref_tiles();
        }
    }

    /// 查询当前去重瓦片 0-ref 延迟 LRU 保留帧数阈值。
    #[inline]
    #[must_use]
    pub const fn zero_ref_retain_frames(&self) -> u64 {
        self.zero_ref_retain_frames
    }

    /// 立即回收全部引用计数为 0 的去重瓦片物理格，返回回收的物理格数量。
    pub fn reclaim_zero_ref_tiles(&mut self) -> usize {
        let keys: Vec<ContentHash128> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| (entry.ref_count == 0).then_some(key))
            .collect();
        let count = keys.len();
        for key in keys {
            self.release_zero_ref_content_key(key);
        }
        if count > 0 {
            self.dirty = true;
        }
        count
    }

    /// 查询指定瓦片句柄底层物理格当前的共享引用计数（未找到或已释放返回 `0`）。
    #[must_use]
    pub fn tile_ref_count(&self, handle: TileAtlasHandle) -> usize {
        let Some(record) = self.entries.get(&handle) else {
            return 0;
        };
        if record.status != TileRecordStatus::Resident {
            return 0;
        }
        match record.content_key {
            Some(key) => self.content_cache.get(&key).map_or(1, |e| e.ref_count),
            None => 1,
        }
    }

    /// 为指定瓦片句柄设置或清除可读调试标签（供 VRAM 盘点 L2 视图展示）。
    pub fn set_tile_label(&mut self, handle: TileAtlasHandle, label: impl Into<Arc<str>>) {
        let label: Arc<str> = label.into();
        if label.is_empty() {
            self.labels.remove(&handle);
        } else {
            self.labels.insert(handle, label);
        }
    }

    /// 查询指定瓦片句柄的可读调试标签。
    #[must_use]
    pub fn tile_label(&self, handle: TileAtlasHandle) -> Option<&str> {
        self.labels.get(&handle).map(AsRef::as_ref)
    }

    /// 分配新句柄并上传一个满尺寸（`tile_px × tile_px` 内容 + `halo_px` 边距）RGBA8 瓦片。
    ///
    /// # Errors
    /// 当像素字节长度不匹配或图集分配失败时返回 [`GpuError`]。
    pub fn upload_tile(&mut self, rgba: Vec<u8>) -> Result<TileAtlasHandle, GpuError> {
        let tile_px = self.allocator.layout().tile_px;
        self.upload_tile_with_content_size(tile_px, tile_px, rgba)
    }

    /// 分配新句柄、附加调试标签并上传满尺寸 RGBA8 瓦片。
    ///
    /// # Errors
    /// 当像素字节长度不匹配或图集分配失败时返回 [`GpuError`]。
    pub fn upload_tile_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        rgba: Vec<u8>,
    ) -> Result<TileAtlasHandle, GpuError> {
        let handle = self.upload_tile(rgba)?;
        self.set_tile_label(handle, label);
        Ok(handle)
    }

    /// 分配新句柄、附加调试标签并上传指定有效内容尺寸的 RGBA8 瓦片。
    ///
    /// # Errors
    /// 当内容尺寸越界、像素字节长度不匹配或图集分配失败时返回 [`GpuError`]。
    pub fn upload_tile_with_content_size_labeled(
        &mut self,
        label: impl Into<Arc<str>>,
        content_width: u32,
        content_height: u32,
        rgba: Vec<u8>,
    ) -> Result<TileAtlasHandle, GpuError> {
        let handle = self.upload_tile_with_content_size(content_width, content_height, rgba)?;
        self.set_tile_label(handle, label);
        Ok(handle)
    }

    /// 分配新句柄并上传指定有效内容尺寸（`content_width <= tile_px`, `content_height <= tile_px`）
    /// 的 RGBA8 瓦片（像素缓冲仍为完整 `cell_px × cell_px × 4` 含 Halo 数据）。
    ///
    /// # Errors
    /// 当内容尺寸越界、像素字节长度不匹配或图集分配失败时返回 [`GpuError`]。
    fn alloc_handle_id(&mut self) -> TileAtlasHandle {
        let handle = TileAtlasHandle(self.next_handle_id);
        self.next_handle_id = self.next_handle_id.wrapping_add(1).max(1);
        handle
    }

    fn release_zero_ref_content_key(&mut self, key: ContentHash128) -> bool {
        let Some(entry) = self.content_cache.remove(&key) else {
            return false;
        };
        self.owner_to_content.remove(&entry.owner_handle);
        let _ = self.allocator.release(&entry.owner_handle);
        true
    }

    fn evict_oldest_zero_ref_if_full(&mut self) {
        let max_cells = self
            .allocator
            .max_pages()
            .saturating_mul(self.allocator.layout().cells_per_page() as usize);
        if self.allocator.resident_count() < max_cells {
            return;
        }
        let oldest = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                (entry.ref_count == 0).then_some((entry.zero_ref_since.unwrap_or(0), key.0, key))
            })
            .min_by_key(|&(since, hash, _)| (since, hash))
            .map(|(_, _, key)| key);
        if let Some(key) = oldest {
            self.release_zero_ref_content_key(key);
        }
    }

    fn mark_owner_evicted(&mut self, owner: TileAtlasHandle) {
        if let Some(key) = self.owner_to_content.remove(&owner) {
            if let Some(entry) = self.content_cache.remove(&key) {
                for h in entry.handles {
                    if let Some(record) = self.entries.get_mut(&h) {
                        if record.status == TileRecordStatus::Resident {
                            record.status = TileRecordStatus::Evicted;
                            record.content_key = None;
                            self.eviction_count = self.eviction_count.saturating_add(1);
                            self.evicted_handles.push(h);
                        }
                    }
                }
                return;
            }
        }
        if let Some(record) = self.entries.get_mut(&owner) {
            record.status = TileRecordStatus::Evicted;
            record.content_key = None;
        }
        self.eviction_count = self.eviction_count.saturating_add(1);
        self.evicted_handles.push(owner);
    }

    pub fn upload_tile_with_content_size(
        &mut self,
        content_width: u32,
        content_height: u32,
        rgba: Vec<u8>,
    ) -> Result<TileAtlasHandle, GpuError> {
        let layout = self.allocator.layout();
        if content_width == 0
            || content_height == 0
            || content_width > layout.tile_px
            || content_height > layout.tile_px
        {
            return Err(GpuError::InvalidArgument(format!(
                "tile content size {content_width}x{content_height} must be in 1..={}",
                layout.tile_px
            )));
        }
        validate_tile_rgba8_bytes(layout, &rgba)?;

        let content_key = hash_tile_rgba8(
            self.srgb,
            layout.tile_px,
            layout.halo_px,
            content_width,
            content_height,
            &rgba,
        );

        // 内容寻址去重命中：零额外物理格分配与零 GPU 上传，递增引用计数复用既有物理格。
        if let Some(existing_owner) = self
            .content_cache
            .get(&content_key)
            .map(|entry| entry.owner_handle)
        {
            if self.allocator.locate(&existing_owner).is_some() {
                let handle = self.alloc_handle_id();
                if let Some(entry) = self.content_cache.get_mut(&content_key) {
                    entry.ref_count = entry.ref_count.saturating_add(1);
                    entry.zero_ref_since = None;
                    entry.handles.push(handle);
                }
                let _ = self.allocator.touch(&existing_owner);
                self.entries.insert(
                    handle,
                    TileRecord {
                        content_width,
                        content_height,
                        status: TileRecordStatus::Resident,
                        owner_handle: existing_owner,
                        content_key: Some(content_key),
                    },
                );
                self.dirty = true;
                return Ok(handle);
            }
            if let Some(stale) = self.content_cache.remove(&content_key) {
                self.owner_to_content.remove(&stale.owner_handle);
            }
        }

        self.evict_oldest_zero_ref_if_full();
        let handle = self.alloc_handle_id();
        let outcome = self.allocator.allocate_or_evict(handle)?;
        self.apply_alloc_outcome(
            handle,
            handle,
            Some(content_key),
            content_width,
            content_height,
            outcome,
            rgba,
        )?;
        self.content_cache.insert(
            content_key,
            TileContentEntry {
                owner_handle: handle,
                ref_count: 1,
                zero_ref_since: None,
                handles: vec![handle],
            },
        );
        self.owner_to_content.insert(handle, content_key);
        Ok(handle)
    }

    /// 更新已有瓦片句柄的 RGBA8 像素内容；若该句柄曾被满页 LRU 淘汰，则重新分配并驻留；
    /// 若该句柄与其他句柄共享物理格（`ref_count > 1`），自动触发写时脱离（COW）防踩踏。
    ///
    /// # Errors
    /// 当句柄不存在、已释放、像素长度不匹配或图集分配失败时返回 [`GpuError`]。
    /// 将指定逻辑句柄从旧的内容去重项解除绑定；若引用归零则同步清理缓存映射。
    fn detach_handle_from_content_key(
        &mut self,
        handle: TileAtlasHandle,
        old_key: Option<ContentHash128>,
    ) {
        let Some(old_key) = old_key else {
            return;
        };
        let mut remove_owner = None;
        if let Some(entry) = self.content_cache.get_mut(&old_key) {
            let prev_len = entry.handles.len();
            entry.handles.retain(|h| *h != handle);
            if entry.handles.len() != prev_len {
                entry.ref_count = entry.ref_count.saturating_sub(1);
            }
            if entry.ref_count == 0 {
                remove_owner = Some(entry.owner_handle);
            }
        }
        if let Some(removed_owner) = remove_owner {
            self.content_cache.remove(&old_key);
            self.owner_to_content.remove(&removed_owner);
        }
    }

    pub fn update_tile(&mut self, handle: TileAtlasHandle, rgba: Vec<u8>) -> Result<(), GpuError> {
        self.update_tile_with_allocator(handle, rgba, |allocator, owner| {
            allocator.allocate_or_evict(owner)
        })
    }

    fn update_tile_with_allocator<F>(
        &mut self,
        handle: TileAtlasHandle,
        rgba: Vec<u8>,
        allocate: F,
    ) -> Result<(), GpuError>
    where
        F: FnOnce(
            &mut TileAtlasAllocator<TileAtlasHandle>,
            TileAtlasHandle,
        )
            -> Result<unbound_gpu::tile_atlas::TileAllocOutcome<TileAtlasHandle>, GpuError>,
    {
        let layout = self.allocator.layout();
        validate_tile_rgba8_bytes(layout, &rgba)?;

        let old_record = match self.entries.get(&handle).copied() {
            Some(record) if record.status != TileRecordStatus::Released => record,
            Some(_) => {
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas handle {} has already been released",
                    handle.0
                )));
            }
            None => {
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas handle {} does not exist",
                    handle.0
                )));
            }
        };

        let content_width = old_record.content_width;
        let content_height = old_record.content_height;
        let new_content_key = hash_tile_rgba8(
            self.srgb,
            layout.tile_px,
            layout.halo_px,
            content_width,
            content_height,
            &rgba,
        );

        // 先只读判定原物理格是否仍被其他共享句柄持有；延后至分配成功后再扣减旧引用计数，
        // 避免 `allocate_or_evict` 失败时破坏旧 `content_cache` 一致性。
        let can_reuse_old_owner = old_record.content_key.is_none_or(|old_key| {
            self.content_cache
                .get(&old_key)
                .is_none_or(|entry| !entry.handles.iter().any(|&h| h != handle))
        });

        // 若新像素内容已在去重缓存中驻留，直接复用既有物理格并释放旧独占格。
        if let Some(existing_owner) = self
            .content_cache
            .get(&new_content_key)
            .map(|entry| entry.owner_handle)
        {
            if self.allocator.locate(&existing_owner).is_some() {
                if old_record.content_key == Some(new_content_key)
                    && old_record.owner_handle == existing_owner
                {
                    if let Some(entry) = self.content_cache.get_mut(&new_content_key) {
                        entry.zero_ref_since = None;
                    }
                } else {
                    self.detach_handle_from_content_key(handle, old_record.content_key);
                    if can_reuse_old_owner && old_record.owner_handle != existing_owner {
                        let _ = self.allocator.release(&old_record.owner_handle);
                    }
                    if let Some(entry) = self.content_cache.get_mut(&new_content_key) {
                        entry.ref_count = entry.ref_count.saturating_add(1);
                        entry.zero_ref_since = None;
                        entry.handles.push(handle);
                    }
                }
                let _ = self.allocator.touch(&existing_owner);
                self.entries.insert(
                    handle,
                    TileRecord {
                        content_width,
                        content_height,
                        status: TileRecordStatus::Resident,
                        owner_handle: existing_owner,
                        content_key: Some(new_content_key),
                    },
                );
                self.evicted_handles.retain(|h| *h != handle);
                self.dirty = true;
                return Ok(());
            }
            if let Some(stale) = self.content_cache.remove(&new_content_key) {
                self.owner_to_content.remove(&stale.owner_handle);
            }
        }

        let target_owner = if can_reuse_old_owner {
            old_record.owner_handle
        } else {
            self.evict_oldest_zero_ref_if_full();
            self.alloc_handle_id()
        };
        let outcome = allocate(&mut self.allocator, target_owner)?;
        if self
            .allocator
            .layout()
            .cell_origin(outcome.location.cell_index)
            .is_none()
        {
            return Err(GpuError::Allocation(
                "allocated tile cell index out of range".into(),
            ));
        }

        // 分配已成功且后续写入不可失败，此时再从旧去重项脱离，既防失败污染也避免淘汰误伤自身。
        self.detach_handle_from_content_key(handle, old_record.content_key);
        self.apply_alloc_outcome(
            handle,
            target_owner,
            Some(new_content_key),
            content_width,
            content_height,
            outcome,
            rgba,
        )?;
        self.content_cache.insert(
            new_content_key,
            TileContentEntry {
                owner_handle: target_owner,
                ref_count: 1,
                zero_ref_since: None,
                handles: vec![handle],
            },
        );
        self.owner_to_content.insert(target_owner, new_content_key);
        Ok(())
    }

    /// 分配新句柄并入队一次外部显存纹理到满格图集的 GPU-to-GPU 采样写入任务（零 CPU 回读）。
    ///
    /// # Errors
    /// 当外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn blit_tile_from_external(
        &mut self,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        let tile_px = self.allocator.layout().tile_px;
        self.blit_tile_from_external_with_content_size(tile_px, tile_px, source)
    }

    /// 分配新句柄并入队一次外部显存纹理到指定内容尺寸图集格的 GPU-to-GPU 采样写入任务。
    ///
    /// # Errors
    /// 当内容尺寸越界、外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn blit_tile_from_external_with_content_size(
        &mut self,
        content_width: u32,
        content_height: u32,
        source: ExternalImageDesc,
    ) -> Result<TileAtlasHandle, GpuError> {
        let layout = self.allocator.layout();
        if content_width == 0
            || content_height == 0
            || content_width > layout.tile_px
            || content_height > layout.tile_px
        {
            return Err(GpuError::InvalidArgument(format!(
                "tile content size {content_width}x{content_height} must be in 1..={}",
                layout.tile_px
            )));
        }
        source
            .validate()
            .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        let handle = TileAtlasHandle(self.next_handle_id);
        self.next_handle_id = self.next_handle_id.wrapping_add(1).max(1);

        let page_storage_enabled = &self.page_storage_enabled;
        let pending_ops = &self.pending_ops;
        let outcome = self
            .allocator
            .allocate_or_evict_matching_page(handle, |pid| {
                Self::page_accepts_external_blit_ref(page_storage_enabled, pending_ops, pid)
            })?;
        self.apply_alloc_outcome_for_external_blit(
            handle,
            content_width,
            content_height,
            outcome,
            source,
            false,
        )?;
        Ok(handle)
    }

    /// 使用外部显存纹理 GPU-to-GPU 原地覆写已有瓦片句柄；若句柄曾被淘汰则重新分配驻留。
    ///
    /// # Errors
    /// 当句柄不存在、已释放、外部图像描述非法或图集分配失败时返回 [`GpuError`]。
    pub fn update_tile_from_external(
        &mut self,
        handle: TileAtlasHandle,
        source: ExternalImageDesc,
    ) -> Result<(), GpuError> {
        source
            .validate()
            .map_err(|msg| GpuError::InvalidArgument(msg.to_string()))?;

        let (content_width, content_height) = match self.entries.get(&handle) {
            Some(record) if record.status != TileRecordStatus::Released => {
                (record.content_width, record.content_height)
            }
            Some(_) => {
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas handle {} has already been released",
                    handle.0
                )));
            }
            None => {
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas handle {} does not exist",
                    handle.0
                )));
            }
        };

        let was_allocated_before = self.allocator.locate(&handle).is_some();
        let page_storage_enabled = &self.page_storage_enabled;
        let pending_ops = &self.pending_ops;
        let outcome = self
            .allocator
            .allocate_or_evict_matching_page(handle, |pid| {
                Self::page_accepts_external_blit_ref(page_storage_enabled, pending_ops, pid)
            })?;
        self.apply_alloc_outcome_for_external_blit(
            handle,
            content_width,
            content_height,
            outcome,
            source,
            was_allocated_before,
        )
    }

    /// 判断指定页是否已启用 `STORAGE_BIT`，或仍在同帧 `pending_ops` 中等待创建（可原地升级）。
    fn page_accepts_external_blit_ref(
        page_storage_enabled: &FxHashMap<u32, bool>,
        pending_ops: &[TileAtlasOp],
        page_id: u32,
    ) -> bool {
        if page_storage_enabled.get(&page_id).copied().unwrap_or(false) {
            return true;
        }
        pending_ops.iter().any(|op| {
            matches!(
                op,
                TileAtlasOp::CreatePage { page_id: pid, .. } if *pid == page_id
            )
        })
    }

    /// 入队显式驱逐外部共享显存缓存键的操作，供窗口运行器在帧初转发给 GPU 渲染器。
    pub fn evict_external_heaps(&mut self, keys: Vec<u64>) {
        if keys.is_empty() {
            return;
        }
        self.pending_ops
            .push(TileAtlasOp::EvictExternalHeaps { keys });
        self.dirty = true;
    }

    fn apply_alloc_outcome_for_external_blit(
        &mut self,
        handle: TileAtlasHandle,
        content_width: u32,
        content_height: u32,
        outcome: unbound_gpu::tile_atlas::TileAllocOutcome<TileAtlasHandle>,
        source: ExternalImageDesc,
        was_allocated_before: bool,
    ) -> Result<(), GpuError> {
        let layout = self.allocator.layout();
        if outcome.created_page {
            self.pending_ops.push(TileAtlasOp::CreatePage {
                page_id: outcome.location.page_id,
                layout,
                srgb: self.srgb,
                enable_storage: true,
            });
            let slot_state = if self.gpu_backed {
                TilePageSlotState::Pending
            } else {
                TilePageSlotState::Ready(Self::fallback_page_slot(outcome.location.page_id))
            };
            self.page_slots.insert(outcome.location.page_id, slot_state);
            self.page_storage_enabled
                .insert(outcome.location.page_id, true);
        } else if !self
            .page_storage_enabled
            .get(&outcome.location.page_id)
            .copied()
            .unwrap_or(false)
        {
            // 若该页仍在同帧待创建队列中尚未提交至 GPU，则原地升级为启用 STORAGE_BIT；
            // 否则拒绝向已创建的非 Blit 普通采样页发起计算着色器外部 Blit，并同步清理分配器与淘汰状态。
            let mut upgraded_pending = false;
            for op in &mut self.pending_ops {
                if let TileAtlasOp::CreatePage {
                    page_id,
                    enable_storage,
                    ..
                } = op
                    && *page_id == outcome.location.page_id
                {
                    *enable_storage = true;
                    upgraded_pending = true;
                    break;
                }
            }
            if upgraded_pending {
                self.page_storage_enabled
                    .insert(outcome.location.page_id, true);
            } else {
                if let Some(evicted_owner) = outcome.evicted {
                    self.mark_owner_evicted(evicted_owner);
                }
                if !was_allocated_before {
                    let _ = self.allocator.release(&handle);
                }
                return Err(GpuError::InvalidArgument(format!(
                    "tile atlas page {} was created without STORAGE_BIT and cannot accept external compute blit",
                    outcome.location.page_id
                )));
            }
        }

        if let Some(evicted_owner) = outcome.evicted {
            self.mark_owner_evicted(evicted_owner);
        }

        let max_px = layout.tile_px.max(1);
        self.pending_ops.push(TileAtlasOp::BlitCellFromExternal {
            page_id: outcome.location.page_id,
            cell_index: outcome.location.cell_index,
            content_width: content_width.clamp(1, max_px),
            content_height: content_height.clamp(1, max_px),
            source,
        });

        self.entries.insert(
            handle,
            TileRecord {
                content_width,
                content_height,
                status: TileRecordStatus::Resident,
                owner_handle: handle,
                content_key: None,
            },
        );
        self.evicted_handles.retain(|h| *h != handle);
        self.dirty = true;
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal allocation outcome helper binding logical/physical handles and content key"
    )]
    fn apply_alloc_outcome(
        &mut self,
        handle: TileAtlasHandle,
        owner_handle: TileAtlasHandle,
        content_key: Option<ContentHash128>,
        content_width: u32,
        content_height: u32,
        outcome: unbound_gpu::tile_atlas::TileAllocOutcome<TileAtlasHandle>,
        rgba: Vec<u8>,
    ) -> Result<(), GpuError> {
        let layout = self.allocator.layout();
        let (x, y) = layout
            .cell_origin(outcome.location.cell_index)
            .ok_or_else(|| GpuError::Allocation("allocated tile cell index out of range".into()))?;
        let cell_px = layout.cell_px();

        if outcome.created_page {
            let enable_storage = self.default_storage_pages;
            self.pending_ops.push(TileAtlasOp::CreatePage {
                page_id: outcome.location.page_id,
                layout,
                srgb: self.srgb,
                enable_storage,
            });
            let slot_state = if self.gpu_backed {
                TilePageSlotState::Pending
            } else {
                TilePageSlotState::Ready(Self::fallback_page_slot(outcome.location.page_id))
            };
            self.page_slots.insert(outcome.location.page_id, slot_state);
            self.page_storage_enabled
                .insert(outcome.location.page_id, enable_storage);
        }

        if let Some(evicted_owner) = outcome.evicted {
            self.mark_owner_evicted(evicted_owner);
        }

        self.pending_ops.push(TileAtlasOp::UploadCell {
            page_id: outcome.location.page_id,
            cell_index: outcome.location.cell_index,
            x,
            y,
            width: cell_px,
            height: cell_px,
            rgba,
        });

        self.entries.insert(
            handle,
            TileRecord {
                content_width,
                content_height,
                status: TileRecordStatus::Resident,
                owner_handle,
                content_key,
            },
        );
        self.evicted_handles.retain(|h| *h != handle);
        self.dirty = true;
        Ok(())
    }

    /// 刷新指定瓦片的 LRU 活跃度，返回该瓦片当前是否处于驻留状态。
    pub fn touch(&mut self, handle: TileAtlasHandle) -> bool {
        let Some(record) = self.entries.get(&handle) else {
            return false;
        };
        if record.status != TileRecordStatus::Resident {
            return false;
        }
        self.allocator.touch(&record.owner_handle).is_some()
    }

    /// 释放指定瓦片逻辑句柄；当共享物理格的引用计数归零后进入 0-ref 延迟 LRU 回收。
    pub fn release_tile(&mut self, handle: TileAtlasHandle) -> bool {
        let Some(record) = self.entries.get_mut(&handle) else {
            return false;
        };
        if record.status == TileRecordStatus::Released {
            return false;
        }
        let owner_handle = record.owner_handle;
        let content_key = record.content_key.take();
        record.status = TileRecordStatus::Released;
        self.labels.remove(&handle);

        if let Some(key) = content_key {
            let mut release_now = false;
            if let Some(entry) = self.content_cache.get_mut(&key) {
                entry.handles.retain(|h| *h != handle);
                entry.ref_count = entry.ref_count.saturating_sub(1);
                if entry.ref_count == 0 {
                    if self.zero_ref_retain_frames == 0 {
                        release_now = true;
                    } else {
                        entry.zero_ref_since = Some(self.allocator.current_frame());
                    }
                }
            }
            if release_now {
                self.release_zero_ref_content_key(key);
            }
        } else {
            let _ = self.allocator.release(&owner_handle);
        }
        self.dirty = true;
        true
    }

    /// 推进一帧逻辑时钟、重置单帧上传/GPU Blit 预算、回收超龄 0-ref 去重物理格并回收超龄空置冷页，
    /// 返回被回收的 `page_id` 列表。
    pub fn advance_frame(&mut self) -> Vec<u32> {
        self.begin_frame_budgets();
        let current_frame = self.allocator.advance_frame();
        let expired_keys: Vec<ContentHash128> = self
            .content_cache
            .iter()
            .filter_map(|(&key, entry)| {
                if entry.ref_count == 0
                    && entry.zero_ref_since.is_some_and(|since| {
                        current_frame.saturating_sub(since) >= self.zero_ref_retain_frames
                    })
                {
                    Some(key)
                } else {
                    None
                }
            })
            .collect();
        for key in expired_keys {
            self.release_zero_ref_content_key(key);
            self.dirty = true;
        }
        let reclaimed = self.allocator.reclaim_cold_pages();
        for &page_id in &reclaimed {
            self.page_slots.remove(&page_id);
            self.page_allocation_bytes.remove(&page_id);
            self.page_storage_enabled.remove(&page_id);
            self.pending_ops.push(TileAtlasOp::DestroyPage { page_id });
            self.dirty = true;
        }
        reclaimed
    }

    /// 忽略冷页保留帧数阈值，立即回收全部零占用空页并入队 [`TileAtlasOp::DestroyPage`]。
    ///
    /// 供显存收缩、退出看图或后台闲置清理路径调用，确保空 `VkImage` 页能通过延迟销毁归还驱动。
    pub fn reclaim_all_empty_pages(&mut self) -> Vec<u32> {
        let reclaimed = self.allocator.reclaim_all_empty_pages();
        for &page_id in &reclaimed {
            self.page_slots.remove(&page_id);
            self.page_allocation_bytes.remove(&page_id);
            self.page_storage_enabled.remove(&page_id);
            self.pending_ops.push(TileAtlasOp::DestroyPage { page_id });
            self.dirty = true;
        }
        reclaimed
    }

    /// 取出并清空当前累积的 GPU 操作列表。
    pub fn take_ops(&mut self) -> Vec<TileAtlasOp> {
        core::mem::take(&mut self.pending_ops)
    }

    /// 取出并清空最近因满页 LRU 淘汰或预算缩容被逐出的瓦片句柄列表。
    pub fn take_evicted_handles(&mut self) -> Vec<TileAtlasHandle> {
        core::mem::take(&mut self.evicted_handles)
    }

    /// 读取并清除脏标志（有新上传、淘汰、释放或槽位提交时为 `true`）。
    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }

    /// 由窗口运行器回写指定图集页的 GPU Bindless 槽位绑定结果。
    pub fn commit_page_slot(&mut self, page_id: u32, slot: Result<u32, String>) {
        self.commit_page_slot_with_allocation(page_id, slot, None);
    }

    /// 由窗口运行器回写指定图集页的 GPU Bindless 槽位绑定结果与驱动真实显存分配字节数。
    ///
    /// 当 `allocation_bytes` 为 `Some(bytes)` 且 `bytes > 0` 时，持久化该页驱动真实分配字节，
    /// 并按真实页显存重新计算 `max_pages` 上限（超预算时主动按 LRU 驱逐多余页）。
    pub fn commit_page_slot_with_allocation(
        &mut self,
        page_id: u32,
        slot: Result<u32, String>,
        allocation_bytes: Option<u64>,
    ) {
        let Some(state) = self.page_slots.get_mut(&page_id) else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                *state = TilePageSlotState::Ready(bound_slot);
                if let Some(bytes) = allocation_bytes.filter(|&bytes| bytes > 0) {
                    self.page_allocation_bytes.insert(page_id, bytes);
                    self.observed_page_allocation_bytes = Some(
                        self.observed_page_allocation_bytes
                            .map_or(bytes, |prev| prev.max(bytes)),
                    );
                    self.sync_max_pages_for_current_budget();
                }
            }
            Err(_) => {
                *state = TilePageSlotState::Failed;
                self.page_allocation_bytes.remove(&page_id);
                self.page_storage_enabled.remove(&page_id);
                let failed_owners = self.allocator.remove_page(page_id);
                for owner in failed_owners {
                    if let Some(key) = self.owner_to_content.remove(&owner) {
                        if let Some(entry) = self.content_cache.remove(&key) {
                            for h in entry.handles {
                                if let Some(record) = self.entries.get_mut(&h) {
                                    record.status = TileRecordStatus::Failed;
                                    record.content_key = None;
                                }
                            }
                            continue;
                        }
                    }
                    if let Some(record) = self.entries.get_mut(&owner) {
                        record.status = TileRecordStatus::Failed;
                        record.content_key = None;
                    }
                }
            }
        }
        self.dirty = true;
    }

    /// 只读解析指定瓦片的 Bindless 槽位与扣除 `halo_px` 后的精确 UV 区域。
    #[must_use]
    pub fn resolve(&self, handle: TileAtlasHandle) -> Option<ResolvedTile> {
        let record = self.entries.get(&handle)?;
        if record.status != TileRecordStatus::Resident {
            return None;
        }
        let loc = self.allocator.locate(&record.owner_handle)?;
        let TilePageSlotState::Ready(bindless_slot) = self.page_slots.get(&loc.page_id).copied()?
        else {
            return None;
        };
        let uv_bounds = self.allocator.layout().cell_uv_bounds_subrect(
            loc.cell_index,
            record.content_width,
            record.content_height,
        )?;
        let [u0, v0, u1, v1] = uv_bounds;
        Some(ResolvedTile {
            page_id: loc.page_id,
            cell_index: loc.cell_index,
            bindless_slot,
            uv: Rect::new(u0, v0, u1 - u0, v1 - v0),
            uv_bounds,
            content_size: Vec2::new(record.content_width as f32, record.content_height as f32),
            halo_uv: self.allocator.layout().uses_halo_uv(),
        })
    }

    /// 导出指定 Bindless 槽位所属瓦片图集页的只读 L2 装箱子项列表。
    #[must_use]
    pub fn page_items_by_slot(&self, slot: u32) -> Vec<TileAtlasPackingItem<'_>> {
        let Some((&page_id, _)) = self
            .page_slots
            .iter()
            .find(|(_, state)| matches!(state, TilePageSlotState::Ready(s) if *s == slot))
        else {
            return Vec::new();
        };
        let layout = self.allocator.layout();
        // 按物理格所属 `owner_handle` 去重，避免共享同一物理格的多个逻辑句柄在 L2 视图重复叠加输出；
        // 同组内确定性优先选择 `owner_handle` 自身，否则选择最小逻辑句柄 ID。
        let mut rep_by_owner: FxHashMap<TileAtlasHandle, (TileAtlasHandle, TileRecord)> =
            FxHashMap::default();
        for (&handle, &record) in &self.entries {
            if record.status != TileRecordStatus::Resident {
                continue;
            }
            rep_by_owner
                .entry(record.owner_handle)
                .and_modify(|(rep_handle, rep_record)| {
                    let prefer_current = handle == record.owner_handle
                        || (*rep_handle != record.owner_handle && handle.0 < rep_handle.0);
                    if prefer_current {
                        *rep_handle = handle;
                        *rep_record = record;
                    }
                })
                .or_insert((handle, record));
        }
        let mut items = Vec::with_capacity(rep_by_owner.len());
        for (handle, record) in rep_by_owner.into_values() {
            let Some(loc) = self.allocator.locate(&record.owner_handle) else {
                continue;
            };
            if loc.page_id != page_id {
                continue;
            }
            let Some((x, y)) = layout.cell_origin(loc.cell_index) else {
                continue;
            };
            let Some(uv_bounds) = layout.cell_uv_bounds_subrect(
                loc.cell_index,
                record.content_width,
                record.content_height,
            ) else {
                continue;
            };
            items.push(TileAtlasPackingItem {
                handle,
                label: self.tile_label(handle),
                cell_index: loc.cell_index,
                x: x + layout.halo_px,
                y: y + layout.halo_px,
                content_width: record.content_width,
                content_height: record.content_height,
                uv_bounds,
            });
        }
        items.sort_by_key(|item| item.cell_index);
        items
    }

    /// 查询单个瓦片句柄当前的生命周期状态。
    #[must_use]
    pub fn state(&self, handle: TileAtlasHandle) -> Option<TileAtlasEntryState> {
        let record = self.entries.get(&handle)?;
        match record.status {
            TileRecordStatus::Resident => {
                let loc = self.allocator.locate(&record.owner_handle)?;
                match self.page_slots.get(&loc.page_id).copied() {
                    Some(TilePageSlotState::Ready(bindless_slot)) => {
                        Some(TileAtlasEntryState::Ready {
                            page_id: loc.page_id,
                            cell_index: loc.cell_index,
                            bindless_slot,
                        })
                    }
                    Some(TilePageSlotState::Pending) | None => {
                        Some(TileAtlasEntryState::PendingPage {
                            page_id: loc.page_id,
                            cell_index: loc.cell_index,
                        })
                    }
                    Some(TilePageSlotState::Failed) => Some(TileAtlasEntryState::Failed),
                }
            }
            TileRecordStatus::Evicted => Some(TileAtlasEntryState::Evicted),
            TileRecordStatus::Released => Some(TileAtlasEntryState::Released),
            TileRecordStatus::Failed => Some(TileAtlasEntryState::Failed),
        }
    }

    /// 在设备丢失或重建上下文时清空所有图集页、槽位映射与待发操作队列；
    /// 既有驻留句柄回退为 `Evicted` 状态，以便调用方重新上传恢复。
    pub fn invalidate_all(&mut self) {
        self.allocator.clear();
        self.page_slots.clear();
        self.page_allocation_bytes.clear();
        self.observed_page_allocation_bytes = None;
        self.page_storage_enabled.clear();
        self.pending_ops.clear();
        self.evicted_handles.clear();
        self.content_cache.clear();
        self.owner_to_content.clear();
        for record in self.entries.values_mut() {
            record.content_key = None;
            if record.status == TileRecordStatus::Resident {
                record.status = TileRecordStatus::Evicted;
            }
        }
        self.dirty = true;
    }

    /// 查询指定活跃图集页已回写的驱动真实显存分配字节数（无头或未回写时返回 `None`）。
    #[must_use]
    pub fn page_allocation_bytes(&self, page_id: u32) -> Option<u64> {
        self.page_allocation_bytes.get(&page_id).copied()
    }

    /// 当前所有活跃图集页占用的总显存字节数。
    ///
    /// 优先累加每页已回写的驱动真实 `allocation_bytes`；无头模式或尚未回写的新页
    /// 安全回退至 `layout.page_vram_bytes()` 逻辑估算。
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        let fallback_bytes = self.allocator.layout().page_vram_bytes();
        self.allocator
            .page_ids()
            .into_iter()
            .fold(0u64, |acc, page_id| {
                let page_bytes = self
                    .page_allocation_bytes
                    .get(&page_id)
                    .copied()
                    .filter(|&bytes| bytes > 0)
                    .unwrap_or(fallback_bytes);
                acc.saturating_add(page_bytes)
            })
    }

    /// 当前活跃图集页总数（每页仅占 1 个外部 Bindless 槽位）。
    #[inline]
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.allocator.page_count()
    }

    /// 当前活跃驻留的瓦片总数。
    #[inline]
    #[must_use]
    pub fn resident_tile_count(&self) -> usize {
        self.allocator.resident_count()
    }

    /// 累计因满页上限触发的 LRU 原地淘汰次数。
    #[inline]
    #[must_use]
    pub const fn eviction_count(&self) -> u64 {
        self.eviction_count
    }

    /// 当前显存预算下允许的最大活跃页数。
    #[inline]
    #[must_use]
    pub fn max_pages(&self) -> usize {
        self.allocator.max_pages()
    }

    /// 当前逻辑帧号。
    #[inline]
    #[must_use]
    pub fn current_frame(&self) -> u64 {
        self.allocator.current_frame()
    }

    /// 无头模式下为图集页分配确定性模拟外部 Bindless 槽位（`EXTERNAL_TEXTURE_BASE..`）。
    #[inline]
    fn fallback_page_slot(page_id: u32) -> u32 {
        EXTERNAL_TEXTURE_BASE + (page_id % EXTERNAL_TEXTURE_SLOTS)
    }
}

/// 默认单帧瓦片 CPU 字节上传预算（常规显存下的基线值）。
pub const DEFAULT_TILE_UPLOAD_BUDGET_PER_FRAME: usize = 8;

/// 默认单帧 GPU-to-GPU 外部采样写入预算（无 CPU 回读，单帧可安全批处理 64 格）。
pub const DEFAULT_TILE_GPU_BLIT_BUDGET_PER_FRAME: usize = 64;

/// 单帧瓦片上传预算节流器。
///
/// 用于控制每帧提交到 [`TileAtlasPool`] 的纹理上传数量，避免突发解码集中上传造成帧时间抖动。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileUploadBudgetThrottler {
    budget_per_frame: usize,
    uploaded_this_frame: usize,
}

impl Default for TileUploadBudgetThrottler {
    fn default() -> Self {
        Self::new(DEFAULT_TILE_UPLOAD_BUDGET_PER_FRAME)
    }
}

impl TileUploadBudgetThrottler {
    /// 以指定单帧上传上限构造节流器（下限自动钳制为 `1`）。
    #[must_use]
    pub fn new(budget_per_frame: usize) -> Self {
        Self {
            budget_per_frame: budget_per_frame.max(1),
            uploaded_this_frame: 0,
        }
    }

    /// 返回当前单帧上传预算上限。
    #[inline]
    #[must_use]
    pub const fn budget_per_frame(&self) -> usize {
        self.budget_per_frame
    }

    /// 动态调整单帧上传预算上限（下限自动钳制为 `1`）。
    pub fn set_budget_per_frame(&mut self, budget: usize) {
        self.budget_per_frame = budget.max(1);
    }

    /// 返回本帧已消耗的上传配额。
    #[inline]
    #[must_use]
    pub const fn uploaded_this_frame(&self) -> usize {
        self.uploaded_this_frame
    }

    /// 返回本帧剩余可用的上传配额。
    #[inline]
    #[must_use]
    pub const fn remaining_this_frame(&self) -> usize {
        self.budget_per_frame
            .saturating_sub(self.uploaded_this_frame)
    }

    /// 在每帧开始时重置本帧已上传计数。
    pub fn begin_frame(&mut self) {
        self.uploaded_this_frame = 0;
    }

    /// 尝试消耗 1 次单帧上传配额；若已达预算上限则返回 `false`。
    pub fn try_consume(&mut self) -> bool {
        if self.uploaded_this_frame < self.budget_per_frame {
            self.uploaded_this_frame += 1;
            true
        } else {
            false
        }
    }

    /// 尝试消耗最多 `count` 次单帧上传配额，返回实际获准的次数。
    pub fn try_consume_n(&mut self, count: usize) -> usize {
        let allowed = count.min(self.remaining_this_frame());
        self.uploaded_this_frame += allowed;
        allowed
    }
}

/// 将含 Halo 边距的瓦片像素钳边填充至图集物理格边长（如 `520×520×4`）。
///
/// 当源缓冲尺寸小于 `cell_px`（如图像右边缘/底边缘不足整格的残片瓦片）时，
/// 对右/下越界像素自动复制源图像末列/末行像素，避免双线性采样渗入未定义透明黑边。
#[must_use]
pub fn fill_tile_cell_rgba8(pixels: &[u8], width: u32, height: u32, cell_px: u32) -> Vec<u8> {
    let src_w = width as usize;
    let src_h = height as usize;
    let target = cell_px as usize;
    if src_w == target && src_h == target && pixels.len() == target * target * 4 {
        return pixels.to_vec();
    }
    let mut output = vec![0_u8; target * target * 4];
    if src_w == 0 || src_h == 0 || target == 0 {
        return output;
    }
    for y in 0..target {
        let sy = y.min(src_h - 1);
        for x in 0..target {
            let sx = x.min(src_w - 1);
            let src_off = (sy * src_w + sx) * 4;
            let dst_off = (y * target + x) * 4;
            if src_off + 4 <= pixels.len() {
                output[dst_off..dst_off + 4].copy_from_slice(&pixels[src_off..src_off + 4]);
            }
        }
    }
    output
}

/// 将无 Halo 的有效内容瓦片像素（`width × height`）按指定 `halo_px` 进行四周钳边扩展并填充至
/// `(tile_px + 2 * halo_px)` 物理格边长。
#[must_use]
pub fn fill_tile_cell_with_halo_rgba8(
    pixels: &[u8],
    width: u32,
    height: u32,
    tile_px: u32,
    halo_px: u32,
) -> Vec<u8> {
    let cell_px = tile_px.saturating_add(halo_px.saturating_mul(2));
    let target = cell_px as usize;
    let mut output = vec![0_u8; target * target * 4];
    let src_w = width as usize;
    let src_h = height as usize;
    if src_w == 0 || src_h == 0 || target == 0 {
        return output;
    }
    let halo = halo_px as isize;
    let max_x = (src_w - 1) as isize;
    let max_y = (src_h - 1) as isize;
    for y in 0..target {
        let sy = (y as isize - halo).clamp(0, max_y) as usize;
        for x in 0..target {
            let sx = (x as isize - halo).clamp(0, max_x) as usize;
            let src_off = (sy * src_w + sx) * 4;
            let dst_off = (y * target + x) * 4;
            if src_off + 4 <= pixels.len() {
                output[dst_off..dst_off + 4].copy_from_slice(&pixels[src_off..src_off + 4]);
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_vram_budget_bytes_actively_evicts_cold_pages_and_records_evicted_handles() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 tile layout");
        let page_bytes = layout.page_vram_bytes();
        let mut pool = TileAtlasPool::with_layout(layout, page_bytes * 3, 60);
        let h0 = pool
            .upload_tile(vec![0xC1u8; layout.cell_byte_len()])
            .expect("tile 0");
        let _ = pool.advance_frame();
        let h1 = pool
            .upload_tile(vec![0xC2u8; layout.cell_byte_len()])
            .expect("tile 1");
        let _ = pool.advance_frame();
        let h2 = pool
            .upload_tile(vec![0xC3u8; layout.cell_byte_len()])
            .expect("tile 2");
        let _ = pool.take_ops();
        let _ = pool.take_dirty();

        // 触摸 h0 使其比 h1 更热，缩容到 1 页后应驱逐 h1 与 h2 所在页。
        let _ = pool.advance_frame();
        assert!(pool.touch(h0));

        pool.set_vram_budget_bytes(page_bytes);
        assert_eq!(pool.page_count(), 1);
        assert!(pool.take_dirty());
        assert_eq!(pool.eviction_count(), 2);
        assert_eq!(pool.state(h1), Some(TileAtlasEntryState::Evicted));
        assert_eq!(pool.state(h2), Some(TileAtlasEntryState::Evicted));
        assert!(pool.resolve(h0).is_some());
        assert!(pool.resolve(h1).is_none());

        let evicted = pool.take_evicted_handles();
        assert_eq!(evicted, vec![h1, h2]);
        assert!(pool.take_evicted_handles().is_empty());

        let ops = pool.take_ops();
        assert_eq!(
            ops,
            vec![
                TileAtlasOp::DestroyPage { page_id: 1 },
                TileAtlasOp::DestroyPage { page_id: 2 },
            ]
        );
    }

    #[test]
    fn single_cell_lru_eviction_pushes_handle_to_evicted_handles() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 tile layout");
        let page_bytes = layout.page_vram_bytes();
        let mut pool = TileAtlasPool::with_layout(layout, page_bytes, 60);
        let h0 = pool
            .upload_tile(vec![0x51u8; layout.cell_byte_len()])
            .expect("tile 0");
        let _ = pool.advance_frame();
        let h1 = pool
            .upload_tile(vec![0x52u8; layout.cell_byte_len()])
            .expect("tile 1 evicts tile 0");

        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));
        assert!(pool.resolve(h1).is_some());
        assert_eq!(pool.take_evicted_handles(), vec![h0]);
    }

    #[test]
    fn update_tile_deduplicates_handle_from_pending_evicted_handles() {
        let Ok(layout) = TileAtlasLayout::custom(64, 0, 1) else {
            panic!("1x1 tile layout should be valid");
        };
        let page_bytes = layout.page_vram_bytes();
        let mut pool = TileAtlasPool::with_layout(layout, page_bytes, 60);
        let bytes0 = vec![0x31u8; layout.cell_byte_len()];
        let bytes1 = vec![0x32u8; layout.cell_byte_len()];

        let Ok(h0) = pool.upload_tile(bytes0.clone()) else {
            panic!("tile 0 upload should succeed");
        };
        let _ = pool.advance_frame();
        let Ok(h1) = pool.upload_tile(bytes1) else {
            panic!("tile 1 upload should evict tile 0");
        };
        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));

        // 上层尚未消费 take_evicted_handles() 前重新上传 h0，应从待通知淘汰列表中去重。
        assert!(pool.update_tile(h0, bytes0).is_ok());
        assert!(pool.resolve(h0).is_some());
        assert_eq!(pool.take_evicted_handles(), vec![h1]);
    }

    #[test]
    fn tile_cell_clamp_fill_and_upload_budget_throttler_invariants() {
        let mut throttler = TileUploadBudgetThrottler::new(0);
        assert_eq!(throttler.budget_per_frame(), 1);
        assert_eq!(throttler.remaining_this_frame(), 1);
        assert!(throttler.try_consume());
        assert!(!throttler.try_consume());
        throttler.begin_frame();
        assert_eq!(throttler.uploaded_this_frame(), 0);
        throttler.set_budget_per_frame(4);
        assert_eq!(throttler.try_consume_n(10), 4);
        assert_eq!(throttler.remaining_this_frame(), 0);

        let src = [
            10, 20, 30, 255, // (0,0)
            40, 50, 60, 255, // (1,0)
            70, 80, 90, 255, // (0,1)
            100, 110, 120, 255, // (1,1)
        ];
        let filled = fill_tile_cell_rgba8(&src, 2, 2, 4);
        assert_eq!(filled.len(), 4 * 4 * 4);
        let corner_off = (3 * 4 + 3) * 4;
        assert_eq!(&filled[corner_off..corner_off + 4], &[100, 110, 120, 255]);

        let halo_filled = fill_tile_cell_with_halo_rgba8(&src, 2, 2, 2, 1);
        assert_eq!(halo_filled.len(), 4 * 4 * 4);
        // 左上角 Halo (0,0) 应钳边复制源 (0,0)
        assert_eq!(&halo_filled[0..4], &[10, 20, 30, 255]);
        // 右下角 Halo (3,3) 应钳边复制源 (1,1)
        assert_eq!(
            &halo_filled[corner_off..corner_off + 4],
            &[100, 110, 120, 255]
        );
    }

    #[test]
    fn tile_labels_and_page_items_by_slot_work() {
        let layout = TileAtlasLayout::custom(64, 2, 2).expect("2x2 tile layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 60);
        let cell_bytes = vec![0x77u8; layout.cell_byte_len()];

        let h0 = pool
            .upload_tile_labeled("tile://thumb/0", cell_bytes.clone())
            .expect("upload labeled tile");
        assert_eq!(pool.tile_label(h0), Some("tile://thumb/0"));
        let resolved = pool.resolve(h0).expect("resolved tile");
        let items = pool.page_items_by_slot(resolved.bindless_slot);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].handle, h0);
        assert_eq!(items[0].label, Some("tile://thumb/0"));
        assert_eq!((items[0].content_width, items[0].content_height), (64, 64));

        pool.set_tile_label(h0, "tile://thumb/0-renamed");
        assert_eq!(pool.tile_label(h0), Some("tile://thumb/0-renamed"));
        assert!(pool.release_tile(h0));
        assert_eq!(pool.tile_label(h0), None);
    }

    #[test]
    fn thumbnail128_pool_preset_and_independent_budgets_work() {
        let mut pool = TileAtlasPool::new(TileAtlasPagePreset::Thumbnail128)
            .with_upload_budget_per_frame(12)
            .with_gpu_blit_budget_per_frame(48);
        assert_eq!(pool.layout().tile_px, 128);
        assert_eq!(pool.layout().halo_px, 0);
        assert_eq!(pool.layout().cell_px(), 128);
        assert_eq!(pool.layout().grid_dim, 16);
        assert_eq!(pool.layout().cells_per_page(), 256);
        assert_eq!(pool.layout().page_px(), 2048);
        assert!(!pool.layout().uses_halo_uv());
        assert_eq!(pool.upload_budget().budget_per_frame(), 12);
        assert_eq!(pool.gpu_blit_budget().budget_per_frame(), 48);

        let default_pool = TileAtlasPool::default();
        assert_eq!(
            default_pool.layout(),
            TileAtlasPagePreset::Standard2080.to_layout()
        );
        assert_eq!(
            default_pool.upload_budget().budget_per_frame(),
            DEFAULT_TILE_UPLOAD_BUDGET_PER_FRAME
        );
        assert_eq!(
            default_pool.gpu_blit_budget().budget_per_frame(),
            DEFAULT_TILE_GPU_BLIT_BUDGET_PER_FRAME
        );

        assert_eq!(pool.gpu_blit_budget_mut().try_consume_n(100), 48);
        assert_eq!(pool.gpu_blit_budget().remaining_this_frame(), 0);
        let _ = pool.advance_frame();
        assert_eq!(pool.gpu_blit_budget().remaining_this_frame(), 48);

        pool.reconfigure_preset(TileAtlasPagePreset::Standard2080);
        assert_eq!(pool.layout().tile_px, 512);
    }

    #[test]
    fn blit_tile_from_external_and_evict_heaps_emit_ops() {
        let mut pool = TileAtlasPool::new(TileAtlasPagePreset::Thumbnail128);
        let desc = ExternalImageDesc::from_format(
            256,
            256,
            unbound_gpu::ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
            0x1234,
            256 * 256 * 4,
        )
        .with_memory_offset(4096)
        .with_heap_cache_key(99);

        let h0 = pool
            .blit_tile_from_external(desc)
            .expect("blit tile from external should succeed");
        assert!(pool.resolve(h0).is_some());
        pool.evict_external_heaps(vec![99, 100]);

        let ops = pool.take_ops();
        assert_eq!(ops.len(), 3);
        assert!(matches!(
            ops[0],
            TileAtlasOp::CreatePage {
                page_id: 0,
                enable_storage: true,
                ..
            }
        ));
        assert_eq!(
            ops[1],
            TileAtlasOp::BlitCellFromExternal {
                page_id: 0,
                cell_index: 0,
                content_width: pool.layout().tile_px,
                content_height: pool.layout().tile_px,
                source: desc,
            }
        );
        assert_eq!(
            ops[2],
            TileAtlasOp::EvictExternalHeaps {
                keys: vec![99, 100],
            }
        );
    }

    #[test]
    fn blit_tile_from_external_preserves_nonsquare_content_size() {
        let layout = TileAtlasLayout::custom(128, 2, 2).expect("128px 2x2 layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 0);
        let desc = ExternalImageDesc::from_format(
            676,
            208,
            unbound_gpu::ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::D3D12Heap,
            0x7777,
            676 * 208 * 4,
        );
        // 676x208 等比缩放到 128px 格内为 128x39。
        let h = pool
            .blit_tile_from_external_with_content_size(128, 39, desc)
            .expect("nonsquare external blit");
        let ops = pool.take_ops();
        assert_eq!(ops.len(), 2);
        assert_eq!(
            ops[1],
            TileAtlasOp::BlitCellFromExternal {
                page_id: 0,
                cell_index: 0,
                content_width: 128,
                content_height: 39,
                source: desc,
            }
        );
        let resolved = pool.resolve(h).expect("resolve nonsquare handle");
        let expected_uv = layout
            .cell_uv_bounds_subrect(0, 128, 39)
            .expect("expected subrect UV");
        for i in 0..4 {
            assert!((resolved.uv_bounds[i] - expected_uv[i]).abs() < 1e-6);
        }
        assert!((resolved.content_size.x - 128.0).abs() < 1e-6);
        assert!((resolved.content_size.y - 39.0).abs() < 1e-6);
    }

    #[test]
    fn tile_content_dedup_shares_single_cell_and_reclaims_after_release() {
        let layout = TileAtlasLayout::custom(64, 2, 2).expect("2x2 tile layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 0);
        let tile_bytes = vec![0xA5u8; layout.cell_byte_len()];

        // 连续提交 3 份相同内容瓦片：仅分配 1 个物理格、仅发出 1 次 UploadCell。
        let h0 = pool.upload_tile(tile_bytes.clone()).expect("h0");
        let h1 = pool.upload_tile(tile_bytes.clone()).expect("h1");
        let h2 = pool.upload_tile(tile_bytes).expect("h2");
        assert_ne!(h0, h1);
        assert_ne!(h1, h2);
        assert_eq!(pool.resident_tile_count(), 1);
        assert_eq!(pool.tile_ref_count(h0), 3);
        assert_eq!(pool.resolve(h0), pool.resolve(h1));
        assert_eq!(pool.resolve(h0), pool.resolve(h2));

        let ops = pool.take_ops();
        let upload_count = ops
            .iter()
            .filter(|op| matches!(op, TileAtlasOp::UploadCell { .. }))
            .count();
        assert_eq!(upload_count, 1);

        // 逐一释放，前两次保持物理格驻留，全部释放后物理格归零。
        assert!(pool.release_tile(h0));
        assert_eq!(pool.resident_tile_count(), 1);
        assert!(pool.release_tile(h1));
        assert_eq!(pool.resident_tile_count(), 1);
        assert!(pool.release_tile(h2));
        assert_eq!(pool.resident_tile_count(), 0);
    }

    #[test]
    fn tile_update_on_shared_handle_triggers_cow_and_delayed_lru_reclaims() {
        let layout = TileAtlasLayout::custom(64, 2, 2).expect("2x2 tile layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 2);
        let bytes_a = vec![0x11u8; layout.cell_byte_len()];
        let bytes_b = vec![0x22u8; layout.cell_byte_len()];

        let h0 = pool.upload_tile(bytes_a.clone()).expect("h0");
        let h1 = pool.upload_tile(bytes_a).expect("h1");
        let _ = pool.take_ops();
        let loc_before = pool.resolve(h0).expect("h0 resolved");
        assert_eq!(pool.resolve(h1), Some(loc_before));

        // 对共享句柄 h1 执行 update_tile 必须触发 COW 分配独立物理格，h0 保持原格不变。
        pool.update_tile(h1, bytes_b).expect("cow update h1");
        let loc_h0 = pool.resolve(h0).expect("h0 still resolved");
        let loc_h1 = pool.resolve(h1).expect("h1 resolved on new cell");
        assert_eq!(loc_h0, loc_before);
        assert_ne!(loc_h1.cell_index, loc_h0.cell_index);
        assert_eq!(pool.resident_tile_count(), 2);

        // 释放全部句柄后进入 2 帧延迟 LRU，2 帧后物理格归零。
        assert!(pool.release_tile(h0));
        assert!(pool.release_tile(h1));
        assert_eq!(pool.resident_tile_count(), 2);
        let _ = pool.advance_frame();
        assert_eq!(pool.resident_tile_count(), 2);
        let _ = pool.advance_frame();
        assert_eq!(pool.resident_tile_count(), 0);
    }

    #[test]
    fn page_items_by_slot_deduplicates_shared_physical_cells() {
        let layout = TileAtlasLayout::custom(64, 2, 2).expect("2x2 tile layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 0);
        let shared_bytes = vec![0x5Au8; layout.cell_byte_len()];

        let h0 = pool
            .upload_tile_labeled("tile://shared/0", shared_bytes.clone())
            .expect("h0");
        let h1 = pool
            .upload_tile_labeled("tile://shared/1", shared_bytes.clone())
            .expect("h1");
        let h2 = pool
            .upload_tile_labeled("tile://shared/2", shared_bytes)
            .expect("h2");

        let slot = pool.resolve(h0).expect("h0 resolved").bindless_slot;
        let items = pool.page_items_by_slot(slot);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].handle, h0);
        assert_eq!(items[0].label, Some("tile://shared/0"));

        // 释放原始 owner 后，共享物理格仍只输出 1 条且确定性切至剩余最小句柄 h1。
        assert!(pool.release_tile(h0));
        let items_after = pool.page_items_by_slot(slot);
        assert_eq!(items_after.len(), 1);
        assert_eq!(items_after[0].handle, h1);
        assert_eq!(items_after[0].label, Some("tile://shared/1"));

        assert!(pool.release_tile(h1));
        assert!(pool.release_tile(h2));
        assert!(pool.page_items_by_slot(slot).is_empty());
    }

    #[test]
    fn update_tile_allocation_failure_preserves_old_content_cache_and_ref_count() {
        let layout = TileAtlasLayout::custom(64, 2, 2).expect("2x2 tile layout");
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 0);
        let bytes_a = vec![0x11u8; layout.cell_byte_len()];
        let bytes_b = vec![0x22u8; layout.cell_byte_len()];
        let bytes_c = vec![0x33u8; layout.cell_byte_len()];
        let bytes_d = vec![0x44u8; layout.cell_byte_len()];

        // 1. 共享物理格 COW 分配失败：旧 content_cache 引用计数与句柄集合必须完整保留。
        let h0 = pool.upload_tile(bytes_a.clone()).expect("h0");
        let h1 = pool.upload_tile(bytes_a).expect("h1");
        let loc_a = pool.resolve(h0).expect("h0 resolved");
        assert_eq!(pool.tile_ref_count(h0), 2);
        assert_eq!(pool.tile_ref_count(h1), 2);

        let err = pool
            .update_tile_with_allocator(h1, bytes_b, |_, _| {
                Err(GpuError::Allocation(
                    "simulated tile allocation failure".into(),
                ))
            })
            .expect_err("simulated failure must propagate");
        assert!(matches!(err, GpuError::Allocation(_)));
        assert_eq!(pool.tile_ref_count(h0), 2);
        assert_eq!(pool.tile_ref_count(h1), 2);
        assert_eq!(pool.resolve(h0), Some(loc_a));
        assert_eq!(pool.resolve(h1), Some(loc_a));
        assert!(pool.release_tile(h0));
        assert_eq!(pool.tile_ref_count(h1), 1);
        assert_eq!(pool.resolve(h1), Some(loc_a));

        // 2. 独占物理格分配失败：旧 content_cache 条目不得被提前删除，后续相同内容仍可命中去重。
        let h2 = pool.upload_tile(bytes_c.clone()).expect("h2");
        let loc_c = pool.resolve(h2).expect("h2 resolved");
        let _ = pool.take_ops();
        let err = pool
            .update_tile_with_allocator(h2, bytes_d, |_, _| {
                Err(GpuError::Allocation(
                    "simulated tile allocation failure".into(),
                ))
            })
            .expect_err("simulated failure must propagate");
        assert!(matches!(err, GpuError::Allocation(_)));
        assert_eq!(pool.tile_ref_count(h2), 1);
        assert_eq!(pool.resolve(h2), Some(loc_c));

        let h3 = pool.upload_tile(bytes_c).expect("h3 dedup hit");
        assert_eq!(pool.resolve(h3), Some(loc_c));
        assert_eq!(pool.tile_ref_count(h2), 2);
        assert!(pool.take_ops().is_empty());
    }

    #[test]
    fn driver_allocation_bytes_accounting_updates_vram_and_budget_with_headless_fallback() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 tile layout");
        let logical_bytes = layout.page_vram_bytes();
        // 逻辑估算下预算可容纳 3 页，但驱动真实对齐分配若每页多出 50%，预算仅容 2 页。
        let driver_bytes = logical_bytes + (logical_bytes / 2);
        let budget = logical_bytes * 3;
        let mut pool = TileAtlasPool::with_layout(layout, budget, 60);
        pool.set_gpu_backed(true);
        assert_eq!(pool.max_pages(), 3);

        let h0 = pool
            .upload_tile(vec![0x11u8; layout.cell_byte_len()])
            .expect("tile 0");
        let _ = pool.advance_frame();
        let h1 = pool
            .upload_tile(vec![0x22u8; layout.cell_byte_len()])
            .expect("tile 1");
        let _ = pool.advance_frame();
        let h2 = pool
            .upload_tile(vec![0x33u8; layout.cell_byte_len()])
            .expect("tile 2");

        // CPU 普通上传页必须不附加 STORAGE_BIT。
        let ops = pool.take_ops();
        let create_pages: Vec<bool> = ops
            .iter()
            .filter_map(|op| match *op {
                TileAtlasOp::CreatePage { enable_storage, .. } => Some(enable_storage),
                _ => None,
            })
            .collect();
        assert_eq!(create_pages, vec![false, false, false]);

        // 未回写真实分配字节前，安全回退为逻辑估算字节。
        assert_eq!(pool.vram_bytes(), logical_bytes * 3);
        assert_eq!(pool.page_allocation_bytes(0), None);

        // 回写 page 0 的真实驱动分配字节：vram_bytes 反映真实 + 未回写页逻辑回退，
        // 且 max_pages 立即从 3 收紧为 2（主动驱逐最冷页 page 0? 注意 page 0 最冷，因此我们触摸 h0 后再回写）。
        assert!(pool.touch(h1));
        assert!(pool.touch(h2));
        pool.commit_page_slot_with_allocation(2, Ok(50), Some(driver_bytes));
        assert_eq!(pool.max_pages(), 2);
        assert_eq!(pool.page_count(), 2);
        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));
        assert_eq!(pool.page_allocation_bytes(2), Some(driver_bytes));
        // page 1 尚未回写（逻辑回退），page 2 已回写（driver_bytes）。
        assert_eq!(pool.vram_bytes(), logical_bytes + driver_bytes);

        pool.commit_page_slot_with_allocation(1, Ok(49), Some(driver_bytes));
        assert_eq!(pool.vram_bytes(), driver_bytes * 2);
        assert!(pool.resolve(h1).is_some());
        assert!(pool.resolve(h2).is_some());
    }

    #[test]
    fn resolved_tile_halo_uv_and_sampling_filter_guard_match_preset_contract() {
        let mut thumb_pool = TileAtlasPool::new(TileAtlasPagePreset::Thumbnail128);
        let h_thumb = thumb_pool
            .upload_tile(vec![0x44u8; thumb_pool.layout().cell_byte_len()])
            .expect("thumb tile");
        let resolved_thumb = thumb_pool.resolve(h_thumb).expect("resolved thumb");
        assert!(!resolved_thumb.halo_uv);
        assert!(
            thumb_pool
                .validate_sampling_filter(true, ExternalTextureFilter::Lanczos3)
                .is_err()
        );
        assert!(
            thumb_pool
                .validate_sampling_filter(resolved_thumb.halo_uv, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );

        let mut std_pool = TileAtlasPool::new(TileAtlasPagePreset::Standard2080);
        let h_std = std_pool
            .upload_tile(vec![0x55u8; std_pool.layout().cell_byte_len()])
            .expect("std tile");
        let resolved_std = std_pool.resolve(h_std).expect("resolved std");
        assert!(resolved_std.halo_uv);
        assert!(
            std_pool
                .validate_sampling_filter(resolved_std.halo_uv, ExternalTextureFilter::Lanczos3)
                .is_ok()
        );
    }

    #[test]
    fn external_blit_rejects_committed_non_storage_page_without_dirty_eviction_or_zombie_slots() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 tile layout");
        // 预算仅允许 1 页，且每页仅 1 格，强制触发淘汰/拒绝边界。
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes(), 60);

        // 先通过 CPU 上传创建并提交（排空 pending_ops）非 STORAGE_BIT 页。
        let h0 = pool
            .upload_tile(vec![0x11u8; layout.cell_byte_len()])
            .expect("cpu tile h0");
        let ops = pool.take_ops();
        assert!(ops.iter().any(|op| matches!(
            op,
            TileAtlasOp::CreatePage {
                page_id: 0,
                enable_storage: false,
                ..
            }
        )));
        assert_eq!(pool.resident_tile_count(), 1);
        assert_eq!(pool.allocator.resident_count(), 1);

        let ext_desc = ExternalImageDesc::from_format(
            64,
            64,
            unbound_gpu::ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
            42,
            64 * 64 * 4,
        )
        .with_heap_cache_key(0x1701);

        // 1. 新句柄发起外部 Blit：唯一已提交页无 STORAGE_BIT，必须拒绝且不得脏淘汰 h0 或残留僵尸槽位。
        let err = pool
            .blit_tile_from_external(ext_desc)
            .expect_err("must reject external blit when only non-storage page exists");
        assert!(matches!(err, GpuError::InvalidArgument(_)));
        assert!(matches!(
            pool.state(h0),
            Some(TileAtlasEntryState::Ready { page_id: 0, .. })
        ));
        assert!(pool.resolve(h0).is_some());
        assert_eq!(pool.resident_tile_count(), 1);
        assert_eq!(pool.allocator.resident_count(), 1);
        assert!(pool.take_ops().is_empty());

        // 2. 已驻留于非 STORAGE_BIT 页的句柄调 update_tile_from_external：必须拒绝且保持原驻留完好。
        let err_resident = pool
            .update_tile_from_external(h0, ext_desc)
            .expect_err("must reject external update on committed non-storage page");
        assert!(matches!(err_resident, GpuError::InvalidArgument(_)));
        assert!(matches!(
            pool.state(h0),
            Some(TileAtlasEntryState::Ready { page_id: 0, .. })
        ));
        assert_eq!(pool.resident_tile_count(), 1);
        assert_eq!(pool.allocator.resident_count(), 1);

        // 3. 制造已淘汰句柄 h0（由 CPU 上传 h1 挤出），再对已 Evicted 句柄调 update_tile_from_external：
        //    必须拒绝且不得脏淘汰 h1 或在分配器中残留僵尸槽位。
        let h1 = pool
            .upload_tile(vec![0x22u8; layout.cell_byte_len()])
            .expect("cpu tile h1 evicts h0");
        let _ = pool.take_ops();
        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));
        assert!(matches!(
            pool.state(h1),
            Some(TileAtlasEntryState::Ready { page_id: 0, .. })
        ));
        assert_eq!(pool.allocator.resident_count(), 1);

        let err_evicted = pool.update_tile_from_external(h0, ext_desc).expect_err(
            "must reject external update for evicted handle when no storage page exists",
        );
        assert!(matches!(err_evicted, GpuError::InvalidArgument(_)));
        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));
        assert!(matches!(
            pool.state(h1),
            Some(TileAtlasEntryState::Ready { page_id: 0, .. })
        ));
        assert!(pool.resolve(h1).is_some());
        assert_eq!(pool.resident_tile_count(), 1);
        assert_eq!(pool.allocator.resident_count(), 1);
        assert!(pool.take_ops().is_empty());
    }

    #[test]
    fn external_blit_routes_to_dedicated_storage_page_when_budget_allows() {
        let layout = TileAtlasLayout::custom(64, 0, 2).expect("2x2 tile layout");
        // 允许 2 页：page 0 已提交为非 STORAGE_BIT 采样页（仍有空槽），外部 Blit 应自动开新页 page 1。
        let mut pool = TileAtlasPool::with_layout(layout, layout.page_vram_bytes() * 2, 60);

        let h_cpu = pool
            .upload_tile(vec![0x33u8; layout.cell_byte_len()])
            .expect("cpu tile");
        let _ = pool.take_ops();
        assert_eq!(pool.page_count(), 1);

        let ext_desc = ExternalImageDesc::from_format(
            64,
            64,
            unbound_gpu::ExternalTextureFormat::Rgba8Unorm,
            unbound_gpu::ExternalMemoryHandleKind::OpaqueWin32,
            77,
            64 * 64 * 4,
        )
        .with_heap_cache_key(0x1702);

        let h_ext = pool
            .blit_tile_from_external(ext_desc)
            .expect("external blit allocates dedicated storage page");
        let ops = pool.take_ops();
        assert!(ops.iter().any(|op| matches!(
            op,
            TileAtlasOp::CreatePage {
                page_id: 1,
                enable_storage: true,
                ..
            }
        )));
        assert_eq!(pool.page_count(), 2);
        assert!(matches!(
            pool.state(h_cpu),
            Some(TileAtlasEntryState::Ready { page_id: 0, .. })
        ));
        assert!(matches!(
            pool.state(h_ext),
            Some(TileAtlasEntryState::Ready { page_id: 1, .. })
        ));
        assert_ne!(
            pool.resolve(h_cpu).map(|r| r.bindless_slot),
            pool.resolve(h_ext).map(|r| r.bindless_slot)
        );
        assert_eq!(pool.resident_tile_count(), 2);
        assert_eq!(pool.allocator.resident_count(), 2);
    }
}
