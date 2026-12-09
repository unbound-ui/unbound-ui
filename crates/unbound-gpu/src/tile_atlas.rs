//! Bindless 固定格 RGBA8 瓦片图集池与持久化异步 Staging 上传环。
//!
//! 本模块面向需要高频流式更新的固定尺寸 RGBA8 瓦片（例如 `512×512` 内容加四边 `4px` Halo，
//! 对齐为 `520×520` 物理格），提供：
//!
//! * 两种按 `520×520` 对齐的固定格页预设：[`TileAtlasPagePreset::Standard2080`]（`2080×2080`，
//!   4×4 = 16 格/页，约 16.5 MiB/页）与 [`TileAtlasPagePreset::Large4160`]（`4160×4160`，
//!   8×8 = 64 格/页，约 66 MiB/页），同时支持自定义 `tile_px`、`halo_px` 与 `grid_dim`；
//! * 纯 CPU 可测的精确 UV 计算（扣除 `halo_px` 内缩边距并返回 `[u0, v0, u1, v1]`，避免相邻瓦片
//!   双线性或高阶采样渗色）与固定格位图 + LRU 原地淘汰 + 冷页回收状态机 [`TileAtlasAllocator`]；
//! * GPU 侧多页管理器 [`TileAtlasManager`]：每页仅占 1 个外部 Bindless 槽位，新页通过持久化
//!   异步 Staging 环整页清零，满页淘汰时直接复用旧格并通过 `vkCmdCopyBufferToImage` 子区域
//!   原地覆写（零 `VkImage` 反复建删），冷页销毁时经 [`DeferredDestroyQueue`] 按 `frames_in_flight`
//!   安全回收底层 Vulkan 对象与 Bindless 槽位。

use std::collections::HashMap;
use std::hash::Hash;

use ash::vk;

use crate::deferred_destroy::DeferredDestroyQueue;
use crate::device::{Buffer, Gpu, GpuError, MemoryKind};
use crate::frame::align_up;
use crate::pipeline::{ExternalTextureSlots, Pipelines};
use crate::staging_policy::{AdaptiveStagingTracker, StagingDecision, StagingShrinkPolicy};

/// 默认瓦片有效内容边长（像素）。
pub const DEFAULT_TILE_PX: u32 = 512;

/// 默认单边 Halo 防渗色边距（像素）。
pub const DEFAULT_TILE_HALO_PX: u32 = 4;

/// 默认物理单格边长（`512 + 4 * 2 = 520` 像素）。
pub const DEFAULT_CELL_PX: u32 = DEFAULT_TILE_PX + DEFAULT_TILE_HALO_PX * 2;

/// RGBA8 单像素字节数。
pub const RGBA8_BYTES_PER_PIXEL: usize = 4;

/// 默认冷页保留帧数阈值（整页空置满该帧数后自动回收并释放 Bindless 槽位）。
pub const DEFAULT_COLD_PAGE_RETAIN_FRAMES: u64 = 60;

/// 单页每维允许的最大固定格数（16×16 = 256 格，适配 4×u64 零堆分配位图）。
pub const MAX_TILE_GRID_DIM: u32 = 16;

/// 单页最大支持纹理边长（像素，保守兼容主流桌面 Vulkan `maxImageDimension2D`）。
pub const MAX_TILE_PAGE_DIM: u32 = 16384;

/// 每个在飞帧槽位持久化 Staging 缓冲区的最小常驻保底容量（2 MiB）。
const DEFAULT_STAGING_MIN_RESIDENT_BYTES: u64 = 2 << 20;

/// 固定格 RGBA8 瓦片图集页预设规格。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TileAtlasPagePreset {
    /// `2080×2080` 标准页（4×4 = 16 格/页，按 `520×520` 对齐，约 16.5 MiB/页）。
    #[default]
    Standard2080,
    /// `4160×4160` 大页（8×8 = 64 格/页，按 `520×520` 对齐，约 66 MiB/页）。
    Large4160,
}

impl TileAtlasPagePreset {
    /// 返回预设页每行/每列的固定格数量（4 或 8）。
    #[inline]
    #[must_use]
    pub const fn grid_dim(self) -> u32 {
        match self {
            Self::Standard2080 => 4,
            Self::Large4160 => 8,
        }
    }

    /// 返回预设页总固定格数（16 或 64）。
    #[inline]
    #[must_use]
    pub const fn cells_per_page(self) -> u32 {
        let d = self.grid_dim();
        d * d
    }

    /// 给定物理单格边长，返回对应的整页像素边长。
    #[inline]
    #[must_use]
    pub const fn page_size_for_cell(self, cell_px: u32) -> u32 {
        self.grid_dim() * cell_px
    }

    /// 以默认 `512px` 瓦片内容 + `4px` Halo（`520×520` 单格）构造 [`TileAtlasLayout`]。
    #[inline]
    #[must_use]
    pub const fn to_layout(self) -> TileAtlasLayout {
        TileAtlasLayout {
            tile_px: DEFAULT_TILE_PX,
            halo_px: DEFAULT_TILE_HALO_PX,
            grid_dim: self.grid_dim(),
        }
    }
}

/// 固定格 RGBA8 瓦片图集页几何布局参数。
///
/// 每格物理尺寸为 `cell_px = tile_px + halo_px * 2`，整页尺寸为 `page_px = cell_px * grid_dim`。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileAtlasLayout {
    /// 单个瓦片的有效内容边长（像素，不含 Halo）。
    pub tile_px: u32,
    /// 四边各扩展的防渗色 Halo 像素数。
    pub halo_px: u32,
    /// 每行/每列的固定格数量（总格数为 `grid_dim * grid_dim`）。
    pub grid_dim: u32,
}

impl Default for TileAtlasLayout {
    fn default() -> Self {
        TileAtlasPagePreset::Standard2080.to_layout()
    }
}

impl TileAtlasLayout {
    /// 从预设构造标准 `520×520` 对齐的图集布局。
    #[inline]
    #[must_use]
    pub const fn from_preset(preset: TileAtlasPagePreset) -> Self {
        preset.to_layout()
    }

    /// 按预设的行列格数搭配自定义 `tile_px` 与 `halo_px` 构造布局并校验合法性。
    ///
    /// # Errors
    /// 当尺寸为零、超出最大页边长或发生算术溢出时返回 [`GpuError::InvalidArgument`]。
    pub fn from_preset_with_tile(
        preset: TileAtlasPagePreset,
        tile_px: u32,
        halo_px: u32,
    ) -> Result<Self, GpuError> {
        Self::custom(tile_px, halo_px, preset.grid_dim())
    }

    /// 构造完全自定义的固定格布局并校验所有几何约束。
    ///
    /// # Errors
    /// 当 `tile_px == 0`、`grid_dim == 0`、`grid_dim > MAX_TILE_GRID_DIM`、
    /// 整页边长超过 `MAX_TILE_PAGE_DIM` 或计算溢出时返回 [`GpuError::InvalidArgument`]。
    pub fn custom(tile_px: u32, halo_px: u32, grid_dim: u32) -> Result<Self, GpuError> {
        if tile_px == 0 {
            return Err(GpuError::InvalidArgument(
                "tile_px must be greater than 0".into(),
            ));
        }
        if grid_dim == 0 || grid_dim > MAX_TILE_GRID_DIM {
            return Err(GpuError::InvalidArgument(format!(
                "grid_dim must be in 1..={MAX_TILE_GRID_DIM}, got {grid_dim}"
            )));
        }
        let halo_total = halo_px.checked_mul(2).ok_or_else(|| {
            GpuError::InvalidArgument(format!("halo_px * 2 overflows u32: {halo_px}"))
        })?;
        let cell_px = tile_px.checked_add(halo_total).ok_or_else(|| {
            GpuError::InvalidArgument(format!("cell_px overflows u32: {tile_px} + 2 * {halo_px}"))
        })?;
        let page_px = cell_px.checked_mul(grid_dim).ok_or_else(|| {
            GpuError::InvalidArgument(format!("page_px overflows u32: {cell_px} * {grid_dim}"))
        })?;
        if page_px > MAX_TILE_PAGE_DIM {
            return Err(GpuError::InvalidArgument(format!(
                "tile atlas page dimension {page_px} exceeds limit {MAX_TILE_PAGE_DIM}"
            )));
        }
        Ok(Self {
            tile_px,
            halo_px,
            grid_dim,
        })
    }

    /// 单格物理边长（`tile_px + halo_px * 2`）。
    #[inline]
    #[must_use]
    pub const fn cell_px(self) -> u32 {
        self.tile_px + self.halo_px * 2
    }

