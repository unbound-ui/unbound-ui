use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};

use unbound_input::{
    CURSOR_ANGLE_BUCKETS, CURSOR_ANGLE_STEP_DEG, CustomCursorId, RotatedCursorKind,
    quantize_cursor_angle_5deg, quantize_cursor_dpr,
};

pub const MAX_CUSTOM_CURSOR_SIZE: u32 = 256;

pub const MAX_CUSTOM_CURSORS: usize = 256;

pub const DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE: u32 = 40;

pub const ROTATED_CURSOR_ANGLE_BUCKETS: usize = CURSOR_ANGLE_BUCKETS;

pub const VECTOR_CURSOR_STEP_DEG: f32 = CURSOR_ANGLE_STEP_DEG;
const ROTATION_CURSOR_BUCKETS: usize = CURSOR_ANGLE_BUCKETS;
const SCALE_CURSOR_BUCKETS: usize = CURSOR_ANGLE_BUCKETS / 2;
const VECTOR_CURSOR_SIZE: u32 = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomCursorBitmap {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub hotspot_x: u32,
    pub hotspot_y: u32,
}

struct CustomCursorEntry {
    bitmap: CustomCursorBitmap,
    pinned: bool,
    #[cfg(target_os = "windows")]
    win32_hcursor: Option<isize>,
}

impl Drop for CustomCursorEntry {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(raw) = self.win32_hcursor.take() {
            destroy_win32_hcursor(raw);
        }
    }
}

pub struct CustomCursorRegistry {
    entries: HashMap<u16, CustomCursorEntry>,
    order: VecDeque<u16>,
    next_id: u16,
    max_capacity: usize,
}

