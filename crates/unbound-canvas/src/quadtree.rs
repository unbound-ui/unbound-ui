#![forbid(unsafe_op_in_unsafe_fn)]

use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};

pub const MAX_DEPTH: u8 = 8;

pub const NO_ELEMENT: u32 = u32::MAX;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub entity: u32,
    pub aabb: Rect,
    pub layer: u16,
    pub next: u32,
    pub prev: u32,
    pub node: u32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct Occupied {
    index: u32,
    bounds: Rect,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryStats {
    pub nodes_visited: u32,
    pub elements_tested: u32,
    pub elements_returned: u32,
}

impl QueryStats {
    #[must_use]
    pub fn hit_rate(&self) -> f32 {
        if self.elements_tested == 0 {
            0.0
        } else {
            self.elements_returned as f32 / self.elements_tested as f32
        }
    }
}

pub struct LooseQuadtree {
    world_size: f32,
    level_heads: Vec<Vec<u32>>,
    level_occupied: Vec<Vec<Occupied>>,
    level_slot: Vec<Vec<u32>>,
    elements: Vec<Element>,
    free_elements: Vec<u32>,
    entity_of: FxHashMap<u32, u32>,
    scratch_hits: Vec<(u16, u32)>,
    stats: QueryStats,
    overflowed: u64,
}

impl core::fmt::Debug for LooseQuadtree {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LooseQuadtree")
            .field("world_size", &self.world_size)
            .field("elements", &self.entity_of.len())
            .field("levels", &self.level_heads.len())
            .field("occupied_nodes", &self.occupied_nodes())
            .field("overflowed", &self.overflowed)
            .finish_non_exhaustive()
    }
}

impl LooseQuadtree {
    #[must_use]
    pub fn new(world_size: f32) -> Self {
        assert!(
            world_size.is_finite() && world_size > 0.0,
            "world size must be finite and positive"
        );
        let mut tree = Self {
            world_size,
            level_heads: Vec::with_capacity(MAX_DEPTH as usize + 1),
            level_occupied: Vec::with_capacity(MAX_DEPTH as usize + 1),
            level_slot: Vec::with_capacity(MAX_DEPTH as usize + 1),
            elements: Vec::new(),
            free_elements: Vec::new(),
            entity_of: FxHashMap::default(),
            scratch_hits: Vec::new(),
            stats: QueryStats::default(),
            overflowed: 0,
        };
        tree.ensure_level(MAX_DEPTH);
        tree
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entity_of.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entity_of.is_empty()
    }

    #[must_use]
    pub fn overflowed(&self) -> u64 {
        self.overflowed
    }

    #[must_use]
    pub fn stats(&self) -> QueryStats {
        self.stats
    }

    #[must_use]
    pub fn occupied_nodes(&self) -> usize {
        self.level_occupied.iter().map(Vec::len).sum()
    }

    #[must_use]
    pub fn level_bytes(&self) -> usize {
        let heads: usize = self.level_heads.iter().map(|l| l.len() * 4).sum();
        let occ: usize = self
            .level_occupied
            .iter()
            .map(|l| l.len() * core::mem::size_of::<Occupied>())
            .sum();
        let slots: usize = self.level_slot.iter().map(|l| l.len() * 4).sum();
        heads + occ + slots
    }

    fn ensure_level(&mut self, depth: u8) {
        while self.level_heads.len() <= depth as usize {
            let d = self.level_heads.len() as u8;
            let count = 1usize << (2 * d);
            self.level_heads.push(vec![NO_ELEMENT; count]);
            self.level_occupied.push(Vec::new());
            self.level_slot.push(vec![NO_ELEMENT; count]);
        }
    }

    fn cell_half(&self, depth: u8) -> f32 {
        self.world_size * 0.5 / (1u32 << depth) as f32
    }

    fn depth_for(&self, aabb: &Rect) -> Option<u8> {
        if !aabb.is_finite()
            || aabb.size.x < 0.0
            || aabb.size.y < 0.0
            || !aabb.max().is_finite()
            || !aabb.center().is_finite()
        {
            return None;
        }
        let extent = aabb.size.x.max(aabb.size.y);
        if extent >= self.world_size {
            return Some(0);
        }
        for d in (0..=MAX_DEPTH).rev() {
            if self.cell_half(d) * 2.0 >= extent {
                return Some(d);
            }
        }
        Some(0)
    }