    /// 整页物理边长（`cell_px * grid_dim`）。
    #[inline]
    #[must_use]
    pub const fn page_px(self) -> u32 {
        self.cell_px() * self.grid_dim
    }

    /// 单页固定格总数（`grid_dim * grid_dim`）。
    #[inline]
    #[must_use]
    pub const fn cells_per_page(self) -> u32 {
        self.grid_dim * self.grid_dim
    }

    /// 单格 RGBA8 像素字节数（`cell_px * cell_px * 4`）。
    #[inline]
    #[must_use]
    pub const fn cell_byte_len(self) -> usize {
        let cell = self.cell_px() as usize;
        cell * cell * RGBA8_BYTES_PER_PIXEL
    }

    /// 单页 RGBA8 显存占用字节数（`page_px * page_px * 4`）。
    #[inline]
    #[must_use]
    pub const fn page_vram_bytes(self) -> u64 {
        let page = self.page_px() as u64;
        page * page * (RGBA8_BYTES_PER_PIXEL as u64)
    }

    /// 计算第 `cell_index` 格在页内的物理左上角像素坐标 `(x, y)`。
    ///
    /// 索引按行主序排列：`col = cell_index % grid_dim`，`row = cell_index / grid_dim`。
    /// 越界时返回 `None`。
    #[inline]
    #[must_use]
    pub const fn cell_origin(self, cell_index: u32) -> Option<(u32, u32)> {
        if cell_index >= self.cells_per_page() {
            return None;
        }
        let col = cell_index % self.grid_dim;
        let row = cell_index / self.grid_dim;
        let cell = self.cell_px();
        Some((col * cell, row * cell))
    }

    /// 计算第 `cell_index` 格扣除 `halo_px` 内缩边距后的精确归一化 UV 区间 `[u0, v0, u1, v1]`。
    ///
    /// 仅覆盖 `[origin + halo_px, origin + halo_px + tile_px]` 有效内容区域，防止采样器过滤时
    /// 渗入相邻格像素。`cell_index` 越界时返回 `None`。
    #[inline]
    #[must_use]
    pub fn cell_uv_bounds(self, cell_index: u32) -> Option<[f32; 4]> {
        self.cell_uv_bounds_subrect(cell_index, self.tile_px, self.tile_px)
    }

    /// 计算第 `cell_index` 格内局部有效内容矩形 `(content_w, content_h)` 的精确 UV 区间
    /// `[u0, v0, u1, v1]`，扣除四边 `halo_px` 内缩边距。
    ///
    /// 适用于边缘非满尺寸瓦片（`content_w <= tile_px`、`content_h <= tile_px`）。
    /// `cell_index` 越界或内容尺寸超过 `tile_px` 时返回 `None`。
    #[inline]
    #[must_use]
    pub fn cell_uv_bounds_subrect(
        self,
        cell_index: u32,
        content_w: u32,
        content_h: u32,
    ) -> Option<[f32; 4]> {
        if content_w > self.tile_px || content_h > self.tile_px {
            return None;
        }
        let (ox, oy) = self.cell_origin(cell_index)?;
        let page_f = self.page_px() as f32;
        if page_f <= 0.0 {
            return None;
        }
        let u0 = (ox + self.halo_px) as f32 / page_f;
        let v0 = (oy + self.halo_px) as f32 / page_f;
        let u1 = (ox + self.halo_px + content_w) as f32 / page_f;
        let v1 = (oy + self.halo_px + content_h) as f32 / page_f;
        Some([u0, v0, u1, v1])
    }
}

/// 纯函数便捷入口：计算指定布局与格索引扣除 `halo_px` 内缩边距后的 `[u0, v0, u1, v1]`。
#[inline]
#[must_use]
pub fn compute_tile_cell_uv(layout: TileAtlasLayout, cell_index: u32) -> Option<[f32; 4]> {
    layout.cell_uv_bounds(cell_index)
}

/// 校验单个 RGBA8 瓦片像素字节切片是否与布局单格物理字节数精确匹配。
///
/// # Errors
/// 字节长度不等于 `layout.cell_byte_len()` 时返回 [`GpuError::InvalidArgument`]。
pub fn validate_tile_rgba8_bytes(
    layout: TileAtlasLayout,
    rgba_bytes: &[u8],
) -> Result<(), GpuError> {
    let expected = layout.cell_byte_len();
    if rgba_bytes.len() != expected {
        return Err(GpuError::InvalidArgument(format!(
            "tile cell {}x{} RGBA8 expects {} bytes, got {}",
            layout.cell_px(),
            layout.cell_px(),
            expected,
            rgba_bytes.len()
        )));
    }
    Ok(())
}

/// 瓦片在图集池中的物理落格位置（页号 + 页内格索引）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileCellLocation {
    /// 逻辑图集页编号。
    pub page_id: u32,
    /// 页内行主序固定格索引（`0..layout.cells_per_page()`）。
    pub cell_index: u32,
}

/// 固定格 RGBA8 瓦片图集池配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAtlasConfig {
    /// 图集页几何布局。
    pub layout: TileAtlasLayout,
    /// 允许同时驻留的最大活跃图集页数量（满页后触发 LRU 原地淘汰覆写）。
    pub max_pages: usize,
    /// 整页空置后触发自动回收的冷页保留帧数阈值（`0` 表示变空当帧即可回收）。
    pub cold_page_retain_frames: u64,
    /// 是否使用 `VK_FORMAT_R8G8B8A8_SRGB`（默认 `false` 使用 `VK_FORMAT_R8G8B8A8_UNORM`）。
    pub srgb: bool,
}

impl Default for TileAtlasConfig {
    fn default() -> Self {
        Self {
            layout: TileAtlasPagePreset::Standard2080.to_layout(),
            max_pages: 16,
            cold_page_retain_frames: DEFAULT_COLD_PAGE_RETAIN_FRAMES,
            srgb: false,
        }
    }
}

impl TileAtlasConfig {
    /// 基于预设页规格与最大页数构建默认配置。
    #[must_use]
    pub const fn from_preset(preset: TileAtlasPagePreset, max_pages: usize) -> Self {
        Self {
            layout: preset.to_layout(),
            max_pages,
            cold_page_retain_frames: DEFAULT_COLD_PAGE_RETAIN_FRAMES,
            srgb: false,
        }
    }
}

/// 一次瓦片分配或 LRU 原地淘汰操作的结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAllocOutcome<K = u64> {
    /// 分配或原地复用的物理格位置。
    pub location: TileCellLocation,
    /// 本次分配是否新创建了图集页（为 `true` 时调用方须同步在 GPU 侧创建该页）。
    pub created_page: bool,
    /// 若因满页上限触发 LRU 淘汰，返回被原地覆写的旧瓦片键。
    pub evicted: Option<K>,
}

/// 主动缩减最大图集页数上限时被驱逐的页号与驻留瓦片键集合。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TilePageTrimOutcome<K = u64> {
    /// 按驱逐顺序排列的被移除逻辑图集页编号列表。
    pub evicted_pages: Vec<u32>,
    /// 随这些页一同被逐出的驻留瓦片键列表。
    pub evicted_keys: Vec<K>,
}

/// 单页内的固定格占用位图与冷页时间戳状态。
#[derive(Clone, Debug)]
struct TilePageState<K> {
    occupied: [u64; 4],
    owners: Vec<Option<K>>,
    occupied_count: u32,
    empty_since_frame: Option<u64>,
}

impl<K> TilePageState<K> {
    fn new(cells_per_page: u32) -> Self {
        let mut owners = Vec::with_capacity(cells_per_page as usize);
        owners.resize_with(cells_per_page as usize, || None);
        Self {
            occupied: [0; 4],
            owners,
            occupied_count: 0,
            empty_since_frame: None,
        }
    }

    fn allocate_first_free(&mut self, cells_per_page: u32, key: K) -> Option<u32> {
        if self.occupied_count >= cells_per_page {
            return None;
        }
        for (word_idx, word) in self.occupied.iter_mut().enumerate() {
            if *word != u64::MAX {
                let bit = (!*word).trailing_zeros();
                let cell_index = (word_idx as u32) * 64 + bit;
                if cell_index >= cells_per_page {
                    return None;
                }
                *word |= 1u64 << bit;
                self.owners[cell_index as usize] = Some(key);
                self.occupied_count += 1;
                self.empty_since_frame = None;
                return Some(cell_index);
            }
        }
        None
    }

