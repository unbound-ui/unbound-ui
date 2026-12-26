use rustc_hash::FxHashMap;

use crate::settings::PhaseMode;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphKey {
    pub glyph_id: u16,
    pub phase: u8,
    pub sdf: u8,
    pub size_q4: u16,
    pub face: u32,
    pub weight: u16,
    pub italic: u8,
    pub presentation: u8,
    pub palette_index: u16,
    pub cluster_hash: u64,
}

impl GlyphKey {
    #[must_use]
    pub fn new(glyph_id: u16, size: f32, phase: u8, sdf: bool, face: u64) -> Self {
        Self::styled(glyph_id, size, phase, sdf, face, 400, false)
    }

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

    #[must_use]
    pub fn with_cluster(mut self, cluster_hash: u64) -> Self {
        self.cluster_hash = cluster_hash;
        self
    }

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

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GlyphSlot {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub uv: [f32; 4],
    pub last_used: u64,
}

impl GlyphSlot {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.w > 0 && self.h > 0
    }
}

#[derive(Copy, Clone, Debug)]
pub struct AtlasConfig {
    pub page_size: u32,
    pub max_layers: u32,
    pub padding: u32,
}

impl Default for AtlasConfig {
    fn default() -> Self {
        Self {
            page_size: 512,
            max_layers: 8,
            padding: 1,
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct Shelf {
    y: u32,
    height: u32,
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
    next_y: u32,
}

#[derive(Debug)]
pub struct Atlas {
    config: AtlasConfig,
    pages: Vec<Page>,
    slots: FxHashMap<GlyphKey, GlyphSlot>,
    free: Vec<FreeRect>,
    clock: u64,
    evictions: u64,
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

    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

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

    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        u64::from(self.pages.len() as u32)
            * u64::from(self.config.page_size)
            * u64::from(self.config.page_size)
            * u64::from(self.bytes_per_texel)
    }

    pub fn touch(&mut self, key: &GlyphKey) -> Option<GlyphSlot> {
        let clock = self.clock;
        let slot = self.slots.get_mut(key)?;
        slot.last_used = clock;
        Some(*slot)
    }

    pub fn allocate(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        let pad = self.config.padding;
        let need_w = w.checked_add(pad)?;
        let need_h = h.checked_add(pad)?;
        if w == 0
            || h == 0
            || self.config.page_size == 0
            || self.config.max_layers == 0
            || need_w > self.config.page_size
            || need_h > self.config.page_size
        {
            return None;
        }
        if let Some(existing) = self.touch(&key) {
            return Some(existing);
        }

        if let Some(slot) = self.try_place(need_w, need_h, w, h) {
            self.slots.insert(key, slot);
            return Some(slot);
        }

        const MAX_EVICTIONS_PER_ALLOCATION: usize = 16;
        let free_before = self.free.clone();
        let mut batch: Vec<(GlyphKey, GlyphSlot)> = Vec::new();
        let placement = loop {
            if let Some(slot) = self.try_place(need_w, need_h, w, h) {
                break Some(slot);
            }
            if batch.len() >= MAX_EVICTIONS_PER_ALLOCATION {
                break None;
            }
            match self.evict_coldest() {
                Some(entry) => {
                    batch.push(entry);
                    self.coalesce_free_rects();
                }
                None => break None,
            }
        };
        if let Some(slot) = placement {
            self.slots.insert(key, slot);
            evicted.extend(batch.into_iter().map(|(key, _)| key));
            return Some(slot);
        }
        if need_w <= self.config.page_size
            && need_h <= self.config.page_size
            && self.reset_coldest_page(&mut batch)
        {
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

    fn coalesce_free_rects(&mut self) {
        let mut merged = true;
        while merged {
            merged = false;
            'restart: for i in 0..self.free.len() {
                for j in (i + 1)..self.free.len() {
                    let a = self.free[i];
                    let b = self.free[j];
                    if a.layer != b.layer {
                        continue;
                    }
                    if a.y == b.y && a.h == b.h && (a.x + a.w == b.x || b.x + b.w == a.x) {
                        self.free[i] = FreeRect {
                            layer: a.layer,
                            x: a.x.min(b.x),
                            y: a.y,
                            w: a.w + b.w,
                            h: a.h,
                        };
                        self.free.swap_remove(j);
                        merged = true;
                        break 'restart;
                    }
                    if a.x == b.x && a.w == b.w && (a.y + a.h == b.y || b.y + b.h == a.y) {
                        self.free[i] = FreeRect {
                            layer: a.layer,
                            x: a.x,
                            y: a.y.min(b.y),
                            w: a.w,
                            h: a.h + b.h,
                        };
                        self.free.swap_remove(j);
                        merged = true;
                        break 'restart;
                    }
                }
            }
        }
    }

    fn reset_coldest_page(&mut self, batch: &mut Vec<(GlyphKey, GlyphSlot)>) -> bool {
        let mut best: Option<(u64, usize)> = None;
        for (index, page) in self.pages.iter().enumerate() {
            if page.shelves.is_empty() {
                continue;
            }
            let Some(oldest) = self
                .slots
                .values()
                .filter(|slot| slot.layer as usize == index)
                .map(|slot| slot.last_used)
                .min()
            else {
                continue;
            };
            if best.is_none_or(|(stamp, _)| oldest < stamp) {
                best = Some((oldest, index));
            }
        }
        let Some((_, layer)) = best else {
            return false;
        };
        let keys: Vec<GlyphKey> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.layer as usize == layer)
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            if let Some(slot) = self.slots.remove(&key) {
                batch.push((key, slot));
                self.evictions += 1;
            }
        }
        self.pages[layer].shelves.clear();
        self.pages[layer].next_y = 0;
        self.free.retain(|rect| rect.layer as usize != layer);
        true
    }

    fn try_place(&mut self, need_w: u32, need_h: u32, w: u32, h: u32) -> Option<GlyphSlot> {
        let page_size = self.config.page_size;

        let mut best: Option<usize> = None;
        for (i, r) in self.free.iter().enumerate() {
            if r.w >= need_w && r.h >= need_h {
                let better = best
                    .map(|b| {
                        let cur = self.free[b].w * self.free[b].h;
                        r.w * r.h < cur
                    })
                    .unwrap_or(true);
                if better {
                    best = Some(i);
                }
            }
        }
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

    fn evict_coldest(&mut self) -> Option<(GlyphKey, GlyphSlot)> {
        let (&key, &slot) = self
            .slots
            .iter()
            .min_by_key(|(_, s)| (s.last_used, s.layer, s.x, s.y))?;
        self.slots.remove(&key);
        let pad = self.config.padding;
        self.free.push(FreeRect {
            layer: slot.layer,
            x: slot.x,
            y: slot.y,
            w: slot.w + pad,
            h: slot.h + pad,
        });
        self.evictions += 1;
        Some((key, slot))
    }

    pub fn remove(&mut self, key: &GlyphKey) -> Option<GlyphSlot> {
        let slot = self.slots.remove(key)?;
        let pad = self.config.padding;
        self.free.push(FreeRect {
            layer: slot.layer,
            x: slot.x,
            y: slot.y,
            w: slot.w + pad,
            h: slot.h + pad,
        });
        Some(slot)
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasReport {
    pub r8_bytes: u64,
    pub rgba_allocated: bool,
    pub rgba_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug)]
pub struct GlyphAtlas {
    config: AtlasConfig,
    pub r8: Atlas,
    pub rgba: Option<Box<Atlas>>,
    pub frame: u64,
    base_layer: u32,
}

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

    #[must_use]
    pub fn config(&self) -> AtlasConfig {
        self.config
    }

    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.base_layer
    }

    pub fn set_base_layer(&mut self, base_layer: u32) {
        self.base_layer = base_layer;
    }

    #[must_use]
    pub fn rgba(&self) -> Option<&Atlas> {
        self.rgba.as_deref()
    }

    pub fn rgba_mut(&mut self) -> Option<&mut Atlas> {
        self.rgba.as_deref_mut()
    }

    #[must_use]
    pub fn has_rgba(&self) -> bool {
        self.rgba.is_some()
    }

    #[must_use]
    pub fn packing_snapshot_r8(&self, layer: u32) -> Vec<(GlyphKey, GlyphSlot)> {
        let Some(local_layer) = layer.checked_sub(self.base_layer) else {
            return Vec::new();
        };
        self.r8.layer_slots(local_layer)
    }

    #[must_use]
    pub fn packing_snapshot_rgba(&self, layer: u32) -> Vec<(GlyphKey, GlyphSlot)> {
        let Some(local_layer) = layer.checked_sub(self.base_layer) else {
            return Vec::new();
        };
        self.rgba
            .as_deref()
            .map_or_else(Vec::new, |rgba| rgba.layer_slots(local_layer))
    }

    pub fn ensure_rgba(&mut self) -> &mut Atlas {
        let config = self.config;
        let frame = self.frame;
        self.rgba.get_or_insert_with(|| {
            let mut atlas = Box::new(Atlas::new(config, 4));
            atlas.begin_frame(frame);
            atlas
        })
    }

    pub fn begin_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.r8.begin_frame(frame);
        if let Some(rgba) = self.rgba.as_mut() {
            rgba.begin_frame(frame);
        }
    }