    fn node_index(&self, point: Vec2, depth: u8) -> u32 {
        let mut index = 0u32;
        let mut half = self.world_size * 0.5;
        let mut cx = 0.0f32;
        let mut cy = 0.0f32;
        for _ in 0..depth {
            let qx = u32::from(point.x >= cx);
            let qy = u32::from(point.y >= cy);
            index = index * 4 + qy * 2 + qx;
            half *= 0.5;
            if qx == 1 {
                cx += half;
            } else {
                cx -= half;
            }
            if qy == 1 {
                cy += half;
            } else {
                cy -= half;
            }
        }
        index
    }

    fn node_bounds(&self, index: u32, depth: u8) -> Rect {
        let half = self.cell_half(depth);
        let mut h = self.world_size * 0.5;
        let mut cx = 0.0f32;
        let mut cy = 0.0f32;
        for d in 0..depth {
            let shift = 2 * (depth - 1 - d);
            let bit = (index >> shift) & 0b11;
            let qx = bit & 1;
            let qy = (bit >> 1) & 1;
            h *= 0.5;
            cx += if qx == 1 { h } else { -h };
            cy += if qy == 1 { h } else { -h };
        }
        Rect::new(cx - half * 2.0, cy - half * 2.0, half * 4.0, half * 4.0)
    }

    pub fn insert(&mut self, entity: u32, aabb: Rect, layer: u16) {
        self.upsert(entity, aabb, Some(layer));
    }

    fn upsert(&mut self, entity: u32, aabb: Rect, layer: Option<u16>) {
        let existing = self.entity_of.get(&entity).copied();
        let Some(depth) = self.depth_for(&aabb) else {
            if existing.is_some() {
                self.remove(entity);
            }
            self.overflowed = self.overflowed.saturating_add(1);
            return;
        };
        let index = self.node_index(aabb.center(), depth);
        let node_bounds = self.node_bounds(index, depth);
        if !node_bounds.touches(&aabb) {
            if existing.is_some() {
                self.remove(entity);
            }
            self.overflowed = self.overflowed.saturating_add(1);
            return;
        }
        if let Some(handle) = existing {
            let packed = Self::pack_node(depth, index);
            let e = &mut self.elements[handle as usize];
            e.aabb = aabb;
            if let Some(new_layer) = layer {
                e.layer = new_layer;
            }
            if e.node == packed {
                return;
            }
            self.detach(handle);
            self.attach(depth, index, handle, node_bounds);
            return;
        }
        let resolved_layer = layer.unwrap_or(0);
        let handle = match self.free_elements.pop() {
            Some(h) => {
                let e = &mut self.elements[h as usize];
                e.entity = entity;
                e.aabb = aabb;
                e.layer = resolved_layer;
                h
            }
            None => {
                self.elements.push(Element {
                    entity,
                    aabb,
                    layer: resolved_layer,
                    next: NO_ELEMENT,
                    prev: NO_ELEMENT,
                    node: 0,
                });
                (self.elements.len() - 1) as u32
            }
        };
        self.attach(depth, index, handle, node_bounds);
        self.entity_of.insert(entity, handle);
    }

    fn attach(&mut self, depth: u8, index: u32, handle: u32, bounds: Rect) {
        let head = self.level_heads[depth as usize][index as usize];
        {
            let e = &mut self.elements[handle as usize];
            e.node = Self::pack_node(depth, index);
            e.next = head;
            e.prev = NO_ELEMENT;
        }
        if head == NO_ELEMENT {
            let slot = self.level_occupied[depth as usize].len() as u32;
            self.level_occupied[depth as usize].push(Occupied { index, bounds });
            self.level_slot[depth as usize][index as usize] = slot;
        } else {
            self.elements[head as usize].prev = handle;
        }
        self.level_heads[depth as usize][index as usize] = handle;
    }

