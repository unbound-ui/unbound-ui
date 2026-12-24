//! 面向游戏 HUD 的 Bindless UI 精灵图集子区域注册与热更新绑定器。
//!
//! 复用 [`AtlasSet`]（`AtlasKind::Rgba8`，对应主描述符集 `u_atlas_rgba[0..48]`）的按需分页与
//! `512 → 1024 → 2048` 阶梯扩容机制，为游戏 HUD 技能图标、边框与状态徽章提供：
//! * 可配置起始图层区间（[`UiAtlasBinder::with_layer_range`]）与运行期层占用冲突守卫，
//!   确保 UI 精灵与 `unbound-text` / `unbound-app` 彩色字形/图像物理隔离；
//! * 子区域货架装箱、空闲块合并回收与空页重置，避免注销或变尺寸热更新泄漏货架空间；
//! * 代次化稳定句柄（[`UiSpriteHandle`]），支持同尺寸原地热更新与变尺寸重分配；
//! * 图集页发生 `512 → 1024 → 2048` 扩容时，自动对同页所有已注册精灵执行 UV 精确重映射。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use crate::atlas::{
    AtlasKind, AtlasSet, AtlasUpload, INITIAL_PAGE_SIZE, MAX_PAGE_SIZE, next_page_size_tier,
    page_size_tier_for_extent, remap_uv_rect_for_page_resize, uv_rect_for_page_size,
};
use crate::device::{Gpu, GpuError};
use crate::pipeline::EXTERNAL_TEXTURE_BASE;

/// 默认相邻 UI 精灵之间的像素隔离带宽度（防止双线性采样跨图标渗色）。
pub const DEFAULT_UI_ATLAS_GUTTER_PX: u32 = 1;

/// UI 精灵强类型唯一标识。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiSpriteId(pub u64);

impl UiSpriteId {
    /// 返回底层原始 `u64` 数值。
    #[inline]
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 带代次校验的 UI 精灵句柄（注销后旧句柄自动失效，防止悬垂引用）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiSpriteHandle {
    /// 精灵槽位标识。
    pub id: UiSpriteId,
    /// 代次号。
    pub generation: u32,
}

/// 已绑定到 `AtlasSet::rgba` 某页的 UI 精灵子区域元数据与归一化 UV。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiSpriteRegion {
    /// 目标 `AtlasSet::rgba` 图集页索引（直接作为 `GpuPrimitiveInstance::border_token_or_tex`）。
    pub layer: u32,
    /// 图集页内左上角纹素 X 坐标。
    pub x: u32,
    /// 图集页内左上角纹素 Y 坐标。
    pub y: u32,
    /// 精灵像素宽度。
    pub width: u32,
    /// 精灵像素高度。
    pub height: u32,
    /// 当前所在图集页的边长（512 / 1024 / 2048）。
    pub page_size: u32,
    /// 相对当前 `page_size` 的归一化 UV `[u0, v0, u1, v1]`。
    pub uv: [f32; 4],
    /// 精灵修订号（每次热更新或图集页扩容重映射均单调自增）。
    pub revision: u64,
}

/// UI 图集绑定与上传错误。
#[derive(Debug)]
pub enum UiAtlasError {
    /// 精灵宽或高为零。
    EmptySprite,
    /// 精灵尺寸超过单页最大边长 [`MAX_PAGE_SIZE`]。
    OversizedSprite { width: u32, height: u32 },
    /// RGBA8 像素字节长度与 `width * height * 4` 不匹配。
    PixelLengthMismatch { expected: usize, actual: usize },
    /// 请求的图层区间为空或超出 `AtlasSet::rgba` 上限 [`EXTERNAL_TEXTURE_BASE`]。
    InvalidLayerRange {
        base_layer: u32,
        max_layers: u32,
        limit: u32,
    },
    /// 所有可用图集页均已写满。
    OutOfPages { max_layers: u32 },
    /// 传入的句柄不存在或已过期注销。
    InvalidHandle(UiSpriteHandle),
    /// 底层 GPU 上传错误。
    Gpu(GpuError),
}

impl fmt::Display for UiAtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySprite => write!(f, "UI sprite width and height must both be > 0"),
            Self::OversizedSprite { width, height } => write!(
                f,
                "UI sprite {width}x{height} exceeds atlas max page size {MAX_PAGE_SIZE}"
            ),
            Self::PixelLengthMismatch { expected, actual } => write!(
                f,
                "UI sprite RGBA8 byte length mismatch: expected {expected}, got {actual}"
            ),
            Self::InvalidLayerRange {
                base_layer,
                max_layers,
                limit,
            } => write!(
                f,
                "invalid UI atlas layer range [{base_layer}, {base_layer} + {max_layers}) (must be non-empty and within 0..{limit})"
            ),
            Self::OutOfPages { max_layers } => {
                write!(f, "UI atlas exhausted all {max_layers} RGBA8 layers")
            }
            Self::InvalidHandle(h) => write!(
                f,
                "invalid or stale UI sprite handle (id={}, gen={})",
                h.id.0, h.generation
            ),
            Self::Gpu(err) => write!(f, "GPU atlas upload error: {err}"),
        }
    }
}

