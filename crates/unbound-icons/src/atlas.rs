//! 物理像素图标图集装箱器与帧代际 LRU 缓存（ADR-0078）。
//!
//! 图集层段严格隔离（ADR-0049）：
//! - R8 覆盖率图集：`u_atlas_r8[56..64]`（`base_layer = 56`，最多 8 页 × 4 MiB）
//! - RGBA8 多色图集：`u_atlas_rgba[40..48]`（`base_layer = 40`，最多 8 页 × 16 MiB）

use rustc_hash::FxHashMap;

/// 图集单页边长（与 `unbound-gpu::atlas::PAGE_SIZE` 一致）。
pub const ICON_ATLAS_PAGE_SIZE: u32 = 2048;

/// R8 图标图集物理起始层号（占用 `56..64`，与 `GlyphCache` 隔离）。
pub const ICON_R8_BASE_LAYER: u32 = 56;
/// R8 图标图集最大页数。
pub const ICON_R8_MAX_PAGES: u32 = 8;

/// RGBA8 图标图集物理起始层号（占用 `40..48`，与 `AssetHub` 及外部纹理槽 `48..560` 隔离）。
pub const ICON_RGBA8_BASE_LAYER: u32 = 40;
/// RGBA8 图标图集最大页数。
pub const ICON_RGBA8_MAX_PAGES: u32 = 8;

/// 图标光栅化模式与图层索引。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconRasterMode {
    /// 单色覆盖率掩码（`u_atlas_r8` + `PRIM_GLYPH`）。
    Monochrome,
    /// 双色/分层图标第 N 层掩码（`u_atlas_r8` + 多 `PRIM_GLYPH`）。
    DuotoneLayer(u8),
    /// 多色 sRGB 直通 RGBA8（`u_atlas_rgba` + `PRIM_IMAGE`）。
    Multicolor,
}

/// 图标缓存唯一键：按物理像素尺寸键控，杜绝跨 DPI 二次缩放。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconCacheKey {
    /// 源内容 64-bit 稳定哈希。
    pub source_hash: u64,
    /// 物理像素宽度（`1..=512`）。
    pub phys_w: u16,
    /// 物理像素高度（`1..=512`）。
    pub phys_h: u16,
    /// 光栅化模式。
    pub mode: IconRasterMode,
}

/// 图标图集像素格式。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconAtlasFormat {
    /// 单通道 `R8_UNORM`（1 B/px）。
    R8,
    /// 四通道直通 Alpha `R8G8B8A8_UNORM`（4 B/px）。
    Rgba8,
}

/// 已驻留图集的图标槽位描述。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconAtlasSlot {
    /// 物理图集层号（R8: `56..64`，RGBA8: `40..48`）。
    pub layer: u32,
    /// 归一化 UV 区域 `[u0, v0, u1, v1]`，严格指向去除 `1px` padding 后的有效内容区。
    pub uv_rect: [f32; 4],
    /// 有效物理像素宽度。
    pub phys_w: u16,
    /// 有效物理像素高度。
    pub phys_h: u16,
    /// 像素格式。
    pub format: IconAtlasFormat,
}

/// 待提交给 GPU `AtlasSet::upload_batch` 的脏区域上传载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconAtlasUpload {
    /// 物理图集层号。
    pub layer: u32,
    /// 上传区域左上角 X（含 `1px` padding）。
    pub x: u32,
    /// 上传区域左上角 Y（含 `1px` padding）。
    pub y: u32,
    /// 上传区域宽度（`phys_w + 2`）。
    pub width: u32,
    /// 上传区域高度（`phys_h + 2`）。
    pub height: u32,
    /// 像素格式。
    pub format: IconAtlasFormat,
    /// 像素字节数据。
    pub data: Vec<u8>,
}

/// 图集运行期统计信息（供诊断面板与 Showcase 零重光栅化验证读取）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct IconAtlasStats {
    /// 已缓存 R8 槽位数。
    pub r8_entries: usize,
    /// 已缓存 RGBA8 槽位数。
    pub rgba8_entries: usize,
    /// 已分配 R8 页数。
    pub r8_pages: usize,
    /// 已分配 RGBA8 页数。
    pub rgba8_pages: usize,
    /// 累计缓存命中次数。
    pub cache_hits: u64,
    /// 累计光栅化/上传次数（切主题/Accent 时应保持不变）。
    pub rasterizations: u64,
    /// 累计页重置次数。
    pub page_resets: u64,
}