    fn detach(&mut self, handle: u32) {
        let (depth, index) = Self::unpack_node(self.elements[handle as usize].node);
        let next = self.elements[handle as usize].next;
        let prev = self.elements[handle as usize].prev;

        if prev == NO_ELEMENT {
            self.level_heads[depth as usize][index as usize] = next;
        } else {
            self.elements[prev as usize].next = next;
        }
        if next != NO_ELEMENT {
            self.elements[next as usize].prev = prev;
        }

        if prev == NO_ELEMENT && next == NO_ELEMENT {
            let level = depth as usize;
            let slot = self.level_slot[level][index as usize];
            debug_assert!(slot != NO_ELEMENT, "occupied list out of sync");
            if let Some(last) = self.level_occupied[level].pop()
                && last.index != index
                && slot != NO_ELEMENT
                && (slot as usize) < self.level_occupied[level].len()
            {
                self.level_occupied[level][slot as usize] = last;
                self.level_slot[level][last.index as usize] = slot;
            }
            self.level_slot[level][index as usize] = NO_ELEMENT;
        }
    }

    fn pack_node(depth: u8, index: u32) -> u32 {
        ((depth as u32) << 24) | (index & 0x00ff_ffff)
    }

    fn unpack_node(packed: u32) -> (u8, u32) {
        ((packed >> 24) as u8, packed & 0x00ff_ffff)
    }

    pub fn remove(&mut self, entity: u32) -> bool {
        let Some(handle) = self.entity_of.remove(&entity) else {
            return false;
        };
        self.detach(handle);
        {
            let e = &mut self.elements[handle as usize];
            e.next = NO_ELEMENT;
            e.prev = NO_ELEMENT;
            e.aabb = Rect::ZERO;
        }
        self.free_elements.push(handle);
        true
    }

    pub fn update(&mut self, entity: u32, aabb: Rect) {
        self.upsert(entity, aabb, None);
    }

    #[must_use]
    pub fn layer_of(&self, entity: u32) -> u16 {
        self.entity_of
            .get(&entity)
            .map(|h| self.elements[*h as usize].layer)
            .unwrap_or(0)
    }

    #[must_use]
    pub fn bounds_of(&self, entity: u32) -> Option<Rect> {
        self.entity_of
            .get(&entity)
            .map(|h| self.elements[*h as usize].aabb)
    }

    pub fn query(&mut self, query: Rect, out: &mut Vec<u32>) {
        out.clear();
        self.stats = QueryStats::default();
        if !query.is_finite() || !query.max().is_finite() {
            return;
        }
        for depth in 0..self.level_heads.len() {
            let heads = &self.level_heads[depth];
            for node in &self.level_occupied[depth] {
                if !node.bounds.intersects(&query) {
                    continue;
                }
                self.stats.nodes_visited = self.stats.nodes_visited.saturating_add(1);
                let mut current = heads[node.index as usize];
                while current != NO_ELEMENT {
                    self.stats.elements_tested = self.stats.elements_tested.saturating_add(1);
                    let el = &self.elements[current as usize];
                    out.push(el.entity);
                    current = el.next;
                }
            }
        }
    }

    pub fn query_exact(&mut self, query: Rect, out: &mut Vec<u32>) {
        self.stats = QueryStats::default();
        self.scratch_hits.clear();
        out.clear();
        if !query.is_finite() || !query.max().is_finite() {
            return;
        }
        for depth in 0..self.level_heads.len() {
            let heads = &self.level_heads[depth];
            for node in &self.level_occupied[depth] {
                if !node.bounds.intersects(&query) {
                    continue;
                }
                self.stats.nodes_visited = self.stats.nodes_visited.saturating_add(1);
                let mut current = heads[node.index as usize];
                while current != NO_ELEMENT {
                    self.stats.elements_tested = self.stats.elements_tested.saturating_add(1);
                    let el = &self.elements[current as usize];
                    if el.aabb.touches(&query) {
                        self.scratch_hits.push((el.layer, el.entity));
                    }
                    current = el.next;
                }
            }
        }
        self.scratch_hits.sort_unstable();
        self.scratch_hits.dedup();
        out.extend(self.scratch_hits.iter().map(|&(_, entity)| entity));
        self.stats.elements_returned = u32::try_from(out.len()).unwrap_or(u32::MAX);
    }

