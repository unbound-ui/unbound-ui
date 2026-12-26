use rustc_hash::FxHashMap;

pub const ICON_ATLAS_PAGE_SIZE_TIERS: [u32; 3] = [512, 1024, 2048];
pub const ICON_ATLAS_INITIAL_PAGE_SIZE: u32 = ICON_ATLAS_PAGE_SIZE_TIERS[0];
pub const ICON_ATLAS_MAX_PAGE_SIZE: u32 = ICON_ATLAS_PAGE_SIZE_TIERS[2];
pub const ICON_ATLAS_PAGE_SIZE: u32 = ICON_ATLAS_MAX_PAGE_SIZE;

#[must_use]
pub const fn next_icon_page_size_tier(current: u32) -> Option<u32> {
    if current < ICON_ATLAS_PAGE_SIZE_TIERS[0] {
        Some(ICON_ATLAS_PAGE_SIZE_TIERS[0])
    } else if current < ICON_ATLAS_PAGE_SIZE_TIERS[1] {
        Some(ICON_ATLAS_PAGE_SIZE_TIERS[1])
    } else if current < ICON_ATLAS_PAGE_SIZE_TIERS[2] {
        Some(ICON_ATLAS_PAGE_SIZE_TIERS[2])
    } else {
        None
    }
}

#[must_use]
pub const fn icon_uv_rect_for_page_size(
    content_x: u32,
    content_y: u32,
    phys_w: u16,
    phys_h: u16,
    page_size: u32,
) -> [f32; 4] {
    if page_size == 0 {
        return [0.0; 4];
    }
    let inv = 1.0 / page_size as f32;
    [
        content_x as f32 * inv,
        content_y as f32 * inv,
        content_x.saturating_add(phys_w as u32) as f32 * inv,
        content_y.saturating_add(phys_h as u32) as f32 * inv,
    ]
}

pub const ICON_R8_BASE_LAYER: u32 = 56;
pub const ICON_R8_MAX_PAGES: u32 = 8;

pub const ICON_RGBA8_BASE_LAYER: u32 = 40;
pub const ICON_RGBA8_MAX_PAGES: u32 = 8;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconRasterMode {
    Monochrome,
    DuotoneLayer(u8),
    Multicolor,
}

