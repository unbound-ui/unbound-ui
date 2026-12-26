use unbound_math::{Affine2, Rect, Vec2};

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RenderTransform {
    pub translation: Vec2,
    pub scale: Vec2,
    pub rotation: f32,
    pub anchor: Vec2,
}

impl Default for RenderTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl RenderTransform {
    pub const IDENTITY: Self = Self {
        translation: Vec2::ZERO,
        scale: Vec2::new(1.0, 1.0),
        rotation: 0.0,
        anchor: Vec2::new(0.5, 0.5),
    };

    #[inline]
    #[must_use]
    pub const fn new(translation: Vec2, scale: Vec2, rotation: f32, anchor: Vec2) -> Self {
        Self {
            translation,
            scale,
            rotation,
            anchor,
        }
    }

    #[inline]
    #[must_use]
    pub const fn from_translation(translation: Vec2) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    #[inline]
    #[must_use]
    pub const fn from_scale(scale: Vec2) -> Self {
        Self {
            scale,
            ..Self::IDENTITY
        }
    }

    #[inline]
    #[must_use]
    pub const fn from_rotation(rotation: f32) -> Self {
        Self {
            rotation,
            ..Self::IDENTITY
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_translation(mut self, translation: Vec2) -> Self {
        self.translation = translation;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_scale(mut self, scale: Vec2) -> Self {
        self.scale = scale;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_rotation(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_anchor(mut self, anchor: Vec2) -> Self {
        self.anchor = anchor;
        self
    }

    #[inline]
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.translation.x == 0.0
            && self.translation.y == 0.0
            && self.scale.x == 1.0
            && self.scale.y == 1.0
            && self.rotation == 0.0
    }

    #[inline]
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.translation.x.is_finite()
            && self.translation.y.is_finite()
            && self.scale.x.is_finite()
            && self.scale.y.is_finite()
            && self.rotation.is_finite()
            && self.anchor.x.is_finite()
            && self.anchor.y.is_finite()
    }

    #[inline]
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            translation: Vec2::new(
                if self.translation.x.is_finite() {
                    self.translation.x
                } else {
                    0.0
                },
                if self.translation.y.is_finite() {
                    self.translation.y
                } else {
                    0.0
                },
            ),
            scale: Vec2::new(
                if self.scale.x.is_finite() {
                    self.scale.x
                } else {
                    1.0
                },
                if self.scale.y.is_finite() {
                    self.scale.y
                } else {
                    1.0
                },
            ),
            rotation: if self.rotation.is_finite() {
                self.rotation
            } else {
                0.0
            },
            anchor: Vec2::new(
                if self.anchor.x.is_finite() {
                    self.anchor.x
                } else {
                    0.5
                },
                if self.anchor.y.is_finite() {
                    self.anchor.y
                } else {
                    0.5
                },
            ),
        }
    }

    #[inline]
    #[must_use]
    pub(crate) fn eq_bits(&self, other: &Self) -> bool {
        self.translation.x.to_bits() == other.translation.x.to_bits()
            && self.translation.y.to_bits() == other.translation.y.to_bits()
            && self.scale.x.to_bits() == other.scale.x.to_bits()
            && self.scale.y.to_bits() == other.scale.y.to_bits()
            && self.rotation.to_bits() == other.rotation.to_bits()
            && self.anchor.x.to_bits() == other.anchor.x.to_bits()
            && self.anchor.y.to_bits() == other.anchor.y.to_bits()
    }

    #[inline]
    #[must_use]
    pub fn to_affine(&self, rect: Rect) -> Affine2 {
        let clean = self.sanitized();
        if clean.is_identity() {
            return Affine2::IDENTITY;
        }
        let pivot = if rect.is_finite() {
            Vec2::new(
                rect.origin.x + rect.size.x * clean.anchor.x,
                rect.origin.y + rect.size.y * clean.anchor.y,
            )
        } else {
            Vec2::ZERO
        };
        let affine = Affine2::around(pivot, clean.scale, clean.rotation, clean.translation);
        if affine.is_finite() {
            affine
        } else {
            Affine2::IDENTITY
        }
    }

    #[inline]
    #[must_use]
    pub fn transform_rect(&self, rect: Rect) -> Rect {
        self.to_affine(rect).transform_rect_bounds(&rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_produces_identity_affine() {
        let rect = Rect::new(20.0, 40.0, 120.0, 60.0);
        assert!(RenderTransform::IDENTITY.is_identity());
        assert_eq!(RenderTransform::IDENTITY.to_affine(rect), Affine2::IDENTITY);
        assert_eq!(RenderTransform::IDENTITY.transform_rect(rect), rect);
    }

    #[test]
    fn scale_and_rotate_around_anchor_match_affine2_around() {
        let rect = Rect::new(100.0, 50.0, 200.0, 80.0);
        let rt = RenderTransform::IDENTITY
            .with_translation(Vec2::new(12.0, -8.0))
            .with_scale(Vec2::new(1.5, 0.5))
            .with_rotation(core::f32::consts::FRAC_PI_2)
            .with_anchor(Vec2::new(0.25, 0.75));
        let expected_pivot = Vec2::new(100.0 + 200.0 * 0.25, 50.0 + 80.0 * 0.75);
        let expected = Affine2::around(
            expected_pivot,
            Vec2::new(1.5, 0.5),
            core::f32::consts::FRAC_PI_2,
            Vec2::new(12.0, -8.0),
        );
        assert_eq!(rt.to_affine(rect), expected);

        let moved_pivot = rt.to_affine(rect).apply(expected_pivot);
        assert!((moved_pivot.x - (expected_pivot.x + 12.0)).abs() < 1e-4);
        assert!((moved_pivot.y - (expected_pivot.y - 8.0)).abs() < 1e-4);
    }

    #[test]
    fn sanitized_recovers_from_non_finite_inputs() {
        let broken = RenderTransform::new(
            Vec2::new(f32::NAN, f32::INFINITY),
            Vec2::new(f32::NEG_INFINITY, f32::NAN),
            f32::NAN,
            Vec2::new(f32::INFINITY, f32::NAN),
        );
        let clean = broken.sanitized();
        assert!(clean.is_finite());
        assert_eq!(clean, RenderTransform::IDENTITY);
        assert_eq!(
            broken.to_affine(Rect::new(0.0, 0.0, 100.0, 100.0)),
            Affine2::IDENTITY
        );
    }
}