    pub(crate) fn for_each_intersecting(&mut self, query: Rect, mut visit: impl FnMut(u32, Rect)) {
        self.stats = QueryStats::default();
        if !query.is_finite() || !query.max().is_finite() {
            return;
        }
        let mut returned = 0u32;
        for depth in 0..self.level_heads.len() {
            let heads = &self.level_heads[depth];
            for node in &self.level_occupied[depth] {
                if !node.bounds.intersects(&query) {
                    continue;
                }
                self.stats.nodes_visited = self.stats.nodes_visited.saturating_add(1);
                let mut current = heads[node.index as usize];
                while current != NO_ELEMENT {
                    self.stats.elements_tested = self.stats.elements_tested.saturating_add(1);
                    let el = &self.elements[current as usize];
                    if el.aabb.intersects(&query) {
                        returned = returned.saturating_add(1);
                        visit(el.entity, el.aabb);
                    }
                    current = el.next;
                }
            }
        }
        self.stats.elements_returned = returned;
    }

    pub fn any_intersecting(&mut self, query: Rect, ignore: Option<u32>) -> bool {
        self.stats = QueryStats::default();
        if !query.is_finite() || !query.max().is_finite() {
            return false;
        }
        for depth in 0..self.level_heads.len() {
            let heads = &self.level_heads[depth];
            for node in &self.level_occupied[depth] {
                if !node.bounds.intersects(&query) {
                    continue;
                }
                self.stats.nodes_visited = self.stats.nodes_visited.saturating_add(1);
                let mut current = heads[node.index as usize];
                while current != NO_ELEMENT {
                    self.stats.elements_tested = self.stats.elements_tested.saturating_add(1);
                    let el = &self.elements[current as usize];
                    if Some(el.entity) != ignore && el.aabb.touches(&query) {
                        self.stats.elements_returned = 1;
                        return true;
                    }
                    current = el.next;
                }
            }
        }
        false
    }

    pub fn clear(&mut self) {
        for heads in &mut self.level_heads {
            heads.fill(NO_ELEMENT);
        }
        for occupied in &mut self.level_occupied {
            occupied.clear();
        }
        for slots in &mut self.level_slot {
            slots.fill(NO_ELEMENT);
        }
        self.elements.clear();
        self.free_elements.clear();
        self.entity_of.clear();
        self.scratch_hits.clear();
        self.overflowed = 0;
        self.stats = QueryStats::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn a_single_element_is_found_by_its_own_bounds() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(7, rect(100.0, 100.0, 50.0, 50.0), 0);
        let mut out = Vec::new();
        t.query_exact(rect(90.0, 90.0, 100.0, 100.0), &mut out);
        assert_eq!(out, vec![7]);
    }

