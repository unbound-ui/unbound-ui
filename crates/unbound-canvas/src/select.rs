#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::{Rect, RectAnchor, Vec2};

use crate::obb::{Obb, quad_intersects_rect};
use crate::quadtree::LooseQuadtree;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        shift: false,
        alt: false,
        ctrl: false,
    };
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Handle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    Rotate,
}

impl Handle {
    pub const ALL: [Self; 9] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::Rotate,
    ];

    #[must_use]
    pub fn is_corner(self) -> bool {
        matches!(
            self,
            Self::NorthWest | Self::NorthEast | Self::SouthEast | Self::SouthWest
        )
    }

    #[inline]
    #[must_use]
    pub const fn to_rect_anchor(&self) -> Option<RectAnchor> {
        match self {
            Self::NorthWest => Some(RectAnchor::TopLeft),
            Self::North => Some(RectAnchor::TopCenter),
            Self::NorthEast => Some(RectAnchor::TopRight),
            Self::East => Some(RectAnchor::CenterRight),
            Self::SouthEast => Some(RectAnchor::BottomRight),
            Self::South => Some(RectAnchor::BottomCenter),
            Self::SouthWest => Some(RectAnchor::BottomLeft),
            Self::West => Some(RectAnchor::CenterLeft),
            Self::Rotate => None,
        }
    }

    #[must_use]
    pub fn position(self, bounds: Rect, rotate_offset: f32) -> Vec2 {
        let min = bounds.min();
        let max = bounds.max();
        let mid = bounds.center();
        match self {
            Self::NorthWest => Vec2::new(min.x, min.y),
            Self::North => Vec2::new(mid.x, min.y),
            Self::NorthEast => Vec2::new(max.x, min.y),
            Self::East => Vec2::new(max.x, mid.y),
            Self::SouthEast => Vec2::new(max.x, max.y),
            Self::South => Vec2::new(mid.x, max.y),
            Self::SouthWest => Vec2::new(min.x, max.y),
            Self::West => Vec2::new(min.x, mid.y),
            Self::Rotate => Vec2::new(mid.x, min.y - rotate_offset),
        }
    }

    #[must_use]
    pub fn position_rotated(self, bounds: Rect, rotation: f32, rotate_offset: f32) -> Vec2 {
        let unrotated = self.position(bounds, rotate_offset);
        if rotation.abs() < 1e-6 || !rotation.is_finite() {
            return unrotated;
        }
        let center = bounds.center();
        let (sin, cos) = rotation.sin_cos();
        center + (unrotated - center).rotate(cos, sin)
    }

    #[must_use]
    pub fn obb_corners(bounds: Rect, rotation: f32) -> [Vec2; 4] {
        let min = bounds.min();
        let max = bounds.max();
        let raw = [
            Vec2::new(min.x, min.y),
            Vec2::new(max.x, min.y),
            Vec2::new(max.x, max.y),
            Vec2::new(min.x, max.y),
        ];
        if rotation.abs() < 1e-6 || !rotation.is_finite() {
            return raw;
        }
        let center = bounds.center();
        let (sin, cos) = rotation.sin_cos();
        [
            center + (raw[0] - center).rotate(cos, sin),
            center + (raw[1] - center).rotate(cos, sin),
            center + (raw[2] - center).rotate(cos, sin),
            center + (raw[3] - center).rotate(cos, sin),
        ]
    }

    #[must_use]
    pub fn hit(bounds: Rect, point: Vec2, radius: f32, rotate_offset: f32) -> Option<Self> {
        Self::hit_rotated(bounds, 0.0, point, radius, rotate_offset)
    }

    #[must_use]
    pub fn hit_rotated(
        bounds: Rect,
        rotation: f32,
        point: Vec2,
        radius: f32,
        rotate_offset: f32,
    ) -> Option<Self> {
        if !bounds.is_finite()
            || !rotation.is_finite()
            || !point.is_finite()
            || !radius.is_finite()
            || !rotate_offset.is_finite()
            || radius < 0.0
        {
            return None;
        }
        let radius_sq = radius * radius;
        let center = bounds.center();
        let rot = if rotation.abs() >= 1e-6 {
            Some(rotation.sin_cos())
        } else {
            None
        };
        let mut best: Option<(f32, Self)> = None;
        for handle in Self::ALL {
            let unrotated = handle.position(bounds, rotate_offset);
            let pos = match rot {
                Some((sin, cos)) => center + (unrotated - center).rotate(cos, sin),
                None => unrotated,
            };
            let distance = (pos - point).length_squared();
            if distance.is_finite()
                && distance <= radius_sq
                && best.is_none_or(|(d, _)| distance < d)
            {
                best = Some((distance, handle));
            }
        }
        best.map(|(_, handle)| handle)
    }

    #[must_use]
    pub fn axis_locked(self) -> bool {
        matches!(self, Self::North | Self::South | Self::East | Self::West)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: Vec<u32>,
}