impl std::error::Error for UiAtlasError {}

impl From<GpuError> for UiAtlasError {
    fn from(value: GpuError) -> Self {
        Self::Gpu(value)
    }
}

/// 货架内部已回收的可复用水平空闲跨度（包含尾部 `gutter` 步进）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeSpan {
    x: u32,
    span_w: u32,
}

/// 单条水平货架（Shelf）装箱与空闲块回收状态。
#[derive(Clone, Debug)]
struct ShelfRow {
    y: u32,
    height: u32,
    cursor_x: u32,
    /// 按 `x` 升序维护、相邻自动合并的空闲水平块。
    free_spans: Vec<FreeSpan>,
}

impl ShelfRow {
    /// 归还一段水平跨度 `[x, x + span_w)`，与相邻空闲块合并，并尽量回退 `cursor_x`。
    fn reclaim_span(&mut self, x: u32, span_w: u32) {
        if span_w == 0 {
            return;
        }
        let pos = self.free_spans.partition_point(|s| s.x < x);
        self.free_spans.insert(pos, FreeSpan { x, span_w });

        // 与后继相邻空闲块合并。
        if pos + 1 < self.free_spans.len() {
            let curr = self.free_spans[pos];
            let next = self.free_spans[pos + 1];
            if curr.x.saturating_add(curr.span_w) == next.x {
                self.free_spans[pos].span_w = curr.span_w.saturating_add(next.span_w);
                self.free_spans.remove(pos + 1);
            }
        }

        // 与前驱相邻空闲块合并。
        if pos > 0 {
            let prev = self.free_spans[pos - 1];
            let curr = self.free_spans[pos];
            if prev.x.saturating_add(prev.span_w) == curr.x {
                self.free_spans[pos - 1].span_w = prev.span_w.saturating_add(curr.span_w);
                self.free_spans.remove(pos);
            }
        }

        // 若末尾空闲块紧贴 `cursor_x`，直接回退游标释放尾端空间。
        while let Some(&last) = self.free_spans.last() {
            if last.x.saturating_add(last.span_w) == self.cursor_x {
                self.cursor_x = last.x;
                self.free_spans.pop();
            } else {
                break;
            }
        }
    }
}

/// 单个逻辑图集页的货架装箱、回收与尺寸状态。
#[derive(Clone, Debug)]
struct LogicalAtlasPage {
    layer: u32,
    page_size: u32,
    shelves: Vec<ShelfRow>,
    next_y: u32,
    live_sprites: usize,
    synced_with_atlas: bool,
}

impl LogicalAtlasPage {
    fn new(layer: u32, initial_size: u32, gutter: u32) -> Self {
        Self {
            layer,
            page_size: initial_size,
            shelves: Vec::new(),
            next_y: gutter,
            live_sprites: 0,
            synced_with_atlas: false,
        }
    }

    /// 判断在假设页边长为 `candidate_size` 时是否能够容纳 `(width, height)`（只读试探）。
    fn can_fit_in_size(&self, candidate_size: u32, width: u32, height: u32, gutter: u32) -> bool {
        let limit = candidate_size.saturating_sub(gutter);
        let step_w = width.saturating_add(gutter);
        for shelf in &self.shelves {
            if height <= shelf.height {
                if shelf
                    .free_spans
                    .iter()
                    .any(|span| span.span_w >= step_w && span.x.saturating_add(width) <= limit)
                {
                    return true;
                }
                if shelf.cursor_x.saturating_add(width) <= limit {
                    return true;
                }
            }
        }
        self.next_y.saturating_add(height) <= limit && gutter.saturating_add(width) <= limit
    }

