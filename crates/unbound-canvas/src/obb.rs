//! 有向包围盒（OBB）、凸四边形与 SAT 分离轴相交原语。
//!
//! 提供纯 CPU、零堆分配的精确旋转几何判定，用于：
//! - 旋转图元的精确点选（避免外接膨胀 AABB 角落误命中）；
//! - 橡皮筋框选（Marquee）与旋转 OBB / 仿射四边形的精确 SAT 多边形相交；
//! - 多选旋转后的组 OBB 紧致边界计算。

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::{Affine2, Rect, Vec2};

/// 世界空间中的有向包围盒（Oriented Bounding Box）。
///
/// 由未旋转的局部矩形 [`Self::bounds`] 与绕其中心点顺时针旋转的弧度角 [`Self::rotation`] 组成，
/// 与 [`crate::Handle::obb_corners`] 及 [`crate::HandleDrag::new_rotated`] 保持完全一致的坐标约定。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Obb {
    /// 未旋转时的局部轴对齐矩形（旋转中心为 `bounds.center()`）。
    pub bounds: Rect,
    /// 绕 `bounds.center()` 顺时针旋转的弧度角（屏幕坐标系 +X 向右、+Y 向下）。
    pub rotation: f32,
}

impl Obb {
    /// 构造一个有向包围盒；若 `rotation` 非有限值则回退为 `0.0`。
    #[must_use]
    pub fn new(bounds: Rect, rotation: f32) -> Self {
        Self {
            bounds,
            rotation: if rotation.is_finite() { rotation } else { 0.0 },
        }
    }

    /// 由中心点、尺寸与顺时针旋转角构造有向包围盒。
    #[must_use]
    pub fn from_center_size(center: Vec2, size: Vec2, rotation: f32) -> Self {
        let half = size * 0.5;
        let bounds = Rect::new(center.x - half.x, center.y - half.y, size.x, size.y);
        Self::new(bounds, rotation)
    }

    /// 旋转中心（世界空间坐标）。
    #[inline]
    #[must_use]
    pub fn center(&self) -> Vec2 {
        self.bounds.center()
    }

    /// 局部空间半长 `(width / 2, height / 2)`。
    #[inline]
    #[must_use]
    pub fn half_extents(&self) -> Vec2 {
        self.bounds.size * 0.5
    }