impl Selection {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    #[must_use]
    pub fn contains(&self, id: u32) -> bool {
        self.ids.binary_search(&id).is_ok()
    }

    #[must_use]
    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    pub fn insert(&mut self, id: u32) -> bool {
        match self.ids.binary_search(&id) {
            Ok(_) => false,
            Err(pos) => {
                self.ids.insert(pos, id);
                true
            }
        }
    }

    pub fn remove(&mut self, id: u32) -> bool {
        match self.ids.binary_search(&id) {
            Ok(pos) => {
                self.ids.remove(pos);
                true
            }
            Err(_) => false,
        }
    }

    pub fn toggle(&mut self, id: u32) -> bool {
        if self.remove(id) {
            false
        } else {
            self.insert(id);
            true
        }
    }

    pub fn set(&mut self, ids: &[u32]) {
        self.ids.clear();
        self.ids.extend_from_slice(ids);
        self.ids.sort_unstable();
        self.ids.dedup();
    }

    #[must_use]
    pub fn bounds(&self, mut lookup: impl FnMut(u32) -> Option<Rect>) -> Option<Rect> {
        let mut acc: Option<Rect> = None;
        for id in &self.ids {
            let Some(rect) = lookup(*id) else { continue };
            acc = Some(match acc {
                None => rect,
                Some(current) => current.union(&rect),
            });
        }
        acc
    }

    #[must_use]
    pub fn obb_bounds(
        &self,
        group_rotation: f32,
        mut lookup: impl FnMut(u32) -> Option<Obb>,
    ) -> Option<Obb> {
        Obb::group_bounds(self.ids.iter().filter_map(|id| lookup(*id)), group_rotation)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SelectionMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Toggle,
}

impl SelectionMode {
    #[inline]
    #[must_use]
    pub const fn from(modifiers: Modifiers) -> Self {
        Self::from_modifiers(modifiers.alt, modifiers.ctrl, modifiers.shift)
    }