    /// 尝试在当前 `page_size` 下为 `(width, height)` 分配一个子区域（不触发扩容）。
    fn try_alloc_in_current_size(
        &mut self,
        width: u32,
        height: u32,
        gutter: u32,
    ) -> Option<(u32, u32)> {
        let limit = self.page_size.saturating_sub(gutter);
        let step_w = width.saturating_add(gutter);
        let step_h = height.saturating_add(gutter);

        // 1. 优先从已有货架的空闲回收块中执行最佳匹配（最小高度差、最小宽度差）。
        let mut best_free: Option<(usize, usize, u32, u32)> = None;
        for (shelf_idx, shelf) in self.shelves.iter().enumerate() {
            if height > shelf.height {
                continue;
            }
            let h_waste = shelf.height - height;
            for (span_idx, span) in shelf.free_spans.iter().enumerate() {
                if span.span_w >= step_w && span.x.saturating_add(width) <= limit {
                    let w_waste = span.span_w - step_w;
                    let better = match best_free {
                        None => true,
                        Some((_, _, best_h, best_w)) => (h_waste, w_waste) < (best_h, best_w),
                    };
                    if better {
                        best_free = Some((shelf_idx, span_idx, h_waste, w_waste));
                    }
                }
            }
        }
        if let Some((shelf_idx, span_idx, _, _)) = best_free {
            let shelf = &mut self.shelves[shelf_idx];
            let span = &mut shelf.free_spans[span_idx];
            let x = span.x;
            if span.span_w == step_w {
                shelf.free_spans.remove(span_idx);
            } else {
                span.x = span.x.saturating_add(step_w);
                span.span_w -= step_w;
            }
            self.live_sprites = self.live_sprites.saturating_add(1);
            return Some((x, shelf.y));
        }

        // 2. 次优复用高度足够且横向仍有余量的已有货架（按最小高度差选择）。
        let mut best_shelf: Option<(usize, u32)> = None;
        for (shelf_idx, shelf) in self.shelves.iter().enumerate() {
            if height <= shelf.height && shelf.cursor_x.saturating_add(width) <= limit {
                let h_waste = shelf.height - height;
                let better = match best_shelf {
                    None => true,
                    Some((_, best_h)) => h_waste < best_h,
                };
                if better {
                    best_shelf = Some((shelf_idx, h_waste));
                }
            }
        }
        if let Some((shelf_idx, _)) = best_shelf {
            let shelf = &mut self.shelves[shelf_idx];
            let x = shelf.cursor_x;
            shelf.cursor_x = shelf.cursor_x.saturating_add(step_w);
            self.live_sprites = self.live_sprites.saturating_add(1);
            return Some((x, shelf.y));
        }

        // 3. 否则在底部开启一条新货架。
        if self.next_y.saturating_add(height) <= limit && gutter.saturating_add(width) <= limit {
            let y = self.next_y;
            let x = gutter;
            self.shelves.push(ShelfRow {
                y,
                height,
                cursor_x: x.saturating_add(step_w),
                free_spans: Vec::new(),
            });
            self.next_y = self.next_y.saturating_add(step_h);
            self.live_sprites = self.live_sprites.saturating_add(1);
            return Some((x, y));
        }

        None
    }

    /// 回收指定子区域占用的货架空间；若整页活跃精灵归零则整体重置货架。
    fn free_region(&mut self, x: u32, y: u32, width: u32, gutter: u32) {
        self.live_sprites = self.live_sprites.saturating_sub(1);
        if self.live_sprites == 0 {
            self.shelves.clear();
            self.next_y = gutter;
            return;
        }
        let span_w = width.saturating_add(gutter);
        if let Some(shelf) = self.shelves.iter_mut().find(|s| s.y == y) {
            shelf.reclaim_span(x, span_w);
        }
        // 回退底部已完全清空的尾随货架。
        while let Some(last) = self.shelves.last() {
            if last.cursor_x == gutter && last.free_spans.is_empty() {
                self.next_y = last.y;
                self.shelves.pop();
            } else {
                break;
            }
        }
    }
}

#[derive(Clone, Debug)]
struct SpriteEntry {
    generation: u32,
    region: UiSpriteRegion,
}

/// 面向游戏 HUD 的 Bindless UI 精灵图集绑定与热更新管理器。
///
/// 当与 `unbound-text` / `unbound-app` 共用同一个 [`AtlasSet`]（后者从 `layer = 0` 起向上分配）时，
/// 请通过 [`UiAtlasBinder::with_layer_range`] 指定互不相交的高位图层区间（例如 `32..48`）以实现物理隔离。
#[derive(Debug)]
pub struct UiAtlasBinder {
    base_layer: u32,
    max_layers: u32,
    gutter_px: u32,
    next_id: u64,
    pages: Vec<LogicalAtlasPage>,
    sprites: BTreeMap<UiSpriteId, SpriteEntry>,
    pending_uploads: Vec<AtlasUpload>,
}

impl Default for UiAtlasBinder {
    fn default() -> Self {
        Self::new()
    }
}

