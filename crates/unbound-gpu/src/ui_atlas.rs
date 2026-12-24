//! 面向游戏 HUD 的 Bindless UI 精灵图集子区域注册与热更新绑定器。
//!
//! 复用 [`AtlasSet`]（`AtlasKind::Rgba8`，对应主描述符集 `u_atlas_rgba[0..48]`）的按需分页与
//! `512 → 1024 → 2048` 阶梯扩容机制，为游戏 HUD 技能图标、边框与状态徽章提供：
//! * 子区域货架装箱与可选像素隔离带（Gutter），避免逐图标创建独立 Vulkan 纹理；
//! * 代次化稳定句柄（[`UiSpriteHandle`]），支持同尺寸原地热更新与变尺寸重分配；
//! * 图集页发生 `512 → 1024 → 2048` 扩容时，自动对同页所有已注册精灵执行 UV 精确重映射。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::BTreeMap;
use std::fmt;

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

/// 单条水平货架（Shelf）装箱状态。
#[derive(Clone, Debug)]
struct ShelfRow {
    y: u32,
    height: u32,
    cursor_x: u32,
}

/// 单个逻辑图集页的货架装箱与尺寸状态。
#[derive(Clone, Debug)]
struct LogicalAtlasPage {
    layer: u32,
    page_size: u32,
    shelves: Vec<ShelfRow>,
    next_y: u32,
}

impl LogicalAtlasPage {
    fn new(layer: u32, initial_size: u32, gutter: u32) -> Self {
        Self {
            layer,
            page_size: initial_size,
            shelves: Vec::new(),
            next_y: gutter,
        }
    }

    /// 尝试在当前 `page_size` 下为 `(width, height)` 分配一个子区域（不触发扩容）。
    /// 判断在假设页边长为 `candidate_size` 时是否能够容纳 `(width, height)`（只读试探）。
    fn can_fit_in_size(&self, candidate_size: u32, width: u32, height: u32, gutter: u32) -> bool {
        let limit = candidate_size.saturating_sub(gutter);
        for shelf in &self.shelves {
            if height <= shelf.height && shelf.cursor_x.saturating_add(width) <= limit {
                return true;
            }
        }
        self.next_y.saturating_add(height) <= limit && gutter.saturating_add(width) <= limit
    }

    fn try_alloc_in_current_size(
        &mut self,
        width: u32,
        height: u32,
        gutter: u32,
    ) -> Option<(u32, u32)> {
        let limit = self.page_size.saturating_sub(gutter);
        let step_w = width.saturating_add(gutter);
        let step_h = height.saturating_add(gutter);

        // 优先复用高度足够且横向仍有余量的已有货架。
        for shelf in &mut self.shelves {
            if height <= shelf.height && shelf.cursor_x.saturating_add(width) <= limit {
                let x = shelf.cursor_x;
                shelf.cursor_x = shelf.cursor_x.saturating_add(step_w);
                return Some((x, shelf.y));
            }
        }

        // 否则在底部开启一条新货架。
        if self.next_y.saturating_add(height) <= limit && gutter.saturating_add(width) <= limit {
            let y = self.next_y;
            let x = gutter;
            self.shelves.push(ShelfRow {
                y,
                height,
                cursor_x: x.saturating_add(step_w),
            });
            self.next_y = self.next_y.saturating_add(step_h);
            return Some((x, y));
        }

        None
    }
}

#[derive(Clone, Debug)]
struct SpriteEntry {
    generation: u32,
    region: UiSpriteRegion,
}

/// 面向游戏 HUD 的 Bindless UI 精灵图集绑定与热更新管理器。
#[derive(Debug)]
pub struct UiAtlasBinder {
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
    /// 使用默认配置（`max_layers = EXTERNAL_TEXTURE_BASE (48)`、`gutter_px = 1`）创建绑定器。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(EXTERNAL_TEXTURE_BASE, DEFAULT_UI_ATLAS_GUTTER_PX)
    }

    /// 使用自定义最大层数与隔离带宽度创建绑定器。
    #[must_use]
    pub fn with_config(max_layers: u32, gutter_px: u32) -> Self {
        Self {
            max_layers: max_layers.clamp(1, EXTERNAL_TEXTURE_BASE),
            gutter_px: gutter_px.min(16),
            next_id: 1,
            pages: Vec::new(),
            sprites: BTreeMap::new(),
            pending_uploads: Vec::new(),
        }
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
    /// * 若尺寸变化，自动分配新子区域并原地更新句柄绑定（调用方持有的 [`UiSpriteHandle`] 保持有效）。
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

        let existing_same_size = match self.sprites.get(&handle.id) {
            Some(entry) if entry.generation == handle.generation => (entry.region.width == width
                && entry.region.height == height)
                .then_some(entry.region),
            _ => return Err(UiAtlasError::InvalidHandle(handle)),
        };

        if let Some(mut region) = existing_same_size {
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

        // 尺寸变化：重新分配子区域并刷新句柄绑定的最新 UV 与修订号。
        let (layer, x, y, page_size) = self.allocate_region(width, height)?;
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

    /// 注销指定精灵句柄；成功后旧句柄再次查询将返回 `None`。
    pub fn unregister(&mut self, handle: UiSpriteHandle) -> bool {
        match self.sprites.get(&handle.id) {
            Some(entry) if entry.generation == handle.generation => {
                self.sprites.remove(&handle.id);
                true
            }
            _ => false,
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
    /// 返回本次提交的上传条目数。
    ///
    /// # Errors
    /// 透传 [`AtlasSet::upload_batch`] 返回的 [`GpuError`]。
    pub fn flush_to_atlas_set(&mut self, gpu: &Gpu, atlas: &AtlasSet) -> Result<usize, GpuError> {
        if self.pending_uploads.is_empty() {
            return Ok(0);
        }
        let uploads = std::mem::take(&mut self.pending_uploads);
        if let Err(err) = atlas.upload_batch(gpu, &uploads) {
            self.pending_uploads = uploads;
            return Err(err);
        }
        let count = uploads.len();

        // 与实际 GPU `AtlasSet::rgba` 页尺寸对账：若外部曾先一步扩容某页，自动补齐 UV 重映射。
        let layers: Vec<u32> = self.pages.iter().map(|p| p.layer).collect();
        for layer in layers {
            if let Some(gpu_size) = atlas.page_size(AtlasKind::Rgba8, layer) {
                let _ = self.on_atlas_page_resized(layer, gpu_size);
            }
        }
        Ok(count)
    }

    /// 在已有页（含自动阶梯扩容 `512 → 1024 → 2048`）或新页中为精灵分配子区域。
    fn allocate_region(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32, u32), UiAtlasError> {
        validate_dimensions(width, height, self.gutter_px)?;

        // 1. 尝试在已有页的当前尺寸中直接分配。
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

        // 3. 所有已有页均满且已达 2048 上限，申请一张新图层页。
        let next_layer = self.pages.len() as u32;
        if next_layer >= self.max_layers {
            return Err(UiAtlasError::OutOfPages {
                max_layers: self.max_layers,
            });
        }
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
}