    #[inline]
    #[must_use]
    pub const fn from_modifiers(alt: bool, ctrl: bool, shift: bool) -> Self {
        if alt {
            Self::Subtract
        } else if ctrl {
            Self::Toggle
        } else if shift {
            Self::Add
        } else {
            Self::Replace
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Marquee {
    pub origin: Vec2,
    pub current: Vec2,
}

impl Marquee {
    #[must_use]
    pub fn new(origin: Vec2) -> Self {
        Self {
            origin,
            current: origin,
        }
    }

    pub fn drag_to(&mut self, point: Vec2) {
        self.current = point;
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::from_points(self.origin, self.current)
    }

    #[must_use]
    pub fn is_active(&self, threshold: f32) -> bool {
        if !self.origin.is_finite() || !self.current.is_finite() || !threshold.is_finite() {
            return false;
        }
        let r = self.rect();
        r.size.x.max(r.size.y) >= threshold
    }

    pub fn apply(&self, tree: &mut LooseQuadtree, mode: SelectionMode, selection: &mut Selection) {
        let band = self.rect();
        let mut hits = Vec::new();
        tree.query_exact(band, &mut hits);
        Self::apply_hits(&hits, mode, selection);
    }

    pub fn apply_obb(
        &self,
        tree: &mut LooseQuadtree,
        mode: SelectionMode,
        selection: &mut Selection,
        mut lookup_obb: impl FnMut(u32) -> Option<Obb>,
    ) {
        let band = self.rect();
        let mut candidates = Vec::new();
        tree.query_exact(band, &mut candidates);
        candidates.retain(|&id| lookup_obb(id).is_some_and(|obb| obb.intersects_rect(band)));
        Self::apply_hits(&candidates, mode, selection);
    }

    pub fn apply_quad(
        &self,
        tree: &mut LooseQuadtree,
        mode: SelectionMode,
        selection: &mut Selection,
        mut lookup_quad: impl FnMut(u32) -> Option<[Vec2; 4]>,
    ) {
        let band = self.rect();
        let mut candidates = Vec::new();
        tree.query_exact(band, &mut candidates);
        candidates
            .retain(|&id| lookup_quad(id).is_some_and(|quad| quad_intersects_rect(&quad, band)));
        Self::apply_hits(&candidates, mode, selection);
    }

    fn apply_hits(hits: &[u32], mode: SelectionMode, selection: &mut Selection) {
        match mode {
            SelectionMode::Replace => selection.set(hits),
            SelectionMode::Add => {
                for &id in hits {
                    selection.insert(id);
                }
            }
            SelectionMode::Subtract => {
                for &id in hits {
                    selection.remove(id);
                }
            }
            SelectionMode::Toggle => {
                for &id in hits {
                    selection.toggle(id);
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transform2 {
    pub anchor: Vec2,
    pub scale: Vec2,
    pub translate: Vec2,
    pub rotation: f32,
}

impl Default for Transform2 {
    fn default() -> Self {
        Self {
            anchor: Vec2::ZERO,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: 0.0,
        }
    }
}

impl Transform2 {
    #[must_use]
    pub fn identity() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_identity(&self) -> bool {
        (self.scale.x - 1.0).abs() < 1e-6
            && (self.scale.y - 1.0).abs() < 1e-6
            && self.translate == Vec2::ZERO
            && self.rotation.abs() < 1e-6
    }

    #[inline]
    #[must_use]
    pub fn is_flipped_x(&self) -> bool {
        self.scale.x < 0.0
    }

    #[inline]
    #[must_use]
    pub fn is_flipped_y(&self) -> bool {
        self.scale.y < 0.0
    }

    #[must_use]
    pub fn apply_point(&self, point: Vec2) -> Vec2 {
        let local = point - self.anchor;
        let rotated = if self.rotation.is_finite() && self.rotation.abs() >= 1e-6 {
            let (sin, cos) = self.rotation.sin_cos();
            local.rotate(cos, sin)
        } else {
            local
        };
        Vec2::new(
            self.anchor.x + rotated.x * self.scale.x + self.translate.x,
            self.anchor.y + rotated.y * self.scale.y + self.translate.y,
        )
    }

    #[must_use]
    pub fn apply_rect(&self, rect: Rect) -> Rect {
        let min = rect.min();
        let max = rect.max();
        let rot = if self.rotation.is_finite() && self.rotation.abs() >= 1e-6 {
            Some(self.rotation.sin_cos())
        } else {
            None
        };
        let map_corner = |p: Vec2| {
            let local = p - self.anchor;
            let rotated = match rot {
                Some((sin, cos)) => local.rotate(cos, sin),
                None => local,
            };
            Vec2::new(
                self.anchor.x + rotated.x * self.scale.x + self.translate.x,
                self.anchor.y + rotated.y * self.scale.y + self.translate.y,
            )
        };
        let corners = [
            map_corner(min),
            map_corner(Vec2::new(max.x, min.y)),
            map_corner(max),
            map_corner(Vec2::new(min.x, max.y)),
        ];
        let mut out_min = corners[0];
        let mut out_max = corners[0];
        for corner in &corners[1..] {
            out_min = out_min.min(*corner);
            out_max = out_max.max(*corner);
        }
        Rect::new(
            out_min.x,
            out_min.y,
            out_max.x - out_min.x,
            out_max.y - out_min.y,
        )
    }
}

#[derive(Copy, Clone, Debug)]
pub struct HandleDrag {
    handle: Handle,
    start_bounds: Rect,
    start_rotation: f32,
    start_pointer: Vec2,
    min_size: f32,
    rotate_offset: f32,
    allow_flip: bool,
}

impl HandleDrag {
    #[must_use]
    pub fn new(handle: Handle, start_bounds: Rect, pointer: Vec2, rotate_offset: f32) -> Self {
        Self::new_rotated(handle, start_bounds, 0.0, pointer, rotate_offset)
    }

    #[must_use]
    pub fn new_rotated(
        handle: Handle,
        start_bounds: Rect,
        start_rotation: f32,
        pointer: Vec2,
        rotate_offset: f32,
    ) -> Self {
        Self {
            handle,
            start_bounds,
            start_rotation: if start_rotation.is_finite() {
                start_rotation
            } else {
                0.0
            },
            start_pointer: pointer,
            min_size: 1.0,
            rotate_offset,
            allow_flip: false,
        }
    }

    #[must_use]
    pub fn with_allow_flip(mut self, allow_flip: bool) -> Self {
        self.allow_flip = allow_flip;
        self
    }

    #[must_use]
    pub fn allow_flip(&self) -> bool {
        self.allow_flip
    }

    pub fn set_allow_flip(&mut self, allow_flip: bool) {
        self.allow_flip = allow_flip;
    }

    #[must_use]
    pub fn start_rotation(&self) -> f32 {
        self.start_rotation
    }

    #[must_use]
    pub fn handle(&self) -> Handle {
        self.handle
    }

    pub fn update(&mut self, pointer: Vec2, modifiers: Modifiers) -> Transform2 {
        if !pointer.is_finite() || !self.start_pointer.is_finite() || !self.start_bounds.is_finite()
        {
            return Transform2::identity();
        }
        if self.handle == Handle::Rotate {
            return self.rotate(pointer, modifiers);
        }
        let bounds = self.start_bounds;
        let min = bounds.min();
        let max = bounds.max();
        let centre = bounds.center();

        let anchor = if modifiers.alt {
            centre
        } else {
            match self.handle {
                Handle::East => Vec2::new(min.x, centre.y),
                Handle::West => Vec2::new(max.x, centre.y),
                Handle::North => Vec2::new(centre.x, max.y),
                Handle::South => Vec2::new(centre.x, min.y),
                Handle::NorthWest => max,
                Handle::NorthEast => Vec2::new(min.x, max.y),
                Handle::SouthEast => min,
                Handle::SouthWest => Vec2::new(max.x, min.y),
                Handle::Rotate => centre,
            }
        };

        let (start_local, now_local) = if self.start_rotation.abs() > 1e-6 {
            let (sin, cos) = (-self.start_rotation).sin_cos();
            (
                centre + (self.start_pointer - centre).rotate(cos, sin),
                centre + (pointer - centre).rotate(cos, sin),
            )
        } else {
            (self.start_pointer, pointer)
        };
        let start_vec = start_local - anchor;
        let now_vec = now_local - anchor;
        let mut scale = Vec2::ONE;
        if start_vec.x.abs() > 1e-6 {
            let ratio = now_vec.x / start_vec.x;
            if ratio.is_finite() {
                scale.x = ratio;
            }
        }
        if start_vec.y.abs() > 1e-6 {
            let ratio = now_vec.y / start_vec.y;
            if ratio.is_finite() {
                scale.y = ratio;
            }
        }

        match self.handle {
            Handle::East | Handle::West => scale.y = 1.0,
            Handle::North | Handle::South => scale.x = 1.0,
            _ => {}
        }

        let floor_x = self.min_size / bounds.size.x.max(self.min_size);
        let floor_y = self.min_size / bounds.size.y.max(self.min_size);
        if self.allow_flip {
            scale.x = clamp_scale_with_flip(scale.x, floor_x);
            scale.y = clamp_scale_with_flip(scale.y, floor_y);
            if modifiers.shift && self.handle.is_corner() {
                let uniform = scale.x.abs().max(scale.y.abs());
                scale = Vec2::new(scale.x.signum() * uniform, scale.y.signum() * uniform);
            }
        } else {
            scale.x = scale.x.max(floor_x);
            scale.y = scale.y.max(floor_y);
            if modifiers.shift && self.handle.is_corner() {
                let uniform = scale.x.max(scale.y);
                scale = Vec2::splat(uniform);
            }
        }

        Transform2 {
            anchor,
            scale,
            translate: Vec2::ZERO,
            rotation: 0.0,
        }
    }

    fn rotate(&self, pointer: Vec2, modifiers: Modifiers) -> Transform2 {
        let centre = self.start_bounds.center();
        if !centre.is_finite() {
            return Transform2::identity();
        }
        let start = (self.start_pointer - centre).normalized();
        let now = (pointer - centre).normalized();
        let mut angle = now.y.atan2(now.x) - start.y.atan2(start.x);
        if !angle.is_finite() {
            return Transform2::identity();
        }
        while angle > core::f32::consts::PI {
            angle -= core::f32::consts::TAU;
        }
        while angle <= -core::f32::consts::PI {
            angle += core::f32::consts::TAU;
        }
        if modifiers.shift {
            let step = core::f32::consts::PI / 12.0;
            angle = (angle / step).round() * step;
        }
        Transform2 {
            anchor: centre,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: angle,
        }
    }

    #[must_use]
    pub fn preview(&self, pointer: Vec2, modifiers: Modifiers) -> Rect {
        let mut copy = *self;
        copy.update(pointer, modifiers)
            .apply_rect(self.start_bounds)
    }

    #[must_use]
    pub fn start_bounds(&self) -> Rect {
        self.start_bounds
    }

    #[must_use]
    pub fn rotate_offset(&self) -> f32 {
        self.rotate_offset
    }
}

#[inline]
fn clamp_scale_with_flip(value: f32, floor: f32) -> f32 {
    if !value.is_finite() {
        return floor;
    }
    if value < 0.0 {
        value.min(-floor)
    } else {
        value.max(floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn selection_is_ordered_and_deduplicated() {
        let mut s = Selection::new();
        s.set(&[5, 1, 5, 3]);
        assert_eq!(s.ids(), &[1, 3, 5]);
        assert!(s.contains(3));
        assert!(!s.contains(4));
        assert!(!s.insert(3), "insert of an existing id is a no-op");
        assert!(s.insert(2));
        assert_eq!(s.ids(), &[1, 2, 3, 5]);
        assert!(s.remove(2));
        assert!(!s.remove(2));
    }

    #[test]
    fn toggle_reports_the_new_state() {
        let mut s = Selection::new();
        assert!(s.toggle(9));
        assert!(!s.toggle(9));
        assert!(s.is_empty());
    }

    #[test]
    fn bounds_union_skips_missing_ids() {
        let mut s = Selection::new();
        s.set(&[1, 2, 3]);
        let bounds = s
            .bounds(|id| match id {
                1 => Some(rect(0.0, 0.0, 10.0, 10.0)),
                2 => Some(rect(20.0, 5.0, 10.0, 10.0)),
                _ => None,
            })
            .unwrap();
        assert_eq!(bounds, rect(0.0, 0.0, 30.0, 15.0));
    }

    #[test]
    fn marquee_selects_only_intersecting_entities() {
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        tree.insert(2, rect(100.0, 100.0, 10.0, 10.0), 0);
        tree.insert(3, rect(500.0, 500.0, 10.0, 10.0), 0);
        let mut selection = Selection::new();
        let mut marquee = Marquee::new(Vec2::new(-5.0, -5.0));
        marquee.drag_to(Vec2::new(50.0, 50.0));
        marquee.apply(&mut tree, SelectionMode::Replace, &mut selection);
        assert_eq!(selection.ids(), &[1]);
    }

    #[test]
    fn marquee_modes_compose_with_the_existing_selection() {
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, rect(0.0, 0.0, 10.0, 10.0), 0);
        tree.insert(2, rect(100.0, 100.0, 10.0, 10.0), 0);
        let mut selection = Selection::new();
        selection.set(&[2]);
        let mut marquee = Marquee::new(Vec2::new(-5.0, -5.0));
        marquee.drag_to(Vec2::new(50.0, 50.0));

        marquee.apply(&mut tree, SelectionMode::Add, &mut selection);
        assert_eq!(selection.ids(), &[1, 2]);

        marquee.apply(&mut tree, SelectionMode::Subtract, &mut selection);
        assert_eq!(selection.ids(), &[2]);

        marquee.apply(&mut tree, SelectionMode::Toggle, &mut selection);
        assert_eq!(selection.ids(), &[1, 2]);
    }

    #[test]
    fn marquee_rect_is_normalised_when_dragged_up_left() {
        let mut m = Marquee::new(Vec2::new(100.0, 100.0));
        m.drag_to(Vec2::new(20.0, 30.0));
        assert_eq!(m.rect(), rect(20.0, 30.0, 80.0, 70.0));
        assert!(m.is_active(2.0));
        assert!(!m.is_active(200.0));
    }

    #[test]
    fn handles_sit_on_the_bounds_and_rotate_grip_above() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        assert_eq!(
            Handle::NorthWest.position(bounds, 20.0),
            Vec2::new(0.0, 0.0)
        );
        assert_eq!(
            Handle::SouthEast.position(bounds, 20.0),
            Vec2::new(100.0, 50.0)
        );
        assert_eq!(Handle::East.position(bounds, 20.0), Vec2::new(100.0, 25.0));
        assert_eq!(
            Handle::Rotate.position(bounds, 20.0),
            Vec2::new(50.0, -20.0)
        );
    }

    #[test]
    fn handle_hit_test_picks_the_nearest_grip() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let hit = Handle::hit(bounds, Vec2::new(98.0, 26.0), 6.0, 20.0);
        assert_eq!(hit, Some(Handle::East));
        assert_eq!(Handle::hit(bounds, Vec2::new(50.0, 25.0), 6.0, 20.0), None);
    }

    #[test]
    fn east_drag_only_changes_width() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(150.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.size.x - 150.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.origin.x - 0.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn west_drag_pins_the_right_edge() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::West, bounds, Vec2::new(0.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(-50.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.max().x - 100.0).abs() < 1e-3, "{out:?}");
        assert!((out.min().x + 50.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn north_west_drag_pins_the_opposite_corner() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::NorthWest, bounds, Vec2::new(0.0, 0.0), 20.0);
        let t = drag.update(Vec2::new(-20.0, -10.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!((out.max().x - 100.0).abs() < 1e-3, "{out:?}");
        assert!((out.max().y - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 120.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 60.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn shift_keeps_the_aspect_ratio() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(100.0, 50.0), 20.0);
        let t = drag.update(
            Vec2::new(200.0, 50.0),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((t.scale.x - t.scale.y).abs() < 1e-6, "{:?}", t.scale);
        assert!((t.scale.x - 2.0).abs() < 1e-3, "{:?}", t.scale);
    }

    #[test]
    fn alt_resizes_about_the_centre() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(
            Vec2::new(125.0, 25.0),
            Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        );
        let out = t.apply_rect(bounds);
        assert!((out.center().x - 50.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 150.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn a_drag_never_inverts_the_rectangle() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);
        let mut drag = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0);
        let t = drag.update(Vec2::new(-500.0, 25.0), Modifiers::NONE);
        let out = t.apply_rect(bounds);
        assert!(out.size.x >= 0.0, "{out:?}");
        assert!(out.size.y >= 0.0, "{out:?}");
    }

    #[test]
    fn rotation_wraps_and_snaps_with_shift() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        let centre = bounds.center();
        let mut drag = HandleDrag::new(
            Handle::Rotate,
            bounds,
            Vec2::new(centre.x, centre.y - 60.0),
            20.0,
        );
        let t = drag.update(Vec2::new(centre.x + 60.0, centre.y), Modifiers::NONE);
        assert!(
            (t.rotation - core::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "{:?}",
            t.rotation
        );
        let snapped = drag.update(
            Vec2::new(centre.x + 60.0, centre.y),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((snapped.rotation - core::f32::consts::FRAC_PI_2).abs() < 1e-3);
    }

    #[test]
    fn rotation_preserves_the_centre() {
        let bounds = rect(10.0, 10.0, 100.0, 40.0);
        let centre = bounds.center();
        let t = Transform2 {
            anchor: centre,
            scale: Vec2::ONE,
            translate: Vec2::ZERO,
            rotation: core::f32::consts::FRAC_PI_2,
        };
        let out = t.apply_rect(bounds);
        assert!((out.center().x - centre.x).abs() < 1e-3, "{out:?}");
        assert!((out.center().y - centre.y).abs() < 1e-3, "{out:?}");
        assert!((out.size.x - 40.0).abs() < 1e-3, "{out:?}");
        assert!((out.size.y - 100.0).abs() < 1e-3, "{out:?}");
    }

    #[test]
    fn identity_transform_is_cheap_and_exact() {
        let t = Transform2::identity();
        assert!(t.is_identity());
        let r = rect(3.0, 4.0, 5.0, 6.0);
        assert_eq!(t.apply_rect(r), r);
    }

    #[test]
    fn selection_mode_follows_modifiers() {
        assert_eq!(SelectionMode::from(Modifiers::NONE), SelectionMode::Replace);
        assert_eq!(
            SelectionMode::from(Modifiers {
                shift: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Add
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Toggle
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                shift: true,
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Toggle
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ctrl: true,
                ..Modifiers::NONE
            }),
            SelectionMode::Subtract
        );
        assert_eq!(
            SelectionMode::from(Modifiers {
                alt: true,
                ctrl: true,
                shift: true,
            }),
            SelectionMode::Subtract
        );
    }

    #[test]
    fn obb_handle_positions_and_hit_testing_follow_rotation() {
        let bounds = rect(100.0, 100.0, 200.0, 100.0);
        let center = bounds.center();
        let angle = core::f32::consts::FRAC_PI_2;
        let rotate_offset = 20.0;

        let north = Handle::North.position_rotated(bounds, angle, rotate_offset);
        assert!((north.x - (center.x + 50.0)).abs() < 1e-4);
        assert!((north.y - center.y).abs() < 1e-4);

        let rot = Handle::Rotate.position_rotated(bounds, angle, rotate_offset);
        assert!((rot.x - (center.x + 70.0)).abs() < 1e-4);
        assert!((rot.y - center.y).abs() < 1e-4);

        assert_eq!(
            Handle::hit_rotated(
                bounds,
                angle,
                rot + Vec2::new(2.0, -1.0),
                8.0,
                rotate_offset
            ),
            Some(Handle::Rotate)
        );
        let se = Handle::SouthEast.position_rotated(bounds, angle, rotate_offset);
        assert_eq!(
            Handle::hit_rotated(bounds, angle, se + Vec2::new(-2.0, 2.0), 8.0, rotate_offset),
            Some(Handle::SouthEast)
        );
        let unrotated_north = Handle::North.position(bounds, rotate_offset);
        assert_ne!(
            Handle::hit_rotated(bounds, angle, unrotated_north, 8.0, rotate_offset),
            Some(Handle::North)
        );
    }

    #[test]
    fn obb_handle_drag_scales_along_rotated_local_axes() {
        let bounds = rect(100.0, 100.0, 200.0, 100.0);
        let angle = core::f32::consts::FRAC_PI_2;
        let start = Handle::East.position_rotated(bounds, angle, 20.0);
        let mut drag = HandleDrag::new_rotated(Handle::East, bounds, angle, start, 20.0);
        assert!((drag.start_rotation() - angle).abs() < 1e-6);
        let tf = drag.update(start + Vec2::new(0.0, 100.0), Modifiers::NONE);
        assert!((tf.scale.x - 1.5).abs() < 1e-4);
        assert!((tf.scale.y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn handle_drag_allow_flip_mirrors_across_anchor_and_preserves_shift_signs() {
        let bounds = rect(0.0, 0.0, 100.0, 50.0);

        let mut east = HandleDrag::new(Handle::East, bounds, Vec2::new(100.0, 25.0), 20.0)
            .with_allow_flip(true);
        assert!(east.allow_flip());
        let tf_flip = east.update(Vec2::new(-150.0, 25.0), Modifiers::NONE);
        assert!(tf_flip.is_flipped_x());
        assert!(!tf_flip.is_flipped_y());
        assert!((tf_flip.scale.x + 1.5).abs() < 1e-4);
        assert!((tf_flip.scale.y - 1.0).abs() < 1e-4);
        let mirrored_rect = tf_flip.apply_rect(bounds);
        assert!((mirrored_rect.min().x + 150.0).abs() < 1e-3);
        assert!((mirrored_rect.max().x - 0.0).abs() < 1e-3);

        let tf_zero = east.update(Vec2::new(-0.01, 25.0), Modifiers::NONE);
        assert!(tf_zero.scale.x <= -0.01 + 1e-6);

        let mut se = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(100.0, 50.0), 20.0)
            .with_allow_flip(true);
        let tf_shift = se.update(
            Vec2::new(-200.0, 50.0),
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert!((tf_shift.scale.x + 2.0).abs() < 1e-4);
        assert!((tf_shift.scale.y - 2.0).abs() < 1e-4);
    }

    #[test]
    fn marquee_apply_obb_excludes_inflated_aabb_corner_false_positives() {
        let obb = Obb::new(rect(0.0, 0.0, 100.0, 100.0), core::f32::consts::FRAC_PI_4);
        let mut tree = LooseQuadtree::new(4096.0);
        tree.insert(1, obb.aabb(), 0);

        let mut selection = Selection::new();
        let mut miss = Marquee::new(Vec2::new(-20.0, -20.0));
        miss.drag_to(Vec2::new(5.0, 5.0));
        miss.apply_obb(&mut tree, SelectionMode::Replace, &mut selection, |id| {
            (id == 1).then_some(obb)
        });
        assert!(selection.is_empty());

        let mut hit = Marquee::new(Vec2::new(-20.0, 35.0));
        hit.drag_to(Vec2::new(0.0, 65.0));
        hit.apply_obb(&mut tree, SelectionMode::Replace, &mut selection, |id| {
            (id == 1).then_some(obb)
        });
        assert_eq!(selection.ids(), &[1]);
    }

    #[test]
    fn selection_obb_bounds_computes_group_obb() {
        let angle = core::f32::consts::FRAC_PI_4;
        let o1 = Obb::new(rect(0.0, 0.0, 40.0, 20.0), angle);
        let o2 = Obb::new(rect(60.0, 20.0, 40.0, 20.0), angle);
        let mut selection = Selection::new();
        selection.set(&[1, 2, 99]);

        let group = selection
            .obb_bounds(angle, |id| match id {
                1 => Some(o1),
                2 => Some(o2),
                _ => None,
            })
            .expect("group OBB");
        let padded = Obb::new(group.bounds.inflate(1e-3), group.rotation);
        for corner in o1.corners().into_iter().chain(o2.corners()) {
            assert!(padded.contains_point(corner));
        }
    }

    #[test]
    fn handle_maps_eight_directions_to_rect_anchor_and_rotate_to_none() {
        let cases = [
            (Handle::NorthWest, Some(RectAnchor::TopLeft)),
            (Handle::North, Some(RectAnchor::TopCenter)),
            (Handle::NorthEast, Some(RectAnchor::TopRight)),
            (Handle::East, Some(RectAnchor::CenterRight)),
            (Handle::SouthEast, Some(RectAnchor::BottomRight)),
            (Handle::South, Some(RectAnchor::BottomCenter)),
            (Handle::SouthWest, Some(RectAnchor::BottomLeft)),
            (Handle::West, Some(RectAnchor::CenterLeft)),
            (Handle::Rotate, None),
        ];
        for (handle, expected) in cases {
            assert_eq!(handle.to_rect_anchor(), expected);
        }
    }

    #[test]
    fn non_finite_inputs_and_negative_radius_return_safely() {
        let bounds = rect(10.0, 20.0, 100.0, 50.0);
        assert!(Handle::hit_rotated(bounds, 0.3, Vec2::new(10.0, 20.0), -5.0, 20.0).is_none());
        assert!(Handle::hit_rotated(bounds, 0.3, Vec2::new(10.0, 20.0), f32::NAN, 20.0).is_none());
        assert!(Handle::hit_rotated(bounds, f32::NAN, Vec2::new(10.0, 20.0), 8.0, 20.0).is_none());
        assert!(
            Handle::hit_rotated(bounds, 0.0, Vec2::new(f32::INFINITY, 20.0), 8.0, 20.0).is_none()
        );

        let mut bad_marquee = Marquee::new(Vec2::new(f32::NAN, 0.0));
        bad_marquee.drag_to(Vec2::new(50.0, 50.0));
        assert!(!bad_marquee.is_active(4.0));
        let mut good_marquee = Marquee::new(Vec2::ZERO);
        good_marquee.drag_to(Vec2::new(50.0, 50.0));
        assert!(!good_marquee.is_active(f32::NAN));

        let mut resize = HandleDrag::new(Handle::SouthEast, bounds, Vec2::new(110.0, 70.0), 20.0);
        assert_eq!(
            resize.update(Vec2::new(f32::NAN, 70.0), Modifiers::NONE),
            Transform2::identity()
        );

        let mut rotate = HandleDrag::new(Handle::Rotate, bounds, Vec2::new(60.0, 0.0), 20.0);
        assert_eq!(
            rotate.update(Vec2::new(60.0, f32::INFINITY), Modifiers::NONE),
            Transform2::identity()
        );
    }
}
