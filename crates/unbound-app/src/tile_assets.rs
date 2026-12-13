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
use unbound_gpu::device::GpuError;
use unbound_gpu::inspector::ExternalImageDesc;
use unbound_gpu::pipeline::{EXTERNAL_TEXTURE_BASE, EXTERNAL_TEXTURE_SLOTS};
use unbound_gpu::tile_atlas::{
    DEFAULT_COLD_PAGE_RETAIN_FRAMES, TileAtlasAllocator, TileAtlasLayout, TileAtlasPagePreset,
    validate_tile_rgba8_bytes,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::ResolvedImage;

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
#[inline]
fn max_pages_for_budget(layout: TileAtlasLayout, budget_bytes: u64) -> usize {
    let page_bytes = layout.page_vram_bytes().max(1);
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
        let max_pages = max_pages_for_budget(layout, vram_budget_bytes);
        Self {
            allocator: TileAtlasAllocator::new(layout, max_pages, cold_page_retain_frames),
            vram_budget_bytes,
            srgb: false,
            gpu_backed: false,
            next_handle_id: 1,
            entries: FxHashMap::default(),
            labels: FxHashMap::default(),
            page_slots: FxHashMap::default(),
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
        for (&handle, record) in &mut self.entries {
            if record.status == TileRecordStatus::Resident {
                record.status = TileRecordStatus::Evicted;
                self.evicted_handles.push(handle);
            }
        }
        let max_pages = max_pages_for_budget(new_layout, self.vram_budget_bytes);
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

    /// 动态调整显存预算上限（字节）并同步更新最大允许活跃页数；
    /// 若当前活跃页数超出新上限，立即按 LRU 主动驱逐多余页并生成 [`TileAtlasOp::DestroyPage`]。
    pub fn set_vram_budget_bytes(&mut self, budget_bytes: u64) {
        self.vram_budget_bytes = budget_bytes;
        let max_pages = max_pages_for_budget(self.allocator.layout(), budget_bytes);
        let outcome = self.allocator.set_max_pages_and_evict(max_pages);
        if !outcome.evicted_pages.is_empty() || !outcome.evicted_keys.is_empty() {
            for page_id in outcome.evicted_pages {
                self.page_slots.remove(&page_id);
                self.pending_ops.push(TileAtlasOp::DestroyPage { page_id });
            }
            for handle in outcome.evicted_keys {
                if let Some(record) = self.entries.get_mut(&handle) {
                    record.status = TileRecordStatus::Evicted;
                }
                self.eviction_count = self.eviction_count.saturating_add(1);
                self.evicted_handles.push(handle);
            }
            self.dirty = true;
        }
    }

    /// 动态调整冷页保留帧数阈值。
    pub fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.allocator.set_cold_page_retain_frames(frames);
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

        let handle = TileAtlasHandle(self.next_handle_id);
        self.next_handle_id = self.next_handle_id.wrapping_add(1).max(1);

        let outcome = self.allocator.allocate_or_evict(handle)?;
        self.apply_alloc_outcome(handle, content_width, content_height, outcome, rgba)?;
        Ok(handle)
    }

    /// 更新已有瓦片句柄的 RGBA8 像素内容；若该句柄曾被满页 LRU 淘汰，则重新分配并驻留。
    ///
    /// # Errors
    /// 当句柄不存在、已释放、像素长度不匹配或图集分配失败时返回 [`GpuError`]。
    pub fn update_tile(&mut self, handle: TileAtlasHandle, rgba: Vec<u8>) -> Result<(), GpuError> {
        let layout = self.allocator.layout();
        validate_tile_rgba8_bytes(layout, &rgba)?;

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

        let outcome = self.allocator.allocate_or_evict(handle)?;
        self.apply_alloc_outcome(handle, content_width, content_height, outcome, rgba)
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

        let outcome = self.allocator.allocate_or_evict(handle)?;
        self.apply_alloc_outcome_for_external_blit(
            handle,
            content_width,
            content_height,
            outcome,
            source,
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

        let outcome = self.allocator.allocate_or_evict(handle)?;
        self.apply_alloc_outcome_for_external_blit(
            handle,
            content_width,
            content_height,
            outcome,
            source,
        )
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
    ) -> Result<(), GpuError> {
        let layout = self.allocator.layout();
        if outcome.created_page {
            self.pending_ops.push(TileAtlasOp::CreatePage {
                page_id: outcome.location.page_id,
                layout,
                srgb: self.srgb,
            });
            let slot_state = if self.gpu_backed {
                TilePageSlotState::Pending
            } else {
                TilePageSlotState::Ready(Self::fallback_page_slot(outcome.location.page_id))
            };
            self.page_slots.insert(outcome.location.page_id, slot_state);
        }

        if let Some(evicted_handle) = outcome.evicted {
            if let Some(evicted_record) = self.entries.get_mut(&evicted_handle) {
                evicted_record.status = TileRecordStatus::Evicted;
            }
            self.eviction_count = self.eviction_count.saturating_add(1);
            self.evicted_handles.push(evicted_handle);
        }

        self.pending_ops.push(TileAtlasOp::BlitCellFromExternal {
            page_id: outcome.location.page_id,
            cell_index: outcome.location.cell_index,
            source,
        });

        self.entries.insert(
            handle,
            TileRecord {
                content_width,
                content_height,
                status: TileRecordStatus::Resident,
            },
        );
        self.evicted_handles.retain(|h| *h != handle);
        self.dirty = true;
        Ok(())
    }

    fn apply_alloc_outcome(
        &mut self,
        handle: TileAtlasHandle,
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
            self.pending_ops.push(TileAtlasOp::CreatePage {
                page_id: outcome.location.page_id,
                layout,
                srgb: self.srgb,
            });
            let slot_state = if self.gpu_backed {
                TilePageSlotState::Pending
            } else {
                TilePageSlotState::Ready(Self::fallback_page_slot(outcome.location.page_id))
            };
            self.page_slots.insert(outcome.location.page_id, slot_state);
        }

        if let Some(evicted_handle) = outcome.evicted {
            if let Some(evicted_record) = self.entries.get_mut(&evicted_handle) {
                evicted_record.status = TileRecordStatus::Evicted;
            }
            self.eviction_count = self.eviction_count.saturating_add(1);
            self.evicted_handles.push(evicted_handle);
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
            },
        );
        self.evicted_handles.retain(|h| *h != handle);
        self.dirty = true;
        Ok(())
    }

    /// 刷新指定瓦片的 LRU 活跃度，返回该瓦片当前是否处于驻留状态。
    pub fn touch(&mut self, handle: TileAtlasHandle) -> bool {
        self.allocator.touch(&handle).is_some()
    }

    /// 释放指定瓦片占用的固定格并将句柄标记为已释放。
    pub fn release_tile(&mut self, handle: TileAtlasHandle) -> bool {
        let Some(record) = self.entries.get_mut(&handle) else {
            return false;
        };
        if record.status == TileRecordStatus::Released {
            return false;
        }
        let _ = self.allocator.release(&handle);
        record.status = TileRecordStatus::Released;
        self.labels.remove(&handle);
        self.dirty = true;
        true
    }

    /// 推进一帧逻辑时钟、重置单帧上传/GPU Blit 预算并自动回收所有超龄空置的冷图集页，
    /// 返回被回收的 `page_id` 列表。
    pub fn advance_frame(&mut self) -> Vec<u32> {
        self.begin_frame_budgets();
        let _ = self.allocator.advance_frame();
        let reclaimed = self.allocator.reclaim_cold_pages();
        for &page_id in &reclaimed {
            self.page_slots.remove(&page_id);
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
        let Some(state) = self.page_slots.get_mut(&page_id) else {
            return;
        };
        match slot {
            Ok(bound_slot) => {
                *state = TilePageSlotState::Ready(bound_slot);
            }
            Err(_) => {
                *state = TilePageSlotState::Failed;
                let failed_handles = self.allocator.remove_page(page_id);
                for handle in failed_handles {
                    if let Some(record) = self.entries.get_mut(&handle) {
                        record.status = TileRecordStatus::Failed;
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
        let loc = self.allocator.locate(&handle)?;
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
        let mut items = Vec::new();
        for (&handle, record) in &self.entries {
            if record.status != TileRecordStatus::Resident {
                continue;
            }
            let Some(loc) = self.allocator.locate(&handle) else {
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
                let loc = self.allocator.locate(&handle)?;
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
        self.pending_ops.clear();
        self.evicted_handles.clear();
        for record in self.entries.values_mut() {
            if record.status == TileRecordStatus::Resident {
                record.status = TileRecordStatus::Evicted;
            }
        }
        self.dirty = true;
    }

    /// 当前所有活跃图集页占用的总显存字节数。
    #[inline]
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        self.allocator.vram_bytes()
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
        let cell_bytes = vec![0xCCu8; layout.cell_byte_len()];

        let h0 = pool.upload_tile(cell_bytes.clone()).expect("tile 0");
        let _ = pool.advance_frame();
        let h1 = pool.upload_tile(cell_bytes.clone()).expect("tile 1");
        let _ = pool.advance_frame();
        let h2 = pool.upload_tile(cell_bytes).expect("tile 2");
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
        let cell_bytes = vec![0x55u8; layout.cell_byte_len()];

        let h0 = pool.upload_tile(cell_bytes.clone()).expect("tile 0");
        let _ = pool.advance_frame();
        let h1 = pool.upload_tile(cell_bytes).expect("tile 1 evicts tile 0");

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
        let cell_bytes = vec![0x33u8; layout.cell_byte_len()];

        let Ok(h0) = pool.upload_tile(cell_bytes.clone()) else {
            panic!("tile 0 upload should succeed");
        };
        let _ = pool.advance_frame();
        let Ok(h1) = pool.upload_tile(cell_bytes.clone()) else {
            panic!("tile 1 upload should evict tile 0");
        };
        assert_eq!(pool.state(h0), Some(TileAtlasEntryState::Evicted));

        // 上层尚未消费 take_evicted_handles() 前重新上传 h0，应从待通知淘汰列表中去重。
        assert!(pool.update_tile(h0, cell_bytes).is_ok());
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
        assert_eq!(pool.layout().halo_px, 2);
        assert_eq!(pool.layout().cell_px(), 132);
        assert_eq!(pool.layout().grid_dim, 15);
        assert_eq!(pool.layout().cells_per_page(), 225);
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
        assert!(matches!(ops[0], TileAtlasOp::CreatePage { page_id: 0, .. }));
        assert_eq!(
            ops[1],
            TileAtlasOp::BlitCellFromExternal {
                page_id: 0,
                cell_index: 0,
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
}