/// 图标图集指定页的只读装箱子项描述（供显存盘点 L2 视图消费）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconAtlasPackingItem {
    /// 图标缓存键。
    pub key: IconCacheKey,
    /// 物理图集层号。
    pub layer: u32,
    /// 有效内容区左上角 X（像素，已跳过 `1px` padding）。
    pub x: u32,
    /// 有效内容区左上角 Y（像素，已跳过 `1px` padding）。
    pub y: u32,
    /// 有效物理像素宽度。
    pub phys_w: u16,
    /// 有效物理像素高度。
    pub phys_h: u16,
    /// 归一化 UV 区域 `[u0, v0, u1, v1]`。
    pub uv_rect: [f32; 4],
    /// 像素格式。
    pub format: IconAtlasFormat,
}

#[derive(Clone, Debug)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

#[derive(Clone, Debug)]
struct AtlasPage {
    layer: u32,
    shelves: Vec<Shelf>,
    cursor_y: u32,
    last_used_frame: u64,
}

impl AtlasPage {
    fn new(layer: u32, frame: u64) -> Self {
        Self {
            layer,
            shelves: Vec::new(),
            cursor_y: 0,
            last_used_frame: frame,
        }
    }

    fn reset(&mut self, frame: u64) {
        self.shelves.clear();
        self.cursor_y = 0;
        self.last_used_frame = frame;
    }

    fn alloc(&mut self, w: u32, h: u32, frame: u64) -> Option<(u32, u32)> {
        // 优先匹配高度相近的已有 Shelf（减少垂直浪费）。
        let mut best_idx: Option<usize> = None;
        let mut best_waste = u32::MAX;
        for (i, shelf) in self.shelves.iter().enumerate() {
            if h <= shelf.height && shelf.cursor_x + w <= ICON_ATLAS_PAGE_SIZE {
                let waste = shelf.height - h;
                if waste <= 16 && waste < best_waste {
                    best_waste = waste;
                    best_idx = Some(i);
                }
            }
        }
        if let Some(idx) = best_idx {
            let shelf = &mut self.shelves[idx];
            let x = shelf.cursor_x;
            let y = shelf.y;
            shelf.cursor_x += w;
            self.last_used_frame = frame;
            return Some((x, y));
        }

        // 开新 Shelf。
        if self.cursor_y + h <= ICON_ATLAS_PAGE_SIZE && w <= ICON_ATLAS_PAGE_SIZE {
            let y = self.cursor_y;
            self.cursor_y += h;
            self.shelves.push(Shelf {
                y,
                height: h,
                cursor_x: w,
            });
            self.last_used_frame = frame;
            return Some((0, y));
        }

        None
    }
}

#[derive(Copy, Clone, Debug)]
struct CachedEntry {
    slot: IconAtlasSlot,
    page_idx: usize,
    x: u32,
    y: u32,
    last_used_frame: u64,
}

struct AtlasBank {
    format: IconAtlasFormat,
    base_layer: u32,
    max_pages: u32,
    pages: Vec<AtlasPage>,
    entries: FxHashMap<IconCacheKey, CachedEntry>,
    page_resets: u64,
}

impl AtlasBank {
    fn new(format: IconAtlasFormat, base_layer: u32, max_pages: u32) -> Self {
        Self {
            format,
            base_layer,
            max_pages,
            pages: Vec::new(),
            entries: FxHashMap::default(),
            page_resets: 0,
        }
    }

    fn get(&mut self, key: IconCacheKey, frame: u64) -> Option<IconAtlasSlot> {
        let entry = self.entries.get_mut(&key)?;
        entry.last_used_frame = frame;
        if let Some(page) = self.pages.get_mut(entry.page_idx) {
            page.last_used_frame = frame;
        }
        Some(entry.slot)
    }