    pub fn allocate_coverage(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.r8.allocate(key, w, h, evicted)
    }

    pub fn allocate_color(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.ensure_rgba().allocate(key, w, h, evicted)
    }

    pub fn allocate_sdf(
        &mut self,
        key: GlyphKey,
        w: u32,
        h: u32,
        evicted: &mut Vec<GlyphKey>,
    ) -> Option<GlyphSlot> {
        self.ensure_rgba().allocate(key, w, h, evicted)
    }

    #[must_use]
    pub fn allocated_bytes(&self) -> u64 {
        self.r8.memory_bytes() + self.rgba.as_ref().map_or(0, |a| a.memory_bytes())
    }

    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        self.allocated_bytes()
    }

    #[must_use]
    pub fn layer_count(&self) -> u32 {
        let rgba_layers = self.rgba.as_ref().map_or(0, |a| a.layer_count());
        self.r8.layer_count().max(rgba_layers)
    }

    #[must_use]
    pub fn page_count(&self) -> usize {
        self.r8.page_count() + self.rgba.as_ref().map_or(0, |a| a.page_count())
    }

    pub fn clear(&mut self) {
        self.r8.clear();
        if let Some(rgba) = self.rgba.as_mut() {
            rgba.clear();
        }
    }

    pub fn apply_settings(&mut self, settings: &crate::settings::TextRenderSettings) {
        if self.config.padding != settings.padding {
            self.config.padding = settings.padding;
            self.clear();
        }
    }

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
        for i in 0..9u16 {
            let key = GlyphKey::new(i, 16.0, 0, false, 1);
            assert!(a.allocate(key, 16, 16, &mut evicted).is_some());
        }
        let before = a.len();
        assert_eq!(before, 9);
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
        assert!(atlas.packing_snapshot_r8(0).is_empty());
        assert!(atlas.packing_snapshot_r8(7).is_empty());
        assert!(atlas.packing_snapshot_rgba(0).is_empty());
        assert!(atlas.packing_snapshot_rgba(7).is_empty());
    }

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
    fn oversized_glyph_with_padding_fails_fast_without_evictions() {
        let mut evicted = Vec::new();
        let cfg = AtlasConfig {
            page_size: 64,
            max_layers: 1,
            padding: 1,
        };
        let mut atlas = Atlas::new(cfg, 1);
        let existing_key = GlyphKey::new(1, 14.0, 0, false, 1);
        assert!(atlas.allocate(existing_key, 16, 16, &mut evicted).is_some());
        assert!(evicted.is_empty());

        let oversized_key = GlyphKey::new(2, 64.0, 0, false, 1);
        assert!(
            atlas
                .allocate(oversized_key, 64, 16, &mut evicted)
                .is_none()
        );
        assert!(evicted.is_empty());
        assert!(atlas.slots.contains_key(&existing_key));
    }
}