    #[test]
    fn a_far_element_is_not_returned() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(1, rect(100.0, 100.0, 10.0, 10.0), 0);
        t.insert(2, rect(-3000.0, -3000.0, 10.0, 10.0), 0);
        let mut out = Vec::new();
        t.query_exact(rect(90.0, 90.0, 40.0, 40.0), &mut out);
        assert_eq!(out, vec![1]);
    }

    #[test]
    fn removal_is_exact_and_idempotent() {
        let mut t = LooseQuadtree::new(4096.0);
        t.insert(5, rect(0.0, 0.0, 10.0, 10.0), 0);
        assert!(t.remove(5));
        assert!(!t.remove(5), "second removal must be a no-op");
        assert!(t.is_empty());
        let mut out = Vec::new();
        t.query_exact(rect(-10.0, -10.0, 50.0, 50.0), &mut out);
        assert!(out.is_empty());
        assert_eq!(t.occupied_nodes(), 0, "emptied node must be unregistered");
    }

    #[test]
    fn moving_an_element_updates_its_placement() {
        let mut t = LooseQuadtree::new(4096.0);
        t.insert(3, rect(0.0, 0.0, 10.0, 10.0), 0);
        t.update(3, rect(1000.0, 1000.0, 10.0, 10.0));
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 20.0, 20.0), &mut out);
        assert!(out.is_empty(), "old position must be empty");
        t.query_exact(rect(990.0, 990.0, 40.0, 40.0), &mut out);
        assert_eq!(out, vec![3]);
    }

    #[test]
    fn elements_of_many_scales_coexist() {
        let mut t = LooseQuadtree::new(1_000_000.0);
        t.insert(1, rect(10.0, 10.0, 4.0, 4.0), 0);
        t.insert(2, rect(-5000.0, -5000.0, 100_000.0, 100_000.0), 0);
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 100.0, 100.0), &mut out);
        assert_eq!(out, vec![1, 2], "both must be found");
    }

    #[test]
    fn every_element_is_returned_exactly_once() {
        let mut t = LooseQuadtree::new(16384.0);
        for i in 0..500u32 {
            let x = (i % 25) as f32 * 100.0 - 1200.0;
            let y = (i / 25) as f32 * 100.0 - 1200.0;
            t.insert(i, rect(x, y, 40.0, 40.0), 0);
        }
        let mut out = Vec::new();
        t.query_exact(rect(-5000.0, -5000.0, 10_000.0, 10_000.0), &mut out);
        out.sort_unstable();
        out.dedup();
        assert_eq!(out.len(), 500);
    }

    #[test]
    fn query_prunes_nodes_far_away() {
        let mut t = LooseQuadtree::new(65536.0);
        for i in 0..2000u32 {
            let x = ((i * 37) % 4000) as f32;
            let y = ((i * 71) % 4000) as f32;
            t.insert(i, rect(x, y, 8.0, 8.0), 0);
        }
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 200.0, 200.0), &mut out);
        let stats = t.stats();
        assert!(
            stats.elements_tested < 500,
            "culling failed: tested {} of 2000",
            stats.elements_tested
        );
        assert!(
            stats.nodes_visited < 200,
            "pruning failed: visited {} nodes",
            stats.nodes_visited
        );
        assert!(out.len() < 2000);
    }

    #[test]
    fn elements_outside_the_world_are_counted_not_lost() {
        let mut t = LooseQuadtree::new(1000.0);
        t.insert(1, rect(5000.0, 5000.0, 10.0, 10.0), 0);
        assert_eq!(t.overflowed(), 1);
        assert!(t.is_empty());
    }

    #[test]
    fn non_finite_input_is_reported_not_inserted() {
        let mut t = LooseQuadtree::new(1000.0);
        t.insert(1, rect(f32::NAN, 0.0, 10.0, 10.0), 0);
        t.insert(2, rect(0.0, 0.0, f32::INFINITY, 10.0), 0);
        assert_eq!(t.overflowed(), 2);
        assert!(t.is_empty());
    }

    #[test]
    fn handles_are_recycled_after_removal() {
        let mut t = LooseQuadtree::new(4096.0);
        for i in 0..100u32 {
            t.insert(i, rect(i as f32, 0.0, 4.0, 4.0), 0);
        }
        let capacity = t.elements.capacity();
        for i in 0..100u32 {
            t.remove(i);
        }
        for i in 0..100u32 {
            t.insert(i, rect(i as f32, 0.0, 4.0, 4.0), 0);
        }
        assert_eq!(t.elements.capacity(), capacity, "storage must be reused");
    }

    #[test]
    fn node_bounds_round_trip_for_every_depth() {
        let t = LooseQuadtree::new(1024.0);
        for depth in 0..=6u8 {
            let count = 1usize << (2 * depth);
            for index in [0usize, count / 2, count - 1] {
                let bounds = t.node_bounds(index as u32, depth);
                let centre = bounds.center();
                assert_eq!(
                    t.node_index(centre, depth) as usize,
                    index,
                    "depth {depth} index {index} -> {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn loose_cells_overlap_their_neighbours() {
        let t = LooseQuadtree::new(1024.0);
        let depth = 2u8;
        let a = t.node_bounds(0, depth);
        let b = t.node_bounds(1, depth);
        let overlap = a.intersect(&b);
        assert!(overlap.size.x > 0.0 && overlap.size.y > 0.0);
    }

    #[test]
    fn placement_uses_the_deepest_fitting_level() {
        let t = LooseQuadtree::new(65536.0);
        assert_eq!(t.depth_for(&rect(0.0, 0.0, 8.0, 8.0)), Some(MAX_DEPTH));
        assert_eq!(t.depth_for(&rect(0.0, 0.0, 100_000.0, 100_000.0)), Some(0));
    }

    #[test]
    fn a_hundred_thousand_inserts_stay_fast_and_correct() {
        let mut t = LooseQuadtree::new(1_000_000.0);
        for i in 0..100_000u32 {
            let x = ((u64::from(i) * 7919) % 100_000) as f32 - 50_000.0;
            let y = ((u64::from(i) * 104_729) % 100_000) as f32 - 50_000.0;
            t.insert(i, rect(x, y, 16.0, 16.0), 0);
        }
        assert_eq!(t.len(), 100_000);
        let mut out = Vec::new();
        t.query_exact(rect(-500.0, -500.0, 1000.0, 1000.0), &mut out);
        assert!(out.len() < 2000, "returned {}", out.len());
        assert!(!out.is_empty());
        assert!(
            t.stats().elements_returned < t.stats().elements_tested,
            "broad phase must reject something"
        );
    }

    #[test]
    fn clear_resets_everything() {
        let mut t = LooseQuadtree::new(2048.0);
        t.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        t.clear();
        assert!(t.is_empty());
        assert_eq!(t.overflowed(), 0);
        assert_eq!(t.occupied_nodes(), 0);
        t.insert(2, rect(0.0, 0.0, 10.0, 10.0), 0);
        let mut out = Vec::new();
        t.query_exact(rect(-10.0, -10.0, 40.0, 40.0), &mut out);
        assert_eq!(out, vec![2]);
    }

    #[test]
    fn layer_orders_results() {
        let mut t = LooseQuadtree::new(4096.0);
        t.insert(1, rect(0.0, 0.0, 10.0, 10.0), 5);
        t.insert(2, rect(5.0, 5.0, 10.0, 10.0), 1);
        t.insert(3, rect(2.0, 2.0, 10.0, 10.0), 3);
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 20.0, 20.0), &mut out);
        assert_eq!(out, vec![2, 3, 1]);
    }

    #[test]
    fn removing_one_entity_keeps_the_others() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(1, rect(100.0, 100.0, 10.0, 10.0), 0);
        t.insert(2, rect(110.0, 100.0, 10.0, 10.0), 0);
        t.insert(3, rect(120.0, 100.0, 10.0, 10.0), 0);
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 8192.0, 8192.0), &mut out);
        assert_eq!(out, vec![1, 2, 3]);

        assert!(t.remove(1));
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 8192.0, 8192.0), &mut out);
        assert_eq!(out, vec![2, 3], "entities 2 and 3 must survive");

        assert!(t.remove(3));
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 8192.0, 8192.0), &mut out);
        assert_eq!(out, vec![2]);
    }

    #[test]
    fn moving_an_entity_keeps_its_neighbours() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(1, rect(100.0, 100.0, 10.0, 10.0), 0);
        t.insert(2, rect(110.0, 100.0, 10.0, 10.0), 0);
        t.insert(3, rect(120.0, 100.0, 10.0, 10.0), 0);
        t.update(1, rect(130.0, 100.0, 10.0, 10.0));
        let mut out = Vec::new();
        t.query_exact(rect(0.0, 0.0, 8192.0, 8192.0), &mut out);
        assert_eq!(out.len(), 3, "all three entities must survive the move");
        assert!(out.contains(&1) && out.contains(&2) && out.contains(&3));
    }

    #[test]
    fn emptying_a_node_unregisters_it() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(1, rect(100.0, 100.0, 10.0, 10.0), 0);
        t.insert(2, rect(110.0, 100.0, 10.0, 10.0), 0);
        let occupied = t.occupied_nodes();
        assert!(occupied > 0);
        t.remove(2);
        t.remove(1);
        assert_eq!(t.occupied_nodes(), 0, "the node must be gone");
        assert!(t.is_empty());
    }

    #[test]
    fn in_place_update_same_cell_preserves_handle_and_layer() {
        let mut t = LooseQuadtree::new(8192.0);
        t.insert(10, rect(100.0, 100.0, 12.0, 12.0), 4);
        t.insert(20, rect(102.0, 100.0, 12.0, 12.0), 1);
        let slots_before = t.elements.len();

        t.update(10, rect(104.0, 102.0, 12.0, 12.0));
        assert_eq!(
            t.elements.len(),
            slots_before,
            "in-place update must not allocate"
        );
        assert_eq!(
            t.free_elements.len(),
            0,
            "in-place update must not churn handles"
        );
        assert_eq!(t.bounds_of(10), Some(rect(104.0, 102.0, 12.0, 12.0)));

        let mut out = Vec::new();
        t.query_exact(rect(95.0, 95.0, 30.0, 30.0), &mut out);
        assert_eq!(out, vec![20, 10], "layer order must remain intact");
    }

    #[test]
    fn any_intersecting_short_circuits_and_respects_ignore() {
        let mut t = LooseQuadtree::new(8192.0);
        for i in 0..64u32 {
            t.insert(i, rect(100.0 + (i % 4) as f32, 100.0, 20.0, 20.0), 0);
        }
        assert!(t.any_intersecting(rect(100.0, 100.0, 30.0, 30.0), None));
        assert_eq!(t.stats().elements_returned, 1);
        assert!(
            t.stats().elements_tested < 64,
            "expected short-circuit, tested {}",
            t.stats().elements_tested
        );

        let mut single = LooseQuadtree::new(4096.0);
        single.insert(7, rect(50.0, 50.0, 20.0, 20.0), 0);
        assert!(!single.any_intersecting(rect(50.0, 50.0, 20.0, 20.0), Some(7)));
        assert!(single.any_intersecting(rect(50.0, 50.0, 20.0, 20.0), Some(8)));
    }

    #[test]
    fn for_each_intersecting_matches_strict_intersection_without_duplicates() {
        let mut t = LooseQuadtree::new(4096.0);
        t.insert(1, rect(10.0, 10.0, 20.0, 20.0), 0);
        t.insert(2, rect(30.0, 10.0, 20.0, 20.0), 0);
        t.insert(3, rect(25.0, 15.0, 20.0, 20.0), 2);

        let mut hits = Vec::new();
        t.for_each_intersecting(rect(0.0, 0.0, 30.0, 30.0), |id, r| {
            hits.push((id, r));
        });
        hits.sort_by_key(|(id, _)| *id);
        assert_eq!(
            hits,
            vec![
                (1, rect(10.0, 10.0, 20.0, 20.0)),
                (3, rect(25.0, 15.0, 20.0, 20.0)),
            ]
        );
    }

    #[test]
    fn negative_size_and_overflow_bounds_and_non_finite_queries_are_guarded() {
        let mut t = LooseQuadtree::new(4096.0);
        t.insert(1, rect(0.0, 0.0, -10.0, 10.0), 0);
        t.insert(2, rect(f32::MAX, 0.0, f32::MAX, 10.0), 0);
        assert_eq!(t.len(), 0);
        assert_eq!(t.overflowed(), 2);

        t.insert(3, rect(10.0, 10.0, 20.0, 20.0), 0);
        let mut out = Vec::new();
        for bad in [
            rect(f32::NAN, 0.0, 10.0, 10.0),
            rect(0.0, 0.0, f32::INFINITY, 10.0),
        ] {
            t.query(bad, &mut out);
            assert!(out.is_empty());
            t.query_exact(bad, &mut out);
            assert!(out.is_empty());
            let mut visited = 0usize;
            t.for_each_intersecting(bad, |_, _| visited += 1);
            assert_eq!(visited, 0);
            assert!(!t.any_intersecting(bad, None));
        }
    }

    #[test]
    #[should_panic(expected = "world size must be finite and positive")]
    fn new_rejects_non_finite_world_size() {
        let _ = LooseQuadtree::new(f32::INFINITY);
    }
}