    fn insert(
        &mut self,
        key: IconCacheKey,
        padded_bytes: Vec<u8>,
        frame: u64,
        uploads: &mut Vec<IconAtlasUpload>,
    ) -> Option<IconAtlasSlot> {
        let alloc_w = u32::from(key.phys_w) + 2;
        let alloc_h = u32::from(key.phys_h) + 2;
        let bpp = match self.format {
            IconAtlasFormat::R8 => 1usize,
            IconAtlasFormat::Rgba8 => 4usize,
        };
        if padded_bytes.len() != (alloc_w as usize) * (alloc_h as usize) * bpp {
            return None;
        }

        // 1. 尝试在现有页中分配。
        for (page_idx, page) in self.pages.iter_mut().enumerate() {
            if let Some((x, y)) = page.alloc(alloc_w, alloc_h, frame) {
                return Some(self.commit_slot(key, page_idx, x, y, padded_bytes, frame, uploads));
            }
        }

        // 2. 仍有配额则懒分配新页。
        if (self.pages.len() as u32) < self.max_pages {
            let layer = self.base_layer + self.pages.len() as u32;
            let mut page = AtlasPage::new(layer, frame);
            if let Some((x, y)) = page.alloc(alloc_w, alloc_h, frame) {
                let page_idx = self.pages.len();
                self.pages.push(page);
                return Some(self.commit_slot(key, page_idx, x, y, padded_bytes, frame, uploads));
            }
        }

        // 3. 页满则重置最冷页（帧代际 LRU）。
        let coldest_idx = self
            .pages
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| p.last_used_frame)
            .map(|(i, _)| i)?;
        self.entries.retain(|_, e| e.page_idx != coldest_idx);
        self.pages[coldest_idx].reset(frame);
        self.page_resets += 1;
        let (x, y) = self.pages[coldest_idx].alloc(alloc_w, alloc_h, frame)?;
        Some(self.commit_slot(key, coldest_idx, x, y, padded_bytes, frame, uploads))
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_slot(
        &mut self,
        key: IconCacheKey,
        page_idx: usize,
        x: u32,
        y: u32,
        padded_bytes: Vec<u8>,
        frame: u64,
        uploads: &mut Vec<IconAtlasUpload>,
    ) -> IconAtlasSlot {
        let layer = self.pages[page_idx].layer;
        let inv = 1.0 / ICON_ATLAS_PAGE_SIZE as f32;
        let u0 = (x + 1) as f32 * inv;
        let v0 = (y + 1) as f32 * inv;
        let u1 = (x + 1 + u32::from(key.phys_w)) as f32 * inv;
        let v1 = (y + 1 + u32::from(key.phys_h)) as f32 * inv;

        let slot = IconAtlasSlot {
            layer,
            uv_rect: [u0, v0, u1, v1],
            phys_w: key.phys_w,
            phys_h: key.phys_h,
            format: self.format,
        };
        self.entries.insert(
            key,
            CachedEntry {
                slot,
                page_idx,
                x: x + 1,
                y: y + 1,
                last_used_frame: frame,
            },
        );
        uploads.push(IconAtlasUpload {
            layer,
            x,
            y,
            width: u32::from(key.phys_w) + 2,
            height: u32::from(key.phys_h) + 2,
            format: self.format,
            data: padded_bytes,
        });
        slot
    }

    fn packing_snapshot(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        let mut items: Vec<IconAtlasPackingItem> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.slot.layer == layer)
            .map(|(key, entry)| IconAtlasPackingItem {
                key: *key,
                layer,
                x: entry.x,
                y: entry.y,
                phys_w: entry.slot.phys_w,
                phys_h: entry.slot.phys_h,
                uv_rect: entry.slot.uv_rect,
                format: entry.slot.format,
            })
            .collect();
        items.sort_by_key(|item| (item.y, item.x, item.key.source_hash));
        items
    }

    fn clear(&mut self) {
        self.pages.clear();
        self.entries.clear();
    }
}

/// 每窗独立的物理像素图标图集管理器。
pub struct IconAtlas {
    r8: AtlasBank,
    rgba8: AtlasBank,
    pending_uploads: Vec<IconAtlasUpload>,
    current_frame: u64,
    cache_hits: u64,
    rasterizations: u64,
}

impl Default for IconAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl IconAtlas {
    /// 创建采用 ADR-0078 标准隔离层段的图标图集。
    #[must_use]
    pub fn new() -> Self {
        Self {
            r8: AtlasBank::new(IconAtlasFormat::R8, ICON_R8_BASE_LAYER, ICON_R8_MAX_PAGES),
            rgba8: AtlasBank::new(
                IconAtlasFormat::Rgba8,
                ICON_RGBA8_BASE_LAYER,
                ICON_RGBA8_MAX_PAGES,
            ),
            pending_uploads: Vec::new(),
            current_frame: 0,
            cache_hits: 0,
            rasterizations: 0,
        }
    }

