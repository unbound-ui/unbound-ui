//! ADR-0063 纯同步契约测试：原生 OBB 旋转命中与 5° 旋转光标量化辅助。

use std::f32::consts::FRAC_PI_4;

use unbound_input::{
    CURSOR_ANGLE_BUCKETS, CursorKind, HitLayer, HitRegion, RotatedCursorKind, Shape, pick,
    pick_stack, point_in_obb, point_in_rotated_rect, quantize_cursor_angle_5deg,
    quantize_cursor_dpr,
};
use unbound_math::{Affine2, Rect, Vec2};

#[test]
fn obb_45deg_center_hits_and_inflated_aabb_corners_miss() {
    // 200x40 的水平矩形，中心在 (200, 200)，绕中心顺时针旋转 45°
    let local_rect = Rect::new(100.0, 180.0, 200.0, 40.0);
    let center = local_rect.center();
    let region = HitRegion::new(1, HitLayer::Canvas, 10, local_rect)
        .with_rotated_rect(local_rect, FRAC_PI_4);

    // 1. 旋转后中心必须命中
    assert!(region.hit(center), "rotated OBB center must hit");
    assert!(point_in_rotated_rect(local_rect, FRAC_PI_4, center));

    // 2. 沿 45° 主轴方向延伸 80px（仍在局部 [-100, 100] 半长内）必须命中
    let diag = Vec2::new(FRAC_PI_4.cos(), FRAC_PI_4.sin());
    let along_axis = center + diag * 80.0;
    assert!(
        region.hit(along_axis),
        "point along rotated major axis within half-extent must hit"
    );

    // 3. 膨胀 AABB 的四个角落（处于 region.bounds 内，但远离旋转后的 45° 窄条）必须未命中
    let aabb = region.bounds;
    assert!(aabb.width() > 150.0 && aabb.height() > 150.0);
    let corner_probes = [
        Vec2::new(aabb.min().x + 4.0, aabb.min().y + 4.0),
        Vec2::new(aabb.max().x - 4.0, aabb.min().y + 4.0),
        Vec2::new(aabb.min().x + 4.0, aabb.max().y - 4.0),
        Vec2::new(aabb.max().x - 4.0, aabb.max().y - 4.0),
    ];
    for corner in corner_probes {
        assert!(
            aabb.contains_point(corner),
            "probe {corner:?} must lie inside inflated AABB {aabb:?}"
        );
        assert!(
            !region.hit(corner),
            "inflated AABB corner {corner:?} must NOT hit 45deg rotated OBB"
        );
        assert!(
            !point_in_rotated_rect(local_rect, FRAC_PI_4, corner),
            "point_in_rotated_rect must reject inflated AABB corner {corner:?}"
        );
    }

    // 4. pick / pick_stack 在膨胀 AABB 角落不得拾取该节点
    assert_eq!(pick(std::slice::from_ref(&region), corner_probes[0]), None);
    assert!(pick_stack(std::slice::from_ref(&region), corner_probes[0]).is_empty());
    assert_eq!(
        pick(&[region], along_axis).map(|r| r.node),
        Some(1),
        "pick must return node 1 on rotated interior"
    );
}

#[test]
fn shape_obb_and_hit_region_with_obb_support_mirror_and_non_uniform_scale() {
    let local_rect = Rect::new(0.0, 0.0, 120.0, 30.0);
    let pivot = local_rect.center();
    // 水平镜像 (-1.0, 1.5) + 旋转 45° + 平移 (300, 200)
    let transform = Affine2::around(
        pivot,
        Vec2::new(-1.0, 1.5),
        FRAC_PI_4,
        Vec2::new(300.0, 200.0),
    );
    let shape = Shape::obb(local_rect, transform);
    let region =
        HitRegion::new(42, HitLayer::Canvas, 5, Rect::ZERO).with_obb(local_rect, transform);

    let world_center = transform.apply(pivot);
    assert!(region.hit(world_center));
    assert!(point_in_obb(local_rect, transform, world_center));
    assert!(shape.contains(region.bounds, world_center));

    // 局部边界外一点不应命中
    let outside_local = Vec2::new(local_rect.min().x - 5.0, pivot.y);
    let outside_world = transform.apply(outside_local);
    assert!(!region.hit(outside_world));
    assert!(!point_in_obb(local_rect, transform, outside_world));

    // 奇异（不可逆）变换矩阵必须安全返回 false
    let singular = Affine2::scale(Vec2::new(0.0, 1.0));
    assert!(!point_in_obb(local_rect, singular, pivot));
}

#[test]
fn cursor_angle_5deg_quantization_and_dpr_contract() {
    assert_eq!(CURSOR_ANGLE_BUCKETS, 72);

    // 0°..360° 5° 桶边界与回绕
    let (deg0, b0) = quantize_cursor_angle_5deg(0.0);
    assert_eq!((deg0, b0), (0.0, 0));

    let (deg_wrap, b_wrap) = quantize_cursor_angle_5deg(359.0);
    assert_eq!((deg_wrap, b_wrap), (0.0, 0));

    let (deg_neg, b_neg) = quantize_cursor_angle_5deg(-5.0);
    assert_eq!((deg_neg, b_neg), (355.0, 71));

    let (deg_13, b_13) = quantize_cursor_angle_5deg(13.0);
    assert_eq!((deg_13, b_13), (15.0, 3));

    // 非有限输入安全回退
    assert_eq!(quantize_cursor_angle_5deg(f32::NAN), (0.0, 0));
    assert_eq!(quantize_cursor_angle_5deg(f32::INFINITY), (0.0, 0));

    // DPR 量化（0.25 步进百分比）
    assert_eq!(quantize_cursor_dpr(1.0), 100);
    assert_eq!(quantize_cursor_dpr(1.24), 125);
    assert_eq!(quantize_cursor_dpr(2.0), 200);
    assert_eq!(quantize_cursor_dpr(f32::NAN), 100);
    assert_eq!(quantize_cursor_dpr(-1.0), 100);

    // 旋转手柄光标规格
    let (kind_rot, ang_rot) = CursorKind::rotated_handle_spec(unbound_canvas::Handle::Rotate, 45.0);
    assert_eq!(kind_rot, RotatedCursorKind::Rotate);
    assert!((ang_rot - 45.0).abs() < 1e-4);

    let (kind_east, ang_east) = CursorKind::rotated_handle_spec(unbound_canvas::Handle::East, 45.0);
    assert_eq!(kind_east, RotatedCursorKind::Resize);
    assert!((ang_east - 45.0).abs() < 1e-4);
}