impl Default for CustomCursorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CustomCursorRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(MAX_CUSTOM_CURSORS)
    }

    #[must_use]
    pub fn with_capacity(max_capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            next_id: 1,
            max_capacity: max_capacity.max(1),
        }
    }

    pub fn register(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> Option<CustomCursorId> {
        self.register_with_pin(rgba, width, height, hotspot_x, hotspot_y, false)
    }

    pub fn register_pinned(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> Option<CustomCursorId> {
        self.register_with_pin(rgba, width, height, hotspot_x, hotspot_y, true)
    }

    pub fn pin(&mut self, id: CustomCursorId) -> bool {
        if id.0 == 0 {
            return false;
        }
        if let Some(entry) = self.entries.get_mut(&id.0) {
            entry.pinned = true;
            true
        } else {
            false
        }
    }

    pub fn unpin(&mut self, id: CustomCursorId) -> bool {
        if id.0 == 0 {
            return false;
        }
        if let Some(entry) = self.entries.get_mut(&id.0) {
            entry.pinned = false;
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn is_pinned(&self, id: CustomCursorId) -> bool {
        if id.0 == 0 {
            return false;
        }
        self.entries.get(&id.0).is_some_and(|entry| entry.pinned)
    }

    #[must_use]
    pub fn pinned_len(&self) -> usize {
        self.entries.values().filter(|entry| entry.pinned).count()
    }

    pub fn unregister(&mut self, id: CustomCursorId) -> bool {
        if id.0 == 0 {
            return false;
        }
        if self.entries.remove(&id.0).is_some() {
            self.order.retain(|&existing| existing != id.0);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn lookup_bitmap(&self, id: CustomCursorId) -> Option<CustomCursorBitmap> {
        if id.0 == 0 {
            return None;
        }
        self.entries.get(&id.0).map(|entry| entry.bitmap.clone())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(target_os = "windows")]
    pub fn lookup_or_create_win32_hcursor(&mut self, id: u16) -> Option<isize> {
        if id == 0 {
            return None;
        }
        let entry = self.entries.get_mut(&id)?;
        if let Some(raw) = entry.win32_hcursor {
            return Some(raw);
        }
        let raw = create_win32_hcursor(&entry.bitmap)?;
        entry.win32_hcursor = Some(raw);
        Some(raw)
    }

    fn register_with_pin(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
        pinned: bool,
    ) -> Option<CustomCursorId> {
        if width == 0
            || height == 0
            || width > MAX_CUSTOM_CURSOR_SIZE
            || height > MAX_CUSTOM_CURSOR_SIZE
        {
            return None;
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if rgba.len() != expected_len {
            return None;
        }

        while self.entries.len() >= self.max_capacity {
            if !self.evict_oldest_unpinned() {
                return None;
            }
        }

        let id = self.allocate_id()?;
        let bitmap = CustomCursorBitmap {
            rgba: rgba.to_vec(),
            width,
            height,
            hotspot_x: hotspot_x.min(width - 1),
            hotspot_y: hotspot_y.min(height - 1),
        };
        self.entries.insert(
            id,
            CustomCursorEntry {
                bitmap,
                pinned,
                #[cfg(target_os = "windows")]
                win32_hcursor: None,
            },
        );
        self.order.push_back(id);
        Some(CustomCursorId(id))
    }

    fn evict_oldest_unpinned(&mut self) -> bool {
        let Some(pos) = self.order.iter().position(|id| match self.entries.get(id) {
            Some(entry) => !entry.pinned,
            None => true,
        }) else {
            return false;
        };
        if let Some(evicted) = self.order.remove(pos) {
            self.entries.remove(&evicted);
            return true;
        }
        false
    }

    fn allocate_id(&mut self) -> Option<u16> {
        for _ in 0..u16::MAX {
            let candidate = if self.next_id == 0 { 1 } else { self.next_id };
            self.next_id = if candidate == u16::MAX {
                1
            } else {
                candidate + 1
            };
            if !self.entries.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

static GLOBAL_REGISTRY: LazyLock<Mutex<CustomCursorRegistry>> =
    LazyLock::new(|| Mutex::new(CustomCursorRegistry::new()));

static ROTATION_CURSOR_CACHE: LazyLock<Mutex<[Option<CustomCursorId>; ROTATION_CURSOR_BUCKETS]>> =
    LazyLock::new(|| Mutex::new([None; ROTATION_CURSOR_BUCKETS]));
static SCALE_CURSOR_CACHE: LazyLock<Mutex<[Option<CustomCursorId>; SCALE_CURSOR_BUCKETS]>> =
    LazyLock::new(|| Mutex::new([None; SCALE_CURSOR_BUCKETS]));

#[must_use]
pub fn quantize_angle_5deg(angle_deg: f32) -> (f32, usize) {
    quantize_cursor_angle_5deg(angle_deg)
}

#[inline]
fn scaled_cursor_pixel_size(logical_size: u32, dpr_percent: u16) -> u32 {
    let clamped_logical = logical_size.clamp(1, MAX_CUSTOM_CURSOR_SIZE);
    let scaled = ((clamped_logical as f32) * (dpr_percent as f32 / 100.0)).round() as u32;
    scaled.clamp(1, MAX_CUSTOM_CURSOR_SIZE)
}

#[inline]
fn dist_point_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-6 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    (dx * dx + dy * dy).sqrt()
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn sd_triangle(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let e0x = bx - ax;
    let e0y = by - ay;
    let e1x = cx - bx;
    let e1y = cy - by;
    let e2x = ax - cx;
    let e2y = ay - cy;

    let v0x = px - ax;
    let v0y = py - ay;
    let v1x = px - bx;
    let v1y = py - by;
    let v2x = px - cx;
    let v2y = py - cy;

    let pq0_t = ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y).max(1e-6)).clamp(0.0, 1.0);
    let pq0x = v0x - e0x * pq0_t;
    let pq0y = v0y - e0y * pq0_t;

    let pq1_t = ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y).max(1e-6)).clamp(0.0, 1.0);
    let pq1x = v1x - e1x * pq1_t;
    let pq1y = v1y - e1y * pq1_t;

    let pq2_t = ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y).max(1e-6)).clamp(0.0, 1.0);
    let pq2x = v2x - e2x * pq2_t;
    let pq2y = v2y - e2y * pq2_t;

    let s = (e0x * e2y - e0y * e2x).signum();
    let d0_sq = pq0x * pq0x + pq0y * pq0y;
    let d1_sq = pq1x * pq1x + pq1y * pq1y;
    let d2_sq = pq2x * pq2x + pq2y * pq2y;
    let min_d_sq = d0_sq.min(d1_sq).min(d2_sq);

    let c0 = s * (v0x * e0y - v0y * e0x);
    let c1 = s * (v1x * e1y - v1y * e1x);
    let c2 = s * (v2x * e2y - v2y * e2x);
    let inside = c0.min(c1).min(c2);

    if inside >= 0.0 {
        -min_d_sq.sqrt()
    } else {
        min_d_sq.sqrt()
    }
}

#[inline]
fn shade_cursor_sdf(sd_px: f32, unit: f32) -> [u8; 4] {
    let outline_w = (1.25 * unit).max(1.1);
    let soft_w = (1.15 * unit).max(1.0);
    let total_outer = outline_w + soft_w;
    if sd_px >= total_outer + 0.5 {
        return [0, 0, 0, 0];
    }

    let fill_cov = (0.5 - sd_px).clamp(0.0, 1.0);
    let outline_cov = (outline_w + 0.5 - sd_px).clamp(0.0, 1.0);
    let halo_t = ((total_outer - sd_px) / soft_w).clamp(0.0, 1.0);
    let halo_alpha = halo_t * halo_t * 0.42;

    let alpha = outline_cov.max(halo_alpha);
    if alpha <= 0.0 {
        return [0, 0, 0, 0];
    }

    let r = (24.0 + (255.0 - 24.0) * fill_cov).round() as u8;
    let g = (24.0 + (255.0 - 24.0) * fill_cov).round() as u8;
    let b = (28.0 + (255.0 - 28.0) * fill_cov).round() as u8;
    let a = (alpha * 255.0).round() as u8;
    [r, g, b, a]
}

#[must_use]
pub fn rasterize_rotated_cursor_bitmap(
    kind: RotatedCursorKind,
    angle_deg: f32,
    dpr: f32,
    logical_size: u32,
) -> CustomCursorBitmap {
    let (quantized_deg, _) = quantize_cursor_angle_5deg(angle_deg);
    let dpr_percent = quantize_cursor_dpr(dpr);
    let size = scaled_cursor_pixel_size(logical_size, dpr_percent);
    let half = size as f32 * 0.5;
    let unit = size as f32 / DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE as f32;
    let inv_unit = 1.0 / unit.max(1e-4);

    let rad = quantized_deg.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let mut rgba = vec![0u8; (size as usize) * (size as usize) * 4];

    match kind {
        RotatedCursorKind::Resize => {
            let shaft_half_len = 6.2_f32;
            let shaft_half_thick = 1.35_f32;
            let tip_x = 12.2_f32;
            let base_x = 5.6_f32;
            let base_half_h = 4.6_f32;

            for y in 0..size {
                for x in 0..size {
                    let rx = (x as f32 + 0.5 - half) * inv_unit;
                    let ry = (y as f32 + 0.5 - half) * inv_unit;
                    let lx = rx * cos_a + ry * sin_a;
                    let ly = -rx * sin_a + ry * cos_a;

                    let sd_shaft =
                        dist_point_to_segment(lx, ly, -shaft_half_len, 0.0, shaft_half_len, 0.0)
                            - shaft_half_thick;
                    let sd_right = sd_triangle(
                        lx,
                        ly,
                        tip_x,
                        0.0,
                        base_x,
                        base_half_h,
                        base_x,
                        -base_half_h,
                    );
                    let sd_left = sd_triangle(
                        lx,
                        ly,
                        -tip_x,
                        0.0,
                        -base_x,
                        -base_half_h,
                        -base_x,
                        base_half_h,
                    );
                    let sd = sd_shaft.min(sd_right).min(sd_left);

                    let idx = ((y as usize) * (size as usize) + (x as usize)) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&shade_cursor_sdf(sd * unit, unit));
                }
            }
        }
        RotatedCursorKind::Rotate => {
            let arc_r = 9.0_f32;
            let arc_half_span = 1.05_f32;
            let arc_half_thick = 1.35_f32;
            let head_tip_fwd = 2.6_f32;
            let head_base_back = 2.8_f32;
            let head_half_spread = 3.6_f32;

            let (sin_span, cos_span) = arc_half_span.sin_cos();

            let mut arrow_tris = [(0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32); 2];
            for (slot, sign) in [-1.0_f32, 1.0_f32].into_iter().enumerate() {
                let end_x = arc_r * cos_span;
                let end_y = sign * arc_r * sin_span;
                let tx = -sin_span;
                let ty = sign * cos_span;
                let nx = cos_span;
                let ny = sign * sin_span;

                let tip_x = end_x + tx * head_tip_fwd;
                let tip_y = end_y + ty * head_tip_fwd;
                let bx = end_x - tx * head_base_back;
                let by = end_y - ty * head_base_back;
                arrow_tris[slot] = (
                    tip_x,
                    tip_y,
                    bx + nx * head_half_spread,
                    by + ny * head_half_spread,
                    bx - nx * head_half_spread,
                    by - ny * head_half_spread,
                );
            }

            for y in 0..size {
                for x in 0..size {
                    let rx = (x as f32 + 0.5 - half) * inv_unit;
                    let ry = (y as f32 + 0.5 - half) * inv_unit;
                    let lx = rx * cos_a + ry * sin_a;
                    let ly = -rx * sin_a + ry * cos_a;

                    let r = (lx * lx + ly * ly).sqrt();
                    let theta = ly.atan2(lx);
                    let sd_arc = if theta.abs() <= arc_half_span {
                        (r - arc_r).abs() - arc_half_thick
                    } else {
                        let sign = if theta >= 0.0 { 1.0 } else { -1.0 };
                        let ex = arc_r * cos_span;
                        let ey = sign * arc_r * sin_span;
                        ((lx - ex).powi(2) + (ly - ey).powi(2)).sqrt() - arc_half_thick
                    };

                    let (t0ax, t0ay, t0bx, t0by, t0cx, t0cy) = arrow_tris[0];
                    let (t1ax, t1ay, t1bx, t1by, t1cx, t1cy) = arrow_tris[1];
                    let sd_head0 = sd_triangle(lx, ly, t0ax, t0ay, t0bx, t0by, t0cx, t0cy);
                    let sd_head1 = sd_triangle(lx, ly, t1ax, t1ay, t1bx, t1by, t1cx, t1cy);
                    let sd = sd_arc.min(sd_head0).min(sd_head1);

                    let idx = ((y as usize) * (size as usize) + (x as usize)) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&shade_cursor_sdf(sd * unit, unit));
                }
            }
        }
    }

    CustomCursorBitmap {
        rgba,
        width: size,
        height: size,
        hotspot_x: size / 2,
        hotspot_y: size / 2,
    }
}

#[derive(Debug)]
pub struct QuantizedRotatedCursorCache {
    logical_size: u32,
    dpr_percent: u16,
    resize_buckets: [Option<CustomCursorId>; SCALE_CURSOR_BUCKETS],
    rotate_buckets: [Option<CustomCursorId>; ROTATED_CURSOR_ANGLE_BUCKETS],
}

impl Default for QuantizedRotatedCursorCache {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl QuantizedRotatedCursorCache {
    #[must_use]
    pub fn new(dpr: f32) -> Self {
        Self::with_logical_size(DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE, dpr)
    }

    #[must_use]
    pub fn with_logical_size(logical_size: u32, dpr: f32) -> Self {
        Self {
            logical_size: logical_size.clamp(1, MAX_CUSTOM_CURSOR_SIZE),
            dpr_percent: quantize_cursor_dpr(dpr),
            resize_buckets: [None; SCALE_CURSOR_BUCKETS],
            rotate_buckets: [None; ROTATED_CURSOR_ANGLE_BUCKETS],
        }
    }

    #[must_use]
    pub const fn logical_size(&self) -> u32 {
        self.logical_size
    }

    #[must_use]
    pub const fn dpr_percent(&self) -> u16 {
        self.dpr_percent
    }

    #[must_use]
    pub fn dpr(&self) -> f32 {
        self.dpr_percent as f32 / 100.0
    }

    #[must_use]
    pub fn pixel_size(&self) -> u32 {
        scaled_cursor_pixel_size(self.logical_size, self.dpr_percent)
    }

    #[must_use]
    pub fn cached_len(&self) -> usize {
        self.resize_buckets
            .iter()
            .filter(|slot| slot.is_some())
            .count()
            + self
                .rotate_buckets
                .iter()
                .filter(|slot| slot.is_some())
                .count()
    }

    pub fn sync_dpr_in(&mut self, registry: &mut CustomCursorRegistry, dpr: f32) -> bool {
        let next_dpr = quantize_cursor_dpr(dpr);
        if next_dpr == self.dpr_percent {
            return false;
        }
        self.invalidate_in(registry);
        self.dpr_percent = next_dpr;
        true
    }

    pub fn sync_dpr(&mut self, dpr: f32) -> bool {
        let next_dpr = quantize_cursor_dpr(dpr);
        if next_dpr == self.dpr_percent {
            return false;
        }
        self.invalidate();
        self.dpr_percent = next_dpr;
        true
    }

    pub fn invalidate_in(&mut self, registry: &mut CustomCursorRegistry) {
        for slot in &mut self.resize_buckets {
            if let Some(id) = slot.take() {
                registry.unregister(id);
            }
        }
        for slot in &mut self.rotate_buckets {
            if let Some(id) = slot.take() {
                registry.unregister(id);
            }
        }
    }

    pub fn invalidate(&mut self) {
        if let Ok(mut guard) = GLOBAL_REGISTRY.lock() {
            self.invalidate_in(&mut guard);
        } else {
            self.resize_buckets = [None; SCALE_CURSOR_BUCKETS];
            self.rotate_buckets = [None; ROTATED_CURSOR_ANGLE_BUCKETS];
        }
    }

    #[must_use]
    pub fn get_or_insert_in(
        &mut self,
        registry: &mut CustomCursorRegistry,
        kind: RotatedCursorKind,
        angle_deg: f32,
        dpr: f32,
    ) -> Option<CustomCursorId> {
        self.sync_dpr_in(registry, dpr);
        let (quantized_deg, raw_bucket) = quantize_cursor_angle_5deg(angle_deg);

        let existing = match kind {
            RotatedCursorKind::Resize => self.resize_buckets[raw_bucket % SCALE_CURSOR_BUCKETS],
            RotatedCursorKind::Rotate => self.rotate_buckets[raw_bucket],
        };

        if let Some(id) = existing {
            if registry.lookup_bitmap(id).is_some() {
                return Some(id);
            }
            match kind {
                RotatedCursorKind::Resize => {
                    self.resize_buckets[raw_bucket % SCALE_CURSOR_BUCKETS] = None;
                }
                RotatedCursorKind::Rotate => {
                    self.rotate_buckets[raw_bucket] = None;
                }
            }
        }

        let bitmap =
            rasterize_rotated_cursor_bitmap(kind, quantized_deg, self.dpr(), self.logical_size);
        let id = registry.register(
            &bitmap.rgba,
            bitmap.width,
            bitmap.height,
            bitmap.hotspot_x,
            bitmap.hotspot_y,
        )?;
        match kind {
            RotatedCursorKind::Resize => {
                self.resize_buckets[raw_bucket % SCALE_CURSOR_BUCKETS] = Some(id);
            }
            RotatedCursorKind::Rotate => {
                self.rotate_buckets[raw_bucket] = Some(id);
            }
        }
        Some(id)
    }

    #[must_use]
    pub fn get_or_insert(
        &mut self,
        kind: RotatedCursorKind,
        angle_deg: f32,
        dpr: f32,
    ) -> Option<CustomCursorId> {
        let mut guard = GLOBAL_REGISTRY.lock().ok()?;
        self.get_or_insert_in(&mut guard, kind, angle_deg, dpr)
    }

    #[must_use]
    pub fn resize_cursor_in(
        &mut self,
        registry: &mut CustomCursorRegistry,
        angle_deg: f32,
        dpr: f32,
    ) -> Option<CustomCursorId> {
        self.get_or_insert_in(registry, RotatedCursorKind::Resize, angle_deg, dpr)
    }

    #[must_use]
    pub fn rotate_cursor_in(
        &mut self,
        registry: &mut CustomCursorRegistry,
        angle_deg: f32,
        dpr: f32,
    ) -> Option<CustomCursorId> {
        self.get_or_insert_in(registry, RotatedCursorKind::Rotate, angle_deg, dpr)
    }

    #[must_use]
    pub fn resize_cursor(&mut self, angle_deg: f32, dpr: f32) -> Option<CustomCursorId> {
        self.get_or_insert(RotatedCursorKind::Resize, angle_deg, dpr)
    }

    #[must_use]
    pub fn rotate_cursor(&mut self, angle_deg: f32, dpr: f32) -> Option<CustomCursorId> {
        self.get_or_insert(RotatedCursorKind::Rotate, angle_deg, dpr)
    }
}

#[must_use]
pub fn rasterize_rotation_cursor_rgba(angle_deg: f32) -> CustomCursorBitmap {
    rasterize_rotated_cursor_bitmap(
        RotatedCursorKind::Rotate,
        angle_deg,
        1.0,
        VECTOR_CURSOR_SIZE,
    )
}

#[must_use]
pub fn rasterize_scale_cursor_rgba(angle_deg: f32) -> CustomCursorBitmap {
    rasterize_rotated_cursor_bitmap(
        RotatedCursorKind::Resize,
        angle_deg,
        1.0,
        VECTOR_CURSOR_SIZE,
    )
}

#[must_use]
pub fn rotation_cursor_for_angle_deg(angle_deg: f32) -> Option<CustomCursorId> {
    let (quantized, bucket) = quantize_angle_5deg(angle_deg);
    let mut cache = ROTATION_CURSOR_CACHE.lock().ok()?;
    if let Some(id) = cache[bucket] {
        if lookup_custom_cursor_bitmap(id).is_some() {
            return Some(id);
        }
    }
    let bmp = rasterize_rotation_cursor_rgba(quantized);
    let id = register_custom_cursor(
        &bmp.rgba,
        bmp.width,
        bmp.height,
        bmp.hotspot_x,
        bmp.hotspot_y,
    )?;
    cache[bucket] = Some(id);
    Some(id)
}

#[must_use]
pub fn scale_cursor_for_angle_deg(angle_deg: f32) -> Option<CustomCursorId> {
    let (quantized, raw_bucket) = quantize_angle_5deg(angle_deg);
    let bucket = raw_bucket % SCALE_CURSOR_BUCKETS;
    let mut cache = SCALE_CURSOR_CACHE.lock().ok()?;
    if let Some(id) = cache[bucket] {
        if lookup_custom_cursor_bitmap(id).is_some() {
            return Some(id);
        }
    }
    let bmp = rasterize_scale_cursor_rgba(quantized);
    let id = register_custom_cursor(
        &bmp.rgba,
        bmp.width,
        bmp.height,
        bmp.hotspot_x,
        bmp.hotspot_y,
    )?;
    cache[bucket] = Some(id);
    Some(id)
}

#[must_use]
pub fn register_custom_cursor(
    rgba: &[u8],
    width: u32,
    height: u32,
    hotspot_x: u32,
    hotspot_y: u32,
) -> Option<CustomCursorId> {
    GLOBAL_REGISTRY
        .lock()
        .ok()?
        .register(rgba, width, height, hotspot_x, hotspot_y)
}

#[must_use]
pub fn register_pinned_custom_cursor(
    rgba: &[u8],
    width: u32,
    height: u32,
    hotspot_x: u32,
    hotspot_y: u32,
) -> Option<CustomCursorId> {
    GLOBAL_REGISTRY
        .lock()
        .ok()?
        .register_pinned(rgba, width, height, hotspot_x, hotspot_y)
}

pub fn pin_custom_cursor(id: CustomCursorId) -> bool {
    GLOBAL_REGISTRY
        .lock()
        .map(|mut guard| guard.pin(id))
        .unwrap_or(false)
}

pub fn unpin_custom_cursor(id: CustomCursorId) -> bool {
    GLOBAL_REGISTRY
        .lock()
        .map(|mut guard| guard.unpin(id))
        .unwrap_or(false)
}

#[must_use]
pub fn is_custom_cursor_pinned(id: CustomCursorId) -> bool {
    GLOBAL_REGISTRY
        .lock()
        .map(|guard| guard.is_pinned(id))
        .unwrap_or(false)
}

pub fn unregister_custom_cursor(id: CustomCursorId) -> bool {
    GLOBAL_REGISTRY
        .lock()
        .map(|mut guard| guard.unregister(id))
        .unwrap_or(false)
}

#[must_use]
pub fn lookup_custom_cursor_bitmap(id: CustomCursorId) -> Option<CustomCursorBitmap> {
    GLOBAL_REGISTRY.lock().ok()?.lookup_bitmap(id)
}

#[cfg(target_os = "windows")]
#[must_use]
pub fn lookup_or_create_win32_hcursor(id: u16) -> Option<isize> {
    GLOBAL_REGISTRY
        .lock()
        .ok()?
        .lookup_or_create_win32_hcursor(id)
}

#[cfg(target_os = "windows")]
#[must_use]
pub fn create_win32_hcursor(bitmap: &CustomCursorBitmap) -> Option<isize> {
    use ::windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, HGDIOBJ,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
    use ::windows::core::BOOL;
    use core::ffi::c_void;
    use core::mem::size_of;

    let expected_len = (bitmap.width as usize)
        .checked_mul(bitmap.height as usize)?
        .checked_mul(4)?;
    if bitmap.width == 0
        || bitmap.height == 0
        || bitmap.width > MAX_CUSTOM_CURSOR_SIZE
        || bitmap.height > MAX_CUSTOM_CURSOR_SIZE
        || bitmap.rgba.len() != expected_len
    {
        return None;
    }

    let width_i32 = i32::try_from(bitmap.width).ok()?;
    let height_i32 = i32::try_from(bitmap.height).ok()?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width_i32,
            biHeight: -height_i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = core::ptr::null_mut();
    // SAFETY: `info` 为栈上已初始化的顶向下 32-bit BGRA `BITMAPINFO`，`bits_ptr` 接收 GDI 分配的像素缓冲指针。
    let hbm_color =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }.ok()?;
    if hbm_color.is_invalid() || bits_ptr.is_null() {
        if !hbm_color.is_invalid() {
            // SAFETY: `hbm_color` 为刚创建的 GDI 位图句柄，释放以防泄漏。
            unsafe {
                let _ = DeleteObject(HGDIOBJ(hbm_color.0));
            }
        }
        return None;
    }

    // SAFETY: `CreateDIBSection` 已按 `width * height * 4` 字节分配了连续可写像素缓冲。
    let dst = unsafe { core::slice::from_raw_parts_mut(bits_ptr.cast::<u8>(), expected_len) };
    for (src_px, dst_px) in bitmap.rgba.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        dst_px[0] = src_px[2];
        dst_px[1] = src_px[1];
        dst_px[2] = src_px[0];
        dst_px[3] = src_px[3];
    }

    // SAFETY: `width_i32` 与 `height_i32` 均在 1..=256 范围内，`None` 表示不传入初始位图数据。
    let hbm_mask = unsafe { CreateBitmap(width_i32, height_i32, 1, 1, None) };
    if hbm_mask.is_invalid() {
        // SAFETY: 释放已创建的彩色 DIB 位图句柄。
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        }
        return None;
    }

    let icon_info = ICONINFO {
        fIcon: BOOL(0),
        xHotspot: bitmap.hotspot_x.min(bitmap.width - 1),
        yHotspot: bitmap.hotspot_y.min(bitmap.height - 1),
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    // SAFETY: `icon_info` 持有两个有效 GDI 位图句柄，调用结束后立即释放临时位图句柄。
    let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
    // SAFETY: `CreateIconIndirect` 内部会复制位图数据，此处立即释放两个临时 GDI 位图。
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
    }

    hicon.and_then(|icon| (!icon.is_invalid()).then_some(icon.0 as isize))
}