    fn release_cell(&mut self, cell_index: u32, current_frame: u64) -> Option<K> {
        let idx = cell_index as usize;
        if idx >= self.owners.len() {
            return None;
        }
        let word_idx = (cell_index / 64) as usize;
        let bit = cell_index % 64;
        let mask = 1u64 << bit;
        if self.occupied[word_idx] & mask == 0 {
            return None;
        }
        self.occupied[word_idx] &= !mask;
        self.occupied_count = self.occupied_count.saturating_sub(1);
        if self.occupied_count == 0 {
            self.empty_since_frame = Some(current_frame);
        }
        self.owners[idx].take()
    }

    fn replace_cell(&mut self, cell_index: u32, new_key: K) -> Option<K> {
        let idx = cell_index as usize;
        if idx >= self.owners.len() {
            return None;
        }
        self.empty_since_frame = None;
        self.owners[idx].replace(new_key)
    }

    fn is_empty(&self) -> bool {
        self.occupied_count == 0
    }
}

/// 驻留瓦片的 LRU 元数据。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct TileResidentEntry {
    location: TileCellLocation,
    last_used_frame: u64,
    lru_seq: u64,
}

/// 纯 CPU 可测的固定格图集分配、LRU 原地淘汰与冷页回收状态机。
///
/// 不依赖任何 Vulkan 句柄，可在无 GPU 环境下验证满页淘汰、原地覆写、UV 计算与冷页释放契约。
#[derive(Debug)]
pub struct TileAtlasAllocator<K = u64>
where
    K: Copy + Eq + Hash,
{
    layout: TileAtlasLayout,
    max_pages: usize,
    cold_page_retain_frames: u64,
    next_page_id: u32,
    pages: HashMap<u32, TilePageState<K>>,
    resident: HashMap<K, TileResidentEntry>,
    lru_clock: u64,
    current_frame: u64,
}

impl<K> TileAtlasAllocator<K>
where
    K: Copy + Eq + Hash,
{
    /// 创建新的固定格图集分配器。
    #[must_use]
    pub fn new(layout: TileAtlasLayout, max_pages: usize, cold_page_retain_frames: u64) -> Self {
        Self {
            layout,
            max_pages: max_pages.max(1),
            cold_page_retain_frames,
            next_page_id: 0,
            pages: HashMap::new(),
            resident: HashMap::new(),
            lru_clock: 0,
            current_frame: 0,
        }
    }

    /// 返回当前图集布局参数。
    #[inline]
    #[must_use]
    pub const fn layout(&self) -> TileAtlasLayout {
        self.layout
    }

    /// 返回允许的最大活跃页数。
    #[inline]
    #[must_use]
    pub const fn max_pages(&self) -> usize {
        self.max_pages
    }

    /// 动态调整最大活跃页数上限（至少为 1）；若当前页数超限则主动按 LRU 驱逐多余页。
    pub fn set_max_pages(&mut self, max_pages: usize) {
        let _ = self.set_max_pages_and_evict(max_pages);
    }

    /// 动态调整最大活跃页数上限（至少为 1），并在当前页数超限时主动驱逐多余页。
    ///
    /// 驱逐优先级：
    /// 1. 先驱逐空页（按 `page_id` 升序保持确定性）；
    /// 2. 仍超限时按每页最热瓦片的 `(max_last_used_frame, max_lru_seq, page_id)` 升序
    ///    选择最冷活跃页，移除整页并收集其被逐出的驻留键。
    pub fn set_max_pages_and_evict(&mut self, max_pages: usize) -> TilePageTrimOutcome<K> {
        self.max_pages = max_pages.max(1);
        let mut outcome = TilePageTrimOutcome {
            evicted_pages: Vec::new(),
            evicted_keys: Vec::new(),
        };

        while self.pages.len() > self.max_pages {
            // 优先驱逐空页（按 page_id 升序）。
            let empty_victim = self
                .pages
                .iter()
                .filter(|(_, page)| page.is_empty())
                .map(|(&page_id, _)| page_id)
                .min();

            let victim_page_id = if let Some(page_id) = empty_victim {
                page_id
            } else {
                // 按每页最热瓦片的 (max_last_used_frame, max_lru_seq, page_id) 升序选择最冷活跃页。
                let mut coldest: Option<(u64, u64, u32)> = None;
                for (&page_id, page) in &self.pages {
                    let mut max_frame = 0u64;
                    let mut max_seq = 0u64;
                    for owner in page.owners.iter().flatten() {
                        if let Some(entry) = self.resident.get(owner)
                            && (entry.last_used_frame, entry.lru_seq) > (max_frame, max_seq)
                        {
                            max_frame = entry.last_used_frame;
                            max_seq = entry.lru_seq;
                        }
                    }
                    let rank = (max_frame, max_seq, page_id);
                    if coldest.is_none_or(|best| rank < best) {
                        coldest = Some(rank);
                    }
                }
                let Some((_, _, page_id)) = coldest else {
                    break;
                };
                page_id
            };

            let evicted_keys = self.remove_page(victim_page_id);
            outcome.evicted_pages.push(victim_page_id);
            outcome.evicted_keys.extend(evicted_keys);
        }

        outcome
    }

    /// 返回冷页保留帧数阈值。
    #[inline]
    #[must_use]
    pub const fn cold_page_retain_frames(&self) -> u64 {
        self.cold_page_retain_frames
    }

    /// 动态调整冷页保留帧数阈值。
    pub fn set_cold_page_retain_frames(&mut self, frames: u64) {
        self.cold_page_retain_frames = frames;
    }

    /// 返回当前逻辑帧号。
    #[inline]
    #[must_use]
    pub const fn current_frame(&self) -> u64 {
        self.current_frame
    }

    /// 推进逻辑帧号并返回新帧号。
    pub fn advance_frame(&mut self) -> u64 {
        self.current_frame = self.current_frame.saturating_add(1);
        self.current_frame
    }

    fn next_lru_seq(&mut self) -> u64 {
        self.lru_clock = self.lru_clock.saturating_add(1);
        self.lru_clock
    }

    /// 刷新指定瓦片的最近使用时间戳并返回其物理位置。
    pub fn touch(&mut self, key: &K) -> Option<TileCellLocation> {
        let seq = self.next_lru_seq();
        let entry = self.resident.get_mut(key)?;
        entry.last_used_frame = self.current_frame;
        entry.lru_seq = seq;
        Some(entry.location)
    }

    /// 只读查询指定瓦片的物理落格位置（不修改 LRU）。
    #[must_use]
    pub fn locate(&self, key: &K) -> Option<TileCellLocation> {
        self.resident.get(key).map(|entry| entry.location)
    }

    /// 只读查询指定瓦片扣除 `halo_px` 边距后的归一化 UV 区间 `[u0, v0, u1, v1]`。
    #[must_use]
    pub fn uv_bounds(&self, key: &K) -> Option<[f32; 4]> {
        let loc = self.locate(key)?;
        self.layout.cell_uv_bounds(loc.cell_index)
    }

    /// 为指定键分配固定格；若全部活跃页已满且达到 `max_pages` 上限，直接淘汰最久未使用的旧瓦片
    /// 并原地返回其 `(page_id, cell_index)` 以供子区域覆写。
    ///
    /// 若 `key` 已驻留，则刷新其 LRU 并原地返回现有格位置（`created_page = false`, `evicted = None`）。
    ///
    /// # Errors
    /// 当图集页容量耗尽且无任何可淘汰驻留条目时返回 [`GpuError::Allocation`]。
    pub fn allocate_or_evict(&mut self, key: K) -> Result<TileAllocOutcome<K>, GpuError> {
        let seq = self.next_lru_seq();

        // 1. 已驻留：原地复用并刷新 LRU。
        if let Some(entry) = self.resident.get_mut(&key) {
            entry.last_used_frame = self.current_frame;
            entry.lru_seq = seq;
            return Ok(TileAllocOutcome {
                location: entry.location,
                created_page: false,
                evicted: None,
            });
        }

        let cells_per_page = self.layout.cells_per_page();

        // 2. 优先在已有占用且尚未满的活跃页分配，避免无谓激活冷页；
        //    若不存在，再复用尚未回收的空冷页（按 page_id 升序保持确定性）。
        let mut partial_page: Option<u32> = None;
        let mut empty_page: Option<u32> = None;
        for (&page_id, page) in &self.pages {
            if page.occupied_count < cells_per_page {
                if page.occupied_count > 0 {
                    if partial_page.is_none_or(|best| page_id < best) {
                        partial_page = Some(page_id);
                    }
                } else if empty_page.is_none_or(|best| page_id < best) {
                    empty_page = Some(page_id);
                }
            }
        }

        if let Some(page_id) = partial_page.or(empty_page) {
            let page = self
                .pages
                .get_mut(&page_id)
                .ok_or_else(|| GpuError::Allocation("selected tile atlas page missing".into()))?;
            let cell_index = page
                .allocate_first_free(cells_per_page, key)
                .ok_or_else(|| GpuError::Allocation("tile atlas page bitmap full".into()))?;
            let location = TileCellLocation {
                page_id,
                cell_index,
            };
            self.resident.insert(
                key,
                TileResidentEntry {
                    location,
                    last_used_frame: self.current_frame,
                    lru_seq: seq,
                },
            );
            return Ok(TileAllocOutcome {
                location,
                created_page: false,
                evicted: None,
            });
        }

        // 3. 所有现有页均满，若尚未达到 max_pages 上限则创建新页。
        if self.pages.len() < self.max_pages {
            let page_id = self.allocate_page_id()?;
            let mut page = TilePageState::new(cells_per_page);
            let cell_index = page
                .allocate_first_free(cells_per_page, key)
                .ok_or_else(|| {
                    GpuError::Allocation("fresh tile atlas page allocation failed".into())
                })?;
            self.pages.insert(page_id, page);
            let location = TileCellLocation {
                page_id,
                cell_index,
            };
            self.resident.insert(
                key,
                TileResidentEntry {
                    location,
                    last_used_frame: self.current_frame,
                    lru_seq: seq,
                },
            );
            return Ok(TileAllocOutcome {
                location,
                created_page: true,
                evicted: None,
            });
        }

        // 4. 满页达到上限：找出最久未使用的驻留瓦片并原地接管其物理格。
        let victim_key = self
            .resident
            .iter()
            .min_by_key(|(_, entry)| (entry.last_used_frame, entry.lru_seq))
            .map(|(&k, _)| k)
            .ok_or_else(|| {
                GpuError::Allocation("tile atlas full with no evictable resident entry".into())
            })?;
        let victim_entry = self
            .resident
            .remove(&victim_key)
            .ok_or_else(|| GpuError::Allocation("tile atlas victim disappeared".into()))?;
        let location = victim_entry.location;
        let page = self
            .pages
            .get_mut(&location.page_id)
            .ok_or_else(|| GpuError::Allocation("tile atlas victim page missing".into()))?;
        page.replace_cell(location.cell_index, key);
        self.resident.insert(
            key,
            TileResidentEntry {
                location,
                last_used_frame: self.current_frame,
                lru_seq: seq,
            },
        );
        Ok(TileAllocOutcome {
            location,
            created_page: false,
            evicted: Some(victim_key),
        })
    }

    fn allocate_page_id(&mut self) -> Result<u32, GpuError> {
        for _ in 0..=u32::MAX {
            let candidate = self.next_page_id;
            self.next_page_id = self.next_page_id.wrapping_add(1);
            if !self.pages.contains_key(&candidate) {
                return Ok(candidate);
            }
        }
        Err(GpuError::Allocation(
            "exhausted all tile atlas page IDs".into(),
        ))
    }

    /// 释放指定瓦片占用的固定格。若所在页因此变空，则记录其空置起始帧号。
    pub fn release(&mut self, key: &K) -> Option<TileCellLocation> {
        let entry = self.resident.remove(key)?;
        if let Some(page) = self.pages.get_mut(&entry.location.page_id) {
            let _ = page.release_cell(entry.location.cell_index, self.current_frame);
        }
        Some(entry.location)
    }

    /// 强制移除指定页及其全部驻留条目（例如 GPU 页创建失败时回滚）。
    pub fn remove_page(&mut self, page_id: u32) -> Vec<K> {
        let Some(page) = self.pages.remove(&page_id) else {
            return Vec::new();
        };
        let mut removed = Vec::new();
        for owner in page.owners.into_iter().flatten() {
            if self.resident.remove(&owner).is_some() {
                removed.push(owner);
            }
        }
        removed
    }

    /// 扫描并回收所有整页空置且空闲帧数达到 `cold_page_retain_frames` 阈值的冷页，
    /// 按 `page_id` 升序返回被回收的页号列表。
    pub fn reclaim_cold_pages(&mut self) -> Vec<u32> {
        let mut reclaimed: Vec<u32> = self
            .pages
            .iter()
            .filter_map(|(&page_id, page)| {
                if !page.is_empty() {
                    return None;
                }
                let empty_since = page.empty_since_frame.unwrap_or(self.current_frame);
                if self.current_frame.saturating_sub(empty_since) >= self.cold_page_retain_frames {
                    Some(page_id)
                } else {
                    None
                }
            })
            .collect();
        reclaimed.sort_unstable();
        for &page_id in &reclaimed {
            self.pages.remove(&page_id);
        }
        reclaimed
    }

    /// 当前活跃图集页总数（含尚未达到回收阈值的空冷页）。
    #[inline]
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// 当前活跃驻留的瓦片总数。
    #[inline]
    #[must_use]
    pub fn resident_count(&self) -> usize {
        self.resident.len()
    }

    /// 当前所有活跃页占用的总显存字节数（`page_count * layout.page_vram_bytes()`）。
    #[inline]
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        (self.pages.len() as u64).saturating_mul(self.layout.page_vram_bytes())
    }

    /// 查询指定页当前已占用的格数；页不存在时返回 `None`。
    #[must_use]
    pub fn page_occupied_count(&self, page_id: u32) -> Option<u32> {
        self.pages.get(&page_id).map(|p| p.occupied_count)
    }

    /// 返回当前所有活跃页的页号列表（升序）。
    #[must_use]
    pub fn page_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.pages.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// 清空全部页与驻留表（设备丢失恢复时调用）。
    pub fn clear(&mut self) {
        self.pages.clear();
        self.resident.clear();
    }
}