    /// 在每帧开始时推进帧代际时钟（供 LRU 老化使用）。
    pub fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
    }

    /// 查找或光栅化插入一个 R8 单色/双色图层槽位。
    pub fn get_or_insert_r8<F>(&mut self, key: IconCacheKey, rasterize: F) -> Option<IconAtlasSlot>
    where
        F: FnOnce() -> Option<Vec<u8>>,
    {
        if let Some(slot) = self.r8.get(key, self.current_frame) {
            self.cache_hits += 1;
            return Some(slot);
        }
        let data = rasterize()?;
        let slot = self
            .r8
            .insert(key, data, self.current_frame, &mut self.pending_uploads)?;
        self.rasterizations += 1;
        Some(slot)
    }

    /// 查找或光栅化插入一个 RGBA8 多色/系统图标槽位。
    pub fn get_or_insert_rgba8<F>(
        &mut self,
        key: IconCacheKey,
        rasterize: F,
    ) -> Option<IconAtlasSlot>
    where
        F: FnOnce() -> Option<Vec<u8>>,
    {
        if let Some(slot) = self.rgba8.get(key, self.current_frame) {
            self.cache_hits += 1;
            return Some(slot);
        }
        let data = rasterize()?;
        let slot = self
            .rgba8
            .insert(key, data, self.current_frame, &mut self.pending_uploads)?;
        self.rasterizations += 1;
        Some(slot)
    }

    /// 取出本帧待上传至 GPU 的全部脏矩形载荷。
    pub fn take_pending_uploads(&mut self) -> Vec<IconAtlasUpload> {
        std::mem::take(&mut self.pending_uploads)
    }

    /// 是否有待上传载荷。
    #[must_use]
    pub fn has_pending_uploads(&self) -> bool {
        !self.pending_uploads.is_empty()
    }

    /// 在 `DeviceLost` GPU 重建时清空全部驻留槽位与待上传队列。
    pub fn clear(&mut self) {
        self.r8.clear();
        self.rgba8.clear();
        self.pending_uploads.clear();
    }

    /// 导出 R8 图标图集指定物理层的只读装箱子项列表。
    #[must_use]
    pub fn packing_snapshot_r8(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        self.r8.packing_snapshot(layer)
    }

    /// 导出 RGBA8 图标图集指定物理层的只读装箱子项列表。
    #[must_use]
    pub fn packing_snapshot_rgba8(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        self.rgba8.packing_snapshot(layer)
    }

    /// 读取运行期图集统计快照。
    #[must_use]
    pub fn stats(&self) -> IconAtlasStats {
        IconAtlasStats {
            r8_entries: self.r8.entries.len(),
            rgba8_entries: self.rgba8.entries.len(),
            r8_pages: self.r8.pages.len(),
            rgba8_pages: self.rgba8.pages.len(),
            cache_hits: self.cache_hits,
            rasterizations: self.rasterizations,
            page_resets: self.r8.page_resets + self.rgba8.page_resets,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_snapshot_exposes_r8_and_rgba8_items() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let k_r8 = IconCacheKey {
            source_hash: 0xABCD,
            phys_w: 16,
            phys_h: 16,
            mode: IconRasterMode::Monochrome,
        };
        let k_rgba = IconCacheKey {
            source_hash: 0x1234,
            phys_w: 24,
            phys_h: 24,
            mode: IconRasterMode::Multicolor,
        };
        let s_r8 = atlas
            .get_or_insert_r8(k_r8, || Some(vec![255u8; 18 * 18]))
            .unwrap();
        let s_rgba = atlas
            .get_or_insert_rgba8(k_rgba, || Some(vec![255u8; 26 * 26 * 4]))
            .unwrap();

        let r8_items = atlas.packing_snapshot_r8(s_r8.layer);
        assert_eq!(r8_items.len(), 1);
        assert_eq!(r8_items[0].key, k_r8);
        assert_eq!(
            (
                r8_items[0].x,
                r8_items[0].y,
                r8_items[0].phys_w,
                r8_items[0].phys_h
            ),
            (1, 1, 16, 16)
        );

        let rgba_items = atlas.packing_snapshot_rgba8(s_rgba.layer);
        assert_eq!(rgba_items.len(), 1);
        assert_eq!(rgba_items[0].key, k_rgba);
        assert_eq!(
            (
                rgba_items[0].x,
                rgba_items[0].y,
                rgba_items[0].phys_w,
                rgba_items[0].phys_h
            ),
            (1, 1, 24, 24)
        );
    }
}
