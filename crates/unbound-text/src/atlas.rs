//! 双格式分页字形图集，支持按帧代际 LRU 淘汰。
//!
//! 两个独立的 `Texture2DArray`：
//!
//! * `Atlas_R8` —— 每像素 1 字节，每个字形包含 8 个水平亚像素相位（⅛ px）。
//!   标准 UI 文本仅需覆盖率，为其分配每纹素 4 字节会使图集体积膨胀四倍
//!   却无任何视觉收益。
//! * `Atlas_RGBA8` —— 彩色 Emoji 与多通道距离场，必须使用四通道存储。
//!
//!
//! 页内采用架子（shelf）分配策略并维护空闲矩形列表，使被淘汰的字形留下
//! 可复用的空洞而非永久碎片。淘汰依据**帧代际**而非挂钟时间：上一帧刚用过的
//! 字形绝不会比一千帧未用的字形先被淘汰，无论那些帧实际耗时多久。
//!
//!

use rustc_hash::FxHashMap;

use crate::settings::PhaseMode;

/// 标识单个已光栅化的字形变体。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphKey {
    /// 字体内的字形 ID。
    pub glyph_id: u16,
    /// 水平亚像素相位（0..7，步长 ⅛ px）；非亚像素图集为 0。
    pub phase: u8,
    /// 1 表示距离场，0 表示普通覆盖率位图。
    pub sdf: u8,
    /// 舍入到 ¼ px 的字号，使 0.1px 的动画步进不会引发缓存抖动。
    pub size_q4: u16,
    /// 字形所属的字体（face）。
    pub face: u32,
    /// 光栅化该字形时使用的字重。
    ///
    /// 光栅化结果取决于字重，因此必须纳入键中：同一字形的两种字重对应两张不同图像。
    ///
    pub weight: u16,
    /// 当字形使用合成斜体倾斜光栅化时为 1。
    ///
    /// 即使字形 ID 与字体相同，倾斜后的光栅结果也是与正体不同的图像。
    ///
    pub italic: u8,
    /// Emoji 呈现模式（0: 彩色, 1: 单色）。
    pub presentation: u8,
    /// 调色板索引（用于彩色 Emoji 调色板区分）。
    pub palette_index: u16,
    /// 彩色簇标识（簇内字形 id 的哈希）；`0` 表示单字形路径。
    ///
    /// 一个簇可能由多个字形组成，位图属于整簇而不是其中某个字形，
    /// 因此不能只按 `glyph_id` 缓存——那会让共享前缀的不同序列串味。
    pub cluster_hash: u64,
}

impl GlyphKey {
    #[must_use]
    pub fn new(glyph_id: u16, size: f32, phase: u8, sdf: bool, face: u64) -> Self {
        Self::styled(glyph_id, size, phase, sdf, face, 400, false)
    }

    /// 完整缓存键，包含字重、斜体倾斜标记与亚像素相位档位掩码。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn styled_with_mode(
        glyph_id: u16,
        size: f32,
        phase: u8,
        sdf: bool,
        face: u64,
        weight: u16,
        italic: bool,
        mode: PhaseMode,
        presentation: u8,
        palette_index: u16,
    ) -> Self {
        Self {
            glyph_id,
            phase: phase & mode.mask(),
            sdf: u8::from(sdf),
            size_q4: (size.max(0.0) * 4.0).round().clamp(0.0, 65535.0) as u16,
            face: (face & 0xffff_ffff) as u32,
            weight,
            italic: u8::from(italic),
            presentation,
            palette_index,
            cluster_hash: 0,
        }
    }

    /// 标记该键属于一个多字形彩色簇。
    ///
    /// `cluster_hash` 由 [`crate::composite::cluster_hash`] 产出；传 `0` 或单字形簇的
    /// 哈希（同样是 `0`）等价于单字形路径。
    #[must_use]
    pub fn with_cluster(mut self, cluster_hash: u64) -> Self {
        self.cluster_hash = cluster_hash;
        self
    }

    /// 完整缓存键，包含字重与斜体倾斜标记（默认 8 相位）。
    #[must_use]
    pub fn styled(
        glyph_id: u16,
        size: f32,
        phase: u8,
        sdf: bool,
        face: u64,
        weight: u16,
        italic: bool,
    ) -> Self {
        Self::styled_with_mode(
            glyph_id,
            size,
            phase,
            sdf,
            face,
            weight,
            italic,
            PhaseMode::Eight,
            0,
            0,
        )
    }
}

/// 字形在图集中的驻留位置。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GlyphSlot {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// 归一化纹理坐标 `[u0, v0, u1, v1]`。
    pub uv: [f32; 4],
    /// 最近一次请求该槽位的帧号。
    pub last_used: u64,
}

impl GlyphSlot {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.w > 0 && self.h > 0
    }
}

/// 图集尺寸与容量配置。
#[derive(Copy, Clone, Debug)]
pub struct AtlasConfig {
    pub page_size: u32,
    pub max_layers: u32,
    /// 字形间的透明边距，防止双线性采样将相邻字形混入当前字形。
    ///
    pub padding: u32,
}

