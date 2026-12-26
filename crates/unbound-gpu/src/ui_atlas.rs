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

pub const DEFAULT_UI_ATLAS_GUTTER_PX: u32 = 1;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiSpriteId(pub u64);

impl UiSpriteId {
    #[inline]
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UiSpriteHandle {
    pub id: UiSpriteId,
    pub generation: u32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiSpriteRegion {
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub page_size: u32,
    pub uv: [f32; 4],
    pub revision: u64,
}

#[derive(Debug)]
pub enum UiAtlasError {
    EmptySprite,
    OversizedSprite {
        width: u32,
        height: u32,
    },
    PixelLengthMismatch {
        expected: usize,
        actual: usize,
    },
    InvalidLayerRange {
        base_layer: u32,
        max_layers: u32,
        limit: u32,
    },
    OutOfPages {
        max_layers: u32,
    },
    InvalidHandle(UiSpriteHandle),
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeSpan {
    x: u32,
    span_w: u32,
}

#[derive(Clone, Debug)]
struct ShelfRow {
    y: u32,
    height: u32,
    cursor_x: u32,
    free_spans: Vec<FreeSpan>,
}

impl ShelfRow {
    fn reclaim_span(&mut self, x: u32, span_w: u32) {
        if span_w == 0 {
            return;
        }
        let pos = self.free_spans.partition_point(|s| s.x < x);
        self.free_spans.insert(pos, FreeSpan { x, span_w });

        if pos + 1 < self.free_spans.len() {
            let curr = self.free_spans[pos];
            let next = self.free_spans[pos + 1];
            if curr.x.saturating_add(curr.span_w) == next.x {
                self.free_spans[pos].span_w = curr.span_w.saturating_add(next.span_w);
                self.free_spans.remove(pos + 1);
            }
        }

        if pos > 0 {
            let prev = self.free_spans[pos - 1];
            let curr = self.free_spans[pos];
            if prev.x.saturating_add(prev.span_w) == curr.x {
                self.free_spans[pos - 1].span_w = prev.span_w.saturating_add(curr.span_w);
                self.free_spans.remove(pos);
            }
        }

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

    fn try_alloc_in_current_size(
        &mut self,
        width: u32,
        height: u32,
        gutter: u32,
    ) -> Option<(u32, u32)> {
        let limit = self.page_size.saturating_sub(gutter);
        let step_w = width.saturating_add(gutter);
        let step_h = height.saturating_add(gutter);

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
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(EXTERNAL_TEXTURE_BASE, DEFAULT_UI_ATLAS_GUTTER_PX)
    }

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

    #[inline]
    #[must_use]
    pub const fn base_layer(&self) -> u32 {
        self.base_layer
    }

    #[inline]
    #[must_use]
    pub const fn max_layers(&self) -> u32 {
        self.max_layers
    }

    #[inline]
    #[must_use]
    pub const fn layer_range(&self) -> Range<u32> {
        self.base_layer..(self.base_layer + self.max_layers)
    }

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

    #[must_use]
    pub fn resolve(&self, handle: UiSpriteHandle) -> Option<UiSpriteRegion> {
        self.sprites
            .get(&handle.id)
            .filter(|entry| entry.generation == handle.generation)
            .map(|entry| entry.region)
    }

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

    #[must_use]
    pub fn page_size(&self, layer: u32) -> Option<u32> {
        self.pages
            .iter()
            .find(|p| p.layer == layer)
            .map(|p| p.page_size)
    }

    #[must_use]
    pub fn sprite_count(&self) -> usize {
        self.sprites.len()
    }

    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn pending_uploads(&self) -> &[AtlasUpload] {
        &self.pending_uploads
    }

    #[must_use]
    pub fn drain_uploads(&mut self) -> Vec<AtlasUpload> {
        std::mem::take(&mut self.pending_uploads)
    }

    pub fn flush_to_atlas_set(&mut self, gpu: &Gpu, atlas: &AtlasSet) -> Result<usize, GpuError> {
        if self.pending_uploads.is_empty() {
            return Ok(0);
        }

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

        let layers: Vec<u32> = self.pages.iter().map(|p| p.layer).collect();
        for layer in layers {
            if let Some(gpu_size) = atlas.page_size(AtlasKind::Rgba8, layer) {
                let _ = self.on_atlas_page_resized(layer, gpu_size);
            }
        }
        Ok(count)
    }

    fn free_region(&mut self, region: UiSpriteRegion) {
        if let Some(page) = self.pages.iter_mut().find(|p| p.layer == region.layer) {
            page.free_region(region.x, region.y, region.width, self.gutter_px);
        }
    }

    fn allocate_region(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32, u32), UiAtlasError> {
        validate_dimensions(width, height, self.gutter_px)?;

        for page in &mut self.pages {
            if let Some((x, y)) = page.try_alloc_in_current_size(width, height, self.gutter_px) {
                return Ok((page.layer, x, y, page.page_size));
            }
        }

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

        let handle_b = binder
            .register_region_only(512, 512)
            .expect("register 512x512 sprite triggers growth");
        let region_b = binder.resolve(handle_b).expect("resolve sprite B");
        assert_eq!(region_b.layer, 0);
        assert_eq!(region_b.page_size, 1024);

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

        let updated_px = vec![200u8; 32 * 32 * 4];
        let r2 = binder
            .update_rgba8(handle, 32, 32, &updated_px)
            .expect("in-place hot update");
        assert_eq!((r2.layer, r2.x, r2.y), (r1.layer, r1.x, r1.y));
        assert!(approx_uv(r2.uv, r1.uv));
        assert_eq!(r2.revision, r1.revision + 1);
        assert_eq!(binder.pending_uploads().len(), 1);
        let _ = binder.drain_uploads();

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
        let mut binder = UiAtlasBinder::with_config(1, 1);
        let ha = binder.register_region_only(64, 64).expect("A");
        let hb = binder.register_region_only(64, 64).expect("B");
        let _hc = binder.register_region_only(64, 64).expect("C");
        let ra = binder.resolve(ha).expect("ra");
        assert_eq!(ra.page_size, 512);

        assert!(binder.unregister(ha));
        assert!(binder.unregister(hb));

        let hd = binder.register_region_only(128, 64).expect("D reuses A+B");
        let rd = binder.resolve(hd).expect("rd");
        assert_eq!((rd.layer, rd.x, rd.y), (ra.layer, ra.x, ra.y));
        assert_eq!(rd.page_size, 512);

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