    /// 当矩形与旋转角均为有限数值时返回 `true`。
    #[inline]
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.bounds.is_finite() && self.rotation.is_finite()
    }

    /// 当任一轴尺寸小于等于零时返回 `true`。
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }

    /// 返回按 `[NW, NE, SE, SW]` 排列的世界空间四个角点。
    #[must_use]
    pub fn corners(&self) -> [Vec2; 4] {
        let min = self.bounds.min();
        let max = self.bounds.max();
        let raw = [
            Vec2::new(min.x, min.y),
            Vec2::new(max.x, min.y),
            Vec2::new(max.x, max.y),
            Vec2::new(min.x, max.y),
        ];
        if self.rotation.abs() < 1e-6 || !self.rotation.is_finite() {
            return raw;
        }
        let center = self.bounds.center();
        let (sin, cos) = self.rotation.sin_cos();
        [
            center + (raw[0] - center).rotate(cos, sin),
            center + (raw[1] - center).rotate(cos, sin),
            center + (raw[2] - center).rotate(cos, sin),
            center + (raw[3] - center).rotate(cos, sin),
        ]
    }

    /// 返回包裹此 OBB 的最小世界空间轴对齐包围盒（AABB）。
    #[must_use]
    pub fn aabb(&self) -> Rect {
        let corners = self.corners();
        let mut min = corners[0];
        let mut max = corners[0];
        for c in &corners[1..] {
            min = min.min(*c);
            max = max.max(*c);
        }
        Rect::from_min_max(min, max)
    }

    /// 转换为等价的 2D 仿射变换矩阵（绕 `bounds.center()` 顺时针旋转）。
    #[must_use]
    pub fn to_affine(&self) -> Affine2 {
        Affine2::around(self.bounds.center(), Vec2::ONE, self.rotation, Vec2::ZERO)
    }

    /// 精确点命中判定：当且仅当 `point` 落在旋转后的 OBB 内部（含边界）时返回 `true`。
    #[must_use]
    pub fn contains_point(&self, point: Vec2) -> bool {
        if !self.is_finite() || !point.is_finite() || self.is_empty() {
            return false;
        }
        let center = self.bounds.center();
        let half = self.bounds.size * 0.5;
        let delta = point - center;
        let local = if self.rotation.abs() < 1e-6 {
            delta
        } else {
            let (sin, cos) = (-self.rotation).sin_cos();
            delta.rotate(cos, sin)
        };
        local.x.abs() <= half.x && local.y.abs() <= half.y
    }

    /// 精确 SAT 相交判定：当此 OBB 与轴对齐矩形 `rect` 重叠或相触时返回 `true`。
    #[must_use]
    pub fn intersects_rect(&self, rect: Rect) -> bool {
        if !self.is_finite() || self.is_empty() {
            return false;
        }
        quad_intersects_rect(&self.corners(), rect)
    }

    /// 精确 SAT 相交判定：当两个 OBB 重叠或相触时返回 `true`。
    #[must_use]
    pub fn intersects_obb(&self, other: &Obb) -> bool {
        if !self.is_finite() || !other.is_finite() || self.is_empty() || other.is_empty() {
            return false;
        }
        quad_intersects_quad(&self.corners(), &other.corners())
    }

    /// 在指定 `rotation` 朝向下，计算包裹一组世界空间点集的紧致 OBB。
    ///
    /// 若点集为空或不包含有限点则返回 `None`。
    #[must_use]
    pub fn from_points(points: impl IntoIterator<Item = Vec2>, rotation: f32) -> Option<Self> {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        let (sin, cos) = angle.sin_cos();
        let axis_x = Vec2::new(cos, sin);
        let axis_y = Vec2::new(-sin, cos);

        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        let mut has_any = false;

        for p in points {
            if !p.is_finite() {
                continue;
            }
            let u = p.dot(axis_x);
            let v = p.dot(axis_y);
            if !u.is_finite() || !v.is_finite() {
                continue;
            }
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            has_any = true;
        }

        if !has_any {
            return None;
        }

        let center_u = (min_u + max_u) * 0.5;
        let center_v = (min_v + max_v) * 0.5;
        let center = axis_x * center_u + axis_y * center_v;
        let size = Vec2::new((max_u - min_u).max(0.0), (max_v - min_v).max(0.0));
        if !center.is_finite() || !size.is_finite() {
            return None;
        }
        Some(Self::from_center_size(center, size, angle))
    }

    /// 在指定组旋转角 `group_rotation` 下，计算多个 OBB 的紧致组 OBB 边界。
    ///
    /// 每个成员的 4 个世界空间角点都会投影到 `group_rotation` 定义的局部正交基上；
    /// 当列表为空或无有效 OBB 时返回 `None`。
    #[must_use]
    pub fn group_bounds(obbs: impl IntoIterator<Item = Obb>, group_rotation: f32) -> Option<Self> {
        let angle = if group_rotation.is_finite() {
            group_rotation
        } else {
            0.0
        };
        let (sin, cos) = angle.sin_cos();
        let axis_x = Vec2::new(cos, sin);
        let axis_y = Vec2::new(-sin, cos);

        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        let mut has_any = false;

        for obb in obbs {
            if !obb.is_finite() {
                continue;
            }
            let corners = obb.corners();
            if corners.iter().any(|p| !p.is_finite()) {
                continue;
            }
            let mut obb_valid = true;
            let mut local_min_u = f32::INFINITY;
            let mut local_max_u = f32::NEG_INFINITY;
            let mut local_min_v = f32::INFINITY;
            let mut local_max_v = f32::NEG_INFINITY;
            for p in corners {
                let u = p.dot(axis_x);
                let v = p.dot(axis_y);
                if !u.is_finite() || !v.is_finite() {
                    obb_valid = false;
                    break;
                }
                local_min_u = local_min_u.min(u);
                local_max_u = local_max_u.max(u);
                local_min_v = local_min_v.min(v);
                local_max_v = local_max_v.max(v);
            }
            if !obb_valid {
                continue;
            }
            min_u = min_u.min(local_min_u);
            max_u = max_u.max(local_max_u);
            min_v = min_v.min(local_min_v);
            max_v = max_v.max(local_max_v);
            has_any = true;
        }

        if !has_any {
            return None;
        }

        let center_u = (min_u + max_u) * 0.5;
        let center_v = (min_v + max_v) * 0.5;
        let center = axis_x * center_u + axis_y * center_v;
        let size = Vec2::new((max_u - min_u).max(0.0), (max_v - min_v).max(0.0));
        if !center.is_finite() || !size.is_finite() {
            return None;
        }
        Some(Self::from_center_size(center, size, angle))
    }
}