/// 单个托管 RGBA8 瓦片图集页的 Vulkan 图像与布局状态。
#[derive(Debug)]
struct TileAtlasImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    width: u32,
    height: u32,
    format: vk::Format,
    layout: TileAtlasLayout,
    bindless_slot: u32,
    image_layout: vk::ImageLayout,
    /// 驱动实际分配的设备本地显存字节数（`requirements.size`）。
    allocation_bytes: u64,
}

impl TileAtlasImage {
    fn create(
        gpu: &Gpu,
        layout: TileAtlasLayout,
        format: vk::Format,
        bindless_slot: u32,
    ) -> Result<Self, GpuError> {
        let width = layout.page_px();
        let height = width;
        // SAFETY: 顺序创建图像、设备本地显存与图像视图；任一步骤失败均完整回滚。
        unsafe {
            let device = &gpu.device;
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
                        .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(GpuError::from)?;
            let requirements = device.get_image_memory_requirements(image);
            let type_index = match gpu
                .memory_type_index_for_bits(requirements.memory_type_bits, MemoryKind::DeviceLocal)
            {
                Some(index) => index,
                None => {
                    device.destroy_image(image, None);
                    return Err(GpuError::Allocation(
                        "no device-local memory for RGBA8 tile atlas page".into(),
                    ));
                }
            };
            let memory = match device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(type_index),
                None,
            ) {
                Ok(mem) => mem,
                Err(err) => {
                    device.destroy_image(image, None);
                    return Err(GpuError::from(err));
                }
            };
            if let Err(err) = device.bind_image_memory(image, memory, 0) {
                device.destroy_image(image, None);
                device.free_memory(memory, None);
                return Err(GpuError::from(err));
            }
            let view = match device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            ) {
                Ok(view) => view,
                Err(err) => {
                    device.destroy_image(image, None);
                    device.free_memory(memory, None);
                    return Err(GpuError::from(err));
                }
            };
            Ok(Self {
                image,
                memory,
                view,
                width,
                height,
                format,
                layout,
                bindless_slot,
                image_layout: vk::ImageLayout::UNDEFINED,
                allocation_bytes: requirements.size,
            })
        }
    }

    /// # Safety
    /// 调用方须确保已无任何在飞命令缓冲区引用该图像。
    unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: 由调用方保证无在飞引用。
        unsafe {
            gpu.device.destroy_image_view(self.view, None);
            gpu.device.destroy_image(self.image, None);
            gpu.device.free_memory(self.memory, None);
        }
    }
}

