use bytemuck::{Pod, Zeroable};

use crate::rect::Rect;
use crate::vec2::Vec2;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct Affine2 {
    pub m00: f32,
    pub m10: f32,
    pub m01: f32,
    pub m11: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Default for Affine2 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2 {
    pub const IDENTITY: Self = Self {
        m00: 1.0,
        m10: 0.0,
        m01: 0.0,
        m11: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    #[inline]
    #[must_use]
    pub const fn translation(t: Vec2) -> Self {
        Self {
            m00: 1.0,
            m10: 0.0,
            m01: 0.0,
            m11: 1.0,
            tx: t.x,
            ty: t.y,
        }
    }

    #[inline]
    #[must_use]
    pub fn scale(s: Vec2) -> Self {
        Self {
            m00: s.x,
            m10: 0.0,
            m01: 0.0,
            m11: s.y,
            tx: 0.0,
            ty: 0.0,
        }
    }

    #[inline]
    #[must_use]
    pub fn rotation(radians: f32) -> Self {
        let (sin, cos) = radians.sin_cos();
        Self {
            m00: cos,
            m10: sin,
            m01: -sin,
            m11: cos,
            tx: 0.0,
            ty: 0.0,
        }
    }

    #[inline]
    #[must_use]
    pub fn around(pivot: Vec2, scale: Vec2, radians: f32, translate: Vec2) -> Self {
        let (sin, cos) = radians.sin_cos();
        let m00 = cos * scale.x;
        let m10 = sin * scale.x;
        let m01 = -sin * scale.y;
        let m11 = cos * scale.y;
        Self {
            m00,
            m10,
            m01,
            m11,
            tx: pivot.x - (m00 * pivot.x + m01 * pivot.y) + translate.x,
            ty: pivot.y - (m10 * pivot.x + m11 * pivot.y) + translate.y,
        }
    }

    #[must_use]
    pub fn then(&self, rhs: &Self) -> Self {
        Self {
            m00: self.m00 * rhs.m00 + self.m01 * rhs.m10,
            m10: self.m10 * rhs.m00 + self.m11 * rhs.m10,
            m01: self.m00 * rhs.m01 + self.m01 * rhs.m11,
            m11: self.m10 * rhs.m01 + self.m11 * rhs.m11,
            tx: self.m00 * rhs.tx + self.m01 * rhs.ty + self.tx,
            ty: self.m10 * rhs.tx + self.m11 * rhs.ty + self.ty,
        }
    }

    #[inline]
    #[must_use]
    pub fn determinant(&self) -> f32 {
        self.m00 * self.m11 - self.m01 * self.m10
    }

    #[must_use]
    pub fn inverse(&self) -> Option<Self> {
        if !self.is_finite() {
            return None;
        }
        let det =
            f64::from(self.m00) * f64::from(self.m11) - f64::from(self.m01) * f64::from(self.m10);
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let inv_det = 1.0 / det;
        let m00 = (f64::from(self.m11) * inv_det) as f32;
        let m11 = (f64::from(self.m00) * inv_det) as f32;
        let m01 = (-f64::from(self.m01) * inv_det) as f32;
        let m10 = (-f64::from(self.m10) * inv_det) as f32;
        let tx =
            -(f64::from(m00) * f64::from(self.tx) + f64::from(m01) * f64::from(self.ty)) as f32;
        let ty =
            -(f64::from(m10) * f64::from(self.tx) + f64::from(m11) * f64::from(self.ty)) as f32;
        let inv = Self {
            m00,
            m10,
            m01,
            m11,
            tx,
            ty,
        };
        inv.is_finite().then_some(inv)
    }

    #[inline]
    #[must_use]
    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.m00 * p.x + self.m01 * p.y + self.tx,
            self.m10 * p.x + self.m11 * p.y + self.ty,
        )
    }

    #[inline]
    #[must_use]
    pub fn apply_vector(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.m00 * p.x + self.m01 * p.y,
            self.m10 * p.x + self.m11 * p.y,
        )
    }

    #[inline]
    #[must_use]
    pub fn max_scale(&self) -> f32 {
        if !self.m00.is_finite()
            || !self.m10.is_finite()
            || !self.m01.is_finite()
            || !self.m11.is_finite()
        {
            return 0.0;
        }
        let sx_sq = self.m00 * self.m00 + self.m10 * self.m10;
        let sy_sq = self.m01 * self.m01 + self.m11 * self.m11;
        let max_sq = sx_sq.max(sy_sq);
        if max_sq.is_finite() {
            max_sq.sqrt()
        } else {
            self.m00.hypot(self.m10).max(self.m01.hypot(self.m11))
        }
    }

    #[must_use]
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.m00.is_finite()
            && self.m01.is_finite()
            && self.m10.is_finite()
            && self.m11.is_finite()
            && self.tx.is_finite()
            && self.ty.is_finite()
    }

    #[inline]
    #[must_use]
    pub fn transform_rect_bounds(&self, rect: &Rect) -> Rect {
        if !self.is_finite() || !rect.is_finite() {
            return Rect::ZERO;
        }
        let p0 = self.apply(rect.origin);
        let ex_x = self.m00 * rect.size.x;
        let ex_y = self.m10 * rect.size.x;
        let ey_x = self.m01 * rect.size.y;
        let ey_y = self.m11 * rect.size.y;
        let min = Vec2::new(
            p0.x + ex_x.min(0.0) + ey_x.min(0.0),
            p0.y + ex_y.min(0.0) + ey_y.min(0.0),
        );
        let max = Vec2::new(
            p0.x + ex_x.max(0.0) + ey_x.max(0.0),
            p0.y + ex_y.max(0.0) + ey_y.max(0.0),
        );
        let out = Rect::from_min_max(min, max);
        if out.is_finite() { out } else { Rect::ZERO }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: Vec2, b: Vec2) {
        assert!((a.x - b.x).abs() < 1e-4, "{a:?} != {b:?}");
        assert!((a.y - b.y).abs() < 1e-4, "{a:?} != {b:?}");
    }

    #[test]
    fn identity_is_neutral() {
        let p = Vec2::new(3.0, -7.0);
        approx(Affine2::IDENTITY.apply(p), p);
        let m = Affine2::rotation(0.4);
        let composed = m.then(&Affine2::IDENTITY);
        approx(composed.apply(p), m.apply(p));
    }

    #[test]
    fn inverse_round_trips() {
        let m = Affine2::around(
            Vec2::new(10.0, 5.0),
            Vec2::new(2.0, 0.5),
            0.7,
            Vec2::new(3.0, -1.0),
        );
        let inv = m.inverse().expect("invertible");
        for p in [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 5.0),
            Vec2::new(-4.0, 22.0),
        ] {
            approx(inv.apply(m.apply(p)), p);
        }
    }

    #[test]
    fn singular_has_no_inverse() {
        let m = Affine2::scale(Vec2::new(0.0, 1.0));
        assert!(m.inverse().is_none());
    }

    #[test]
    fn rotation_bounds_are_tight_enough() {
        let m = Affine2::rotation(std::f32::consts::FRAC_PI_4);
        let bounds = m.transform_rect_bounds(&Rect::new(0.0, 0.0, 10.0, 10.0));
        let diag = 10.0 * std::f32::consts::SQRT_2;
        assert!((bounds.width() - diag).abs() < 1e-3);
        assert!((bounds.height() - diag).abs() < 1e-3);
    }

    #[test]
    fn max_scale_tracks_uniform_zoom() {
        assert!((Affine2::scale(Vec2::new(3.0, 3.0)).max_scale() - 3.0).abs() < 1e-6);
        assert!(Affine2::IDENTITY.is_identity());
        assert!(Affine2::IDENTITY.is_finite());
    }

    #[test]
    fn non_finite_and_overflow_transforms_fail_safely() {
        let bad_tx = Affine2::translation(Vec2::new(f32::NAN, 0.0));
        assert!(bad_tx.inverse().is_none());
        let inf_ty = Affine2::translation(Vec2::new(0.0, f32::INFINITY));
        assert!(inf_ty.inverse().is_none());

        let overflow_inv = Affine2 {
            m00: 1e-5,
            m10: 0.0,
            m01: 0.0,
            m11: 1e-5,
            tx: 1e35,
            ty: 0.0,
        };
        assert!(overflow_inv.inverse().is_none());

        let huge_scale = Affine2::scale(Vec2::new(3.0e30, 4.0e30));
        assert!((huge_scale.max_scale() - 4.0e30).abs() < 1e25);

        let valid_rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(bad_tx.transform_rect_bounds(&valid_rect), Rect::ZERO);
        assert_eq!(
            Affine2::IDENTITY.transform_rect_bounds(&Rect::new(f32::NAN, 0.0, 10.0, 10.0)),
            Rect::ZERO
        );
    }
}