/// 将局部矩形通过 2D 仿射变换映射为按 `[NW, NE, SE, SW]` 排列的世界空间四边形顶点。
#[must_use]
pub fn quad_from_affine(local_rect: Rect, transform: Affine2) -> [Vec2; 4] {
    let min = local_rect.min();
    let max = local_rect.max();
    [
        transform.apply(Vec2::new(min.x, min.y)),
        transform.apply(Vec2::new(max.x, min.y)),
        transform.apply(Vec2::new(max.x, max.y)),
        transform.apply(Vec2::new(min.x, max.y)),
    ]
}

/// 精确判定 `point` 是否落在凸四边形 `quad` 内部（含边界），兼容顺时针与逆时针绕序。
///
/// 若顶点存在非有限值或四边形面积退化为零，返回 `false`。
#[must_use]
pub fn point_in_quad(quad: &[Vec2; 4], point: Vec2) -> bool {
    if !point.is_finite() || quad.iter().any(|p| !p.is_finite()) {
        return false;
    }
    // 以 `quad[0]` 为局部原点计算有向面积（鞋带公式 2 倍面积），
    // 消除大世界坐标下的大数相减精度灾难，并拒绝退化或溢出四边形。
    let origin = quad[0];
    let mut double_area = 0.0_f32;
    for i in 0..4 {
        let a = quad[i] - origin;
        let b = quad[(i + 1) % 4] - origin;
        double_area += a.cross(b);
    }
    if !(double_area.is_finite() && double_area.abs() > 1e-12) {
        return false;
    }

    let mut has_pos = false;
    let mut has_neg = false;
    for i in 0..4 {
        let a = quad[i];
        let b = quad[(i + 1) % 4];
        let cross = (b - a).cross(point - a);
        if !cross.is_finite() {
            return false;
        }
        if cross > 1e-6 {
            has_pos = true;
        } else if cross < -1e-6 {
            has_neg = true;
        }
        if has_pos && has_neg {
            return false;
        }
    }
    true
}

/// 检查两组点集在 `axis` 方向上的投影区间是否严格分离。
fn separated_on_axis(poly_a: &[Vec2], poly_b: &[Vec2], axis: Vec2) -> bool {
    let len_sq = axis.length_squared();
    if len_sq <= 1e-12 || !len_sq.is_finite() {
        return false;
    }
    let dir = axis / len_sq.sqrt();
    let (mut min_a, mut max_a) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in poly_a {
        let proj = p.dot(dir);
        if !proj.is_finite() {
            return false;
        }
        min_a = min_a.min(proj);
        max_a = max_a.max(proj);
    }
    let (mut min_b, mut max_b) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in poly_b {
        let proj = p.dot(dir);
        if !proj.is_finite() {
            return false;
        }
        min_b = min_b.min(proj);
        max_b = max_b.max(proj);
    }
    max_a < min_b || max_b < min_a
}

/// 基于分离轴定理（SAT）判定两个凸多边形是否相交或相触。
///
/// 兼容任意绕序（顺时针/逆时针，包含镜像翻转后的多边形）。
#[must_use]
pub fn sat_convex_polygons_intersect(poly_a: &[Vec2], poly_b: &[Vec2]) -> bool {
    if poly_a.len() < 3 || poly_b.len() < 3 {
        return false;
    }
    if poly_a.iter().any(|p| !p.is_finite()) || poly_b.iter().any(|p| !p.is_finite()) {
        return false;
    }

    for i in 0..poly_a.len() {
        let edge = poly_a[(i + 1) % poly_a.len()] - poly_a[i];
        if !edge.is_finite() || separated_on_axis(poly_a, poly_b, edge.perp()) {
            return false;
        }
    }
    for i in 0..poly_b.len() {
        let edge = poly_b[(i + 1) % poly_b.len()] - poly_b[i];
        if !edge.is_finite() || separated_on_axis(poly_a, poly_b, edge.perp()) {
            return false;
        }
    }
    true
}

