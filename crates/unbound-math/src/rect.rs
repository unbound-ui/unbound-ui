use bytemuck::{Pod, Zeroable};

use crate::vec2::Vec2;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Rect {
    pub origin: Vec2,
    pub size: Vec2,
}

impl Rect {
    pub const ZERO: Self = Self {
        origin: Vec2::ZERO,
        size: Vec2::ZERO,
    };

    #[inline]
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            origin: Vec2::new(x, y),
            size: Vec2::new(w, h),
        }
    }

    #[inline]
    #[must_use]
    pub const fn from_min_max(min: Vec2, max: Vec2) -> Self {
        Self {
            origin: min,
            size: Vec2::new(max.x - min.x, max.y - min.y),
        }
    }

    #[inline]
    #[must_use]
    pub fn from_points(a: Vec2, b: Vec2) -> Self {
        Self::from_min_max(a.min(b), a.max(b))
    }

    #[inline]
    #[must_use]
    pub fn min(&self) -> Vec2 {
        self.origin
    }

    #[inline]
    #[must_use]
    pub fn max(&self) -> Vec2 {
        self.origin + self.size
    }

    #[inline]
    #[must_use]
    pub fn center(&self) -> Vec2 {
        self.origin + self.size * 0.5
    }

    #[inline]
    #[must_use]
    pub fn width(&self) -> f32 {
        self.size.x
    }

    #[inline]
    #[must_use]
    pub fn height(&self) -> f32 {
        self.size.y
    }

    #[inline]
    #[must_use]
    pub fn area(&self) -> f32 {
        if self.is_empty() {
            0.0
        } else {
            self.size.x * self.size.y
        }
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !(self.size.x > 0.0 && self.size.y > 0.0)
    }

    #[inline]
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.origin.is_finite() && self.size.is_finite()
    }

    #[inline]
    #[must_use]
    pub fn contains_point(&self, p: Vec2) -> bool {
        p.x >= self.origin.x
            && p.y >= self.origin.y
            && p.x <= self.origin.x + self.size.x
            && p.y <= self.origin.y + self.size.y
    }

    #[inline]
    #[must_use]
    pub fn contains_rect(&self, other: &Rect) -> bool {
        other.min().x >= self.min().x
            && other.min().y >= self.min().y
            && other.max().x <= self.max().x
            && other.max().y <= self.max().y
    }

    #[inline]
    #[must_use]
    pub fn intersects(&self, other: &Rect) -> bool {
        let a_max = self.max();
        let b_max = other.max();
        self.origin.x < b_max.x
            && other.origin.x < a_max.x
            && self.origin.y < b_max.y
            && other.origin.y < a_max.y
    }

    #[inline]
    #[must_use]
    pub fn touches(&self, other: &Rect) -> bool {
        let a_max = self.max();
        let b_max = other.max();
        self.origin.x <= b_max.x
            && other.origin.x <= a_max.x
            && self.origin.y <= b_max.y
            && other.origin.y <= a_max.y
    }

    #[inline]
    #[must_use]
    pub fn intersect(&self, other: &Rect) -> Rect {
        if !self.is_finite() || !other.is_finite() {
            return Rect::ZERO;
        }
        let min = self.min().max(other.min());
        let max = self.max().min(other.max());
        if !(max.x > min.x && max.y > min.y) {
            if min.is_finite() {
                Rect {
                    origin: min,
                    size: Vec2::ZERO,
                }
            } else {
                Rect::ZERO
            }
        } else {
            let out = Rect::from_min_max(min, max);
            if out.is_finite() { out } else { Rect::ZERO }
        }
    }

    #[inline]
    #[must_use]
    pub fn union(&self, other: &Rect) -> Rect {
        let self_valid = self.is_finite() && !self.is_empty();
        let other_valid = other.is_finite() && !other.is_empty();
        match (self_valid, other_valid) {
            (false, false) => {
                if other.is_finite() {
                    *other
                } else if self.is_finite() {
                    *self
                } else {
                    Rect::ZERO
                }
            }
            (false, true) => *other,
            (true, false) => *self,
            (true, true) => {
                let out =
                    Rect::from_min_max(self.min().min(other.min()), self.max().max(other.max()));
                if out.is_finite() { out } else { Rect::ZERO }
            }
        }
    }

    #[inline]
    #[must_use]
    pub fn inflate(&self, by: f32) -> Rect {
        if !by.is_finite() {
            return *self;
        }
        let out = Rect::new(
            self.origin.x - by,
            self.origin.y - by,
            self.size.x + by * 2.0,
            self.size.y + by * 2.0,
        );
        if out.is_finite() { out } else { *self }
    }

    #[inline]
    #[must_use]
    pub fn inset(&self, by: f32) -> Rect {
        self.inflate(-by)
    }

    #[inline]
    #[must_use]
    pub fn translate(&self, by: Vec2) -> Rect {
        Rect {
            origin: self.origin + by,
            size: self.size,
        }
    }

    #[inline]
    #[must_use]
    pub fn scale(&self, s: f32) -> Rect {
        Rect::new(
            self.origin.x * s,
            self.origin.y * s,
            self.size.x * s,
            self.size.y * s,
        )
    }

    #[inline]
    #[must_use]
    pub fn to_min_max_array(&self) -> [f32; 4] {
        let max = self.max();
        [self.origin.x, self.origin.y, max.x, max.y]
    }

    #[inline]
    #[must_use]
    pub fn from_min_max_array(a: [f32; 4]) -> Rect {
        Rect {
            origin: Vec2::new(a[0], a[1]),
            size: Vec2::new(a[2] - a[0], a[3] - a[1]),
        }
    }

    #[inline]
    #[must_use]
    pub fn to_center_half(&self) -> [f32; 4] {
        let c = self.center();
        [c.x, c.y, self.size.x * 0.5, self.size.y * 0.5]
    }
}