impl Default for AtlasConfig {
    fn default() -> Self {
        Self {
            // 与 `unbound-gpu::atlas::INITIAL_PAGE_SIZE`（512）对齐，避免首页 UV 缩小 4 倍。
            page_size: 512,
            max_layers: 8,
            // ADR-0120：字形级四周已带 2 px 透明边距，槽位级右/下收紧至 1 px，
            // 维持 5 px 墨迹总间距与 1 px UV 间隙，零渗色前提下提升小字号装箱密度。
            padding: 1,
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct Shelf {
    y: u32,
    height: u32,
    /// 当前架子上可分配的下一个 x 坐标。
    cursor: u32,
}

#[derive(Copy, Clone, Debug)]
struct FreeRect {
    layer: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(Debug, Default)]
struct Page {
    shelves: Vec<Shelf>,
    /// 可新建架子的下一个 y 坐标（位于最后一个架子下方）。
    next_y: u32,
}

/// 单一格式的图集：`max_layers` 页，每页 `page_size²` 纹素。
#[derive(Debug)]
pub struct Atlas {
    config: AtlasConfig,
    pages: Vec<Page>,
    slots: FxHashMap<GlyphKey, GlyphSlot>,
    free: Vec<FreeRect>,
    clock: u64,
    evictions: u64,
    /// 当前已分配的纹素存储字节数（页数 × page_size² × bpp）。
    pub bytes_per_texel: u32,
}

impl Atlas {
    #[must_use]
    pub fn new(config: AtlasConfig, bytes_per_texel: u32) -> Self {
        Self {
            config,
            pages: Vec::new(),
            slots: FxHashMap::default(),
            free: Vec::new(),
            clock: 0,
            evictions: 0,
            bytes_per_texel,
        }
    }

    /// 推进帧时钟并将指定槽位标记为已使用。
    pub fn begin_frame(&mut self, frame: u64) {
        self.clock = frame;
    }

    #[must_use]
    pub fn page_size(&self) -> u32 {
        self.config.page_size
    }

    #[must_use]
    pub fn layer_count(&self) -> u32 {
        self.pages.len() as u32
    }

    /// 当前已分配的图集页数（层数）。
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// 枚举指定图集层中所有已装箱字形的只读槽位与键信息（按 `(y, x)` 升序）。
    #[must_use]
    pub fn layer_slots(&self, layer: u32) -> Vec<(GlyphKey, GlyphSlot)> {
        let mut entries: Vec<(GlyphKey, GlyphSlot)> = self
            .slots
            .iter()
            .filter_map(|(&key, &slot)| (slot.layer == layer).then_some((key, slot)))
            .collect();
        entries.sort_unstable_by_key(|(_, slot)| (slot.y, slot.x));
        entries
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    #[must_use]
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// 迄今已预留的纹素内存字节数。
    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        u64::from(self.pages.len() as u32)
            * u64::from(self.config.page_size)
            * u64::from(self.config.page_size)
            * u64::from(self.bytes_per_texel)
    }

    /// 查找已存在的槽位并刷新其帧代际。
    pub fn touch(&mut self, key: &GlyphKey) -> Option<GlyphSlot> {
        let clock = self.clock;
        let slot = self.slots.get_mut(key)?;
        slot.last_used = clock;
        Some(*slot)
    }

    /// 为 `key` 预留 `w × h` 空间，空间不足时淘汰最冷槽位。
    ///
    /// 仅当请求尺寸无法放入单页时返回 `None`。
    ///
    /// 被淘汰字形的键会追加到 `evicted`，以便调用方清理自身缓存条目。
    ///
    pub fn allocate(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        if w == 0 || h == 0 {
            return None;
        }
        let pad = self.config.padding;
        let need_w = w.checked_add(pad)?;
        let need_h = h.checked_add(pad)?;
        if need_w > self.config.page_size || need_h > self.config.page_size {
            return None;
        }
        if let Some(existing) = self.touch(&key) {
            return Some(existing);
        }

        // 首先尝试在不淘汰任何条目的情况下分配。
        if let Some(slot) = self.try_place(need_w, need_h, w, h) {
            self.slots.insert(key, slot);
            return Some(slot);
        }

        // 空间不足：释放足够多的最冷槽位以容纳当前请求。当新字形比最冷常驻字形
        // 更宽时，单次淘汰并不够——48 px 的字形无法塞进句号的 8 px 矩形中——
        // 若此时直接放弃，会导致该字形从本帧中悄然丢失。
        //
        // 批量淘汰具有事务性：仅当放置成功后才向调用方报告淘汰列表，
        // 若分配最终失败，则将所有槽位（及所有空闲矩形）原样回滚。
        const MAX_EVICTIONS_PER_ALLOCATION: usize = 16;
        let free_before = self.free.clone();
        let mut batch: Vec<(GlyphKey, GlyphSlot)> = Vec::new();
        let mut placement = None;

        // 先尝试单次淘汰（绝大多数同尺寸字形替换仅需 1 次即可命中）。
        if let Some(entry) = self.evict_coldest() {
            batch.push(entry);
            placement = self.try_place(need_w, need_h, w, h);
        }

        // 若单次淘汰仍不足以容纳较大字形，通过单趟扫描一次性选出剩余最冷候选，
        // 避免逐次全表扫描 `self.slots`。
        if placement.is_none() && batch.len() < MAX_EVICTIONS_PER_ALLOCATION {
            const REMAINING_MAX: usize = MAX_EVICTIONS_PER_ALLOCATION - 1;
            type EvictionCandidate = ((u64, u32, u32, u32), GlyphKey);
            let mut coldest: [Option<EvictionCandidate>; REMAINING_MAX] = [None; REMAINING_MAX];
            let mut count = 0usize;
            for (&k, &s) in &self.slots {
                let rank = (s.last_used, s.layer, s.x, s.y);
                if count == REMAINING_MAX
                    && coldest[count - 1].is_some_and(|(worst, _)| rank >= worst)
                {
                    continue;
                }
                let mut pos = count.min(REMAINING_MAX - 1);
                while pos > 0 && coldest[pos - 1].is_some_and(|(prev, _)| rank < prev) {
                    coldest[pos] = coldest[pos - 1];
                    pos -= 1;
                }
                coldest[pos] = Some((rank, k));
                if count < REMAINING_MAX {
                    count += 1;
                }
            }
            for item in coldest.iter().take(count).flatten() {
                if let Some(entry) = self.evict_key(&item.1) {
                    batch.push(entry);
                    if let Some(slot) = self.try_place(need_w, need_h, w, h) {
                        placement = Some(slot);
                        break;
                    }
                }
            }
        }

        if let Some(slot) = placement {
            self.slots.insert(key, slot);
            evicted.extend(batch.into_iter().map(|(key, _)| key));
            return Some(slot);
        }
        // 最后手段：清空最冷的一整页。请求已确认能放入单页，
        // 因此空白页必定能够接纳它。
        if self.reset_coldest_page(&mut batch) {
            if let Some(slot) = self.try_place(need_w, need_h, w, h) {
                self.slots.insert(key, slot);
                evicted.extend(batch.into_iter().map(|(key, _)| key));
                return Some(slot);
            }
            debug_assert!(
                false,
                "an empty page must fit a request that fits in a page"
            );
            return None;
        }
        let evicted_count = batch.len() as u64;
        self.free = free_before;
        for (key, slot) in batch {
            self.slots.insert(key, slot);
        }
        self.evictions = self.evictions.saturating_sub(evicted_count);
        None
    }

    /// 将刚归还的空闲矩形 `idx` 与相邻空闲矩形做增量合并（`O(F)`）。
    ///
    /// 既有空闲池保持极大合并不变式，因此每次仅需围绕新插入（或刚刚合并扩大）的
    /// 矩形检查共享同边的邻居，避免旧版每次全表重启的 `O(F^3)` 合并开销。
    fn coalesce_free_rect_at(&mut self, mut idx: usize) {
        while let Some(&target) = self.free.get(idx) {
            let mut merged_with: Option<(usize, FreeRect)> = None;
            for (j, &other) in self.free.iter().enumerate() {
                if j == idx || target.layer != other.layer {
                    continue;
                }
                if target.y == other.y
                    && target.h == other.h
                    && (target.x + target.w == other.x || other.x + other.w == target.x)
                {
                    merged_with = Some((
                        j,
                        FreeRect {
                            layer: target.layer,
                            x: target.x.min(other.x),
                            y: target.y,
                            w: target.w + other.w,
                            h: target.h,
                        },
                    ));
                    break;
                }
                if target.x == other.x
                    && target.w == other.w
                    && (target.y + target.h == other.y || other.y + other.h == target.y)
                {
                    merged_with = Some((
                        j,
                        FreeRect {
                            layer: target.layer,
                            x: target.x,
                            y: target.y.min(other.y),
                            w: target.w,
                            h: target.h + other.h,
                        },
                    ));
                    break;
                }
            }
            let Some((j, merged)) = merged_with else {
                break;
            };
            // 写回较小下标并 swap_remove 较大下标，确保 `keep` 位置不变。
            let (keep, drop_idx) = if idx < j { (idx, j) } else { (j, idx) };
            self.free[keep] = merged;
            self.free.swap_remove(drop_idx);
            idx = keep;
        }
    }

    /// 淘汰最近最少使用（LRU）页上的所有字形并将该页置空。
    ///
    /// 仅当任意有界次数的单条目淘汰都无法满足请求（即图集确实已满）时触发。
    /// 若没有可重置的页则返回 `false`。
    fn reset_coldest_page(&mut self, batch: &mut Vec<(GlyphKey, GlyphSlot)>) -> bool {
        let mut oldest_per_layer: Vec<Option<u64>> = vec![None; self.pages.len()];
        for slot in self.slots.values() {
            if let Some(entry) = oldest_per_layer.get_mut(slot.layer as usize) {
                *entry = Some(entry.map_or(slot.last_used, |cur| cur.min(slot.last_used)));
            }
        }
        let mut best: Option<(u64, usize)> = None;
        for (index, page) in self.pages.iter().enumerate() {
            if page.shelves.is_empty() {
                continue;
            }
            let Some(oldest) = oldest_per_layer[index] else {
                continue;
            };
            if best.is_none_or(|(stamp, _)| oldest < stamp) {
                best = Some((oldest, index));
            }
        }
        let Some((_, layer)) = best else {
            return false;
        };
        let mut evicted_here = 0u64;
        self.slots.retain(|&key, slot| {
            if slot.layer as usize == layer {
                batch.push((key, *slot));
                evicted_here += 1;
                false
            } else {
                true
            }
        });
        self.evictions += evicted_here;
        self.pages[layer].shelves.clear();
        self.pages[layer].next_y = 0;
        self.free.retain(|rect| rect.layer as usize != layer);
        true
    }

    fn try_place(&mut self, need_w: u32, need_h: u32, w: u32, h: u32) -> Option<GlyphSlot> {
        let page_size = self.config.page_size;

        // 1. 从回收的空闲矩形中执行最佳适配（Best-fit）。
        let mut best: Option<(usize, u64)> = None;
        for (i, r) in self.free.iter().enumerate() {
            if r.w >= need_w && r.h >= need_h {
                let area = u64::from(r.w) * u64::from(r.h);
                if best.is_none_or(|(_, best_area)| area < best_area) {
                    best = Some((i, area));
                }
            }
        }
        let best = best.map(|(i, _)| i);
        if let Some(i) = best {
            let r = self.free.swap_remove(i);
            if r.w > need_w {
                self.free.push(FreeRect {
                    layer: r.layer,
                    x: r.x + need_w,
                    y: r.y,
                    w: r.w - need_w,
                    h: need_h,
                });
            }
            if r.h > need_h {
                self.free.push(FreeRect {
                    layer: r.layer,
                    x: r.x,
                    y: r.y + need_h,
                    w: r.w,
                    h: r.h - need_h,
                });
            }
            return Some(self.make_slot(r.layer, r.x, r.y, w, h));
        }

        // 2. 现有架子（首次适配）。先按索引找到目标，使 `self.pages` 的可变借用
        //    只发生一次。
        let mut hit: Option<(usize, usize, u32, u32)> = None;
        'outer: for (layer, page) in self.pages.iter().enumerate() {
            for (si, shelf) in page.shelves.iter().enumerate() {
                if shelf.height >= need_h && shelf.cursor + need_w <= page_size {
                    hit = Some((layer, si, shelf.cursor, shelf.y));
                    break 'outer;
                }
            }
        }
        if let Some((layer, si, x, y)) = hit {
            self.pages[layer].shelves[si].cursor = x + need_w;
            return Some(self.make_slot(layer as u32, x, y, w, h));
        }

        // 3. 在现有页底部新建一个架子。
        let mut new_shelf: Option<(usize, u32)> = None;
        for (layer, page) in self.pages.iter().enumerate() {
            if page.next_y + need_h <= page_size {
                new_shelf = Some((layer, page.next_y));
                break;
            }
        }
        if let Some((layer, y)) = new_shelf {
            let page = &mut self.pages[layer];
            page.shelves.push(Shelf {
                y,
                height: need_h,
                cursor: need_w,
            });
            page.next_y = y + need_h;
            return Some(self.make_slot(layer as u32, 0, y, w, h));
        }

        // 4. 分配全新的纹理层。
        if (self.pages.len() as u32) < self.config.max_layers {
            let mut page = Page::default();
            page.shelves.push(Shelf {
                y: 0,
                height: need_h,
                cursor: need_w,
            });
            page.next_y = need_h;
            self.pages.push(page);
            let layer = self.pages.len() as u32 - 1;
            return Some(self.make_slot(layer, 0, 0, w, h));
        }

        None
    }

    fn make_slot(&mut self, layer: u32, x: u32, y: u32, w: u32, h: u32) -> GlyphSlot {
        let sz = self.config.page_size as f32;
        GlyphSlot {
            layer,
            x,
            y,
            w,
            h,
            uv: [
                x as f32 / sz,
                y as f32 / sz,
                (x + w) as f32 / sz,
                (y + h) as f32 / sz,
            ],
            last_used: self.clock,
        }
    }

    /// 淘汰最近最少使用的槽位，并将其矩形归还空闲池。
    ///
    /// 同时返回被淘汰的键与槽位，以便调用方上报淘汰记录并在后续分配仍失败时
    /// 放回该字形：矩形归还空闲池后会立即分配给下一个字形，因此陈旧缓存项
    /// 会指向别人的纹素数据。
    ///
    ///
    fn evict_coldest(&mut self) -> Option<(GlyphKey, GlyphSlot)> {
        let (&key, _) = self
            .slots
            .iter()
            .min_by_key(|(_, s)| (s.last_used, s.layer, s.x, s.y))?;
        self.evict_key(&key)
    }

    /// 按键淘汰指定槽位，归还空闲矩形并就地增量合并相邻空洞。
    fn evict_key(&mut self, key: &GlyphKey) -> Option<(GlyphKey, GlyphSlot)> {
        let slot = self.slots.remove(key)?;
        let pad = self.config.padding;
        let idx = self.free.len();
        self.free.push(FreeRect {
            layer: slot.layer,
            x: slot.x,
            y: slot.y,
            w: slot.w + pad,
            h: slot.h + pad,
        });
        self.coalesce_free_rect_at(idx);
        self.evictions += 1;
        Some((*key, slot))
    }

    /// 丢弃指定字形（例如字体已被卸载）。
    pub fn remove(&mut self, key: &GlyphKey) -> Option<GlyphSlot> {
        let slot = self.slots.remove(key)?;
        let pad = self.config.padding;
        let idx = self.free.len();
        self.free.push(FreeRect {
            layer: slot.layer,
            x: slot.x,
            y: slot.y,
            w: slot.w + pad,
            h: slot.h + pad,
        });
        self.coalesce_free_rect_at(idx);
        Some(slot)
    }

    /// 已分配纹理层的占用率，范围 `0..=1`。
    #[must_use]
    pub fn occupancy(&self) -> f32 {
        if self.pages.is_empty() {
            return 0.0;
        }
        let used: u64 = self.slots.values().map(|s| u64::from(s.w * s.h)).sum();
        let total = self.pages.len() as u64
            * u64::from(self.config.page_size)
            * u64::from(self.config.page_size);
        used as f32 / total as f32
    }

    /// 清空图集内已分配的页、架子与已分配槽位，并释放底层堆容量。
    pub fn clear(&mut self) {
        self.pages.clear();
        self.pages.shrink_to_fit();
        self.slots.clear();
        self.slots.shrink_to_fit();
        self.free.clear();
        self.free.shrink_to_fit();
        self.evictions = 0;
    }
}

/// 图集生效状态只读报告。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasReport {
    /// R8 覆盖率图集占用显存字节数。
    pub r8_bytes: u64,
    /// RGBA8 图集是否已开辟。
    pub rgba_allocated: bool,
    /// RGBA8 图集占用显存字节数。
    pub rgba_bytes: u64,
    /// 总显存字节数。
    pub total_bytes: u64,
}

/// 渲染器绑定的一对图集（`Atlas_R8` + `Atlas_RGBA8`）。
#[derive(Debug)]
pub struct GlyphAtlas {
    /// 图集初始配置（用于按需懒分配 RGBA 图集）。
    config: AtlasConfig,
    /// 覆盖率图集，每纹素 1 字节；同一字形按 [`SUBPIXEL_PHASES`] 个亚像素相位各存一份。
    pub r8: Atlas,
    /// 彩色 Emoji 与距离场，每纹素 4 字节；按需懒分配。
    pub rgba: Option<Box<Atlas>>,
    /// 渲染器每帧递增的代际计数器。
    pub frame: u64,
    /// 输出到 GPU `AtlasSet` 时的起始层偏移（默认 `0`，供多缓存共享同一 `AtlasSet` 时物理隔离层段）。
    base_layer: u32,
}

/// R8 图集存储的水平亚像素相位数。
///
/// 必须与 [`GlyphKey`] 的相位掩码保持一致：八相位时键里只留 3 位。
pub const SUBPIXEL_PHASES: u8 = 8;

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new(AtlasConfig::default())
    }
}