/// 基于分离轴定理（SAT）判定凸四边形 `quad` 与轴对齐矩形 `rect` 是否相交或相触。
///
/// 即使 `rect` 退化为水平/垂直线段或单点（`size.x == 0` 或 `size.y == 0`），
/// 显式检验世界坐标轴仍可给出精确结果；负尺寸或非有限矩形直接返回 `false`。\n#[must_use]
pub fn quad_intersects_rect(quad: &[Vec2; 4], rect: Rect) -> bool {
    if !rect.is_finite()
        || !rect.max().is_finite()
        || rect.size.x < 0.0
        || rect.size.y < 0.0
        || quad.iter().any(|p| !p.is_finite())
    {
        return false;
    }
    let min = rect.min();
    let max = rect.max();
    let rect_corners = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];

    if separated_on_axis(quad, &rect_corners, Vec2::X)
        || separated_on_axis(quad, &rect_corners, Vec2::Y)
    {
        return false;
    }

    let mut has_edge = false;
    for i in 0..4 {
        let edge = quad[(i + 1) % 4] - quad[i];
        if !edge.is_finite() {
            return false;
        }
        if edge.length_squared() > 1e-12 {
            has_edge = true;
            if separated_on_axis(quad, &rect_corners, edge.perp()) {
                return false;
            }
        }
    }

    if !has_edge {
        return rect.contains_point(quad[0]);
    }
    true
}

/// 基于分离轴定理（SAT）判定两个凸四边形是否相交或相触。
#[must_use]
pub fn quad_intersects_quad(a: &[Vec2; 4], b: &[Vec2; 4]) -> bool {
    sat_convex_polygons_intersect(a, b)
}

#[cfg(test)]
mod tests {
    use core::f32::consts::FRAC_PI_4;

    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn obb_contains_point_rejects_inflated_aabb_corners() {
        // 中心 (50, 50)、边长 100 的正方形顺时针旋转 45°。
        // 旋转后顶点位于 (50 ± 70.71, 50) 与 (50, 50 ± 70.71)，
        // 外接 AABB 约为 [-20.71, 120.71]^2，其四角 (-15, -15) 位于菱形外部。
        let obb = Obb::new(rect(0.0, 0.0, 100.0, 100.0), FRAC_PI_4);
        let aabb = obb.aabb();

        let corner_miss = Vec2::new(-15.0, -15.0);
        assert!(aabb.contains_point(corner_miss));
        assert!(!obb.contains_point(corner_miss));

        // 中心与旋转后顶角内侧应命中。
        assert!(obb.contains_point(Vec2::new(50.0, 50.0)));
        assert!(obb.contains_point(Vec2::new(50.0, -18.0)));
        assert!(!obb.contains_point(Vec2::new(50.0, -25.0)));
    }

    #[test]
    fn sat_rejects_marquee_in_inflated_aabb_corner_and_accepts_edge_overlap() {
        let obb = Obb::new(rect(0.0, 0.0, 100.0, 100.0), FRAC_PI_4);
        let aabb = obb.aabb();

        // 位于外接 AABB 左上角空隙中的框选带，与 AABB 相交但与 OBB 严格分离。
        let miss_band = rect(-20.0, -20.0, 25.0, 25.0);
        assert!(aabb.intersects(&miss_band));
        assert!(!obb.intersects_rect(miss_band));

        // 仅切到旋转边一角的框选带应精确判定相交。
        let hit_band = rect(-20.0, 35.0, 20.0, 30.0);
        assert!(obb.intersects_rect(hit_band));

        // 完全位于 OBB 内部的小框选带也应判定相交。
        let inner_band = rect(45.0, 45.0, 10.0, 10.0);
        assert!(obb.intersects_rect(inner_band));
    }