#[cfg(target_os = "windows")]
fn destroy_win32_hcursor(raw: isize) {
    if raw == 0 {
        return;
    }
    use ::windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
    use core::ffi::c_void;
    // SAFETY: `raw` 由 `CreateIconIndirect` 创建且每个条目独占，销毁后不再使用。
    unsafe {
        let _ = DestroyIcon(HICON(raw as *mut c_void));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32_window::CursorIcon;

    fn solid_rgba(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let count = (width as usize) * (height as usize);
        let mut buf = Vec::with_capacity(count * 4);
        for _ in 0..count {
            buf.extend_from_slice(&rgba);
        }
        buf
    }

    #[test]
    fn register_lookup_and_unregister_roundtrip() {
        let mut registry = CustomCursorRegistry::new();
        let pixels = solid_rgba(16, 16, [255, 128, 64, 255]);
        let id = registry
            .register(&pixels, 16, 16, 4, 8)
            .expect("valid cursor bitmap should register");
        assert_ne!(id.raw(), 0);
        assert_eq!(registry.len(), 1);

        let found = registry
            .lookup_bitmap(id)
            .expect("registered cursor should be retrievable");
        assert_eq!(found.width, 16);
        assert_eq!(found.height, 16);
        assert_eq!(found.hotspot_x, 4);
        assert_eq!(found.hotspot_y, 8);
        assert_eq!(found.rgba, pixels);

        assert!(registry.unregister(id));
        assert!(!registry.unregister(id));
        assert!(registry.lookup_bitmap(id).is_none());
        assert!(registry.is_empty());
    }

    #[test]
    fn rejects_invalid_dimensions_and_buffer_lengths() {
        let mut registry = CustomCursorRegistry::new();
        assert!(registry.register(&[], 0, 16, 0, 0).is_none());
        assert!(registry.register(&[], 16, 0, 0, 0).is_none());
        assert!(
            registry
                .register(&solid_rgba(4, 4, [0, 0, 0, 255]), 257, 1, 0, 0)
                .is_none()
        );
        assert!(
            registry
                .register(&solid_rgba(4, 4, [0, 0, 0, 255]), 1, 257, 0, 0)
                .is_none()
        );
        assert!(registry.register(&[255; 12], 2, 2, 0, 0).is_none());
        assert!(registry.is_empty());
    }

    #[test]
    fn clamps_hotspot_to_bitmap_bounds() {
        let mut registry = CustomCursorRegistry::new();
        let pixels = solid_rgba(8, 12, [10, 20, 30, 255]);
        let id = registry
            .register(&pixels, 8, 12, 999, 500)
            .expect("out-of-bounds hotspot should be clamped");
        let found = registry.lookup_bitmap(id).expect("bitmap should exist");
        assert_eq!(found.hotspot_x, 7);
        assert_eq!(found.hotspot_y, 11);
    }

    #[test]
    fn evicts_oldest_entry_when_capacity_exceeded() {
        let mut registry = CustomCursorRegistry::with_capacity(3);
        let pixels = solid_rgba(4, 4, [255, 255, 255, 255]);
        let id1 = registry.register(&pixels, 4, 4, 0, 0).unwrap();
        let id2 = registry.register(&pixels, 4, 4, 1, 1).unwrap();
        let id3 = registry.register(&pixels, 4, 4, 2, 2).unwrap();
        assert_eq!(registry.len(), 3);

        let id4 = registry.register(&pixels, 4, 4, 3, 3).unwrap();
        assert_eq!(registry.len(), 3);
        assert!(registry.lookup_bitmap(id1).is_none());
        assert!(registry.lookup_bitmap(id2).is_some());
        assert!(registry.lookup_bitmap(id3).is_some());
        assert!(registry.lookup_bitmap(id4).is_some());
    }

    #[test]
    fn pinned_entries_are_skipped_during_fifo_eviction() {
        let mut registry = CustomCursorRegistry::with_capacity(3);
        let pixels = solid_rgba(4, 4, [255, 255, 255, 255]);

        let pinned1 = registry.register_pinned(&pixels, 4, 4, 0, 0).unwrap();
        let unpinned2 = registry.register(&pixels, 4, 4, 1, 1).unwrap();
        let pinned3 = registry.register(&pixels, 4, 4, 2, 2).unwrap();
        assert!(registry.pin(pinned3));
        assert!(registry.is_pinned(pinned1));
        assert!(!registry.is_pinned(unpinned2));
        assert!(registry.is_pinned(pinned3));
        assert_eq!(registry.pinned_len(), 2);

        let unpinned4 = registry.register(&pixels, 4, 4, 3, 3).unwrap();
        assert_eq!(registry.len(), 3);
        assert!(registry.lookup_bitmap(pinned1).is_some());
        assert!(registry.lookup_bitmap(unpinned2).is_none());
        assert!(registry.lookup_bitmap(pinned3).is_some());
        assert!(registry.lookup_bitmap(unpinned4).is_some());

        assert!(registry.unpin(pinned1));
        assert!(!registry.is_pinned(pinned1));
        assert_eq!(registry.pinned_len(), 1);

        let unpinned5 = registry.register(&pixels, 4, 4, 1, 2).unwrap();
        assert!(registry.lookup_bitmap(pinned1).is_none());
        assert!(registry.lookup_bitmap(pinned3).is_some());
        assert!(registry.lookup_bitmap(unpinned4).is_some());
        assert!(registry.lookup_bitmap(unpinned5).is_some());
    }

    #[test]
    fn register_returns_none_when_all_slots_are_pinned() {
        let mut registry = CustomCursorRegistry::with_capacity(2);
        let pixels = solid_rgba(4, 4, [120, 200, 255, 255]);

        let p1 = registry.register_pinned(&pixels, 4, 4, 0, 0).unwrap();
        let p2 = registry.register_pinned(&pixels, 4, 4, 1, 1).unwrap();
        assert!(registry.register(&pixels, 4, 4, 2, 2).is_none());
        assert!(registry.register_pinned(&pixels, 4, 4, 2, 2).is_none());
        assert_eq!(registry.len(), 2);
        assert!(registry.lookup_bitmap(p1).is_some());
        assert!(registry.lookup_bitmap(p2).is_some());

        assert!(registry.unregister(p1));
        let p3 = registry.register(&pixels, 4, 4, 2, 2).unwrap();
        assert!(registry.lookup_bitmap(p2).is_some());
        assert!(registry.lookup_bitmap(p3).is_some());
    }

    #[test]
    fn pin_and_unpin_reject_zero_and_missing_ids() {
        let mut registry = CustomCursorRegistry::new();
        assert!(!registry.pin(CustomCursorId(0)));
        assert!(!registry.unpin(CustomCursorId(0)));
        assert!(!registry.is_pinned(CustomCursorId(0)));
        assert!(!registry.pin(CustomCursorId(99)));
        assert!(!registry.unpin(CustomCursorId(99)));
        assert!(!registry.is_pinned(CustomCursorId(99)));
    }

    #[test]
    fn cursor_icon_u32_roundtrip_covers_standard_and_custom() {
        let standard = [
            CursorIcon::Default,
            CursorIcon::Pointer,
            CursorIcon::Text,
            CursorIcon::Grab,
            CursorIcon::Grabbing,
            CursorIcon::Crosshair,
            CursorIcon::Move,
            CursorIcon::NsResize,
            CursorIcon::EwResize,
            CursorIcon::NwseResize,
            CursorIcon::NeswResize,
            CursorIcon::NotAllowed,
            CursorIcon::Hidden,
        ];
        for icon in standard {
            let encoded = icon.to_u32();
            assert_eq!(CursorIcon::from_u32(encoded), icon);
        }

        let custom = CursorIcon::Custom(1234);
        assert_eq!(custom.to_u32(), 0x1_0000 | 1234);
        assert_eq!(CursorIcon::from_u32(custom.to_u32()), custom);
        assert_eq!(CursorIcon::from_u32(0xDEAD_BEEF), CursorIcon::Default);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn win32_create_and_destroy_custom_hcursor() {
        let mut registry = CustomCursorRegistry::new();
        let pixels = solid_rgba(16, 16, [255, 0, 0, 255]);
        let id = registry
            .register(&pixels, 16, 16, 8, 8)
            .expect("register should succeed");
        let hcursor = registry
            .lookup_or_create_win32_hcursor(id.raw())
            .expect("CreateIconIndirect should produce a non-null HCURSOR");
        assert_ne!(hcursor, 0);
        assert_eq!(
            registry.lookup_or_create_win32_hcursor(id.raw()),
            Some(hcursor)
        );
        assert!(registry.unregister(id));
    }

    #[test]
    fn rotation_and_scale_cursors_quantize_to_5_deg_and_cache() {
        assert_eq!(quantize_angle_5deg(0.0), (0.0, 0));
        assert_eq!(quantize_angle_5deg(2.4), (0.0, 0));
        assert_eq!(quantize_angle_5deg(2.6), (5.0, 1));
        assert_eq!(quantize_angle_5deg(-5.0), (355.0, 71));

        let rot1 = rotation_cursor_for_angle_deg(12.2).expect("rotation cursor");
        let rot2 = rotation_cursor_for_angle_deg(11.9).expect("same 5deg bucket");
        assert_eq!(rot1, rot2);

        let bmp = lookup_custom_cursor_bitmap(rot1).expect("cached bitmap");
        assert_eq!(bmp.width, 32);
        assert_eq!(bmp.height, 32);
        assert_eq!(bmp.hotspot_x, 16);
        assert_eq!(bmp.hotspot_y, 16);
        assert!(bmp.rgba.chunks_exact(4).any(|px| px[3] > 0));

        let sc1 = scale_cursor_for_angle_deg(45.0).expect("scale cursor");
        let sc2 = scale_cursor_for_angle_deg(225.0).expect("180deg symmetric bucket");
        assert_eq!(sc1, sc2);
    }

    #[test]
    fn quantized_rotated_cursor_cache_uses_40x40_center_hotspot_and_5deg_buckets() {
        let mut registry = CustomCursorRegistry::new();
        let mut cache = QuantizedRotatedCursorCache::new(1.0);
        assert_eq!(cache.logical_size(), DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE);
        assert_eq!(cache.dpr_percent(), 100);
        assert_eq!(cache.pixel_size(), 40);

        let r1 = cache
            .rotate_cursor_in(&mut registry, 14.2, 1.0)
            .expect("rotate cursor");
        let r2 = cache
            .rotate_cursor_in(&mut registry, 15.8, 1.0)
            .expect("same 15deg bucket");
        assert_eq!(r1, r2);
        let r_opp = cache
            .rotate_cursor_in(&mut registry, 195.0, 1.0)
            .expect("opposite rotate angle is distinct");
        assert_ne!(r1, r_opp);

        let bmp = registry.lookup_bitmap(r1).expect("cached rotate bitmap");
        assert_eq!(bmp.width, 40);
        assert_eq!(bmp.height, 40);
        assert_eq!(bmp.hotspot_x, 20);
        assert_eq!(bmp.hotspot_y, 20);

        let s1 = cache
            .resize_cursor_in(&mut registry, 30.0, 1.0)
            .expect("resize cursor");
        let s2 = cache
            .resize_cursor_in(&mut registry, 210.0, 1.0)
            .expect("180deg symmetric resize bucket");
        assert_eq!(s1, s2);
        assert_eq!(cache.cached_len(), 3);
    }

    #[test]
    fn quantized_rotated_cursor_cache_invalidates_and_rerasterizes_on_dpr_change() {
        let mut registry = CustomCursorRegistry::new();
        let mut cache = QuantizedRotatedCursorCache::new(1.0);

        let id_1x = cache
            .resize_cursor_in(&mut registry, 0.0, 1.0)
            .expect("1x resize cursor");
        let bmp_1x = registry.lookup_bitmap(id_1x).expect("1x bitmap");
        assert_eq!((bmp_1x.width, bmp_1x.height), (40, 40));
        assert_eq!((bmp_1x.hotspot_x, bmp_1x.hotspot_y), (20, 20));

        let id_2x = cache
            .resize_cursor_in(&mut registry, 0.0, 2.0)
            .expect("2x resize cursor");
        assert_eq!(cache.dpr_percent(), 200);
        assert_eq!(cache.pixel_size(), 80);
        assert!(registry.lookup_bitmap(id_1x).is_none());

        let bmp_2x = registry.lookup_bitmap(id_2x).expect("2x bitmap");
        assert_eq!((bmp_2x.width, bmp_2x.height), (80, 80));
        assert_eq!((bmp_2x.hotspot_x, bmp_2x.hotspot_y), (40, 40));
        assert_eq!(cache.cached_len(), 1);
    }

    #[test]
    fn quantized_rotated_cursor_cache_respects_pinned_registry_slots() {
        let mut registry = CustomCursorRegistry::with_capacity(4);
        let pinned_tool = registry
            .register_pinned(&solid_rgba(8, 8, [255, 0, 255, 255]), 8, 8, 4, 4)
            .expect("pinned tool cursor");

        let mut cache = QuantizedRotatedCursorCache::new(1.5);
        for step in 0..12 {
            let angle = (step as f32) * 15.0;
            let id = cache
                .rotate_cursor_in(&mut registry, angle, 1.5)
                .expect("should still register into remaining unpinned slots");
            assert!(registry.lookup_bitmap(id).is_some());
            assert!(registry.lookup_bitmap(pinned_tool).is_some());
        }
        assert_eq!(registry.len(), 4);
        assert!(registry.is_pinned(pinned_tool));
    }

    #[test]
    fn rasterize_rotated_cursor_bitmap_is_headless_safe_and_contrasty() {
        for kind in [RotatedCursorKind::Resize, RotatedCursorKind::Rotate] {
            let bmp = rasterize_rotated_cursor_bitmap(kind, 37.5, 1.5, 40);
            assert_eq!(bmp.width, 60);
            assert_eq!(bmp.height, 60);
            assert_eq!(bmp.hotspot_x, 30);
            assert_eq!(bmp.hotspot_y, 30);
            assert_eq!(bmp.rgba.len(), 60 * 60 * 4);

            let has_white_fill = bmp
                .rgba
                .chunks_exact(4)
                .any(|px| px[0] >= 245 && px[1] >= 245 && px[2] >= 245 && px[3] >= 245);
            let has_dark_outline = bmp
                .rgba
                .chunks_exact(4)
                .any(|px| px[0] <= 40 && px[1] <= 40 && px[2] <= 45 && px[3] >= 180);
            let has_transparent_bg = bmp.rgba.chunks_exact(4).any(|px| px[3] == 0);
            assert!(has_white_fill);
            assert!(has_dark_outline);
            assert!(has_transparent_bg);
        }

        let fallback = rasterize_rotated_cursor_bitmap(
            RotatedCursorKind::Resize,
            f32::NAN,
            f32::NEG_INFINITY,
            0,
        );
        assert_eq!(fallback.width, 1);
        assert_eq!(fallback.height, 1);
        assert_eq!(fallback.hotspot_x, 0);
        assert_eq!(fallback.hotspot_y, 0);
    }
}