impl GlyphAtlas {
    #[must_use]
    pub fn new(config: AtlasConfig) -> Self {
        Self {
            config,
            r8: Atlas::new(config, 1),
            rgba: None,
            frame: 0,
            base_layer: 0,
        }
    }

    /// 获取图集配置。
    #[must_use]
    pub fn config(&self) -> AtlasConfig {
        self.config
    }

    /// 返回输出到 GPU `AtlasSet` 时的层索引基址偏移。
    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.base_layer
    }

    /// 设置输出到 GPU `AtlasSet` 时的层索引基址偏移。
    pub fn set_base_layer(&mut self, base_layer: u32) {
        self.base_layer = base_layer;
    }

    /// 获取 RGBA 图集只读引用（若已分配）。
    #[must_use]
    pub fn rgba(&self) -> Option<&Atlas> {
        self.rgba.as_deref()
    }

    /// 获取 RGBA 图集可变引用（若已分配）。
    pub fn rgba_mut(&mut self) -> Option<&mut Atlas> {
        self.rgba.as_deref_mut()
    }

    /// 是否已开辟 RGBA 图集。
    #[must_use]
    pub fn has_rgba(&self) -> bool {
        self.rgba.is_some()
    }

    /// 导出 R8 图集指定层的只读装箱子项矩形与字形键列表。
    #[must_use]
    pub fn packing_snapshot_r8(&self, layer: u32) -> Vec<(GlyphKey, GlyphSlot)> {
        let Some(local_layer) = layer.checked_sub(self.base_layer) else {
            return Vec::new();
        };
        self.r8.layer_slots(local_layer)
    }

    /// 导出 RGBA8 图集指定层的只读装箱子项矩形与字形键列表。
    #[must_use]
    pub fn packing_snapshot_rgba(&self, layer: u32) -> Vec<(GlyphKey, GlyphSlot)> {
        let Some(local_layer) = layer.checked_sub(self.base_layer) else {
            return Vec::new();
        };
        self.rgba
            .as_deref()
            .map_or_else(Vec::new, |rgba| rgba.layer_slots(local_layer))
    }

    /// 按需初始化并返回 RGBA 图集的可变引用。
    pub fn ensure_rgba(&mut self) -> &mut Atlas {
        let config = self.config;
        let frame = self.frame;
        self.rgba.get_or_insert_with(|| {
            let mut atlas = Box::new(Atlas::new(config, 4));
            atlas.begin_frame(frame);
            atlas
        })
    }

    /// 开始新一帧；同时刷新淘汰时钟。
    pub fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.r8.begin_frame(frame);
        if let Some(rgba) = self.rgba.as_mut() {
            rgba.begin_frame(frame);
        }
    }

    /// 为指定亚像素相位下的字形分配覆盖率存储空间。
    ///
    /// 被淘汰字形的键会追加到 `evicted`，以便调用方清理自身缓存条目。
    pub fn allocate_coverage(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.r8.allocate(key, w, h, evicted)
    }

    /// 分配 RGBA 存储空间（彩色 Emoji）。
    ///
    /// 键中携带相位、字重与斜体倾斜标记，因为不同相位（或字重、倾斜度）
    /// 生成的光栅结果是完全不同的图像。遗漏其中任意一项都会导致两个变体
    /// 共享同一图集矩形，第二次上传将覆盖第一次的纹素。
    ///
    /// 被淘汰字形的键会追加到 `evicted`，以便调用方清理自身缓存条目。
    pub fn allocate_color(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.ensure_rgba().allocate(key, w, h, evicted)
    }

    /// 分配 SDF 欧氏距离场存储空间。
    ///
    /// 被淘汰字形的键会追加到 `evicted`，以便调用方清理自身缓存条目。
    pub fn allocate_sdf(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.ensure_rgba().allocate(key, w, h, evicted)
    }

    /// 当前已分配的图集纹素内存字节数。未分配 RGBA 时仅计入 R8 显存大小。
    #[must_use]
    pub fn allocated_bytes(&self) -> u64 {
        self.r8.memory_bytes() + self.rgba.as_ref().map_or(0, |a| a.memory_bytes())
    }

    /// 两个图集占用的总纹素内存。未分配 RGBA 时仅计入 R8 显存大小。
    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        self.allocated_bytes()
    }

    /// 渲染器必须绑定的纹理层数。
    #[must_use]
    pub fn layer_count(&self) -> u32 {
        let rgba_layers = self.rgba.as_ref().map_or(0, |a| a.layer_count());
        self.r8.layer_count().max(rgba_layers)
    }

    /// 两个图集已分配的总页数。
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.r8.page_count() + self.rgba.as_ref().map_or(0, |a| a.page_count())
    }

    /// 清空图集。
    ///
    /// 若 `self.rgba` 为 `Some(ref mut page)`，清空其条目；若为 `None` 则无操作。
    pub fn clear(&mut self) {
        self.r8.clear();
        if let Some(rgba) = self.rgba.as_mut() {
            rgba.clear();
        }
    }

    /// 应用渲染设置，按需重置或保持图集配置。
    pub fn apply_settings(&mut self, settings: &crate::settings::TextRenderSettings) {
        if self.config.padding != settings.padding {
            self.config.padding = settings.padding;
            self.clear();
        }
    }

    /// 应用新图集配置，并在配置变化时清空图集。
    pub fn apply_config(&mut self, config: AtlasConfig) {
        if self.config.page_size != config.page_size
            || self.config.max_layers != config.max_layers
            || self.config.padding != config.padding
        {
            self.config = config;
            self.r8 = Atlas::new(config, 1);
            self.r8.begin_frame(self.frame);
            if let Some(rgba) = self.rgba.as_mut() {
                **rgba = Atlas::new(config, 4);
                rgba.begin_frame(self.frame);
            }
        }
    }

    /// 获取图集生效状态只读报告。
    #[must_use]
    pub fn report(&self) -> AtlasReport {
        let r8_bytes = self.r8.memory_bytes();
        let rgba_bytes = self.rgba.as_ref().map_or(0, |a| a.memory_bytes());
        AtlasReport {
            r8_bytes,
            rgba_allocated: self.rgba.is_some(),
            rgba_bytes,
            total_bytes: r8_bytes + rgba_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> AtlasConfig {
        AtlasConfig {
            page_size: 256,
            max_layers: 2,
            padding: 1,
        }
    }

    #[test]
    fn allocation_returns_a_slot_inside_the_page() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let key = GlyphKey::new(42, 16.0, 0, false, 1);
        let slot = a.allocate(key, 20, 24, &mut evicted).expect("slot");
        assert_eq!(slot.layer, 0);
        assert!(slot.x + slot.w <= 256 && slot.y + slot.h <= 256);
        assert_eq!(slot.w, 20);
        assert_eq!(slot.uv[0], 0.0);
        assert!((slot.uv[2] - 20.0 / 256.0).abs() < 1e-6);
    }

    #[test]
    fn same_key_returns_the_same_slot_and_refreshes_it() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let key = GlyphKey::new(7, 16.0, 2, false, 1);
        a.begin_frame(1);
        let first = a.allocate(key, 10, 10, &mut evicted).unwrap();
        a.begin_frame(50);
        let again = a.allocate(key, 10, 10, &mut evicted).unwrap();
        assert_eq!(
            (first.layer, first.x, first.y),
            (again.layer, again.x, again.y)
        );
        assert_eq!(again.last_used, 50);
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn slots_never_overlap() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let mut rects = Vec::new();
        for i in 0..60u16 {
            let key = GlyphKey::new(i, 12.0, (i % 4) as u8, false, 1);
            if let Some(s) = a.allocate(key, 18, 22, &mut evicted) {
                for (l, x, y, w, h) in &rects {
                    let overlap = *l == s.layer
                        && s.x < x + w
                        && x < &(s.x + s.w)
                        && s.y < y + h
                        && y < &(s.y + s.h);
                    assert!(!overlap, "glyph {i} overlaps a previous slot");
                }
                rects.push((s.layer, s.x, s.y, s.w, s.h));
            }
        }
        assert!(rects.len() > 20, "only {} glyphs fit", rects.len());
    }

    #[test]
    fn eviction_recycles_the_coldest_glyph() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 1,
                padding: 0,
            },
            1,
        );
        // 用 16x16 字形填满单个 64x64 页。
        a.begin_frame(1);
        let mut keys = Vec::new();
        for i in 0..16u16 {
            let key = GlyphKey::new(i, 16.0, 0, false, 1);
            assert!(
                a.allocate(key, 16, 16, &mut evicted).is_some(),
                "glyph {i} should fit"
            );
            keys.push(key);
        }
        // 访问除字形 0 以外的所有字形，使字形 0 成为最冷条目。
        a.begin_frame(2);
        for key in keys.iter().skip(1) {
            assert!(a.allocate(*key, 16, 16, &mut evicted).is_some());
        }
        a.begin_frame(3);
        let fresh = GlyphKey::new(999, 16.0, 0, false, 1);
        assert!(
            a.allocate(fresh, 16, 16, &mut evicted).is_some(),
            "must evict to fit"
        );
        assert_eq!(a.evictions(), 1);
        assert!(
            a.touch(&keys[0]).is_none(),
            "glyph 0 must have been evicted"
        );
        assert!(a.touch(&keys[1]).is_some(), "glyph 1 was hot, keep it");
    }

    #[test]
    fn oversized_glyph_is_rejected_not_corrupted() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let key = GlyphKey::new(1, 16.0, 0, false, 1);
        assert!(a.allocate(key, 512, 10, &mut evicted).is_none());
        assert!(a.allocate(key, 0, 10, &mut evicted).is_none());
        assert_eq!(a.len(), 0);
    }

    #[test]
    fn multiple_layers_are_used_before_evicting() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        for i in 0..40u16 {
            let key = GlyphKey::new(i, 16.0, 0, false, 1);
            assert!(a.allocate(key, 40, 40, &mut evicted).is_some(), "glyph {i}");
        }
        assert!(a.layer_count() >= 2, "should spill into a second layer");
        assert_eq!(a.evictions(), 0);
    }

    #[test]
    fn phase_and_face_are_part_of_the_key() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let base = GlyphKey::new(5, 16.0, 0, false, 1);
        let phase = GlyphKey::new(5, 16.0, 2, false, 1);
        let face = GlyphKey::new(5, 16.0, 0, false, 2);
        let s0 = a.allocate(base, 8, 8, &mut evicted).unwrap();
        let s1 = a.allocate(phase, 8, 8, &mut evicted).unwrap();
        let s2 = a.allocate(face, 8, 8, &mut evicted).unwrap();
        assert_ne!((s0.x, s0.y), (s1.x, s1.y));
        assert_ne!((s0.x, s0.y), (s2.x, s2.y));
    }

    /// 字重和斜体倾斜会改变光栅结果，因此必须作为键的一部分。
    ///
    ///
    /// `FAKE_ITALIC` 会使 swash 从同一字体 ID 生成**倾斜**的光栅结果，
    /// 因此同一字形的斜体与正体在键的其余部分完全相同。若键中不含倾斜标记，
    /// 两者将共享同一个图集矩形，后者会覆盖前者。
    ///
    #[test]
    fn weight_and_italic_are_part_of_the_key() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let upright = GlyphKey::styled(5, 16.0, 0, false, 1, 400, false);
        let italic = GlyphKey::styled(5, 16.0, 0, false, 1, 400, true);
        let bold = GlyphKey::styled(5, 16.0, 0, false, 1, 700, false);
        let s0 = a.allocate(upright, 8, 8, &mut evicted).unwrap();
        let s1 = a.allocate(italic, 8, 8, &mut evicted).unwrap();
        let s2 = a.allocate(bold, 8, 8, &mut evicted).unwrap();
        assert_ne!((s0.x, s0.y), (s1.x, s1.y), "italic must not share a slot");
        assert_ne!((s0.x, s0.y), (s2.x, s2.y), "bold must not share a slot");
    }

    /// 彩色图集也必须将亚像素相位纳入键中。
    ///
    /// 在不同亚像素相位下光栅化的距离场（或彩色 Emoji）是不同的图像。
    /// 遗漏相位曾导致两个相位共享同一矩形，第二次上传覆盖了第一次的纹素。
    ///
    ///
    #[test]
    fn the_colour_atlas_keys_on_the_phase() {
        let mut evicted = Vec::new();
        let mut atlas = GlyphAtlas::new(small());
        atlas.begin_frame(1);
        let p0 = GlyphKey::styled(5, 16.0, 0, true, 1, 400, false);
        let p1 = GlyphKey::styled(5, 16.0, 2, true, 1, 400, false);
        let s0 = atlas.allocate_color(p0, 12, 12, &mut evicted).unwrap();
        let s1 = atlas.allocate_color(p1, 12, 12, &mut evicted).unwrap();
        assert_ne!(
            (s0.x, s0.y),
            (s1.x, s1.y),
            "two phases must not share an atlas rectangle"
        );
    }

    /// 被淘汰的字形必须上报，以便调用方清理缓存条目：矩形归还空闲池后
    /// 会被分配给下一个字形。
    ///
    #[test]
    fn eviction_reports_the_evicted_key() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 1,
                padding: 0,
            },
            1,
        );
        a.begin_frame(1);
        let mut keys = Vec::new();
        for i in 0..16u16 {
            let key = GlyphKey::new(i, 16.0, 0, false, 1);
            assert!(a.allocate(key, 16, 16, &mut evicted).is_some());
            keys.push(key);
        }
        a.begin_frame(3);
        let fresh = GlyphKey::new(999, 16.0, 0, false, 1);
        assert!(
            a.allocate(fresh, 16, 16, &mut evicted).is_some(),
            "must evict"
        );
        assert_eq!(a.evictions(), 1);
        assert_eq!(evicted.len(), 1, "the evicted key must be reported");
        assert_eq!(evicted[0], keys[0], "the coldest glyph is evicted");
    }

    /// 失败的分配绝不能破坏已存活的字形。
    ///
    /// 为腾出空间而执行的淘汰具有破坏性：若重试依然失败，一个无关且完好的
    /// 字形就会白白丢失。
    #[test]
    fn a_failed_allocation_leaves_the_atlas_untouched() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 1,
                padding: 1,
            },
            1,
        );
        a.begin_frame(1);
        // 16 px 字形加上 1 px 边距：每条 64 px 架子可放 3 个，每页可放 3 条架子，
        // 因此 9 个字形恰好填满整页。
        for i in 0..9u16 {
            let key = GlyphKey::new(i, 16.0, 0, false, 1);
            assert!(a.allocate(key, 16, 16, &mut evicted).is_some());
        }
        let before = a.len();
        assert_eq!(before, 9);
        // 64 px 加上 1 px 边距比整页更宽，因此该请求永远无法满足：
        // 途中尝试的所有淘汰都必须全部回滚。
        //
        let impossible = GlyphKey::new(999, 16.0, 0, false, 1);
        assert!(a.allocate(impossible, 64, 16, &mut evicted).is_none());
        assert_eq!(
            a.len(),
            before,
            "the failed allocation must not destroy a live glyph"
        );
        assert!(evicted.is_empty(), "nothing was really evicted");
        assert_eq!(a.evictions(), 0);
    }

    /// 批量淘汰使大于所有冷槽位的新字形也能成功分配。
    ///
    /// 单次淘汰仅释放最冷字形（通常是小标点符号）的矩形，重试仍会失败，
    /// 这曾导致新字形从该帧中完全丢失。
    ///
    #[test]
    fn a_glyph_larger_than_every_cold_slot_still_fits() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 1,
                padding: 0,
            },
            1,
        );
        a.begin_frame(1);
        for i in 0..64u16 {
            assert!(
                a.allocate(GlyphKey::new(i, 8.0, 0, false, 1), 8, 8, &mut evicted)
                    .is_some(),
                "glyph {i}"
            );
        }
        a.begin_frame(2);
        let large = GlyphKey::new(999, 48.0, 0, false, 1);
        let slot = a
            .allocate(large, 48, 48, &mut evicted)
            .expect("the atlas must free enough room for a large glyph");
        assert!(slot.x + 48 <= 64 && slot.y + 48 <= 64);
        assert!(evicted.len() > 1, "one 8 px slot cannot hold a 48 px glyph");
        assert!(a.touch(&large).is_some());
    }

    #[test]
    fn sub_quarter_pixel_size_changes_share_a_slot() {
        let _a = Atlas::new(small(), 1);
        let k1 = GlyphKey::new(5, 16.01, 0, false, 1);
        let k2 = GlyphKey::new(5, 16.10, 0, false, 1);
        assert_eq!(k1, k2, "sizes must bucket to ¼ px");
        let k3 = GlyphKey::new(5, 16.4, 0, false, 1);
        assert_ne!(k1, k3);
    }

    #[test]
    fn dual_atlas_tracks_both_formats() {
        let mut evicted = Vec::new();
        let mut atlas = GlyphAtlas::new(small());
        atlas.begin_frame(1);
        assert!(
            atlas
                .allocate_coverage(GlyphKey::new(1, 16.0, 0, false, 1), 12, 12, &mut evicted)
                .is_some()
        );
        assert!(
            atlas
                .allocate_coverage(GlyphKey::new(1, 16.0, 1, false, 1), 12, 12, &mut evicted)
                .is_some()
        );
        assert!(
            atlas
                .allocate_color(GlyphKey::new(2, 16.0, 0, false, 1), 16, 16, &mut evicted)
                .is_some()
        );
        assert!(
            atlas
                .allocate_color(GlyphKey::new(3, 16.0, 0, true, 1), 32, 32, &mut evicted)
                .is_some()
        );
        assert_eq!(atlas.r8.len(), 2);
        assert_eq!(atlas.rgba.as_ref().map(|a| a.len()), Some(2));
        assert!(atlas.memory_bytes() > 0);
        assert!(atlas.layer_count() >= 1);
    }

    #[test]
    fn removing_a_glyph_frees_its_rectangle() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        let key = GlyphKey::new(3, 16.0, 0, false, 1);
        let slot = a.allocate(key, 32, 32, &mut evicted).unwrap();
        assert!(a.remove(&key).is_some());
        assert_eq!(a.len(), 0);
        let next = a
            .allocate(GlyphKey::new(4, 16.0, 0, false, 1), 32, 32, &mut evicted)
            .unwrap();
        assert_eq!((next.layer, next.x, next.y), (slot.layer, slot.x, slot.y));
    }

    #[test]
    fn occupancy_grows_with_allocations() {
        let mut evicted = Vec::new();
        let mut a = Atlas::new(small(), 1);
        for i in 0..8u16 {
            a.allocate(GlyphKey::new(i, 16.0, 0, false, 1), 40, 40, &mut evicted);
        }
        let occ = a.occupancy();
        assert!(occ > 0.05 && occ < 0.9, "occupancy {occ}");
    }

    #[test]
    fn packing_snapshot_exposes_r8_and_rgba_slots() {
        let mut evicted = Vec::new();
        let mut atlas = GlyphAtlas::new(small());
        atlas.set_base_layer(8);
        atlas.begin_frame(1);
        let k_r8 = GlyphKey::new(11, 16.0, 0, false, 2);
        let k_rgba = GlyphKey::new(22, 20.0, 1, true, 3);
        let s_r8 = atlas.allocate_coverage(k_r8, 12, 14, &mut evicted).unwrap();
        let s_rgba = atlas.allocate_color(k_rgba, 16, 16, &mut evicted).unwrap();

        let r8_items = atlas.packing_snapshot_r8(8 + s_r8.layer);
        assert_eq!(r8_items.len(), 1);
        assert_eq!(r8_items[0].0, k_r8);
        assert_eq!(
            (
                r8_items[0].1.x,
                r8_items[0].1.y,
                r8_items[0].1.w,
                r8_items[0].1.h
            ),
            (s_r8.x, s_r8.y, 12, 14)
        );

        let rgba_items = atlas.packing_snapshot_rgba(8 + s_rgba.layer);
        assert_eq!(rgba_items.len(), 1);
        assert_eq!(rgba_items[0].0, k_rgba);
        assert_eq!((rgba_items[0].1.x, rgba_items[0].1.y), (s_rgba.x, s_rgba.y));
        assert!(atlas.packing_snapshot_r8(99).is_empty());
        // 小于 base_layer 的全局层索引绝不能 saturating_sub 成 local_layer == 0 而越界混叠。
        assert!(atlas.packing_snapshot_r8(0).is_empty());
        assert!(atlas.packing_snapshot_r8(7).is_empty());
        assert!(atlas.packing_snapshot_rgba(0).is_empty());
        assert!(atlas.packing_snapshot_rgba(7).is_empty());
    }

    /// 默认 `AtlasConfig` 采用 1 px 槽位边距（ADR-0120）：配合 `GlyphCache` 的
    /// 2 px 字形四周透明边距，相邻墨迹总间距仍达 5 px、UV 间隙 1 px，零渗色且提升小字号密度。
    #[test]
    fn default_atlas_config_uses_1px_slot_padding() {
        let cfg = AtlasConfig::default();
        assert_eq!(
            cfg.padding, 1,
            "default slot padding must be tightened to 1 px per ADR-0120"
        );
        let mut evicted = Vec::new();
        let mut atlas = Atlas::new(cfg, 1);
        let s0 = atlas
            .allocate(GlyphKey::new(1, 14.0, 0, false, 1), 18, 18, &mut evicted)
            .expect("first slot");
        let s1 = atlas
            .allocate(GlyphKey::new(2, 14.0, 0, false, 1), 18, 18, &mut evicted)
            .expect("second slot");
        assert_eq!(s0.layer, s1.layer);
        assert_eq!(s0.y, s1.y);
        assert_eq!(
            s1.x,
            s0.x + s0.w + 1,
            "adjacent slots must have exactly 1 px UV gap"
        );
    }

    #[test]
    fn atlas_clear_releases_heap_capacity() {
        let mut evicted = Vec::new();
        let mut atlas = Atlas::new(AtlasConfig::default(), 1);
        for id in 0..64u16 {
            let _ = atlas.allocate(GlyphKey::new(id, 14.0, 0, false, 1), 16, 16, &mut evicted);
        }
        assert!(atlas.pages.capacity() > 0);
        assert!(atlas.slots.capacity() > 0);

        atlas.clear();

        assert_eq!(atlas.pages.len(), 0);
        assert_eq!(atlas.pages.capacity(), 0);
        assert_eq!(atlas.slots.len(), 0);
        assert_eq!(atlas.slots.capacity(), 0);
        assert_eq!(atlas.free.len(), 0);
        assert_eq!(atlas.free.capacity(), 0);
    }

    #[test]
    fn incremental_coalesce_merges_removed_neighbors_for_larger_slot() {
        let mut evicted = Vec::new();
        let mut atlas = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 1,
                padding: 0,
            },
            1,
        );
        let k0 = GlyphKey::new(1, 16.0, 0, false, 1);
        let k1 = GlyphKey::new(2, 16.0, 0, false, 1);
        let s0 = atlas.allocate(k0, 16, 16, &mut evicted).expect("s0");
        let s1 = atlas.allocate(k1, 16, 16, &mut evicted).expect("s1");
        assert_eq!((s0.x, s0.y), (0, 0));
        assert_eq!((s1.x, s1.y), (16, 0));

        assert!(atlas.remove(&k0).is_some());
        assert!(atlas.remove(&k1).is_some());
        // 两个相邻 16x16 空洞应合并为一个 32x16 空闲矩形。
        assert_eq!(atlas.free.len(), 1);
        assert_eq!(
            (
                atlas.free[0].x,
                atlas.free[0].y,
                atlas.free[0].w,
                atlas.free[0].h
            ),
            (0, 0, 32, 16)
        );

        let wide = atlas
            .allocate(GlyphKey::new(3, 16.0, 0, false, 1), 32, 16, &mut evicted)
            .expect("wide slot should reuse merged hole");
        assert_eq!((wide.x, wide.y, wide.w, wide.h), (0, 0, 32, 16));
    }

    #[test]
    fn reset_coldest_page_evicts_only_coldest_layer() {
        let mut evicted = Vec::new();
        let mut atlas = Atlas::new(
            AtlasConfig {
                page_size: 64,
                max_layers: 2,
                padding: 0,
            },
            1,
        );
        // 第 0 层在 frame 1 填满 16 个 16x16 字形（较冷）。
        atlas.begin_frame(1);
        let mut layer0_keys = Vec::new();
        for i in 0..16u16 {
            let k = GlyphKey::new(i, 16.0, 0, false, 1);
            let s = atlas.allocate(k, 16, 16, &mut evicted).expect("layer 0");
            assert_eq!(s.layer, 0);
            layer0_keys.push(k);
        }
        // 第 1 层在 frame 10 填满 16 个 16x16 字形（较热）。
        atlas.begin_frame(10);
        let mut layer1_keys = Vec::new();
        for i in 16..32u16 {
            let k = GlyphKey::new(i, 16.0, 0, false, 1);
            let s = atlas.allocate(k, 16, 16, &mut evicted).expect("layer 1");
            assert_eq!(s.layer, 1);
            layer1_keys.push(k);
        }
        // 分配一个 64x64 大字形：超过单条淘汰上限，触发整页重置，应清空第 0 层并保留第 1 层。
        atlas.begin_frame(20);
        let big = GlyphKey::new(999, 64.0, 0, false, 1);
        let slot = atlas
            .allocate(big, 64, 64, &mut evicted)
            .expect("coldest page reset must accommodate full-page glyph");
        assert_eq!(slot.layer, 0);
        assert!(layer0_keys.iter().all(|k| atlas.touch(k).is_none()));
        assert!(layer1_keys.iter().all(|k| atlas.touch(k).is_some()));
    }
}