impl IconRasterMode {
    #[inline]
    const fn hash_tag(self) -> [u8; 2] {
        match self {
            Self::Monochrome => [0, 0],
            Self::DuotoneLayer(layer) => [1, layer],
            Self::Multicolor => [2, 0],
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconCacheKey {
    pub source_hash: u64,
    pub phys_w: u16,
    pub phys_h: u16,
    pub mode: IconRasterMode,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconContentKey {
    pub hash_128: u128,
    pub width: u16,
    pub height: u16,
    pub mode: IconRasterMode,
}

impl IconContentKey {
    #[must_use]
    pub fn from_pixels(width: u16, height: u16, mode: IconRasterMode, pixel_bytes: &[u8]) -> Self {
        Self {
            hash_128: hash_icon_content_128(width, height, mode, pixel_bytes),
            width,
            height,
            mode,
        }
    }
}

const MURMUR3_C1: u64 = 0x87c3_7b91_1142_53d5;
const MURMUR3_C2: u64 = 0x4cf5_ad43_2745_937f;
const ICON_CONTENT_HASH_SEED_LO: u64 = 0x4943_4f4e_434f_4e54;
const ICON_CONTENT_HASH_SEED_HI: u64 = 0x554e_424f_554e_4431;

#[inline]
const fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

#[inline]
fn murmur3_mix_block(h1: &mut u64, h2: &mut u64, k1: u64, k2: u64) {
    let mut k1 = k1.wrapping_mul(MURMUR3_C1);
    k1 = k1.rotate_left(31);
    k1 = k1.wrapping_mul(MURMUR3_C2);
    *h1 ^= k1;
    *h1 = h1.rotate_left(27);
    *h1 = h1.wrapping_add(*h2);
    *h1 = h1.wrapping_mul(5).wrapping_add(0x52dc_e729);

    let mut k2 = k2.wrapping_mul(MURMUR3_C2);
    k2 = k2.rotate_left(33);
    k2 = k2.wrapping_mul(MURMUR3_C1);
    *h2 ^= k2;
    *h2 = h2.rotate_left(31);
    *h2 = h2.wrapping_add(*h1);
    *h2 = h2.wrapping_mul(5).wrapping_add(0x3849_5ab5);
}

#[must_use]
pub fn hash_icon_content_128(
    width: u16,
    height: u16,
    mode: IconRasterMode,
    pixel_bytes: &[u8],
) -> u128 {
    let mut h1 = ICON_CONTENT_HASH_SEED_LO;
    let mut h2 = ICON_CONTENT_HASH_SEED_HI;

    let mode_tag = mode.hash_tag();
    let header_lo = u64::from_le_bytes([
        (width & 0xFF) as u8,
        (width >> 8) as u8,
        (height & 0xFF) as u8,
        (height >> 8) as u8,
        mode_tag[0],
        mode_tag[1],
        0x49,
        0x43,
    ]);
    let header_hi = pixel_bytes.len() as u64;
    murmur3_mix_block(&mut h1, &mut h2, header_lo, header_hi);

    let mut chunks = pixel_bytes.chunks_exact(16);
    for chunk in &mut chunks {
        let k1 = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let k2 = u64::from_le_bytes([
            chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14], chunk[15],
        ]);
        murmur3_mix_block(&mut h1, &mut h2, k1, k2);
    }

    let tail = chunks.remainder();
    if !tail.is_empty() {
        let mut k1 = 0u64;
        let mut k2 = 0u64;
        for (idx, &byte) in tail.iter().enumerate() {
            if idx < 8 {
                k1 |= u64::from(byte) << (idx * 8);
            } else {
                k2 |= u64::from(byte) << ((idx - 8) * 8);
            }
        }
        if tail.len() > 8 {
            k2 = k2.wrapping_mul(MURMUR3_C2);
            k2 = k2.rotate_left(33);
            k2 = k2.wrapping_mul(MURMUR3_C1);
            h2 ^= k2;
        }
        k1 = k1.wrapping_mul(MURMUR3_C1);
        k1 = k1.rotate_left(31);
        k1 = k1.wrapping_mul(MURMUR3_C2);
        h1 ^= k1;
    }

    let total_len = (pixel_bytes.len() as u64).wrapping_add(16);
    h1 ^= total_len;
    h2 ^= total_len;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);

    (u128::from(h2) << 64) | u128::from(h1)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconAtlasFormat {
    R8,
    Rgba8,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconAtlasSlot {
    pub layer: u32,
    pub uv_rect: [f32; 4],
    pub phys_w: u16,
    pub phys_h: u16,
    pub format: IconAtlasFormat,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconAtlasUpload {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub format: IconAtlasFormat,
    pub data: Vec<u8>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct IconAtlasStats {
    pub r8_entries: usize,
    pub rgba8_entries: usize,
    pub r8_physical_slots: usize,
    pub rgba8_physical_slots: usize,
    pub r8_pages: usize,
    pub rgba8_pages: usize,
    pub cache_hits: u64,
    pub dedup_hits: u64,
    pub rasterizations: u64,
    pub gpu_uploads: u64,
    pub page_resets: u64,
}

impl IconAtlasStats {
    #[must_use]
    pub const fn physical_slots(&self) -> usize {
        self.r8_physical_slots + self.rgba8_physical_slots
    }

    #[must_use]
    pub const fn total_entries(&self) -> usize {
        self.r8_entries + self.rgba8_entries
    }

    #[must_use]
    pub fn dedup_ratio(&self) -> f64 {
        let total = self.dedup_hits.saturating_add(self.gpu_uploads);
        if total == 0 {
            0.0
        } else {
            self.dedup_hits as f64 / total as f64
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconAtlasPackingItem {
    pub key: IconCacheKey,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub phys_w: u16,
    pub phys_h: u16,
    pub uv_rect: [f32; 4],
    pub format: IconAtlasFormat,
}

#[derive(Clone, Debug)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Clone, Debug)]
struct AtlasPage {
    layer: u32,
    page_size: u32,
    shelves: Vec<Shelf>,
    free_slots: Vec<FreeRect>,
    cursor_y: u32,
    live_slots: usize,
    last_used_frame: u64,
}

impl AtlasPage {
    fn new(layer: u32, frame: u64, initial_page_size: u32) -> Self {
        Self {
            layer,
            page_size: initial_page_size.clamp(1, ICON_ATLAS_MAX_PAGE_SIZE),
            shelves: Vec::new(),
            free_slots: Vec::new(),
            cursor_y: 0,
            live_slots: 0,
            last_used_frame: frame,
        }
    }

    fn reset(&mut self, frame: u64, initial_page_size: u32) {
        self.page_size = initial_page_size.clamp(1, ICON_ATLAS_MAX_PAGE_SIZE);
        self.shelves.clear();
        self.free_slots.clear();
        self.cursor_y = 0;
        self.live_slots = 0;
        self.last_used_frame = frame;
    }

    fn alloc(&mut self, w: u32, h: u32, frame: u64) -> Option<(u32, u32)> {
        let mut best_free_idx: Option<usize> = None;
        let mut best_free_waste = u64::MAX;
        let req_area = u64::from(w) * u64::from(h);
        for (idx, rect) in self.free_slots.iter().enumerate() {
            if rect.width >= w && rect.height >= h {
                let waste = u64::from(rect.width) * u64::from(rect.height) - req_area;
                if waste < best_free_waste {
                    best_free_waste = waste;
                    best_free_idx = Some(idx);
                    if waste == 0 {
                        break;
                    }
                }
            }
        }
        if let Some(idx) = best_free_idx {
            let rect = self.free_slots.swap_remove(idx);
            let rem_w = rect.width - w;
            let rem_h = rect.height - h;
            if rem_w > 0 {
                self.free_slots.push(FreeRect {
                    x: rect.x + w,
                    y: rect.y,
                    width: rem_w,
                    height: h,
                });
            }
            if rem_h > 0 {
                self.free_slots.push(FreeRect {
                    x: rect.x,
                    y: rect.y + h,
                    width: rect.width,
                    height: rem_h,
                });
            }
            self.live_slots += 1;
            self.last_used_frame = frame;
            return Some((rect.x, rect.y));
        }

        let mut best_idx: Option<usize> = None;
        let mut best_waste = u32::MAX;
        for (i, shelf) in self.shelves.iter().enumerate() {
            if h <= shelf.height
                && shelf
                    .cursor_x
                    .checked_add(w)
                    .is_some_and(|end| end <= self.page_size)
            {
                let waste = shelf.height - h;
                if waste <= 16 && waste < best_waste {
                    best_waste = waste;
                    best_idx = Some(i);
                    if waste == 0 {
                        break;
                    }
                }
            }
        }
        if let Some(idx) = best_idx {
            let shelf = &mut self.shelves[idx];
            let x = shelf.cursor_x;
            let y = shelf.y;
            shelf.cursor_x += w;
            self.live_slots += 1;
            self.last_used_frame = frame;
            return Some((x, y));
        }

        if w <= self.page_size
            && self
                .cursor_y
                .checked_add(h)
                .is_some_and(|end| end <= self.page_size)
        {
            let y = self.cursor_y;
            self.cursor_y += h;
            self.shelves.push(Shelf {
                y,
                height: h,
                cursor_x: w,
            });
            self.live_slots += 1;
            self.last_used_frame = frame;
            return Some((0, y));
        }

        None
    }

    fn free_slot(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.live_slots = self.live_slots.saturating_sub(1);
        if self.live_slots == 0 {
            self.shelves.clear();
            self.free_slots.clear();
            self.cursor_y = 0;
        } else {
            self.free_slots.push(FreeRect {
                x,
                y,
                width,
                height,
            });
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct ContentSlotEntry {
    slot: IconAtlasSlot,
    representative_key: IconCacheKey,
    page_idx: usize,
    alloc_x: u32,
    alloc_y: u32,
    alloc_w: u32,
    alloc_h: u32,
    ref_count: usize,
    last_used_frame: u64,
}

enum InsertOutcome {
    DedupReused(IconAtlasSlot),
    AllocatedNew(IconAtlasSlot),
}

struct AtlasBank {
    format: IconAtlasFormat,
    base_layer: u32,
    max_pages: u32,
    initial_page_size: u32,
    pages: Vec<AtlasPage>,
    request_to_content: FxHashMap<IconCacheKey, IconContentKey>,
    content_slots: FxHashMap<IconContentKey, ContentSlotEntry>,
    page_resets: u64,
}

impl AtlasBank {
    fn with_initial_page_size(
        format: IconAtlasFormat,
        base_layer: u32,
        max_pages: u32,
        initial_page_size: u32,
    ) -> Self {
        Self {
            format,
            base_layer,
            max_pages,
            initial_page_size: initial_page_size.clamp(1, ICON_ATLAS_MAX_PAGE_SIZE),
            pages: Vec::new(),
            request_to_content: FxHashMap::default(),
            content_slots: FxHashMap::default(),
            page_resets: 0,
        }
    }

    fn recompute_uvs_for_page(&mut self, page_idx: usize, page_size: u32) {
        for entry in self.content_slots.values_mut() {
            if entry.page_idx == page_idx {
                entry.slot.uv_rect = icon_uv_rect_for_page_size(
                    entry.alloc_x + 1,
                    entry.alloc_y + 1,
                    entry.slot.phys_w,
                    entry.slot.phys_h,
                    page_size,
                );
            }
        }
    }

    fn page_size_for_layer(&self, layer: u32) -> Option<u32> {
        self.pages
            .iter()
            .find(|page| page.layer == layer)
            .map(|page| page.page_size)
    }

    fn sync_page_size(&mut self, layer: u32, page_size: u32) -> bool {
        let clamped = page_size.clamp(1, ICON_ATLAS_MAX_PAGE_SIZE);
        let Some((page_idx, old_size)) = self
            .pages
            .iter()
            .enumerate()
            .find(|(_, page)| page.layer == layer)
            .map(|(idx, page)| (idx, page.page_size))
        else {
            return false;
        };
        if clamped <= old_size {
            return false;
        }
        self.pages[page_idx].page_size = clamped;
        self.recompute_uvs_for_page(page_idx, clamped);
        true
    }

    fn get(&mut self, key: IconCacheKey, frame: u64) -> Option<IconAtlasSlot> {
        let content_key = *self.request_to_content.get(&key)?;
        let entry = self.content_slots.get_mut(&content_key)?;
        entry.last_used_frame = frame;
        if let Some(page) = self.pages.get_mut(entry.page_idx) {
            page.last_used_frame = frame;
        }
        Some(entry.slot)
    }

    fn is_valid_key(key: IconCacheKey) -> bool {
        if key.phys_w == 0 || key.phys_h == 0 {
            return false;
        }
        let alloc_w = u32::from(key.phys_w) + 2;
        let alloc_h = u32::from(key.phys_h) + 2;
        alloc_w <= ICON_ATLAS_MAX_PAGE_SIZE && alloc_h <= ICON_ATLAS_MAX_PAGE_SIZE
    }

    fn insert(
        &mut self,
        key: IconCacheKey,
        padded_bytes: Vec<u8>,
        frame: u64,
        uploads: &mut Vec<IconAtlasUpload>,
    ) -> Option<InsertOutcome> {
        if !Self::is_valid_key(key) {
            return None;
        }
        let alloc_w = u32::from(key.phys_w) + 2;
        let alloc_h = u32::from(key.phys_h) + 2;
        let bpp = match self.format {
            IconAtlasFormat::R8 => 1usize,
            IconAtlasFormat::Rgba8 => 4usize,
        };
        let expected_len = (alloc_w as usize)
            .checked_mul(alloc_h as usize)
            .and_then(|n| n.checked_mul(bpp))?;
        if padded_bytes.len() != expected_len {
            return None;
        }

        let content_key =
            IconContentKey::from_pixels(key.phys_w, key.phys_h, key.mode, &padded_bytes);
        if let Some(&old_content_key) = self.request_to_content.get(&key) {
            if old_content_key == content_key {
                if let Some(existing) = self.content_slots.get_mut(&content_key) {
                    existing.last_used_frame = frame;
                    if let Some(page) = self.pages.get_mut(existing.page_idx) {
                        page.last_used_frame = frame;
                    }
                    return Some(InsertOutcome::DedupReused(existing.slot));
                }
            } else {
                let _ = self.release(key);
            }
        }
        if let Some(existing) = self.content_slots.get_mut(&content_key) {
            existing.ref_count += 1;
            existing.last_used_frame = frame;
            if let Some(page) = self.pages.get_mut(existing.page_idx) {
                page.last_used_frame = frame;
            }
            let slot = existing.slot;
            self.request_to_content.insert(key, content_key);
            return Some(InsertOutcome::DedupReused(slot));
        }

        for (page_idx, page) in self.pages.iter_mut().enumerate() {
            if let Some((x, y)) = page.alloc(alloc_w, alloc_h, frame) {
                let slot = self.commit_slot(
                    key,
                    content_key,
                    page_idx,
                    x,
                    y,
                    alloc_w,
                    alloc_h,
                    padded_bytes,
                    frame,
                    uploads,
                );
                return Some(InsertOutcome::AllocatedNew(slot));
            }
        }

        for page_idx in 0..self.pages.len() {
            let mut next_tier = next_icon_page_size_tier(self.pages[page_idx].page_size);
            while let Some(new_size) = next_tier {
                self.pages[page_idx].page_size = new_size;
                if let Some((x, y)) = self.pages[page_idx].alloc(alloc_w, alloc_h, frame) {
                    self.recompute_uvs_for_page(page_idx, new_size);
                    let slot = self.commit_slot(
                        key,
                        content_key,
                        page_idx,
                        x,
                        y,
                        alloc_w,
                        alloc_h,
                        padded_bytes,
                        frame,
                        uploads,
                    );
                    return Some(InsertOutcome::AllocatedNew(slot));
                }
                next_tier = next_icon_page_size_tier(new_size);
            }
        }

        if (self.pages.len() as u32) < self.max_pages {
            let layer = self.base_layer + self.pages.len() as u32;
            let mut page = AtlasPage::new(layer, frame, self.initial_page_size);
            let mut placed = page.alloc(alloc_w, alloc_h, frame);
            while placed.is_none() {
                let Some(next_size) = next_icon_page_size_tier(page.page_size) else {
                    break;
                };
                page.page_size = next_size;
                placed = page.alloc(alloc_w, alloc_h, frame);
            }
            if let Some((x, y)) = placed {
                let page_idx = self.pages.len();
                self.pages.push(page);
                let slot = self.commit_slot(
                    key,
                    content_key,
                    page_idx,
                    x,
                    y,
                    alloc_w,
                    alloc_h,
                    padded_bytes,
                    frame,
                    uploads,
                );
                return Some(InsertOutcome::AllocatedNew(slot));
            }
        }

        let coldest_idx = self
            .pages
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| p.last_used_frame)
            .map(|(i, _)| i)?;
        self.content_slots.retain(|_, e| e.page_idx != coldest_idx);
        self.request_to_content
            .retain(|_, ck| self.content_slots.contains_key(ck));
        self.pages[coldest_idx].reset(frame, self.initial_page_size);
        self.page_resets += 1;
        let mut placed = self.pages[coldest_idx].alloc(alloc_w, alloc_h, frame);
        while placed.is_none() {
            let Some(next_size) = next_icon_page_size_tier(self.pages[coldest_idx].page_size)
            else {
                break;
            };
            self.pages[coldest_idx].page_size = next_size;
            placed = self.pages[coldest_idx].alloc(alloc_w, alloc_h, frame);
        }
        let (x, y) = placed?;
        let slot = self.commit_slot(
            key,
            content_key,
            coldest_idx,
            x,
            y,
            alloc_w,
            alloc_h,
            padded_bytes,
            frame,
            uploads,
        );
        Some(InsertOutcome::AllocatedNew(slot))
    }

    #[expect(clippy::too_many_arguments)]
    fn commit_slot(
        &mut self,
        key: IconCacheKey,
        content_key: IconContentKey,
        page_idx: usize,
        x: u32,
        y: u32,
        alloc_w: u32,
        alloc_h: u32,
        padded_bytes: Vec<u8>,
        frame: u64,
        uploads: &mut Vec<IconAtlasUpload>,
    ) -> IconAtlasSlot {
        let layer = self.pages[page_idx].layer;
        let page_size = self.pages[page_idx].page_size;
        let uv_rect = icon_uv_rect_for_page_size(x + 1, y + 1, key.phys_w, key.phys_h, page_size);

        let slot = IconAtlasSlot {
            layer,
            uv_rect,
            phys_w: key.phys_w,
            phys_h: key.phys_h,
            format: self.format,
        };
        self.content_slots.insert(
            content_key,
            ContentSlotEntry {
                slot,
                representative_key: key,
                page_idx,
                alloc_x: x,
                alloc_y: y,
                alloc_w,
                alloc_h,
                ref_count: 1,
                last_used_frame: frame,
            },
        );
        self.request_to_content.insert(key, content_key);
        uploads.push(IconAtlasUpload {
            layer,
            x,
            y,
            width: alloc_w,
            height: alloc_h,
            format: self.format,
            data: padded_bytes,
        });
        slot
    }

    fn release(&mut self, key: IconCacheKey) -> bool {
        let Some(content_key) = self.request_to_content.remove(&key) else {
            return false;
        };
        let mut recycle_info: Option<(usize, u32, u32, u32, u32)> = None;
        let mut need_rebind_rep = false;
        if let Some(entry) = self.content_slots.get_mut(&content_key) {
            entry.ref_count = entry.ref_count.saturating_sub(1);
            if entry.ref_count == 0 {
                recycle_info = Some((
                    entry.page_idx,
                    entry.alloc_x,
                    entry.alloc_y,
                    entry.alloc_w,
                    entry.alloc_h,
                ));
            } else if entry.representative_key == key {
                need_rebind_rep = true;
            }
        }
        if let Some((page_idx, x, y, w, h)) = recycle_info {
            self.content_slots.remove(&content_key);
            if let Some(page) = self.pages.get_mut(page_idx) {
                page.free_slot(x, y, w, h);
            }
        } else if need_rebind_rep
            && let Some((&next_key, _)) = self
                .request_to_content
                .iter()
                .find(|(_, ck)| **ck == content_key)
            && let Some(entry) = self.content_slots.get_mut(&content_key)
        {
            entry.representative_key = next_key;
        }
        true
    }

    fn content_key_for(&self, key: IconCacheKey) -> Option<IconContentKey> {
        self.request_to_content.get(&key).copied()
    }

    fn ref_count_for_content(&self, content_key: IconContentKey) -> usize {
        self.content_slots
            .get(&content_key)
            .map_or(0, |entry| entry.ref_count)
    }

    fn packing_snapshot(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        let mut items: Vec<IconAtlasPackingItem> = self
            .content_slots
            .values()
            .filter(|entry| entry.slot.layer == layer)
            .map(|entry| IconAtlasPackingItem {
                key: entry.representative_key,
                layer,
                x: entry.alloc_x + 1,
                y: entry.alloc_y + 1,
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
        self.request_to_content.clear();
        self.content_slots.clear();
    }
}

pub struct IconAtlas {
    r8: AtlasBank,
    rgba8: AtlasBank,
    pending_uploads: Vec<IconAtlasUpload>,
    current_frame: u64,
    cache_hits: u64,
    dedup_hits: u64,
    rasterizations: u64,
    gpu_uploads: u64,
}

impl Default for IconAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl IconAtlas {
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_initial_page_size(ICON_ATLAS_INITIAL_PAGE_SIZE)
    }

    #[must_use]
    pub fn new_with_initial_page_size(initial_page_size: u32) -> Self {
        Self {
            r8: AtlasBank::with_initial_page_size(
                IconAtlasFormat::R8,
                ICON_R8_BASE_LAYER,
                ICON_R8_MAX_PAGES,
                initial_page_size,
            ),
            rgba8: AtlasBank::with_initial_page_size(
                IconAtlasFormat::Rgba8,
                ICON_RGBA8_BASE_LAYER,
                ICON_RGBA8_MAX_PAGES,
                initial_page_size,
            ),
            pending_uploads: Vec::new(),
            current_frame: 0,
            cache_hits: 0,
            dedup_hits: 0,
            rasterizations: 0,
            gpu_uploads: 0,
        }
    }

    #[must_use]
    pub fn page_size_r8(&self, layer: u32) -> Option<u32> {
        self.r8.page_size_for_layer(layer)
    }

    #[must_use]
    pub fn page_size_rgba8(&self, layer: u32) -> Option<u32> {
        self.rgba8.page_size_for_layer(layer)
    }

    pub fn sync_page_size(&mut self, format: IconAtlasFormat, layer: u32, page_size: u32) -> bool {
        match format {
            IconAtlasFormat::R8 => self.r8.sync_page_size(layer, page_size),
            IconAtlasFormat::Rgba8 => self.rgba8.sync_page_size(layer, page_size),
        }
    }

    pub fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
    }

    pub fn get_or_insert_r8<F>(&mut self, key: IconCacheKey, rasterize: F) -> Option<IconAtlasSlot>
    where
        F: FnOnce() -> Option<Vec<u8>>,
    {
        if !AtlasBank::is_valid_key(key) {
            return None;
        }
        if let Some(slot) = self.r8.get(key, self.current_frame) {
            self.cache_hits += 1;
            return Some(slot);
        }
        let data = rasterize()?;
        match self
            .r8
            .insert(key, data, self.current_frame, &mut self.pending_uploads)?
        {
            InsertOutcome::DedupReused(slot) => {
                self.dedup_hits += 1;
                Some(slot)
            }
            InsertOutcome::AllocatedNew(slot) => {
                self.rasterizations += 1;
                self.gpu_uploads += 1;
                Some(slot)
            }
        }
    }

    pub fn get_or_insert_rgba8<F>(
        &mut self,
        key: IconCacheKey,
        rasterize: F,
    ) -> Option<IconAtlasSlot>
    where
        F: FnOnce() -> Option<Vec<u8>>,
    {
        if !AtlasBank::is_valid_key(key) {
            return None;
        }
        if let Some(slot) = self.rgba8.get(key, self.current_frame) {
            self.cache_hits += 1;
            return Some(slot);
        }
        let data = rasterize()?;
        match self
            .rgba8
            .insert(key, data, self.current_frame, &mut self.pending_uploads)?
        {
            InsertOutcome::DedupReused(slot) => {
                self.dedup_hits += 1;
                Some(slot)
            }
            InsertOutcome::AllocatedNew(slot) => {
                self.rasterizations += 1;
                self.gpu_uploads += 1;
                Some(slot)
            }
        }
    }

    pub fn release_r8(&mut self, key: IconCacheKey) -> bool {
        self.r8.release(key)
    }

    pub fn release_rgba8(&mut self, key: IconCacheKey) -> bool {
        self.rgba8.release(key)
    }

    pub fn release(&mut self, key: IconCacheKey) -> bool {
        match key.mode {
            IconRasterMode::Multicolor => self.release_rgba8(key),
            IconRasterMode::Monochrome | IconRasterMode::DuotoneLayer(_) => self.release_r8(key),
        }
    }

    #[must_use]
    pub fn lookup_content_key(&self, key: IconCacheKey) -> Option<IconContentKey> {
        match key.mode {
            IconRasterMode::Multicolor => self.rgba8.content_key_for(key),
            IconRasterMode::Monochrome | IconRasterMode::DuotoneLayer(_) => {
                self.r8.content_key_for(key)
            }
        }
    }

    #[must_use]
    pub fn content_ref_count(&self, content_key: IconContentKey) -> usize {
        match content_key.mode {
            IconRasterMode::Multicolor => self.rgba8.ref_count_for_content(content_key),
            IconRasterMode::Monochrome | IconRasterMode::DuotoneLayer(_) => {
                self.r8.ref_count_for_content(content_key)
            }
        }
    }

    pub fn take_pending_uploads(&mut self) -> Vec<IconAtlasUpload> {
        std::mem::take(&mut self.pending_uploads)
    }

    #[must_use]
    pub fn has_pending_uploads(&self) -> bool {
        !self.pending_uploads.is_empty()
    }

    pub fn clear(&mut self) {
        self.r8.clear();
        self.rgba8.clear();
        self.pending_uploads.clear();
    }

    #[must_use]
    pub fn packing_snapshot_r8(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        self.r8.packing_snapshot(layer)
    }

    #[must_use]
    pub fn packing_snapshot_rgba8(&self, layer: u32) -> Vec<IconAtlasPackingItem> {
        self.rgba8.packing_snapshot(layer)
    }

    #[must_use]
    pub fn stats(&self) -> IconAtlasStats {
        IconAtlasStats {
            r8_entries: self.r8.request_to_content.len(),
            rgba8_entries: self.rgba8.request_to_content.len(),
            r8_physical_slots: self.r8.content_slots.len(),
            rgba8_physical_slots: self.rgba8.content_slots.len(),
            r8_pages: self.r8.pages.len(),
            rgba8_pages: self.rgba8.pages.len(),
            cache_hits: self.cache_hits,
            dedup_hits: self.dedup_hits,
            rasterizations: self.rasterizations,
            gpu_uploads: self.gpu_uploads,
            page_resets: self.r8.page_resets + self.rgba8.page_resets,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_rgba_padded(phys_w: u16, phys_h: u16, rgba: [u8; 4]) -> Vec<u8> {
        let count = (usize::from(phys_w) + 2) * (usize::from(phys_h) + 2);
        let mut buf = Vec::with_capacity(count * 4);
        for _ in 0..count {
            buf.extend_from_slice(&rgba);
        }
        buf
    }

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

    #[test]
    fn content_dedup_500_distinct_requests_share_one_physical_slot_and_upload() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let shared_pixels = make_solid_rgba_padded(32, 32, [0x22, 0x88, 0xEE, 0xFF]);

        let mut first_slot: Option<IconAtlasSlot> = None;
        for idx in 0..500u64 {
            let key = IconCacheKey {
                source_hash: 0x1000_0000 + idx,
                phys_w: 32,
                phys_h: 32,
                mode: IconRasterMode::Multicolor,
            };
            let slot = atlas
                .get_or_insert_rgba8(key, || Some(shared_pixels.clone()))
                .expect("dedup insert must succeed");
            if let Some(expected) = first_slot {
                assert_eq!(
                    slot, expected,
                    "request {idx} must reuse identical physical slot"
                );
            } else {
                first_slot = Some(slot);
            }
        }

        let stats = atlas.stats();
        assert_eq!(stats.rgba8_entries, 500);
        assert_eq!(stats.rgba8_physical_slots, 1);
        assert_eq!(stats.physical_slots(), 1);
        assert_eq!(stats.gpu_uploads, 1);
        assert_eq!(stats.dedup_hits, 499);
        assert_eq!(stats.page_resets, 0);
        assert!(
            stats.dedup_ratio() >= 0.99,
            "dedup ratio must be >= 0.99, got {}",
            stats.dedup_ratio()
        );
        assert_eq!(atlas.take_pending_uploads().len(), 1);

        let ck = atlas
            .lookup_content_key(IconCacheKey {
                source_hash: 0x1000_0000,
                phys_w: 32,
                phys_h: 32,
                mode: IconRasterMode::Multicolor,
            })
            .expect("content key must exist");
        assert_eq!(atlas.content_ref_count(ck), 500);
    }

    #[test]
    fn content_hash_prevents_collision_across_dimensions_and_modes() {
        let bytes = vec![0x7Au8; 18 * 34];
        let h_a = hash_icon_content_128(16, 32, IconRasterMode::Monochrome, &bytes);
        let h_b = hash_icon_content_128(32, 16, IconRasterMode::Monochrome, &bytes);
        let h_c = hash_icon_content_128(16, 32, IconRasterMode::DuotoneLayer(0), &bytes);
        let h_d = hash_icon_content_128(16, 32, IconRasterMode::DuotoneLayer(1), &bytes);
        let h_e = hash_icon_content_128(16, 32, IconRasterMode::Multicolor, &bytes);
        assert_ne!(h_a, h_b);
        assert_ne!(h_a, h_c);
        assert_ne!(h_c, h_d);
        assert_ne!(h_a, h_e);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let k_mono = IconCacheKey {
            source_hash: 1,
            phys_w: 16,
            phys_h: 32,
            mode: IconRasterMode::Monochrome,
        };
        let k_rot = IconCacheKey {
            source_hash: 2,
            phys_w: 32,
            phys_h: 16,
            mode: IconRasterMode::Monochrome,
        };
        let k_duo0 = IconCacheKey {
            source_hash: 3,
            phys_w: 16,
            phys_h: 32,
            mode: IconRasterMode::DuotoneLayer(0),
        };
        let k_duo1 = IconCacheKey {
            source_hash: 4,
            phys_w: 16,
            phys_h: 32,
            mode: IconRasterMode::DuotoneLayer(1),
        };

        let s_mono = atlas
            .get_or_insert_r8(k_mono, || Some(bytes.clone()))
            .unwrap();
        let s_rot = atlas
            .get_or_insert_r8(k_rot, || Some(bytes.clone()))
            .unwrap();
        let s_duo0 = atlas
            .get_or_insert_r8(k_duo0, || Some(bytes.clone()))
            .unwrap();
        let s_duo1 = atlas
            .get_or_insert_r8(k_duo1, || Some(bytes.clone()))
            .unwrap();

        assert_ne!(s_mono.uv_rect, s_rot.uv_rect);
        assert_ne!(s_mono.uv_rect, s_duo0.uv_rect);
        assert_ne!(s_duo0.uv_rect, s_duo1.uv_rect);
        let stats = atlas.stats();
        assert_eq!(stats.r8_physical_slots, 4);
        assert_eq!(stats.dedup_hits, 0);
        assert_eq!(stats.gpu_uploads, 4);
    }

    #[test]
    fn releasing_all_references_recycles_and_reuses_physical_slot() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let pixels_a = make_solid_rgba_padded(24, 24, [0xAA, 0x20, 0x30, 0xFF]);
        let pixels_b = make_solid_rgba_padded(24, 24, [0x10, 0xCC, 0x40, 0xFF]);
        let pixels_c = make_solid_rgba_padded(24, 24, [0xEE, 0xDD, 0x11, 0xFF]);

        let k1 = IconCacheKey {
            source_hash: 101,
            phys_w: 24,
            phys_h: 24,
            mode: IconRasterMode::Multicolor,
        };
        let k2 = IconCacheKey {
            source_hash: 102,
            phys_w: 24,
            phys_h: 24,
            mode: IconRasterMode::Multicolor,
        };
        let k_anchor = IconCacheKey {
            source_hash: 200,
            phys_w: 24,
            phys_h: 24,
            mode: IconRasterMode::Multicolor,
        };

        let slot_a1 = atlas
            .get_or_insert_rgba8(k1, || Some(pixels_a.clone()))
            .unwrap();
        let slot_a2 = atlas
            .get_or_insert_rgba8(k2, || Some(pixels_a.clone()))
            .unwrap();
        let _slot_anchor = atlas
            .get_or_insert_rgba8(k_anchor, || Some(pixels_b))
            .unwrap();
        assert_eq!(slot_a1, slot_a2);
        assert_eq!(atlas.stats().rgba8_physical_slots, 2);

        assert!(atlas.release(k1));
        assert!(!atlas.release(k1));
        assert_eq!(atlas.stats().rgba8_physical_slots, 2);
        assert_eq!(atlas.stats().rgba8_entries, 2);

        assert!(atlas.release(k2));
        assert_eq!(atlas.stats().rgba8_physical_slots, 1);
        assert_eq!(atlas.stats().rgba8_entries, 1);

        let k3 = IconCacheKey {
            source_hash: 303,
            phys_w: 24,
            phys_h: 24,
            mode: IconRasterMode::Multicolor,
        };
        let slot_c = atlas.get_or_insert_rgba8(k3, || Some(pixels_c)).unwrap();
        assert_eq!(slot_c.layer, slot_a1.layer);
        assert_eq!(slot_c.uv_rect, slot_a1.uv_rect);
        assert_eq!(atlas.stats().rgba8_physical_slots, 2);

        assert!(atlas.release(k_anchor));
        assert!(atlas.release(k3));
        assert_eq!(atlas.stats().rgba8_physical_slots, 0);
        assert_eq!(atlas.stats().rgba8_entries, 0);
    }

    #[test]
    fn icon_atlas_starts_at_512_grows_to_1024_and_2048_with_exact_uv_remap() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let k0 = IconCacheKey {
            source_hash: 1,
            phys_w: 500,
            phys_h: 500,
            mode: IconRasterMode::Monochrome,
        };
        let s0 = atlas
            .get_or_insert_r8(k0, || Some(vec![0xAA; 502 * 502]))
            .expect("first 500x500 icon fits on 512 page");
        assert_eq!(s0.layer, ICON_R8_BASE_LAYER);
        assert_eq!(atlas.page_size_r8(ICON_R8_BASE_LAYER), Some(512));
        assert_eq!(s0.uv_rect, icon_uv_rect_for_page_size(1, 1, 500, 500, 512));

        let k1 = IconCacheKey {
            source_hash: 2,
            phys_w: 500,
            phys_h: 500,
            mode: IconRasterMode::Monochrome,
        };
        let s1 = atlas
            .get_or_insert_r8(k1, || Some(vec![0xBB; 502 * 502]))
            .expect("second 500x500 icon grows page to 1024");
        assert_eq!(s1.layer, ICON_R8_BASE_LAYER);
        assert_eq!(atlas.page_size_r8(ICON_R8_BASE_LAYER), Some(1024));
        let s0_after_1024 = atlas
            .get_or_insert_r8(k0, || panic!("must hit cache"))
            .expect("k0 still cached");
        assert_eq!(
            s0_after_1024.uv_rect,
            icon_uv_rect_for_page_size(1, 1, 500, 500, 1024)
        );

        for idx in 3..=5u64 {
            let k = IconCacheKey {
                source_hash: idx,
                phys_w: 500,
                phys_h: 500,
                mode: IconRasterMode::Monochrome,
            };
            let s = atlas
                .get_or_insert_r8(k, || Some(vec![idx as u8; 502 * 502]))
                .expect("icon fits after growth");
            assert_eq!(s.layer, ICON_R8_BASE_LAYER);
        }
        assert_eq!(atlas.page_size_r8(ICON_R8_BASE_LAYER), Some(2048));
        let s0_after_2048 = atlas
            .get_or_insert_r8(k0, || panic!("must hit cache"))
            .expect("k0 still cached at 2048");
        assert_eq!(
            s0_after_2048.uv_rect,
            icon_uv_rect_for_page_size(1, 1, 500, 500, 2048)
        );
    }

    #[test]
    fn icon_atlas_sync_page_size_from_host_remaps_existing_uvs() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let k = IconCacheKey {
            source_hash: 99,
            phys_w: 16,
            phys_h: 16,
            mode: IconRasterMode::Multicolor,
        };
        let s = atlas
            .get_or_insert_rgba8(k, || Some(make_solid_rgba_padded(16, 16, [1, 2, 3, 255])))
            .expect("insert rgba icon");
        assert_eq!(atlas.page_size_rgba8(s.layer), Some(512));
        assert_eq!(s.uv_rect, icon_uv_rect_for_page_size(1, 1, 16, 16, 512));

        assert!(atlas.sync_page_size(IconAtlasFormat::Rgba8, s.layer, 1024));
        assert_eq!(atlas.page_size_rgba8(s.layer), Some(1024));
        let remapped = atlas
            .get_or_insert_rgba8(k, || panic!("must hit cache"))
            .expect("cached icon");
        assert_eq!(
            remapped.uv_rect,
            icon_uv_rect_for_page_size(1, 1, 16, 16, 1024)
        );
    }

    #[test]
    fn atlas_rejects_zero_and_oversized_keys_without_evicting_or_rasterizing() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let valid_key = IconCacheKey {
            source_hash: 7,
            phys_w: 16,
            phys_h: 16,
            mode: IconRasterMode::Monochrome,
        };
        assert!(
            atlas
                .get_or_insert_r8(valid_key, || Some(vec![0xFF; 18 * 18]))
                .is_some()
        );

        for bad_key in [
            IconCacheKey {
                source_hash: 10,
                phys_w: 0,
                phys_h: 16,
                mode: IconRasterMode::Monochrome,
            },
            IconCacheKey {
                source_hash: 11,
                phys_w: 16,
                phys_h: 0,
                mode: IconRasterMode::Monochrome,
            },
            IconCacheKey {
                source_hash: 12,
                phys_w: 2048,
                phys_h: 2048,
                mode: IconRasterMode::Monochrome,
            },
        ] {
            assert!(
                atlas
                    .get_or_insert_r8(bad_key, || panic!("invalid key must not invoke rasterize"))
                    .is_none()
            );
        }

        assert_eq!(atlas.stats().r8_entries, 1);
        assert_eq!(atlas.stats().page_resets, 0);
        assert!(
            atlas
                .get_or_insert_r8(valid_key, || panic!("valid key must still be cached"))
                .is_some()
        );
    }

    #[test]
    fn atlas_lru_reset_upgrades_page_tier_for_512px_icon() {
        let mut atlas = IconAtlas::new();
        let mut next_hash = 1u64;
        for frame in 1..=8u64 {
            atlas.begin_frame(frame);
            for _ in 0..9 {
                let k = IconCacheKey {
                    source_hash: next_hash,
                    phys_w: 512,
                    phys_h: 512,
                    mode: IconRasterMode::Monochrome,
                };
                let mut px = vec![0u8; 514 * 514];
                px[0] = (next_hash & 0xFF) as u8;
                px[1] = ((next_hash >> 8) & 0xFF) as u8;
                assert!(atlas.get_or_insert_r8(k, || Some(px)).is_some());
                next_hash += 1;
            }
        }
        assert_eq!(atlas.stats().r8_pages, ICON_R8_MAX_PAGES as usize);
        assert_eq!(atlas.stats().page_resets, 0);

        atlas.begin_frame(9);
        let overflow_key = IconCacheKey {
            source_hash: next_hash,
            phys_w: 512,
            phys_h: 512,
            mode: IconRasterMode::Monochrome,
        };
        let mut px = vec![0x77u8; 514 * 514];
        px[0] = 0xFE;
        let slot = atlas
            .get_or_insert_r8(overflow_key, || Some(px))
            .expect("512px icon must succeed after LRU page reset tier upgrade");
        assert_eq!(atlas.stats().page_resets, 1);
        assert_eq!(atlas.page_size_r8(slot.layer), Some(1024));
    }

    #[test]
    fn duplicate_key_insert_does_not_leak_content_slot_refcount() {
        let mut bank = AtlasBank::with_initial_page_size(
            IconAtlasFormat::R8,
            ICON_R8_BASE_LAYER,
            ICON_R8_MAX_PAGES,
            128,
        );
        let mut uploads = Vec::new();
        let key = IconCacheKey {
            source_hash: 0xDEAD_BEEF,
            phys_w: 8,
            phys_h: 8,
            mode: IconRasterMode::Monochrome,
        };
        let px_a = vec![0xAAu8; 10 * 10];
        let px_b = vec![0xBBu8; 10 * 10];

        assert!(bank.insert(key, px_a.clone(), 1, &mut uploads).is_some());
        let ck_a = bank.content_key_for(key).expect("content key A");
        assert_eq!(bank.ref_count_for_content(ck_a), 1);

        assert!(bank.insert(key, px_a, 2, &mut uploads).is_some());
        assert_eq!(bank.ref_count_for_content(ck_a), 1);

        assert!(bank.insert(key, px_b, 3, &mut uploads).is_some());
        let ck_b = bank.content_key_for(key).expect("content key B");
        assert_ne!(ck_a, ck_b);
        assert_eq!(bank.ref_count_for_content(ck_a), 0);
        assert_eq!(bank.ref_count_for_content(ck_b), 1);

        assert!(bank.release(key));
        assert_eq!(bank.ref_count_for_content(ck_b), 0);
        assert_eq!(bank.content_slots.len(), 0);
    }
}