/// 待上传的 RGBA8 瓦片数据来源。
#[derive(Debug)]
enum PendingTileUploadData {
    /// 新建图集页的整页全透明黑清零（直接经 `vkCmdClearColorImage` 清页，零 Staging 占用）。
    ClearPageZero,
    /// 单个固定格的紧凑 RGBA8 像素副本（用于新格写入或满页 LRU 原地覆写）。
    Bytes(Vec<u8>),
}

impl PendingTileUploadData {
    fn byte_len(&self) -> usize {
        match self {
            Self::ClearPageZero => 0,
            Self::Bytes(bytes) => bytes.len(),
        }
    }

    fn is_clear(&self) -> bool {
        matches!(self, Self::ClearPageZero)
    }
}

/// 排队等待在下一帧命令缓冲区中录制的异步 RGBA8 瓦片拷贝任务。
#[derive(Debug)]
struct PendingTileUpload {
    page_id: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    data: PendingTileUploadData,
}

/// GPU 侧 Bindless 固定格 RGBA8 瓦片图集页管理器。
///
/// 对齐 [`crate::bc7_atlas::Bc7AtlasManager`] 的多页异步 Staging 环、Bindless 槽位分配与
/// [`DeferredDestroyQueue`] 延迟销毁风格：
/// * 每页仅占 1 个外部 Bindless 槽位；
/// * 新页创建时异步整页清零，不调用任何阻塞式同步等待；
/// * 瓦片写入与满页 LRU 淘汰均走 `vkCmdCopyBufferToImage` 子区域原地覆写；
/// * 冷页销毁时先推入延迟队列，待在飞帧围栏退役后再按严格顺序解绑 Bindless 槽位、销毁图像并归还槽位。
#[derive(Debug)]
struct TileStagingSlot {
    buffer: Option<Buffer>,
    tracker: AdaptiveStagingTracker,
    used_this_frame: bool,
}

impl TileStagingSlot {
    fn new() -> Self {
        Self {
            buffer: None,
            tracker: AdaptiveStagingTracker::new(StagingShrinkPolicy::with_min_resident(
                DEFAULT_STAGING_MIN_RESIDENT_BYTES,
            )),
            used_this_frame: false,
        }
    }
}

#[derive(Debug)]
pub struct TileAtlasManager {
    config: TileAtlasConfig,
    pages: HashMap<u32, TileAtlasImage>,
    staging_slots: Vec<TileStagingSlot>,
    pending_uploads: Vec<PendingTileUpload>,
    deferred_images: DeferredDestroyQueue<TileAtlasImage>,
    deferred_staging: DeferredDestroyQueue<Buffer>,
}