impl UiAtlasBinder {
    /// 使用默认配置（图层区间 `0..EXTERNAL_TEXTURE_BASE (48)`、`gutter_px = 1`）创建绑定器。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(EXTERNAL_TEXTURE_BASE, DEFAULT_UI_ATLAS_GUTTER_PX)
    }

    /// 使用自定义最大层数（从 `layer = 0` 起）与隔离带宽度创建绑定器。
    #[must_use]
    pub fn with_config(max_layers: u32, gutter_px: u32) -> Self {
        Self {
            base_layer: 0,
            max_layers: max_layers.clamp(1, EXTERNAL_TEXTURE_BASE),
            gutter_px: gutter_px.min(16),
            next_id: 1,
            pages: Vec::new(),
            sprites: BTreeMap::new(),
            pending_uploads: Vec::new(),
        }
    }

    /// 使用显式起始图层与层数区间 `[base_layer, base_layer + max_layers)` 创建物理隔离的绑定器。
    ///
    /// # Errors
    /// 当 `max_layers == 0` 或 `base_layer + max_layers > EXTERNAL_TEXTURE_BASE` 时返回
    /// [`UiAtlasError::InvalidLayerRange`]。
    pub fn with_layer_range(
        base_layer: u32,
        max_layers: u32,
        gutter_px: u32,
    ) -> Result<Self, UiAtlasError> {
        let valid = max_layers > 0
            && base_layer
                .checked_add(max_layers)
                .is_some_and(|end| end <= EXTERNAL_TEXTURE_BASE);
        if !valid {
            return Err(UiAtlasError::InvalidLayerRange {
                base_layer,
                max_layers,
                limit: EXTERNAL_TEXTURE_BASE,
            });
        }
        Ok(Self {
            base_layer,
            max_layers,
            gutter_px: gutter_px.min(16),
            next_id: 1,
            pages: Vec::new(),
            sprites: BTreeMap::new(),
            pending_uploads: Vec::new(),
        })
    }

    /// 返回当前绑定器配置的起始图层索引。
    #[inline]
    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.base_layer
    }

    /// 返回当前绑定器允许使用的最大图层数。
    #[inline]
    #[must_use]
    pub const fn max_layers(&self) -> u32 {
        self.max_layers
    }

    /// 返回当前绑定器独占的图层区间 `base_layer..(base_layer + max_layers)`。
    #[inline]
    #[must_use]
    pub const fn layer_range(&self) -> Range<u32> {
        self.base_layer..(self.base_layer + self.max_layers)
    }

    /// 注册一张 RGBA8 游戏 UI 精灵并排入待上传队列，返回稳定热更新句柄。
    ///
    /// # Errors
    /// 当精灵为空、超出单页最大边长、像素字节长度不匹配或图集页耗尽时返回 [`UiAtlasError`]。
    pub fn register_rgba8(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<UiSpriteHandle, UiAtlasError> {
        validate_rgba8_input(width, height, pixels)?;
        let (layer, x, y, page_size) = self.allocate_region(width, height)?;
        let id = UiSpriteId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let handle = UiSpriteHandle { id, generation: 1 };
        let uv = uv_rect_for_page_size(x, y, width, height, page_size);
        let region = UiSpriteRegion {
            layer,
            x,
            y,
            width,
            height,
            page_size,
            uv,
            revision: 1,
        };
        self.sprites.insert(
            id,
            SpriteEntry {
                generation: handle.generation,
                region,
            },
        );
        self.pending_uploads.push(AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer,
            x,
            y,
            width,
            height,
            data: pixels.to_vec(),
        });
        Ok(handle)
    }

    /// 仅注册子区域布局（不复制像素数据，适用于纯 CPU 排布或由外部构造 [`AtlasUpload`]）。
    ///
    /// # Errors
    /// 当精灵尺寸非法或图集页耗尽时返回 [`UiAtlasError`]。
    pub fn register_region_only(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<UiSpriteHandle, UiAtlasError> {
        validate_dimensions(width, height, self.gutter_px)?;
        let (layer, x, y, page_size) = self.allocate_region(width, height)?;
        let id = UiSpriteId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let handle = UiSpriteHandle { id, generation: 1 };
        let uv = uv_rect_for_page_size(x, y, width, height, page_size);
        self.sprites.insert(
            id,
            SpriteEntry {
                generation: handle.generation,
                region: UiSpriteRegion {
                    layer,
                    x,
                    y,
                    width,
                    height,
                    page_size,
                    uv,
                    revision: 1,
                },
            },
        );
        Ok(handle)
    }

    /// 通过已有句柄热更新精灵 RGBA8 像素内容。
    ///
    /// * 若新旧尺寸一致，原地复用图集子区域坐标与 UV，仅递增 `revision` 并排入局部上传；
    /// * 若尺寸变化，自动分配新子区域、回收旧货架空间并原地更新句柄绑定（调用方持有的
    ///   [`UiSpriteHandle`] 保持有效）。
    ///
    /// # Errors
    /// 当句柄无效、尺寸非法、字节长度不匹配或图集页耗尽时返回 [`UiAtlasError`]。
    pub fn update_rgba8(
        &mut self,
        handle: UiSpriteHandle,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<UiSpriteRegion, UiAtlasError> {
        validate_rgba8_input(width, height, pixels)?;

        let existing_region = match self.sprites.get(&handle.id) {
            Some(entry) if entry.generation == handle.generation => entry.region,
            _ => return Err(UiAtlasError::InvalidHandle(handle)),
        };

        if existing_region.width == width && existing_region.height == height {
            let mut region = existing_region;
            region.revision = region.revision.saturating_add(1);
            if let Some(entry) = self.sprites.get_mut(&handle.id) {
                entry.region = region;
            }
            self.pending_uploads.push(AtlasUpload {
                kind: AtlasKind::Rgba8,
                layer: region.layer,
                x: region.x,
                y: region.y,
                width,
                height,
                data: pixels.to_vec(),
            });
            return Ok(region);
        }

        // 尺寸变化：校验尺寸后优先直接分配新区域并回收旧区域；若因页满失败，尝试先释放旧区域再重分配
        // （失败时完整回滚旧页快照，保持状态一致性）。
        validate_dimensions(width, height, self.gutter_px)?;
        let (layer, x, y, page_size) = match self.allocate_region(width, height) {
            Ok(alloc) => {
                self.free_region(existing_region);
                alloc
            }
            Err(UiAtlasError::OutOfPages { .. }) => {
                let old_page_idx = self
                    .pages
                    .iter()
                    .position(|p| p.layer == existing_region.layer);
                let old_page_snapshot = old_page_idx.map(|i| self.pages[i].clone());
                self.free_region(existing_region);
                match self.allocate_region(width, height) {
                    Ok(alloc) => alloc,
                    Err(err) => {
                        if let (Some(idx), Some(snapshot)) = (old_page_idx, old_page_snapshot) {
                            self.pages[idx] = snapshot;
                        }
                        return Err(err);
                    }
                }
            }
            Err(err) => return Err(err),
        };

        let uv = uv_rect_for_page_size(x, y, width, height, page_size);
        let entry = self
            .sprites
            .get_mut(&handle.id)
            .ok_or(UiAtlasError::InvalidHandle(handle))?;
        let next_rev = entry.region.revision.saturating_add(1);
        let updated = UiSpriteRegion {
            layer,
            x,
            y,
            width,
            height,
            page_size,
            uv,
            revision: next_rev,
        };
        entry.region = updated;
        self.pending_uploads.push(AtlasUpload {
            kind: AtlasKind::Rgba8,
            layer,
            x,
            y,
            width,
            height,
            data: pixels.to_vec(),
        });
        Ok(updated)
    }

    /// 注销指定精灵句柄并回收其占用的货架空间；成功后旧句柄再次查询将返回 `None`。
    pub fn unregister(&mut self, handle: UiSpriteHandle) -> bool {
        let removed = match self.sprites.get(&handle.id) {
            Some(entry) if entry.generation == handle.generation => self.sprites.remove(&handle.id),
            _ => None,
        };
        if let Some(entry) = removed {
            self.free_region(entry.region);
            true
        } else {
            false
        }
    }

    /// 按句柄查询当前精灵子区域与最新归一化 UV。
    #[must_use]
    pub fn resolve(&self, handle: UiSpriteHandle) -> Option<UiSpriteRegion> {
        self.sprites
            .get(&handle.id)
            .filter(|entry| entry.generation == handle.generation)
            .map(|entry| entry.region)
    }

    /// 显式通知某图集页已扩容至 `new_page_size`，并对该页全部已注册精灵执行 UV 重映射。
    ///
    /// 返回本次被重映射的精灵数量。
    pub fn on_atlas_page_resized(&mut self, layer: u32, new_page_size: u32) -> usize {
        let Some(clamped_new) = page_size_tier_for_extent(new_page_size) else {
            return 0;
        };
        let Some(page) = self.pages.iter_mut().find(|p| p.layer == layer) else {
            return 0;
        };
        let old_size = page.page_size;
        if clamped_new <= old_size {
            return 0;
        }
        page.page_size = clamped_new;
        self.remap_layer_sprites(layer, old_size, clamped_new)
    }

    /// 查询指定图集页当前记录的逻辑边长（未分配返回 `None`）。
    #[must_use]
    pub fn page_size(&self, layer: u32) -> Option<u32> {
        self.pages
            .iter()
            .find(|p| p.layer == layer)
            .map(|p| p.page_size)
    }

    /// 返回当前已注册的活跃精灵数量。
    #[must_use]
    pub fn sprite_count(&self) -> usize {
        self.sprites.len()
    }

    /// 返回当前已启用的逻辑图集页数量。
    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    /// 只读查看尚未冲刷到 [`AtlasSet`] 的待上传队列。
    #[must_use]
    pub fn pending_uploads(&self) -> &[AtlasUpload] {
        &self.pending_uploads
    }

    /// 取出全部待上传的 [`AtlasUpload`] 批次并清空内部队列。
    #[must_use]
    pub fn drain_uploads(&mut self) -> Vec<AtlasUpload> {
        std::mem::take(&mut self.pending_uploads)
    }

    /// 将当前待上传队列一次性提交至 [`AtlasSet`]，并同步校对每页实际 GPU 边长与 UV 映射。
    ///
    /// 提交前会检查尚未由本绑定器接管的目标图层是否已在 `AtlasSet::rgba` 中被其他子系统占用，
    /// 若检测到图层碰撞则拒绝写入并保留 `pending_uploads`，防止纹素静默覆写。
    ///
    /// 返回本次提交的上传条目数。
    ///
    /// # Errors
    /// 当目标图层已被外部占用或底层 [`AtlasSet::upload_batch`] 失败时返回 [`GpuError`]。
    pub fn flush_to_atlas_set(&mut self, gpu: &Gpu, atlas: &AtlasSet) -> Result<usize, GpuError> {
        if self.pending_uploads.is_empty() {
            return Ok(0);
        }

        // 运行期防碰撞检查：首次写入某逻辑页前，确认该层尚未被 `unbound-text` / `unbound-app` 占用。
        for page in &self.pages {
            if !page.synced_with_atlas
                && self.pending_uploads.iter().any(|u| u.layer == page.layer)
                && atlas.page_size(AtlasKind::Rgba8, page.layer).is_some()
            {
                return Err(GpuError::InvalidArgument(format!(
                    "UI atlas layer {} is already occupied in AtlasSet::rgba by another owner; configure a disjoint layer range via UiAtlasBinder::with_layer_range",
                    page.layer
                )));
            }
        }

        let uploads = std::mem::take(&mut self.pending_uploads);
        if let Err(err) = atlas.upload_batch(gpu, &uploads) {
            self.pending_uploads = uploads;
            return Err(err);
        }
        let count = uploads.len();

        for page in &mut self.pages {
            if uploads.iter().any(|u| u.layer == page.layer) {
                page.synced_with_atlas = true;
            }
        }

        // 与实际 GPU `AtlasSet::rgba` 页尺寸对账：若外部曾先一步扩容某页，自动补齐 UV 重映射。
        let layers: Vec<u32> = self.pages.iter().map(|p| p.layer).collect();
        for layer in layers {
            if let Some(gpu_size) = atlas.page_size(AtlasKind::Rgba8, layer) {
                let _ = self.on_atlas_page_resized(layer, gpu_size);
            }
        }
        Ok(count)
    }

    /// 回收指定精灵子区域在其所属逻辑页中的货架空间。
    fn free_region(&mut self, region: UiSpriteRegion) {
        if let Some(page) = self.pages.iter_mut().find(|p| p.layer == region.layer) {
            page.free_region(region.x, region.y, region.width, self.gutter_px);
        }
    }

    /// 在已有页（含自动阶梯扩容 `512 → 1024 → 2048`）或新页中为精灵分配子区域。
    fn allocate_region(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32, u32), UiAtlasError> {
        validate_dimensions(width, height, self.gutter_px)?;

        // 1. 尝试在已有页的当前尺寸中直接分配（优先复用回收的空闲块）。
        for page in &mut self.pages {
            if let Some((x, y)) = page.try_alloc_in_current_size(width, height, self.gutter_px) {
                return Ok((page.layer, x, y, page.page_size));
            }
        }

        // 2. 尝试将尚未达到 `MAX_PAGE_SIZE` 的已有页按 `512 → 1024 → 2048` 阶梯扩容；
        //    先只读试探能够容纳目标精灵的最小档位，避免无谓扩容与修订号空转。
        let gutter = self.gutter_px;
        for idx in 0..self.pages.len() {
            let mut candidate = self.pages[idx].page_size;
            while let Some(next_tier) = next_page_size_tier(candidate) {
                if self.pages[idx].can_fit_in_size(next_tier, width, height, gutter) {
                    let layer = self.pages[idx].layer;
                    let old_size = self.pages[idx].page_size;
                    self.pages[idx].page_size = next_tier;
                    let _ = self.remap_layer_sprites(layer, old_size, next_tier);
                    if let Some((x, y)) =
                        self.pages[idx].try_alloc_in_current_size(width, height, gutter)
                    {
                        return Ok((layer, x, y, next_tier));
                    }
                }
                candidate = next_tier;
            }
        }

        // 3. 所有已有页均满且已达 2048 上限，在配置的 `[base_layer, base_layer + max_layers)` 内申请新页。
        let page_offset = self.pages.len() as u32;
        if page_offset >= self.max_layers {
            return Err(UiAtlasError::OutOfPages {
                max_layers: self.max_layers,
            });
        }
        let next_layer = self.base_layer + page_offset;
        let min_extent = width.max(height).saturating_add(gutter.saturating_mul(2));
        let initial_size = page_size_tier_for_extent(min_extent)
            .unwrap_or(MAX_PAGE_SIZE)
            .max(INITIAL_PAGE_SIZE);
        let mut page = LogicalAtlasPage::new(next_layer, initial_size, gutter);
        let (x, y) = page
            .try_alloc_in_current_size(width, height, gutter)
            .ok_or(UiAtlasError::OversizedSprite { width, height })?;
        self.pages.push(page);
        Ok((next_layer, x, y, initial_size))
    }

    /// 对指定图集页上的所有已注册精灵执行 UV 重映射并递增修订号。
    fn remap_layer_sprites(&mut self, layer: u32, old_size: u32, new_size: u32) -> usize {
        let mut remapped = 0usize;
        for entry in self.sprites.values_mut() {
            if entry.region.layer == layer {
                entry.region.uv =
                    remap_uv_rect_for_page_resize(entry.region.uv, old_size, new_size);
                entry.region.page_size = new_size;
                entry.region.revision = entry.region.revision.saturating_add(1);
                remapped += 1;
            }
        }
        remapped
    }
}

fn validate_dimensions(width: u32, height: u32, gutter: u32) -> Result<(), UiAtlasError> {
    if width == 0 || height == 0 {
        return Err(UiAtlasError::EmptySprite);
    }
    let req = width.max(height).saturating_add(gutter.saturating_mul(2));
    if req > MAX_PAGE_SIZE {
        return Err(UiAtlasError::OversizedSprite { width, height });
    }
    Ok(())
}

fn validate_rgba8_input(width: u32, height: u32, pixels: &[u8]) -> Result<(), UiAtlasError> {
    if width == 0 || height == 0 {
        return Err(UiAtlasError::EmptySprite);
    }
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(AtlasKind::Rgba8.bpp() as usize);
    if pixels.len() != expected {
        return Err(UiAtlasError::PixelLengthMismatch {
            expected,
            actual: pixels.len(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_uv(a: [f32; 4], b: [f32; 4]) -> bool {
        (0..4).all(|i| (a[i] - b[i]).abs() <= 1e-6)
    }

    #[test]
    fn register_and_page_growth_remaps_existing_sprite_uvs_accurately() {
        let mut binder = UiAtlasBinder::with_config(4, 1);

        // 先在首页（512×512）注册一个 64×64 技能图标。
        let icon_a_pixels = vec![0xFFu8; 64 * 64 * 4];
        let handle_a = binder
            .register_rgba8(64, 64, &icon_a_pixels)
            .expect("register icon A");
        let region_a_512 = binder.resolve(handle_a).expect("resolve icon A at 512");
        assert_eq!(region_a_512.layer, 0);
        assert_eq!(region_a_512.page_size, 512);
        assert_eq!(region_a_512.revision, 1);
        assert!(approx_uv(
            region_a_512.uv,
            uv_rect_for_page_size(region_a_512.x, region_a_512.y, 64, 64, 512)
        ));

        // 再注册一个 512×512 精灵，迫使第 0 页从 512 自动扩容至 1024。
        let handle_b = binder
            .register_region_only(512, 512)
            .expect("register 512x512 sprite triggers growth");
        let region_b = binder.resolve(handle_b).expect("resolve sprite B");
        assert_eq!(region_b.layer, 0);
        assert_eq!(region_b.page_size, 1024);

        // 校验旧精灵 A 的 UV 已自动按 512 -> 1024 减半重映射，且修订号递增。
        let region_a_1024 = binder.resolve(handle_a).expect("resolve icon A at 1024");
        assert_eq!(region_a_1024.layer, 0);
        assert_eq!(region_a_1024.page_size, 1024);
        assert_eq!(region_a_1024.revision, 2);
        let expected_1024 = uv_rect_for_page_size(region_a_512.x, region_a_512.y, 64, 64, 1024);
        assert!(approx_uv(region_a_1024.uv, expected_1024));
        assert!(approx_uv(
            region_a_1024.uv,
            remap_uv_rect_for_page_resize(region_a_512.uv, 512, 1024)
        ));

        // 显式触发 1024 -> 2048 扩容通知，验证所有同页精灵同步重映射。
        let remapped = binder.on_atlas_page_resized(0, 2048);
        assert_eq!(remapped, 2);
        let region_a_2048 = binder.resolve(handle_a).expect("resolve icon A at 2048");
        assert_eq!(region_a_2048.page_size, 2048);
        assert!(approx_uv(
            region_a_2048.uv,
            uv_rect_for_page_size(region_a_512.x, region_a_512.y, 64, 64, 2048)
        ));
    }

    #[test]
    fn hot_update_reuses_region_for_same_size_and_reallocates_on_resize() {
        let mut binder = UiAtlasBinder::new();
        let initial_px = vec![10u8; 32 * 32 * 4];
        let handle = binder
            .register_rgba8(32, 32, &initial_px)
            .expect("register");
        let r1 = binder.resolve(handle).expect("resolve r1");
        let _ = binder.drain_uploads();

        // 同尺寸热更新：坐标与 UV 不变，仅修订号自增并产生 1 条新上传。
        let updated_px = vec![200u8; 32 * 32 * 4];
        let r2 = binder
            .update_rgba8(handle, 32, 32, &updated_px)
            .expect("in-place hot update");
        assert_eq!((r2.layer, r2.x, r2.y), (r1.layer, r1.x, r1.y));
        assert!(approx_uv(r2.uv, r1.uv));
        assert_eq!(r2.revision, r1.revision + 1);
        assert_eq!(binder.pending_uploads().len(), 1);
        let _ = binder.drain_uploads();

        // 变尺寸热更新：句柄保持有效，分配新区域并更新尺寸与 UV。
        let bigger_px = vec![50u8; 64 * 48 * 4];
        let r3 = binder
            .update_rgba8(handle, 64, 48, &bigger_px)
            .expect("resized hot update");
        assert_eq!((r3.width, r3.height), (64, 48));
        assert_eq!(r3.revision, r2.revision + 1);
        assert_eq!(binder.resolve(handle), Some(r3));
    }

    #[test]
    fn unregister_and_error_paths_are_enforced() {
        let mut binder = UiAtlasBinder::with_config(1, 0);
        assert!(matches!(
            binder.register_rgba8(0, 16, &[]),
            Err(UiAtlasError::EmptySprite)
        ));
        assert!(matches!(
            binder.register_rgba8(4, 4, &[0u8; 8]),
            Err(UiAtlasError::PixelLengthMismatch {
                expected: 64,
                actual: 8
            })
        ));
        assert!(matches!(
            binder.register_region_only(MAX_PAGE_SIZE + 1, 16),
            Err(UiAtlasError::OversizedSprite { .. })
        ));

        let handle = binder
            .register_region_only(MAX_PAGE_SIZE, MAX_PAGE_SIZE)
            .expect("fill single page");
        assert!(matches!(
            binder.register_region_only(16, 16),
            Err(UiAtlasError::OutOfPages { max_layers: 1 })
        ));

        assert!(binder.unregister(handle));
        assert!(!binder.unregister(handle));
        assert_eq!(binder.resolve(handle), None);
        assert!(matches!(
            binder.update_rgba8(handle, 1, 1, &[0u8; 4]),
            Err(UiAtlasError::InvalidHandle(_))
        ));
    }

    #[test]
    fn with_layer_range_isolates_layers_and_rejects_invalid_ranges() {
        assert!(matches!(
            UiAtlasBinder::with_layer_range(0, 0, 1),
            Err(UiAtlasError::InvalidLayerRange { .. })
        ));
        assert!(matches!(
            UiAtlasBinder::with_layer_range(EXTERNAL_TEXTURE_BASE, 1, 1),
            Err(UiAtlasError::InvalidLayerRange { .. })
        ));
        assert!(matches!(
            UiAtlasBinder::with_layer_range(40, 16, 1),
            Err(UiAtlasError::InvalidLayerRange { .. })
        ));

        let mut binder = UiAtlasBinder::with_layer_range(32, 2, 0).expect("valid isolated range");
        assert_eq!(binder.base_layer(), 32);
        assert_eq!(binder.max_layers(), 2);
        assert_eq!(binder.layer_range(), 32..34);

        let h0 = binder
            .register_region_only(MAX_PAGE_SIZE, MAX_PAGE_SIZE)
            .expect("allocate layer 32");
        let h1 = binder
            .register_region_only(MAX_PAGE_SIZE, MAX_PAGE_SIZE)
            .expect("allocate layer 33");
        assert_eq!(binder.resolve(h0).expect("r0").layer, 32);
        assert_eq!(binder.resolve(h1).expect("r1").layer, 33);
        assert!(matches!(
            binder.register_region_only(16, 16),
            Err(UiAtlasError::OutOfPages { max_layers: 2 })
        ));
    }

    #[test]
    fn unregister_and_resized_updates_reclaim_shelf_space_without_leaking() {
        // 1. 同货架相邻空闲块合并与复用（不触发页扩容或新开货架）。
        let mut binder = UiAtlasBinder::with_config(1, 1);
        let ha = binder.register_region_only(64, 64).expect("A");
        let hb = binder.register_region_only(64, 64).expect("B");
        let _hc = binder.register_region_only(64, 64).expect("C");
        let ra = binder.resolve(ha).expect("ra");
        assert_eq!(ra.page_size, 512);

        assert!(binder.unregister(ha));
        assert!(binder.unregister(hb));

        // A(64+1) + B(64+1) = 130 跨度合并后可直接容纳 128×64 的 D，落在原 A 的起点。
        let hd = binder.register_region_only(128, 64).expect("D reuses A+B");
        let rd = binder.resolve(hd).expect("rd");
        assert_eq!((rd.layer, rd.x, rd.y), (ra.layer, ra.x, ra.y));
        assert_eq!(rd.page_size, 512);

        // 2. 长时间反复变尺寸更新与注销不会耗尽单页容量。
        let mut churn = UiAtlasBinder::with_config(1, 1);
        let h = churn
            .register_rgba8(128, 128, &vec![1u8; 128 * 128 * 4])
            .expect("initial");
        let _ = churn.drain_uploads();
        for i in 0..200u32 {
            let (w, h_px) = if i % 2 == 0 { (256, 192) } else { (128, 128) };
            let px = vec![(i & 0xFF) as u8; (w * h_px * 4) as usize];
            let reg = churn
                .update_rgba8(h, w, h_px, &px)
                .expect("repeated resized updates must reclaim old space");
            assert_eq!(reg.layer, 0);
            let _ = churn.drain_uploads();
        }

        // 3. 满页单精灵变尺寸回退重分配（释放旧区域后再分配，不误报 OutOfPages）。
        let mut full_page = UiAtlasBinder::with_config(1, 0);
        let hf = full_page
            .register_rgba8(2048, 2048, &vec![7u8; 2048 * 2048 * 4])
            .expect("fill 2048x2048");
        let _ = full_page.drain_uploads();
        let r_small = full_page
            .update_rgba8(hf, 1024, 1024, &vec![8u8; 1024 * 1024 * 4])
            .expect("shrink full page sprite");
        assert_eq!((r_small.width, r_small.height), (1024, 1024));
        let _ = full_page.drain_uploads();
        let r_big = full_page
            .update_rgba8(hf, 2048, 2048, &vec![9u8; 2048 * 2048 * 4])
            .expect("regrow full page sprite");
        assert_eq!((r_big.width, r_big.height), (2048, 2048));
    }
}
