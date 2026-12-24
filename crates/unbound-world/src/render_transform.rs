//! 与 Flexbox 布局解耦的纯视觉 2D 变换（`RenderTransform`）。
//!
//! 修改节点的 [`RenderTransform`] 仅标记绘制与变换上传脏状态，
//! 绝不触发 `taffy` 布局重排，供高频 HUD 动画、血条、伤害飘字与 3D 挂点使用。

use unbound_math::{Affine2, Rect, Vec2};

/// 节点纯视觉 2D 变换：平移、缩放、旋转与归一化锚点。
///
/// 底层通过 [`unbound_math::Affine2::around`] 合成列主序 2×3 仿射矩阵，
/// 变换顺序为：围绕锚点缩放 → 围绕同一锚点旋转 → 叠加平移。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RenderTransform {
    /// 逻辑像素平移量（在缩放与旋转之后应用）。
    pub translation: Vec2,
    /// X/Y 轴缩放倍率，默认 `(1.0, 1.0)`。
    pub scale: Vec2,
    /// 绕锚点旋转的弧度角，默认 `0.0`。
    pub rotation: f32,
    /// 节点包围盒内的归一化锚点坐标，默认 `(0.5, 0.5)`（中心点）。
    pub anchor: Vec2,
}

impl Default for RenderTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl RenderTransform {
    /// 恒等视觉变换（无平移、无缩放、无旋转、中心锚点）。
    pub const IDENTITY: Self = Self {
        translation: Vec2::ZERO,
        scale: Vec2::new(1.0, 1.0),
        rotation: 0.0,
        anchor: Vec2::new(0.5, 0.5),
    };

    /// 以完整参数构造 [`RenderTransform`]。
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

    /// 构造仅包含平移的视觉变换。
    #[inline]
    #[must_use]
    pub const fn from_translation(translation: Vec2) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    /// 构造仅包含缩放的视觉变换（默认中心锚点）。
    #[inline]
    #[must_use]
    pub const fn from_scale(scale: Vec2) -> Self {
        Self {
            scale,
            ..Self::IDENTITY
        }
    }

    /// 构造仅包含旋转（弧度）的视觉变换（默认中心锚点）。
    #[inline]
    #[must_use]
    pub const fn from_rotation(rotation: f32) -> Self {
        Self {
            rotation,
            ..Self::IDENTITY
        }
    }

    /// 设置平移量并返回新变换。
    #[inline]
    #[must_use]
    pub const fn with_translation(mut self, translation: Vec2) -> Self {
        self.translation = translation;
        self
    }

    /// 设置缩放倍率并返回新变换。
    #[inline]
    #[must_use]
    pub const fn with_scale(mut self, scale: Vec2) -> Self {
        self.scale = scale;
        self
    }

    /// 设置旋转弧度并返回新变换。
    #[inline]
    #[must_use]
    pub const fn with_rotation(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    /// 设置归一化锚点并返回新变换。
    #[inline]
    #[must_use]
    pub const fn with_anchor(mut self, anchor: Vec2) -> Self {
        self.anchor = anchor;
        self
    }

    /// 判断是否等效于恒等变换（无平移、缩放为 `1.0`、旋转为 `0.0`）。
    #[inline]
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.translation.x == 0.0
            && self.translation.y == 0.0
            && self.scale.x == 1.0
            && self.scale.y == 1.0
            && self.rotation == 0.0
    }

    /// 判断所有浮点分量是否均为有限值。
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

    /// 清洗非有限浮点分量：平移与旋转回退至 `0.0`，缩放回退至 `1.0`，锚点回退至 `0.5`。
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

    /// 按位精确比较两个变换是否一致（含 `-0.0` 与 `NaN` 规整比较）。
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

    /// 以节点世界矩形 `rect` 计算锚点并合成底层 [`Affine2`] 矩阵。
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

    /// 返回节点矩形经本视觉变换后的轴对齐世界包围盒。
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

        // 锚点自身仅受平移影响，不受绕锚点缩放与旋转位移。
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