impl TileAtlasManager {
    /// 创建瓦片图集管理器并为每个在飞帧槽位预留持久化 Staging 槽位（按需懒分配）。
    #[must_use]
    pub fn new(config: TileAtlasConfig, frames_in_flight: usize) -> Self {
        let slot_count = frames_in_flight.max(1);
        let mut staging_slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            staging_slots.push(TileStagingSlot::new());
        }
        Self {
            config,
            pages: HashMap::new(),
            staging_slots,
            pending_uploads: Vec::new(),
            deferred_images: DeferredDestroyQueue::new(),
            deferred_staging: DeferredDestroyQueue::new(),
        }
    }

    /// 返回当前图集几何布局。
    #[inline]
    #[must_use]
    pub const fn layout(&self) -> TileAtlasLayout {
        self.config.layout
    }

    /// 返回当前图集配置。
    #[inline]
    #[must_use]
    pub const fn config(&self) -> TileAtlasConfig {
        self.config
    }

    #[inline]
    const fn vk_format_for_srgb(srgb: bool) -> vk::Format {
        if srgb {
            vk::Format::R8G8B8A8_SRGB
        } else {
            vk::Format::R8G8B8A8_UNORM
        }
    }

    /// 按显式几何布局与色彩空间创建一张新的固定格 RGBA8 瓦片图集页，分配 1 个外部 Bindless 槽位
    /// 并入队异步整页清零。
    ///
    /// # Errors
    /// 当 `layout` 非法、`page_id` 已存在、外部 Bindless 槽位耗尽或底层 Vulkan 分配失败时返回
    /// [`GpuError`]。
    pub fn create_page_with_layout(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        page_id: u32,
        layout: TileAtlasLayout,
        srgb: bool,
    ) -> Result<u32, GpuError> {
        let layout = TileAtlasLayout::custom(layout.tile_px, layout.halo_px, layout.grid_dim)?;
        if self.pages.contains_key(&page_id) {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} already exists"
            )));
        }
        let slot = external_slots.allocate().ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "all {} external bindless slots are in use",
                crate::pipeline::EXTERNAL_TEXTURE_SLOTS
            ))
        })?;
        let page_px = layout.page_px();
        let format = Self::vk_format_for_srgb(srgb);
        let image = match TileAtlasImage::create(gpu, layout, format, slot) {
            Ok(img) => img,
            Err(err) => {
                external_slots.release(slot);
                return Err(err);
            }
        };
        if let Err(err) = pipelines.bind_external_texture(gpu, slot, image.view, pipelines.sampler)
        {
            // SAFETY: 描述符绑定失败，尚无任何在飞帧引用该图像。
            unsafe { image.destroy(gpu) };
            external_slots.release(slot);
            return Err(err);
        }
        self.pages.insert(page_id, image);
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x: 0,
            y: 0,
            width: page_px,
            height: page_px,
            data: PendingTileUploadData::ClearPageZero,
        });
        Ok(slot)
    }

    /// 按管理器默认布局创建一张新的固定格 RGBA8 瓦片图集页，分配 1 个外部 Bindless 槽位并入队异步整页清零。
    ///
    /// # Errors
    /// 当 `page_id` 已存在、外部 Bindless 槽位耗尽或底层 Vulkan 分配失败时返回 [`GpuError`]。
    pub fn create_page(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        page_id: u32,
    ) -> Result<u32, GpuError> {
        self.create_page_with_layout(
            gpu,
            pipelines,
            external_slots,
            page_id,
            self.config.layout,
            self.config.srgb,
        )
    }

    /// 将单个固定格的 RGBA8 像素数据加入下一帧异步 Staging 子区域上传队列（支持原地覆写旧格）。
    ///
    /// 依据目标页自身记录的 `layout` 校验并计算目标格坐标与尺寸。
    ///
    /// # Errors
    /// 当 `page_id` 不存在、`cell_index` 越界或字节长度与目标页单格物理尺寸不匹配时返回
    /// [`GpuError::InvalidArgument`]。
    pub fn stage_cell_rgba8(
        &mut self,
        page_id: u32,
        cell_index: u32,
        rgba_bytes: &[u8],
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        let page_layout = page.layout;
        let Some((x, y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let cell_px = page_layout.cell_px();
        if x + cell_px > page.width || y + cell_px > page.height {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell ({x}, {y}, {cell_px}x{cell_px}) exceeds page bounds {}x{}",
                page.width, page.height
            )));
        }
        validate_tile_rgba8_bytes(page_layout, rgba_bytes)?;
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x,
            y,
            width: cell_px,
            height: cell_px,
            data: PendingTileUploadData::Bytes(rgba_bytes.to_vec()),
        });
        Ok(())
    }

    /// 将单个固定格内指定子矩形的 RGBA8 像素所有权直接移入下一帧异步 Staging 上传队列（零额外拷贝）。
    ///
    /// 依据目标页自身记录的 `layout` 校验 `cell_index`、子矩形边界与像素字节长度。
    ///
    /// # Errors
    /// 当 `page_id` 不存在、`cell_index` 越界、子矩形越出目标格或页边界、或像素字节长度不匹配时
    /// 返回 [`GpuError::InvalidArgument`]。
    #[allow(clippy::too_many_arguments)]
    pub fn stage_cell_subrect_rgba8(
        &mut self,
        page_id: u32,
        cell_index: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.get(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect dimensions must be non-zero, got {width}x{height}"
            )));
        }
        let page_layout = page.layout;
        let Some((cell_x, cell_y)) = page_layout.cell_origin(cell_index) else {
            return Err(GpuError::InvalidArgument(format!(
                "tile cell_index {cell_index} out of range (max {})",
                page_layout.cells_per_page()
            )));
        };
        let cell_px = page_layout.cell_px();
        let cell_max_x = cell_x.saturating_add(cell_px);
        let cell_max_y = cell_y.saturating_add(cell_px);
        let right = x.checked_add(width).ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "tile subrect x + width overflows u32: {x} + {width}"
            ))
        })?;
        let bottom = y.checked_add(height).ok_or_else(|| {
            GpuError::InvalidArgument(format!(
                "tile subrect y + height overflows u32: {y} + {height}"
            ))
        })?;
        if x < cell_x || y < cell_y || right > cell_max_x || bottom > cell_max_y {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect ({x}, {y}, {width}x{height}) exceeds cell {cell_index} bounds ({cell_x}, {cell_y}, {cell_px}x{cell_px})"
            )));
        }
        if right > page.width || bottom > page.height {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect ({x}, {y}, {width}x{height}) exceeds page bounds {}x{}",
                page.width, page.height
            )));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(RGBA8_BYTES_PER_PIXEL))
            .ok_or_else(|| {
                GpuError::InvalidArgument(format!(
                    "tile subrect byte size overflows usize for {width}x{height}"
                ))
            })?;
        if rgba.len() != expected {
            return Err(GpuError::InvalidArgument(format!(
                "tile subrect {width}x{height} RGBA8 expects {expected} bytes, got {}",
                rgba.len()
            )));
        }
        self.pending_uploads.push(PendingTileUpload {
            page_id,
            x,
            y,
            width,
            height,
            data: PendingTileUploadData::Bytes(rgba),
        });
        Ok(())
    }

    /// 将指定瓦片图集页从活跃表移除并推入延迟销毁队列。
    ///
    /// 为规避在飞命令缓冲区引用同一描述符集时触发 `VUID-vkUpdateDescriptorSets-None-03047`，
    /// 本方法不立即覆写描述符，而是留待 [`Self::reclaim_deferred`] 在对应围栏退役后按严格顺序
    /// 解绑 Bindless 槽位、销毁底层图像并归还槽位。
    ///
    /// # Errors
    /// 当 `page_id` 不存在时返回 [`GpuError::InvalidArgument`]。
    pub fn destroy_page(
        &mut self,
        page_id: u32,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        let Some(page) = self.pages.remove(&page_id) else {
            return Err(GpuError::InvalidArgument(format!(
                "RGBA8 tile atlas page {page_id} does not exist"
            )));
        };
        self.pending_uploads.retain(|u| u.page_id != page_id);
        self.deferred_images
            .defer(current_frame, frames_in_flight, page);
        Ok(())
    }

    /// 将当前排队的所有瓦片上传与清页任务录制到命令缓冲区。
    ///
    /// * 新页清零直接通过 `vkCmdClearColorImage` 完成，不分配 Staging 缓冲；
    /// * 瓦片像素上传经由 [`AdaptiveStagingTracker`] 决策复用、扩缩容或 `>= 32 MiB` 一次性直通；
    /// * 同步屏障遵循精确的 Synchronization2 阶段掩码（`CLEAR | COPY`、`CLEAR -> COPY`）。
    ///
    /// # Errors
    /// 当 Staging 缓冲分配或主机映射失败时返回 [`GpuError`]。
    pub fn record_pending_uploads(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) -> Result<(), GpuError> {
        if self.pending_uploads.is_empty() {
            return Ok(());
        }

        let copy_align = gpu
            .properties
            .limits
            .optimal_buffer_copy_offset_alignment
            .max(RGBA8_BYTES_PER_PIXEL as u64);

        let mut planned: Vec<(usize, u32, vk::Image, u64)> =
            Vec::with_capacity(self.pending_uploads.len());
        let mut cursor: u64 = 0;

        for (idx, upload) in self.pending_uploads.iter().enumerate() {
            let Some(page) = self.pages.get(&upload.page_id) else {
                continue;
            };
            let byte_len = upload.data.byte_len() as u64;
            let offset = if byte_len > 0 {
                let aligned_offset = align_up(cursor, copy_align);
                let next_cursor = aligned_offset.checked_add(byte_len).ok_or_else(|| {
                    GpuError::Allocation("RGBA8 tile atlas staging batch size overflow".into())
                })?;
                cursor = next_cursor;
                aligned_offset
            } else {
                0
            };
            planned.push((idx, upload.page_id, page.image, offset));
        }

        if planned.is_empty() {
            self.pending_uploads.clear();
            return Ok(());
        }

        let slot_idx = frame_slot % self.staging_slots.len().max(1);
        let mut oneshot_staging: Option<Buffer> = None;

        // 仅在存在真实像素拷贝（cursor > 0）时分配/复用 Staging 缓冲并校验映射指针；
        // 仅有 ClearPageZero 时跳过 Staging 分配与刷写，继续录制清页与布局转换。
        if cursor > 0 {
            let old_cap = self.staging_slots[slot_idx]
                .buffer
                .as_ref()
                .map_or(0, |buf| buf.size);
            match self.staging_slots[slot_idx]
                .tracker
                .evaluate(old_cap, cursor)
            {
                StagingDecision::Reuse => {}
                StagingDecision::Grow { target_bytes }
                | StagingDecision::Shrink { target_bytes } => {
                    let new_buf = gpu.create_buffer(
                        target_bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "tile-atlas-async-staging",
                    )?;
                    if let Some(old_buf) = self.staging_slots[slot_idx].buffer.replace(new_buf) {
                        self.deferred_staging
                            .defer(current_frame, frames_in_flight, old_buf);
                    }
                }
                StagingDecision::OneShot { bytes } => {
                    let tmp_buf = gpu.create_buffer(
                        bytes,
                        vk::BufferUsageFlags::TRANSFER_SRC,
                        MemoryKind::HostVisible,
                        "tile-atlas-oneshot-staging",
                    )?;
                    oneshot_staging = Some(tmp_buf);
                }
            }

            let staging = if let Some(ref tmp) = oneshot_staging {
                tmp
            } else {
                self.staging_slots[slot_idx]
                    .buffer
                    .as_ref()
                    .ok_or_else(|| GpuError::Allocation("tile atlas staging slot missing".into()))?
            };
            for &(idx, _, _, offset) in &planned {
                if !self.pending_uploads[idx].data.is_clear() && staging.host_ptr(offset).is_none()
                {
                    if let Some(tmp) = oneshot_staging.take() {
                        // SAFETY: 临时缓冲尚未提交给任何命令缓冲区。
                        unsafe { gpu.destroy_buffer(&tmp) };
                    }
                    return Err(GpuError::Allocation(
                        "tile atlas staging buffer not mapped".into(),
                    ));
                }
            }
        }

        let pending = core::mem::take(&mut self.pending_uploads);
        let mut pending_slots: Vec<Option<PendingTileUpload>> =
            pending.into_iter().map(Some).collect();
        let mut resolved: Vec<(u32, vk::Image, PendingTileUpload, u64)> =
            Vec::with_capacity(planned.len());
        for (idx, page_id, image, offset) in planned {
            if let Some(upload) = pending_slots[idx].take() {
                resolved.push((page_id, image, upload, offset));
            }
        }

        let mut staging_raw = vk::Buffer::null();
        if cursor > 0 {
            self.staging_slots[slot_idx].used_this_frame = true;
            let staging = if let Some(ref tmp) = oneshot_staging {
                tmp
            } else {
                self.staging_slots[slot_idx]
                    .buffer
                    .as_ref()
                    .ok_or_else(|| GpuError::Allocation("tile atlas staging slot missing".into()))?
            };
            staging_raw = staging.raw;

            // 1. 将本批次全部子区域像素顺序写入 Staging 缓冲并执行单次非一致刷写。
            // SAFETY: `frame_slot` 对应的前序帧围栏已退役（或为一次性新缓冲），且 `staging.size >= cursor`。
            unsafe {
                for (_, _, upload, offset) in &resolved {
                    if let PendingTileUploadData::Bytes(bytes) = &upload.data {
                        let ptr = staging.host_ptr(*offset).ok_or_else(|| {
                            GpuError::Allocation("tile atlas staging buffer not mapped".into())
                        })?;
                        core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                    }
                }
                gpu.flush(staging, 0, cursor);
            }
        }

        // 2. 收集本批次涉及的去重目标页，批量发出 `old_layout -> TRANSFER_DST_OPTIMAL` 屏障。
        let mut touched_pages: Vec<(u32, vk::Image, vk::ImageLayout)> = Vec::new();
        for (page_id, image, _, _) in &resolved {
            if !touched_pages.iter().any(|(id, _, _)| id == page_id) {
                let old_layout = self.pages[page_id].image_layout;
                touched_pages.push((*page_id, *image, old_layout));
            }
        }

        let pre_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = touched_pages
            .iter()
            .map(|&(_, image, old_layout)| {
                let (src_stage, src_access) = if old_layout == vk::ImageLayout::UNDEFINED {
                    (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE)
                } else {
                    (
                        vk::PipelineStageFlags2::FRAGMENT_SHADER,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(src_stage)
                    .src_access_mask(src_access)
                    .dst_stage_mask(vk::PipelineStageFlags2::CLEAR | vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(old_layout)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        // SAFETY: 向当前帧独占命令缓冲区录制管线屏障。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
            );
        }

        // 3. 先执行 `vkCmdClearColorImage` 整页清零，若有同页后续上传则插入 `CLEAR -> COPY` 屏障。
        let mut clear_images: Vec<vk::Image> = Vec::new();
        let mut update_groups: Vec<(vk::Image, Vec<vk::BufferImageCopy>)> = Vec::new();

        for (_, image, upload, offset) in &resolved {
            if upload.data.is_clear() {
                if !clear_images.contains(image) {
                    clear_images.push(*image);
                }
                continue;
            }
            let region = vk::BufferImageCopy::default()
                .buffer_offset(*offset)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(0)
                        .base_array_layer(0)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D {
                    x: upload.x as i32,
                    y: upload.y as i32,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: upload.width,
                    height: upload.height,
                    depth: 1,
                });

            if let Some((_, regions)) = update_groups.iter_mut().find(|(img, _)| *img == *image) {
                regions.push(region);
            } else {
                update_groups.push((*image, vec![region]));
            }
        }

        let has_overlap = clear_images
            .iter()
            .any(|img| update_groups.iter().any(|(u_img, _)| u_img == img));

        let clear_color = vk::ClearColorValue {
            float32: [0.0, 0.0, 0.0, 0.0],
        };
        let clear_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);

        // SAFETY: 所有目标图像均已转换至 `TRANSFER_DST_OPTIMAL`，清页与拷贝区域均已校验。
        unsafe {
            for &image in &clear_images {
                gpu.device.cmd_clear_color_image(
                    cmd,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &clear_color,
                    &[clear_range],
                );
            }
            if has_overlap {
                let clear_to_copy = [vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
                gpu.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().memory_barriers(&clear_to_copy),
                );
            }
            if !update_groups.is_empty() {
                for (image, regions) in &update_groups {
                    gpu.device.cmd_copy_buffer_to_image(
                        cmd,
                        staging_raw,
                        *image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        regions,
                    );
                }
            }
        }

        // 4. 批量发出 `TRANSFER_DST_OPTIMAL -> SHADER_READ_ONLY_OPTIMAL` 屏障并更新记录布局。
        let post_barriers: Vec<vk::ImageMemoryBarrier2<'_>> = touched_pages
            .iter()
            .map(|&(_, image, _)| {
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::CLEAR | vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    )
            })
            .collect();

        // SAFETY: 所有清页与拷贝命令均已录制，转换为片元着色器只读采样布局。
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );
        }

        for (page_id, _, _) in touched_pages {
            if let Some(page) = self.pages.get_mut(&page_id) {
                page.image_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            }
        }

        // 一次性临时大包缓冲录完即推入延迟销毁队列，待在飞帧退役后回收。
        // `record_pending_uploads` 在当前帧 `frame_index` 尚未递增前录制，而 `reclaim_deferred`
        // 接收 `completed_generation = frame_index + 1`，故须 `+1` 才与本帧围栏退役精确对齐。
        if let Some(tmp_buf) = oneshot_staging {
            self.deferred_staging
                .defer(current_frame.saturating_add(1), frames_in_flight, tmp_buf);
        }

        Ok(())
    }

    /// 回收已完成全部在飞帧引用的延迟销毁图集页、旧 Staging 缓冲并推进空闲帧弹性缩容。
    ///
    /// 当延迟销毁图集页的在飞帧围栏退役后，严格按
    /// `unbind_external_texture` → `image.destroy` → `external_slots.release` 顺序执行，
    /// 确保不会触发 `VUID-vkUpdateDescriptorSets-None-03047`。
    #[allow(clippy::too_many_arguments)]
    pub fn reclaim_deferred(
        &mut self,
        gpu: &Gpu,
        pipelines: &Pipelines,
        external_slots: &mut ExternalTextureSlots,
        completed_generation: u64,
        frame_slot: usize,
        current_frame: u64,
        frames_in_flight: u32,
    ) {
        self.deferred_images
            .drain_ready_with(completed_generation, |image| {
                let slot = image.bindless_slot;
                let _ = pipelines.unbind_external_texture(gpu, slot);
                // SAFETY: 对应在飞帧围栏已退役且描述符已解绑，GPU 不再引用该图像。
                unsafe { image.destroy(gpu) };
                external_slots.release(slot);
            });
        self.deferred_staging
            .drain_ready_with(completed_generation, |buffer| {
                // SAFETY: 对应在飞帧围栏已退役，GPU 不再引用该旧 Staging 缓冲。
                unsafe { gpu.destroy_buffer(&buffer) };
            });

        // 推进本退役帧槽位的空闲帧缩容统计。
        if !self.staging_slots.is_empty() {
            let slot_idx = frame_slot % self.staging_slots.len();
            let slot = &mut self.staging_slots[slot_idx];
            if !slot.used_this_frame
                && let Some(cap) = slot.buffer.as_ref().map(|b| b.size)
                && slot.tracker.record_idle_frame(cap).is_some()
                && let Some(old_buf) = slot.buffer.take()
            {
                self.deferred_staging
                    .defer(current_frame, frames_in_flight, old_buf);
            }
            slot.used_this_frame = false;
        }
    }

    /// 当前所有 Staging 环槽位及延迟销毁队列持有的宿主可见缓冲总字节数。
    #[must_use]
    pub fn staging_bytes(&self) -> u64 {
        let active = self.staging_slots.iter().fold(0u64, |acc, slot| {
            acc.saturating_add(slot.buffer.as_ref().map_or(0, |b| b.size))
        });
        active.saturating_add(self.deferred_staging_bytes())
    }

    /// 当前处于延迟销毁队列中的瓦片 Staging 缓冲字节数。
    #[must_use]
    pub fn deferred_staging_bytes(&self) -> u64 {
        self.deferred_staging
            .iter()
            .fold(0u64, |acc, buf| acc.saturating_add(buf.size))
    }

    /// 当前处于延迟销毁队列中的瓦片图集页显存字节数。
    #[must_use]
    pub fn deferred_image_bytes(&self) -> u64 {
        self.deferred_images
            .iter()
            .fold(0u64, |acc, img| acc.saturating_add(img.allocation_bytes))
    }

    /// 主动裁剪超过保底水位的 Staging 槽位缓冲并推入延迟销毁队列，返回计划回收的字节数。
    pub fn trim_staging(&mut self, current_frame: u64, frames_in_flight: u32) -> u64 {
        let mut reclaimed = 0u64;
        for slot in &mut self.staging_slots {
            if let Some(cap) = slot.buffer.as_ref().map(|b| b.size)
                && slot.tracker.force_trim_target(cap).is_some()
                && let Some(old_buf) = slot.buffer.take()
            {
                reclaimed = reclaimed.saturating_add(old_buf.size);
                self.deferred_staging
                    .defer(current_frame, frames_in_flight, old_buf);
            }
        }
        reclaimed
    }

    /// 在设备空闲后排空并销毁全部活跃页、延迟队列与 Staging 环缓冲。
    ///
    /// # Safety
    /// 调用方须确保已执行 `gpu.wait_idle()` 且设备处于完全空闲状态。
    pub unsafe fn destroy_all(&mut self, gpu: &Gpu) {
        self.pending_uploads.clear();
        for (_, page) in self.pages.drain() {
            // SAFETY: 设备已空闲。
            unsafe { page.destroy(gpu) };
        }
        self.deferred_images.drain_all_with(|image| {
            // SAFETY: 设备已空闲。
            unsafe { image.destroy(gpu) };
        });
        self.deferred_staging.drain_all_with(|buffer| {
            // SAFETY: 设备已空闲。
            unsafe { gpu.destroy_buffer(&buffer) };
        });
        for slot in &mut self.staging_slots {
            if let Some(buffer) = slot.buffer.take() {
                // SAFETY: 设备已空闲。
                unsafe { gpu.destroy_buffer(&buffer) };
            }
            slot.tracker.reset();
            slot.used_this_frame = false;
        }
    }

    /// 查询指定图集页当前绑定的外部 Bindless 槽位。
    /// 根据外部 Bindless 槽位查找对应瓦片图集页的图像视图句柄。
    #[must_use]
    pub(crate) fn slot_view(&self, slot: u32) -> Option<vk::ImageView> {
        self.pages
            .values()
            .find(|p| p.bindless_slot == slot)
            .map(|p| p.view)
    }

    pub fn page_bindless_slot(&self, page_id: u32) -> Option<u32> {
        self.pages.get(&page_id).map(|p| p.bindless_slot)
    }

    /// 当前活跃的 RGBA8 瓦片图集页数量。
    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    /// 当前处于延迟销毁队列中等待在飞帧退役的图集页数量。
    #[must_use]
    pub fn deferred_destroy_count(&self) -> usize {
        self.deferred_images.len()
    }

    /// 当前仍在等待下一帧录制的异步上传任务数量。
    #[must_use]
    pub fn pending_upload_count(&self) -> usize {
        self.pending_uploads.len()
    }

    /// 当前所有活跃页与延迟销毁页占用的驱动显存总字节数。
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        let active = self
            .pages
            .values()
            .fold(0u64, |acc, page| acc.saturating_add(page.allocation_bytes));
        active.saturating_add(self.deferred_image_bytes())
    }

    /// 枚举当前所有活跃瓦片图集页只读元信息（按 `page_id` 升序）。
    #[must_use]
    pub fn page_infos(&self) -> Vec<TileAtlasPageInfo> {
        let mut infos: Vec<TileAtlasPageInfo> = self
            .pages
            .iter()
            .map(|(&page_id, page)| TileAtlasPageInfo {
                page_id,
                width: page.width,
                height: page.height,
                format: page.format,
                bindless_slot: page.bindless_slot,
                allocation_bytes: page.allocation_bytes,
                estimated_bytes: page.layout.page_vram_bytes(),
                is_srgb: page.format == vk::Format::R8G8B8A8_SRGB,
            })
            .collect();
        infos.sort_unstable_by_key(|info| info.page_id);
        infos
    }
}

