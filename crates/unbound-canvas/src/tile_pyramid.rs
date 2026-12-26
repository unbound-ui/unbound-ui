#![forbid(unsafe_op_in_unsafe_fn)]

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_math::Rect;

pub const DEFAULT_TILE_SIZE: u32 = 512;

pub const DEFAULT_TILE_HALO_PX: u32 = 4;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub level: u8,
    pub x: u32,
    pub y: u32,
}

impl TileKey {
    #[inline]
    #[must_use]
    pub const fn new(level: u8, x: u32, y: u32) -> Self {
        Self { level, x, y }
    }

    #[inline]
    #[must_use]
    pub const fn parent(self) -> Option<Self> {
        match self.level.checked_add(1) {
            Some(next_level) => Some(Self {
                level: next_level,
                x: self.x / 2,
                y: self.y / 2,
            }),
            None => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TilePyramidSpec {
    pub image_width: u32,
    pub image_height: u32,
    pub tile_size: u32,
}

impl TilePyramidSpec {
    #[inline]
    #[must_use]
    pub const fn new(image_width: u32, image_height: u32, tile_size: u32) -> Self {
        Self {
            image_width,
            image_height,
            tile_size,
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_default_tile_size(image_width: u32, image_height: u32) -> Self {
        Self::new(image_width, image_height, DEFAULT_TILE_SIZE)
    }

    #[inline]
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.image_width > 0 && self.image_height > 0 && self.tile_size > 0
    }

    #[inline]
    #[must_use]
    pub fn image_world_rect(&self) -> Rect {
        if !self.is_valid() {
            return Rect::ZERO;
        }
        Rect::new(0.0, 0.0, self.image_width as f32, self.image_height as f32)
    }

    #[must_use]
    pub fn max_level(&self) -> u8 {
        if !self.is_valid() {
            return 0;
        }
        let mut level: u8 = 0;
        let mut w = self.image_width;
        let mut h = self.image_height;
        while w > self.tile_size || h > self.tile_size {
            w = w.div_ceil(2);
            h = h.div_ceil(2);
            level = level.saturating_add(1);
        }
        level
    }

    #[must_use]
    pub fn level_dimensions(&self, level: u8) -> (u32, u32) {
        if !self.is_valid() {
            return (0, 0);
        }
        (
            ceil_div_pow2(self.image_width, level),
            ceil_div_pow2(self.image_height, level),
        )
    }

    #[must_use]
    pub fn grid_size(&self, level: u8) -> (u32, u32) {
        if !self.is_valid() {
            return (0, 0);
        }
        let (lw, lh) = self.level_dimensions(level);
        (lw.div_ceil(self.tile_size), lh.div_ceil(self.tile_size))
    }

    #[must_use]
    pub fn contains_key(&self, key: TileKey) -> bool {
        if !self.is_valid() || key.level > self.max_level() {
            return false;
        }
        let (cols, rows) = self.grid_size(key.level);
        key.x < cols && key.y < rows
    }

    #[must_use]
    pub fn parent_of(&self, key: TileKey) -> Option<TileKey> {
        if !self.contains_key(key) || key.level >= self.max_level() {
            return None;
        }
        key.parent()
    }

    #[must_use]
    pub fn select_level(&self, zoom: f32) -> u8 {
        if !self.is_valid() {
            return 0;
        }
        let max_level = self.max_level();
        if zoom.is_nan() || zoom <= 0.0 {
            return max_level;
        }
        if zoom >= 1.0 {
            return 0;
        }
        let ideal = (-f64::from(zoom).log2()).floor();
        if !ideal.is_finite() || ideal <= 0.0 {
            return 0;
        }
        let clamped = ideal.min(f64::from(max_level));
        clamped as u8
    }

    #[must_use]
    pub fn tile_world_rect(&self, key: TileKey) -> Rect {
        if !self.contains_key(key) {
            return Rect::ZERO;
        }
        let span = self.tile_world_span(key.level);
        let img_w = f64::from(self.image_width);
        let img_h = f64::from(self.image_height);

        let min_x = (f64::from(key.x) * span).min(img_w);
        let min_y = (f64::from(key.y) * span).min(img_h);
        let max_x = ((f64::from(key.x) + 1.0) * span).min(img_w);
        let max_y = ((f64::from(key.y) + 1.0) * span).min(img_h);

        Rect::new(
            min_x as f32,
            min_y as f32,
            (max_x - min_x).max(0.0) as f32,
            (max_y - min_y).max(0.0) as f32,
        )
    }

    #[inline]
    #[must_use]
    pub const fn physical_tile_size(&self, halo_px: u32) -> u32 {
        self.tile_size.saturating_add(halo_px.saturating_mul(2))
    }

    #[must_use]
    pub fn apply_halo_uv(&self, logical_uv: Rect, halo_px: u32) -> Rect {
        if !self.is_valid() || logical_uv.is_empty() || !logical_uv.is_finite() {
            return Rect::ZERO;
        }
        if halo_px == 0 {
            return logical_uv;
        }
        let tile = f64::from(self.tile_size);
        let halo = f64::from(halo_px);
        let padded = tile + halo * 2.0;

        let u0 = (halo + f64::from(logical_uv.origin.x) * tile) / padded;
        let v0 = (halo + f64::from(logical_uv.origin.y) * tile) / padded;
        let du = (f64::from(logical_uv.size.x) * tile) / padded;
        let dv = (f64::from(logical_uv.size.y) * tile) / padded;
        Rect::new(u0 as f32, v0 as f32, du as f32, dv as f32)
    }

    #[must_use]
    pub fn fallback_sample_uv(&self, target: TileKey, ancestor: TileKey, halo_px: u32) -> Rect {
        if !self.contains_key(target) || !self.contains_key(ancestor) {
            return Rect::ZERO;
        }
        if ancestor.level < target.level {
            return Rect::ZERO;
        }
        let shift = ancestor.level - target.level;
        let expected_x = if shift >= 32 { 0 } else { target.x >> shift };
        let expected_y = if shift >= 32 { 0 } else { target.y >> shift };
        if ancestor.x != expected_x || ancestor.y != expected_y {
            return Rect::ZERO;
        }

        let logical_uv = if target == ancestor {
            Rect::new(0.0, 0.0, 1.0, 1.0)
        } else {
            let anc_rect = self.tile_world_rect(ancestor);
            let tgt_rect = self.tile_world_rect(target);
            let anc_w = f64::from(anc_rect.size.x);
            let anc_h = f64::from(anc_rect.size.y);
            if anc_w <= 0.0 || anc_h <= 0.0 {
                return Rect::ZERO;
            }
            let anc_x0 = f64::from(anc_rect.origin.x);
            let anc_y0 = f64::from(anc_rect.origin.y);
            let tgt_x0 = f64::from(tgt_rect.origin.x);
            let tgt_y0 = f64::from(tgt_rect.origin.y);
            let tgt_x1 = tgt_x0 + f64::from(tgt_rect.size.x);
            let tgt_y1 = tgt_y0 + f64::from(tgt_rect.size.y);

            let u0 = ((tgt_x0 - anc_x0) / anc_w).clamp(0.0, 1.0);
            let v0 = ((tgt_y0 - anc_y0) / anc_h).clamp(0.0, 1.0);
            let u1 = ((tgt_x1 - anc_x0) / anc_w).clamp(u0, 1.0);
            let v1 = ((tgt_y1 - anc_y0) / anc_h).clamp(v0, 1.0);
            Rect::new(u0 as f32, v0 as f32, (u1 - u0) as f32, (v1 - v0) as f32)
        };

        self.apply_halo_uv(logical_uv, halo_px)
    }

    #[inline]
    fn tile_world_span(&self, level: u8) -> f64 {
        f64::from(self.tile_size) * 2.0_f64.powi(i32::from(level))
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedTileDraw {
    pub target_world_rect: Rect,
    pub resident_key: TileKey,
    pub sample_uv: Rect,
    pub is_fallback: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileSchedulePlan {
    pub target_level: u8,
    pub draws: Vec<ResolvedTileDraw>,
    pub load_queue: Vec<TileKey>,
    pub evict_queue: Vec<TileKey>,
}

#[derive(Clone, Debug)]
pub struct TilePyramidCache {
    spec: TilePyramidSpec,
    capacity: usize,
    halo_px: u32,
    resident: FxHashMap<TileKey, u64>,
    clock: u64,
    scratch_visible_loads: Vec<(f64, TileKey)>,
    scratch_prefetch_loads: Vec<(f64, TileKey)>,
    scratch_protected: FxHashSet<TileKey>,
    scratch_evict_candidates: Vec<(u64, TileKey)>,
}

impl TilePyramidCache {
    #[must_use]
    pub fn new(spec: TilePyramidSpec, capacity: usize) -> Self {
        Self::with_halo(spec, capacity, 0)
    }

    #[must_use]
    pub fn with_halo(spec: TilePyramidSpec, capacity: usize, halo_px: u32) -> Self {
        Self {
            spec,
            capacity,
            halo_px,
            resident: FxHashMap::default(),
            clock: 0,
            scratch_visible_loads: Vec::new(),
            scratch_prefetch_loads: Vec::new(),
            scratch_protected: FxHashSet::default(),
            scratch_evict_candidates: Vec::new(),
        }
    }

    #[inline]
    #[must_use]
    pub const fn spec(&self) -> TilePyramidSpec {
        self.spec
    }

    #[inline]
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    #[inline]
    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
    }

    #[inline]
    #[must_use]
    pub const fn halo_px(&self) -> u32 {
        self.halo_px
    }

    #[inline]
    pub fn set_halo_px(&mut self, halo_px: u32) {
        self.halo_px = halo_px;
    }

    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.resident.len()
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.resident.is_empty()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.resident.clear();
        self.clock = 0;
        self.scratch_visible_loads.clear();
        self.scratch_prefetch_loads.clear();
        self.scratch_protected.clear();
        self.scratch_evict_candidates.clear();
    }

    pub fn mark_resident(&mut self, key: TileKey) {
        if !self.spec.contains_key(key) {
            return;
        }
        let tick = self.next_tick();
        self.resident.insert(key, tick);
    }

    pub fn evict(&mut self, key: TileKey) {
        self.resident.remove(&key);
    }

    #[inline]
    #[must_use]
    pub fn contains(&self, key: TileKey) -> bool {
        self.resident.contains_key(&key)
    }

    #[must_use]
    pub fn plan(
        &mut self,
        viewport_world: Rect,
        zoom: f32,
        prefetch_ring: u32,
    ) -> TileSchedulePlan {
        let target_level = self.spec.select_level(zoom);
        if !self.spec.is_valid() || !viewport_world.is_finite() || viewport_world.is_empty() {
            self.scratch_protected.clear();
            let evict_queue = self.collect_evictions();
            return TileSchedulePlan {
                target_level,
                draws: Vec::new(),
                load_queue: Vec::new(),
                evict_queue,
            };
        }

        let image_rect = self.spec.image_world_rect();
        let clipped = viewport_world.intersect(&image_rect);
        if clipped.is_empty() {
            self.scratch_protected.clear();
            let evict_queue = self.collect_evictions();
            return TileSchedulePlan {
                target_level,
                draws: Vec::new(),
                load_queue: Vec::new(),
                evict_queue,
            };
        }

        let (cols, rows) = self.spec.grid_size(target_level);
        let max_col = cols.saturating_sub(1);
        let max_row = rows.saturating_sub(1);
        let span = self.spec.tile_world_span(target_level);

        let min_x = f64::from(clipped.origin.x).max(0.0);
        let min_y = f64::from(clipped.origin.y).max(0.0);
        let max_x = (f64::from(clipped.origin.x) + f64::from(clipped.size.x))
            .min(f64::from(self.spec.image_width));
        let max_y = (f64::from(clipped.origin.y) + f64::from(clipped.size.y))
            .min(f64::from(self.spec.image_height));

        let vis_x0 = ((min_x / span).floor().max(0.0) as u64).min(u64::from(max_col)) as u32;
        let vis_y0 = ((min_y / span).floor().max(0.0) as u64).min(u64::from(max_row)) as u32;
        let vis_x1 = (((max_x / span).ceil().max(1.0) as u64).saturating_sub(1))
            .min(u64::from(max_col))
            .max(u64::from(vis_x0)) as u32;
        let vis_y1 = (((max_y / span).ceil().max(1.0) as u64).saturating_sub(1))
            .min(u64::from(max_row))
            .max(u64::from(vis_y0)) as u32;

        let vp_cx = f64::from(viewport_world.origin.x) + f64::from(viewport_world.size.x) * 0.5;
        let vp_cy = f64::from(viewport_world.origin.y) + f64::from(viewport_world.size.y) * 0.5;

        let mut draws = Vec::new();
        self.scratch_visible_loads.clear();
        self.scratch_prefetch_loads.clear();
        self.scratch_protected.clear();

        for y in vis_y0..=vis_y1 {
            for x in vis_x0..=vis_x1 {
                let key = TileKey::new(target_level, x, y);
                let target_rect = self.spec.tile_world_rect(key);
                if target_rect.is_empty() {
                    continue;
                }
                if self.resident.contains_key(&key) {
                    self.touch(key);
                    self.scratch_protected.insert(key);
                    draws.push(ResolvedTileDraw {
                        target_world_rect: target_rect,
                        resident_key: key,
                        sample_uv: self.spec.fallback_sample_uv(key, key, self.halo_px),
                        is_fallback: false,
                    });
                } else {
                    let dist_sq = rect_center_dist_sq(target_rect, vp_cx, vp_cy);
                    self.scratch_visible_loads.push((dist_sq, key));
                    if let Some(ancestor) = self.find_resident_ancestor(key) {
                        self.touch(ancestor);
                        self.scratch_protected.insert(ancestor);
                        draws.push(ResolvedTileDraw {
                            target_world_rect: target_rect,
                            resident_key: ancestor,
                            sample_uv: self.spec.fallback_sample_uv(key, ancestor, self.halo_px),
                            is_fallback: true,
                        });
                    }
                }
            }
        }

        if prefetch_ring > 0 {
            let pf_x0 = vis_x0.saturating_sub(prefetch_ring);
            let pf_y0 = vis_y0.saturating_sub(prefetch_ring);
            let pf_x1 = vis_x1.saturating_add(prefetch_ring).min(max_col);
            let pf_y1 = vis_y1.saturating_add(prefetch_ring).min(max_row);

            for y in pf_y0..=pf_y1 {
                for x in pf_x0..=pf_x1 {
                    if x >= vis_x0 && x <= vis_x1 && y >= vis_y0 && y <= vis_y1 {
                        continue;
                    }
                    let key = TileKey::new(target_level, x, y);
                    if self.resident.contains_key(&key) {
                        continue;
                    }
                    let rect = self.spec.tile_world_rect(key);
                    if rect.is_empty() {
                        continue;
                    }
                    let dist_sq = rect_center_dist_sq(rect, vp_cx, vp_cy);
                    self.scratch_prefetch_loads.push((dist_sq, key));
                }
            }
        }

        let cmp_load = |a: &(f64, TileKey), b: &(f64, TileKey)| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.level.cmp(&b.1.level))
                .then_with(|| a.1.y.cmp(&b.1.y))
                .then_with(|| a.1.x.cmp(&b.1.x))
        };
        self.scratch_visible_loads.sort_unstable_by(cmp_load);
        self.scratch_prefetch_loads.sort_unstable_by(cmp_load);

        let mut load_queue = Vec::with_capacity(
            self.scratch_visible_loads.len() + self.scratch_prefetch_loads.len(),
        );
        load_queue.extend(self.scratch_visible_loads.iter().map(|&(_, k)| k));
        load_queue.extend(self.scratch_prefetch_loads.iter().map(|&(_, k)| k));

        let evict_queue = self.collect_evictions();

        TileSchedulePlan {
            target_level,
            draws,
            load_queue,
            evict_queue,
        }
    }

    fn find_resident_ancestor(&self, mut key: TileKey) -> Option<TileKey> {
        while let Some(parent) = self.spec.parent_of(key) {
            if self.resident.contains_key(&parent) {
                return Some(parent);
            }
            key = parent;
        }
        None
    }

    #[inline]
    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    #[inline]
    fn touch(&mut self, key: TileKey) {
        let tick = self.next_tick();
        if let Some(slot) = self.resident.get_mut(&key) {
            *slot = tick;
        }
    }

    fn collect_evictions(&mut self) -> Vec<TileKey> {
        let overflow = self.resident.len().saturating_sub(self.capacity);
        if overflow == 0 {
            return Vec::new();
        }
        self.scratch_evict_candidates.clear();
        self.scratch_evict_candidates.extend(
            self.resident
                .iter()
                .filter(|(key, _)| !self.scratch_protected.contains(key))
                .map(|(&key, &tick)| (tick, key)),
        );
        let cmp_evict = |a: &(u64, TileKey), b: &(u64, TileKey)| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.level.cmp(&b.1.level))
                .then_with(|| a.1.y.cmp(&b.1.y))
                .then_with(|| a.1.x.cmp(&b.1.x))
        };
        if self.scratch_evict_candidates.len() > overflow {
            self.scratch_evict_candidates
                .select_nth_unstable_by(overflow - 1, cmp_evict);
            self.scratch_evict_candidates.truncate(overflow);
        }
        self.scratch_evict_candidates.sort_unstable_by(cmp_evict);
        self.scratch_evict_candidates
            .iter()
            .map(|&(_, key)| key)
            .collect()
    }
}

#[inline]
fn ceil_div_pow2(dim: u32, shift: u8) -> u32 {
    if dim == 0 {
        return 0;
    }
    if shift == 0 {
        return dim;
    }
    if shift >= 32 {
        return 1;
    }
    let d = u64::from(dim);
    let step = 1_u64 << shift;
    ((d + step - 1) >> shift).max(1) as u32
}

#[inline]
fn rect_center_dist_sq(rect: Rect, vp_cx: f64, vp_cy: f64) -> f64 {
    let cx = f64::from(rect.origin.x) + f64::from(rect.size.x) * 0.5;
    let cy = f64::from(rect.origin.y) + f64::from(rect.size.y) * 0.5;
    let dx = cx - vp_cx;
    let dy = cy - vp_cy;
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rect_approx(actual: Rect, expected: Rect, eps: f32) {
        assert!(
            (actual.origin.x - expected.origin.x).abs() <= eps
                && (actual.origin.y - expected.origin.y).abs() <= eps
                && (actual.size.x - expected.size.x).abs() <= eps
                && (actual.size.y - expected.size.y).abs() <= eps,
            "rect mismatch: actual={actual:?}, expected={expected:?}, eps={eps}"
        );
    }

    #[test]
    fn power_of_two_pyramid_geometry_is_exact() {
        let spec = TilePyramidSpec::new(4096, 2048, 512);
        assert_eq!(spec.max_level(), 3);

        assert_eq!(spec.level_dimensions(0), (4096, 2048));
        assert_eq!(spec.level_dimensions(1), (2048, 1024));
        assert_eq!(spec.level_dimensions(2), (1024, 512));
        assert_eq!(spec.level_dimensions(3), (512, 256));

        assert_eq!(spec.grid_size(0), (8, 4));
        assert_eq!(spec.grid_size(1), (4, 2));
        assert_eq!(spec.grid_size(2), (2, 1));
        assert_eq!(spec.grid_size(3), (1, 1));

        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 0, 0)),
            Rect::new(0.0, 0.0, 512.0, 512.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 7, 3)),
            Rect::new(3584.0, 1536.0, 512.0, 512.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(3, 0, 0)),
            Rect::new(0.0, 0.0, 4096.0, 2048.0),
            1e-5,
        );
        assert_eq!(spec.tile_world_rect(TileKey::new(0, 8, 0)), Rect::ZERO);
        assert_eq!(spec.tile_world_rect(TileKey::new(4, 0, 0)), Rect::ZERO);
    }

    #[test]
    fn non_multiple_edge_tiles_clip_precisely_without_gaps() {
        let spec = TilePyramidSpec::new(1000, 700, 512);
        assert_eq!(spec.max_level(), 1);
        assert_eq!(spec.level_dimensions(0), (1000, 700));
        assert_eq!(spec.level_dimensions(1), (500, 350));
        assert_eq!(spec.grid_size(0), (2, 2));
        assert_eq!(spec.grid_size(1), (1, 1));

        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 0, 0)),
            Rect::new(0.0, 0.0, 512.0, 512.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 1, 0)),
            Rect::new(512.0, 0.0, 488.0, 512.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 0, 1)),
            Rect::new(0.0, 512.0, 512.0, 188.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(0, 1, 1)),
            Rect::new(512.0, 512.0, 488.0, 188.0),
            1e-5,
        );
        assert_rect_approx(
            spec.tile_world_rect(TileKey::new(1, 0, 0)),
            Rect::new(0.0, 0.0, 1000.0, 700.0),
            1e-5,
        );
    }

    #[test]
    fn extreme_and_degenerate_specs_never_overflow_or_divide_by_zero() {
        let invalid = TilePyramidSpec::new(0, 1024, 512);
        assert!(!invalid.is_valid());
        assert_eq!(invalid.max_level(), 0);
        assert_eq!(invalid.level_dimensions(0), (0, 0));
        assert_eq!(invalid.grid_size(0), (0, 0));
        assert_eq!(invalid.tile_world_rect(TileKey::new(0, 0, 0)), Rect::ZERO);

        let zero_tile = TilePyramidSpec::new(1024, 1024, 0);
        assert!(!zero_tile.is_valid());
        assert_eq!(zero_tile.max_level(), 0);
        assert_eq!(zero_tile.grid_size(0), (0, 0));

        let huge = TilePyramidSpec::new(u32::MAX, u32::MAX, 512);
        let max_lvl = huge.max_level();
        assert_eq!(max_lvl, 23);
        assert_eq!(huge.grid_size(max_lvl), (1, 1));
        assert_eq!(huge.level_dimensions(32), (1, 1));
        assert_eq!(huge.level_dimensions(u8::MAX), (1, 1));
    }

    #[test]
    fn zoom_maps_to_expected_lod_across_normal_and_extreme_values() {
        let spec = TilePyramidSpec::new(4096, 4096, 512);
        assert_eq!(spec.max_level(), 3);

        assert_eq!(spec.select_level(f32::INFINITY), 0);
        assert_eq!(spec.select_level(4.0), 0);
        assert_eq!(spec.select_level(1.0), 0);
        assert_eq!(spec.select_level(0.75), 0);

        assert_eq!(spec.select_level(0.5), 1);
        assert_eq!(spec.select_level(0.3), 1);
        assert_eq!(spec.select_level(0.25), 2);
        assert_eq!(spec.select_level(0.125), 3);

        assert_eq!(spec.select_level(0.01), 3);
        assert_eq!(spec.select_level(f32::MIN_POSITIVE), 3);
        assert_eq!(spec.select_level(0.0), 3);
        assert_eq!(spec.select_level(-1.0), 3);
        assert_eq!(spec.select_level(f32::NEG_INFINITY), 3);
        assert_eq!(spec.select_level(f32::NAN), 3);
    }

    #[test]
    fn halo_512_plus_4px_uv_mapping_is_exact() {
        let spec = TilePyramidSpec::with_default_tile_size(2048, 2048);
        assert_eq!(spec.tile_size, DEFAULT_TILE_SIZE);
        assert_eq!(spec.physical_tile_size(DEFAULT_TILE_HALO_PX), 520);

        let full = spec.apply_halo_uv(Rect::new(0.0, 0.0, 1.0, 1.0), DEFAULT_TILE_HALO_PX);
        assert_rect_approx(
            full,
            Rect::new(4.0 / 520.0, 4.0 / 520.0, 512.0 / 520.0, 512.0 / 520.0),
            1e-6,
        );

        let mut cache = TilePyramidCache::with_halo(spec, 16, DEFAULT_TILE_HALO_PX);
        let parent = TileKey::new(1, 0, 0);
        cache.mark_resident(parent);

        let plan = cache.plan(Rect::new(512.0, 0.0, 512.0, 512.0), 1.0, 0);
        assert_eq!(plan.target_level, 0);
        assert_eq!(plan.draws.len(), 1);
        let draw = plan.draws[0];
        assert!(draw.is_fallback);
        assert_eq!(draw.resident_key, parent);
        assert_rect_approx(
            draw.sample_uv,
            Rect::new(260.0 / 520.0, 4.0 / 520.0, 256.0 / 520.0, 256.0 / 520.0),
            1e-6,
        );
    }

    #[test]
    fn parent_and_grandparent_fallback_compute_exact_sample_uv() {
        let spec = TilePyramidSpec::new(2048, 2048, 512);
        let mut cache = TilePyramidCache::new(spec, 32);

        let grandparent = TileKey::new(2, 0, 0);
        let parent_tl = TileKey::new(1, 0, 0);
        cache.mark_resident(grandparent);
        cache.mark_resident(parent_tl);

        let plan = cache.plan(Rect::new(600.0, 100.0, 900.0, 600.0), 1.0, 0);
        assert_eq!(plan.target_level, 0);

        let draw_1_0 = plan
            .draws
            .iter()
            .find(|d| d.target_world_rect == Rect::new(512.0, 0.0, 512.0, 512.0))
            .expect("draw for tile (0, 1, 0) must exist");
        assert!(draw_1_0.is_fallback);
        assert_eq!(draw_1_0.resident_key, parent_tl);
        assert_rect_approx(draw_1_0.sample_uv, Rect::new(0.5, 0.0, 0.5, 0.5), 1e-6);

        let draw_2_1 = plan
            .draws
            .iter()
            .find(|d| d.target_world_rect == Rect::new(1024.0, 512.0, 512.0, 512.0))
            .expect("draw for tile (0, 2, 1) must exist");
        assert!(draw_2_1.is_fallback);
        assert_eq!(draw_2_1.resident_key, grandparent);
        assert_rect_approx(draw_2_1.sample_uv, Rect::new(0.5, 0.25, 0.25, 0.25), 1e-6);
    }

    #[test]
    fn non_multiple_edge_tile_fallback_uv_covers_ancestor_seamlessly() {
        let spec = TilePyramidSpec::new(1000, 700, 512);
        let mut cache = TilePyramidCache::new(spec, 8);
        let root = TileKey::new(1, 0, 0);
        cache.mark_resident(root);

        let plan = cache.plan(Rect::new(0.0, 0.0, 1000.0, 700.0), 1.0, 0);
        assert_eq!(plan.draws.len(), 4);
        assert!(
            plan.draws
                .iter()
                .all(|d| d.is_fallback && d.resident_key == root)
        );

        let total_uv_area: f32 = plan.draws.iter().map(|d| d.sample_uv.area()).sum();
        assert!((total_uv_area - 1.0).abs() < 1e-5);

        let br = plan
            .draws
            .iter()
            .find(|d| d.target_world_rect == Rect::new(512.0, 512.0, 488.0, 188.0))
            .expect("bottom-right edge tile must exist");
        assert_rect_approx(
            br.sample_uv,
            Rect::new(512.0 / 1000.0, 512.0 / 700.0, 488.0 / 1000.0, 188.0 / 700.0),
            1e-6,
        );
    }

    #[test]
    fn load_queue_prioritizes_visible_before_prefetch_and_orders_by_center_distance() {
        let spec = TilePyramidSpec::new(2048, 2048, 512);
        let mut cache = TilePyramidCache::new(spec, 32);

        let viewport = Rect::new(600.0, 600.0, 450.0, 300.0);
        let plan = cache.plan(viewport, 1.0, 1);

        assert_eq!(plan.target_level, 0);
        assert!(plan.draws.is_empty());

        assert_eq!(plan.load_queue[0], TileKey::new(0, 1, 1));
        assert_eq!(plan.load_queue[1], TileKey::new(0, 2, 1));

        assert_eq!(plan.load_queue.len(), 12);

        let vp_c = viewport.center();
        let prefetch_dists: Vec<f64> = plan.load_queue[2..]
            .iter()
            .map(|&k| {
                rect_center_dist_sq(
                    spec.tile_world_rect(k),
                    f64::from(vp_c.x),
                    f64::from(vp_c.y),
                )
            })
            .collect();
        for pair in prefetch_dists.windows(2) {
            assert!(pair[0] <= pair[1] + 1e-6);
        }
    }

    #[test]
    fn lru_eviction_protects_active_and_fallback_tiles() {
        let spec = TilePyramidSpec::new(2048, 2048, 512);
        let mut cache = TilePyramidCache::new(spec, 2);

        let cold_oldest = TileKey::new(0, 3, 3);
        let cold_newer = TileKey::new(0, 3, 2);
        let fallback_parent = TileKey::new(1, 0, 0);
        let visible_hit = TileKey::new(0, 0, 0);

        cache.mark_resident(fallback_parent);
        cache.mark_resident(cold_oldest);
        cache.mark_resident(cold_newer);
        cache.mark_resident(visible_hit);
        assert_eq!(cache.len(), 4);

        let plan = cache.plan(Rect::new(0.0, 0.0, 700.0, 400.0), 1.0, 0);
        assert_eq!(plan.draws.len(), 2);

        assert_eq!(plan.evict_queue, vec![cold_oldest, cold_newer]);
        assert!(!plan.evict_queue.contains(&fallback_parent));
        assert!(!plan.evict_queue.contains(&visible_hit));

        for key in plan.evict_queue {
            cache.evict(key);
            assert!(!cache.contains(key));
        }
        assert_eq!(cache.len(), 2);
        assert!(cache.contains(fallback_parent));
        assert!(cache.contains(visible_hit));

        cache.set_capacity(1);
        let tight_plan = cache.plan(Rect::new(0.0, 0.0, 700.0, 400.0), 1.0, 0);
        assert!(tight_plan.evict_queue.is_empty());
    }

    #[test]
    fn empty_non_finite_and_out_of_bounds_viewports_are_handled_safely() {
        let spec = TilePyramidSpec::new(2048, 2048, 512);
        let mut cache = TilePyramidCache::new(spec, 1);
        let k1 = TileKey::new(0, 0, 0);
        let k2 = TileKey::new(0, 1, 0);
        cache.mark_resident(k1);
        cache.mark_resident(k2);

        let empty_plan = cache.plan(Rect::ZERO, 1.0, 1);
        assert!(empty_plan.draws.is_empty());
        assert!(empty_plan.load_queue.is_empty());
        assert_eq!(empty_plan.evict_queue, vec![k1]);

        let nan_plan = cache.plan(Rect::new(f32::NAN, 0.0, 500.0, 500.0), 1.0, 1);
        assert!(nan_plan.draws.is_empty());
        assert!(nan_plan.load_queue.is_empty());

        let outside_plan = cache.plan(Rect::new(5000.0, 5000.0, 500.0, 500.0), 1.0, 2);
        assert!(outside_plan.draws.is_empty());
        assert!(outside_plan.load_queue.is_empty());
    }

    #[test]
    fn repeated_plan_reuses_scratch_cleanly_and_handles_huge_viewport_coords() {
        let spec = TilePyramidSpec::new(2048, 2048, 512);
        let mut cache = TilePyramidCache::new(spec, 1);
        let top_left = TileKey::new(0, 0, 0);
        let bottom_right = TileKey::new(0, 3, 3);
        cache.mark_resident(top_left);
        cache.mark_resident(bottom_right);

        let p1 = cache.plan(Rect::new(0.0, 0.0, 400.0, 400.0), 1.0, 0);
        assert_eq!(p1.evict_queue, vec![bottom_right]);

        let p2 = cache.plan(Rect::new(1600.0, 1600.0, 400.0, 400.0), 1.0, 0);
        assert_eq!(p2.evict_queue, vec![top_left]);

        let huge = cache.plan(Rect::new(1e30, 1e30, 1e30, 1e30), 1.0, 1);
        assert!(huge.draws.is_empty());
        assert!(huge.load_queue.is_empty());
    }
}