#[must_use]
pub fn project_rounded_radii(
    inner: Rect,
    inner_radii: [f32; 4],
    outer: Rect,
    outer_radii: [f32; 4],
) -> [f32; 4] {
    let mut out = [
        if inner_radii[0].is_finite() {
            inner_radii[0].max(0.0)
        } else {
            0.0
        },
        if inner_radii[1].is_finite() {
            inner_radii[1].max(0.0)
        } else {
            0.0
        },
        if inner_radii[2].is_finite() {
            inner_radii[2].max(0.0)
        } else {
            0.0
        },
        if inner_radii[3].is_finite() {
            inner_radii[3].max(0.0)
        } else {
            0.0
        },
    ];
    if !inner.is_finite() || !outer.is_finite() {
        return out;
    }
    let inner_min = inner.min();
    let inner_max = inner.max();
    let outer_min = outer.min();
    let outer_max = outer.max();
    for (corner, &r) in outer_radii.iter().enumerate() {
        if !r.is_finite() || r <= 0.0 {
            continue;
        }
        let (dx, dy) = match corner {
            0 => (inner_min.x - outer_min.x, inner_min.y - outer_min.y),
            1 => (outer_max.x - inner_max.x, inner_min.y - outer_min.y),
            2 => (outer_max.x - inner_max.x, outer_max.y - inner_max.y),
            _ => (inner_min.x - outer_min.x, outer_max.y - inner_max.y),
        };
        if !dx.is_finite() || !dy.is_finite() {
            continue;
        }
        let projected = (r - dx.max(dy)).max(0.0);
        if projected.is_finite() {
            out[corner] = out[corner].max(projected);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_of_overlapping_rects() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersect(&b), Rect::new(5.0, 5.0, 5.0, 5.0));
    }

    #[test]
    fn disjoint_intersection_is_empty_not_nan() {
        let a = Rect::new(0.0, 0.0, 4.0, 4.0);
        let b = Rect::new(10.0, 10.0, 1.0, 1.0);
        let i = a.intersect(&b);
        assert!(i.is_empty());
        assert!(i.is_finite());
        assert_eq!(i.size, Vec2::ZERO);
    }

    #[test]
    fn union_expands_to_cover_both() {
        let a = Rect::new(0.0, 0.0, 4.0, 4.0);
        let b = Rect::new(-2.0, 6.0, 2.0, 2.0);
        let u = a.union(&b);
        assert!(u.contains_rect(&a));
        assert!(u.contains_rect(&b));
        assert_eq!(u, Rect::new(-2.0, 0.0, 6.0, 8.0));
    }

    #[test]
    fn center_half_round_trip() {
        let r = Rect::new(2.0, 4.0, 8.0, 6.0);
        let ch = r.to_center_half();
        assert_eq!(ch, [6.0, 7.0, 4.0, 3.0]);
    }

    #[test]
    fn min_max_array_round_trip() {
        let r = Rect::new(1.0, 2.0, 3.0, 4.0);
        assert_eq!(Rect::from_min_max_array(r.to_min_max_array()), r);
    }

    #[test]
    fn touching_rects_are_distinguished_from_intersecting_ones() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let touching = Rect::new(10.0, 0.0, 10.0, 10.0);
        let overlapping = Rect::new(5.0, 0.0, 10.0, 10.0);
        let apart = Rect::new(11.0, 0.0, 10.0, 10.0);

        assert!(!a.intersects(&touching));
        assert!(a.touches(&touching));
        assert!(a.intersects(&overlapping));
        assert!(a.touches(&overlapping));
        assert!(!a.touches(&apart));
    }

    #[test]
    fn a_nested_corner_radius_is_projected_onto_the_inner_rect() {
        let outer = Rect::new(0.0, 0.0, 100.0, 100.0);
        let inner = Rect::new(10.0, 10.0, 80.0, 80.0);
        let projected = project_rounded_radii(inner, [0.0; 4], outer, [20.0; 4]);
        for r in projected {
            assert!((r - 10.0).abs() < 1e-3, "{projected:?}");
        }

        let same = project_rounded_radii(outer, [0.0; 4], outer, [20.0; 4]);
        assert!(same.iter().all(|r| (r - 20.0).abs() < 1e-4));

        let far = project_rounded_radii(inner, [4.0; 4], outer, [8.0; 4]);
        assert_eq!(far, [4.0; 4]);
    }

    #[test]
    fn non_finite_and_degenerate_rects_stay_safe() {
        let nan_rect = Rect::new(0.0, 0.0, f32::NAN, 10.0);
        assert!(nan_rect.is_empty());
        assert_eq!(nan_rect.area(), 0.0);

        let zero_by_inf = Rect::new(0.0, 0.0, 0.0, f32::INFINITY);
        assert!(zero_by_inf.is_empty());
        assert_eq!(zero_by_inf.area(), 0.0);

        let valid = Rect::new(2.0, 3.0, 10.0, 20.0);
        let inter = valid.intersect(&nan_rect);
        assert!(inter.is_empty() && inter.is_finite());

        assert_eq!(valid.union(&nan_rect), valid);
        assert_eq!(nan_rect.union(&valid), valid);
        assert_eq!(nan_rect.union(&nan_rect), Rect::ZERO);

        assert_eq!(valid.inflate(f32::NAN), valid);
        assert_eq!(valid.inflate(f32::INFINITY), valid);
        assert_eq!(valid.inflate(f32::MAX), valid);
        assert_eq!(valid.inset(f32::MAX), valid);

        let projected = project_rounded_radii(
            valid,
            [f32::NAN, 4.0, -2.0, f32::INFINITY],
            Rect::new(0.0, 0.0, 100.0, 100.0),
            [f32::NAN, f32::INFINITY, 10.0, -5.0],
        );
        assert!(projected.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
}