/// 单个活跃 RGBA8 瓦片图集页的只读显存元信息。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileAtlasPageInfo {
    /// 逻辑页 ID。
    pub page_id: u32,
    /// 页宽度（像素）。
    pub width: u32,
    /// 页高度（像素）。
    pub height: u32,
    /// Vulkan 像素格式（`R8G8B8A8_UNORM` 或 `R8G8B8A8_SRGB`）。
    pub format: vk::Format,
    /// 绑定的外部 Bindless 槽位（`48..560`）。
    pub bindless_slot: u32,
    /// 驱动实际分配字节数（`requirements.size`）。
    pub allocation_bytes: u64,
    /// 理论估算字节数。
    pub estimated_bytes: u64,
    /// 是否启用了硬件 sRGB 格式。
    pub is_srgb: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_page(layout: TileAtlasLayout, bindless_slot: u32) -> TileAtlasImage {
        let page_px = layout.page_px();
        TileAtlasImage {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            width: page_px,
            height: page_px,
            format: vk::Format::R8G8B8A8_UNORM,
            layout,
            bindless_slot,
            image_layout: vk::ImageLayout::UNDEFINED,
            allocation_bytes: layout.page_vram_bytes(),
        }
    }

    #[test]
    fn dynamic_page_layouts_stage_and_accumulate_vram_independently() {
        let mut manager = TileAtlasManager::new(TileAtlasConfig::default(), 2);
        let std_layout = TileAtlasLayout::from_preset(TileAtlasPagePreset::Standard2080);
        let custom_layout = TileAtlasLayout::custom(128, 2, 2).expect("valid custom layout");

        manager.pages.insert(0, fake_page(std_layout, 48));
        manager.pages.insert(1, fake_page(custom_layout, 49));

        assert_eq!(manager.active_page_count(), 2);
        assert_eq!(
            manager.vram_bytes(),
            std_layout.page_vram_bytes() + custom_layout.page_vram_bytes()
        );

        // 自定义布局页按页自身 layout 校验单格尺寸（132x132）而非管理器默认 520x520。
        let custom_cell = vec![0xAAu8; custom_layout.cell_byte_len()];
        manager
            .stage_cell_rgba8(1, 3, &custom_cell)
            .expect("custom layout cell must stage");
        assert!(
            manager.stage_cell_rgba8(1, 4, &custom_cell).is_err(),
            "out-of-range cell index on custom 2x2 page must fail"
        );
        assert!(
            manager.stage_cell_rgba8(1, 0, &[0u8; 16]).is_err(),
            "mismatched byte length must fail"
        );

        // 子区域零拷贝入队应按目标格边界与像素长度精确校验。
        let (cx, cy) = custom_layout.cell_origin(2).expect("cell 2 origin");
        let cell_px = custom_layout.cell_px();
        manager
            .stage_cell_subrect_rgba8(1, 2, cx, cy, cell_px, cell_px, custom_cell.clone())
            .expect("full cell subrect must stage");
        assert!(
            manager
                .stage_cell_subrect_rgba8(1, 2, cx + 1, cy, cell_px, cell_px, custom_cell)
                .is_err(),
            "subrect overflowing cell boundary must fail"
        );
        assert_eq!(manager.pending_upload_count(), 2);
    }

    #[test]
    fn set_max_pages_and_evict_prefers_empty_pages_then_coldest_active_pages() {
        let layout = TileAtlasLayout::custom(64, 0, 1).expect("1x1 cell per page");
        let mut alloc: TileAtlasAllocator<u64> = TileAtlasAllocator::new(layout, 4, 60);

        // 分配 4 个单格页：page 0 (key 10), page 1 (key 20), page 2 (key 30), page 3 (key 40)。
        let o0 = alloc.allocate_or_evict(10).expect("page 0");
        alloc.advance_frame();
        let o1 = alloc.allocate_or_evict(20).expect("page 1");
        alloc.advance_frame();
        let o2 = alloc.allocate_or_evict(30).expect("page 2");
        alloc.advance_frame();
        let o3 = alloc.allocate_or_evict(40).expect("page 3");
        assert_eq!(alloc.page_count(), 4);

        // 释放 page 2 使其成为空页，并触摸 page 0 使其最热（比 page 1/3 更热）。
        alloc.advance_frame();
        assert!(alloc.release(&30).is_some());
        assert!(alloc.touch(&10).is_some());

        // 缩容到 2 页：必须先驱逐空页 page 2，再驱逐最冷活跃页 page 1（保留 page 0 与 page 3）。
        let trim = alloc.set_max_pages_and_evict(2);
        assert_eq!(
            trim.evicted_pages,
            vec![o2.location.page_id, o1.location.page_id]
        );
        assert_eq!(trim.evicted_keys, vec![20]);
        assert_eq!(alloc.page_count(), 2);
        assert!(alloc.locate(&10).is_some());
        assert!(alloc.locate(&40).is_some());
        assert!(alloc.locate(&20).is_none());
        assert_eq!(
            alloc.page_ids(),
            vec![o0.location.page_id, o3.location.page_id]
        );
    }

    #[test]
    fn clear_page_zero_has_zero_staging_byte_len() {
        let clear = PendingTileUploadData::ClearPageZero;
        assert_eq!(clear.byte_len(), 0);
        assert!(clear.is_clear());

        let bytes = PendingTileUploadData::Bytes(vec![1, 2, 3, 4]);
        assert_eq!(bytes.byte_len(), 4);
        assert!(!bytes.is_clear());
    }

    #[test]
    fn oneshot_staging_defer_generation_waits_full_frames_in_flight() {
        let mut queue: DeferredDestroyQueue<&str> = DeferredDestroyQueue::new();
        let frames_in_flight = 2u32;

        // Frame 0（frame_index = 0）录制 OneShot 临时缓冲时以 current_frame + 1 入队。
        let frame0_index = 0u64;
        queue.defer(
            frame0_index.saturating_add(1),
            frames_in_flight,
            "frame0-oneshot",
        );

        let mut reclaimed = Vec::new();
        // Frame 1 开始回收时 completed_generation = frame_index(1) + 1 = 2：
        // Frame 0 所在槽位围栏尚未退役，严禁提前销毁。
        queue.drain_ready_with(2, |buf| reclaimed.push(buf));
        assert!(reclaimed.is_empty());
        assert_eq!(queue.len(), 1);

        // Frame 2 开始回收时 completed_generation = frame_index(2) + 1 = 3：
        // Frame 0 所在槽位围栏已退役，此时才安全释放。
        queue.drain_ready_with(3, |buf| reclaimed.push(buf));
        assert_eq!(reclaimed, vec!["frame0-oneshot"]);
        assert!(queue.is_empty());
    }
}