    #[test]
    fn point_in_quad_supports_mirrored_winding() {
        let local = rect(0.0, 0.0, 100.0, 40.0);
        let mirrored = Affine2::around(local.center(), Vec2::new(-1.0, 1.0), FRAC_PI_4, Vec2::ZERO);
        let quad = quad_from_affine(local, mirrored);

        assert!(point_in_quad(&quad, local.center()));
        assert!(!point_in_quad(&quad, Vec2::new(-30.0, -30.0)));
        assert!(quad_intersects_rect(&quad, rect(48.0, 18.0, 4.0, 4.0)));
        assert!(!quad_intersects_rect(&quad, rect(-40.0, -40.0, 10.0, 10.0)));
    }

    #[test]
    fn obb_intersects_obb_handles_rotated_pairs() {
        let a = Obb::new(rect(0.0, 0.0, 100.0, 20.0), FRAC_PI_4);
        let b = Obb::new(rect(0.0, 0.0, 100.0, 20.0), -FRAC_PI_4);
        // 两个中心重合、互成 90° 的细长条形成十字相交。
        assert!(a.intersects_obb(&b));

        // 平移至足够远处应分离。
        let far = Obb::new(rect(200.0, 200.0, 100.0, 20.0), -FRAC_PI_4);
        assert!(!a.intersects_obb(&far));
    }

    #[test]
    fn group_bounds_computes_tight_oriented_hull() {
        let angle = FRAC_PI_4;
        // 两个在旋转坐标系中沿局部 X 轴紧邻的 40x20 矩形。
        let (sin, cos) = angle.sin_cos();
        let axis_x = Vec2::new(cos, sin);
        let c1 = Vec2::new(100.0, 100.0);
        let c2 = c1 + axis_x * 40.0;
        let o1 = Obb::from_center_size(c1, Vec2::new(40.0, 20.0), angle);
        let o2 = Obb::from_center_size(c2, Vec2::new(40.0, 20.0), angle);

        let group = Obb::group_bounds([o1, o2], angle).expect("non-empty group");
        let expected_center = (c1 + c2) * 0.5;
        assert!((group.center().x - expected_center.x).abs() < 1e-3);
        assert!((group.center().y - expected_center.y).abs() < 1e-3);
        assert!((group.bounds.size.x - 80.0).abs() < 1e-3);
        assert!((group.bounds.size.y - 20.0).abs() < 1e-3);
        assert!((group.rotation - angle).abs() < 1e-6);

        // 所有成员角点均应落在组 OBB 内部。
        let padded = Obb::new(group.bounds.inflate(1e-3), group.rotation);
        for corner in o1.corners().into_iter().chain(o2.corners()) {
            assert!(padded.contains_point(corner));
        }
    }

    /// 大坐标下的四边形命中应保持精度，极端溢出或非有限输入应安全返回 false / None。
    #[test]
    fn large_coordinates_stay_accurate_and_overflow_inputs_return_safely() {
        let big = rect(1_000_000.0, 1_000_000.0, 100.0, 50.0);
        let obb = Obb::new(big, FRAC_PI_4);
        let quad = obb.corners();
        assert!(point_in_quad(&quad, big.center()));
        assert!(!point_in_quad(&quad, big.center() + Vec2::new(200.0, 0.0)));

        let huge_quad = [
            Vec2::new(f32::MAX, f32::MAX),
            Vec2::new(-f32::MAX, f32::MAX),
            Vec2::new(-f32::MAX, -f32::MAX),
            Vec2::new(f32::MAX, -f32::MAX),
        ];
        assert!(!point_in_quad(&huge_quad, Vec2::ZERO));
        assert!(!quad_intersects_rect(
            &huge_quad,
            rect(0.0, 0.0, 10.0, 10.0)
        ));
        assert!(!quad_intersects_rect(
            &quad,
            rect(f32::MAX, 0.0, f32::MAX, 10.0)
        ));
        assert!(Obb::from_points([Vec2::new(f32::MAX, f32::MAX)], FRAC_PI_4).is_none());
        assert!(Obb::group_bounds([Obb::new(rect(f32::MAX, 0.0, 10.0, 10.0), 0.0)], 0.0).is_none());
    }
}
