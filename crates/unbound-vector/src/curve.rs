use unbound_math::Vec2;

use crate::{Obb, QuadSegment, cubic_to_quads_stack};

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CurveInstance {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub matrix: [f32; 4],
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
}

impl CurveInstance {
    #[must_use]
    pub fn from_quad(segment: &QuadSegment, line_width: f32) -> Self {
        let obb = Obb::from_quad(segment, line_width);
        let corner = obb.to_world(Vec2::ZERO);
        let size = obb.size();
        let local = |point: Vec2| obb.to_local(point).to_array();
        Self {
            origin: corner.to_array(),
            size: size.to_array(),
            matrix: obb.matrix(),
            p0: local(segment.p0),
            p1: local(segment.p1),
            p2: local(segment.p2),
        }
    }
}

pub fn cubic_to_instances_into(
    p0: Vec2,
    p1: Vec2,
    p2: Vec2,
    p3: Vec2,
    tolerance: f32,
    line_width: f32,
    out: &mut Vec<CurveInstance>,
) {
    let (quads, count) = cubic_to_quads_stack(p0, p1, p2, p3, tolerance);
    out.clear();
    out.reserve(count);
    for segment in &quads[..count] {
        out.push(CurveInstance::from_quad(segment, line_width));
    }
}

#[must_use]
pub fn cubic_to_instances(
    p0: Vec2,
    p1: Vec2,
    p2: Vec2,
    p3: Vec2,
    tolerance: f32,
    line_width: f32,
) -> Vec<CurveInstance> {
    let mut out = Vec::new();
    cubic_to_instances_into(p0, p1, p2, p3, tolerance, line_width, &mut out);
    out
}

#[must_use]
pub fn cubic_bounds(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2) -> (Vec2, Vec2) {
    let lo = p0.min(p1).min(p2).min(p3);
    let hi = p0.max(p1).max(p2).max(p3);
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_SEGMENTS, cubic_to_quads};

    #[test]
    fn the_control_points_are_in_the_box_frame() {
        let segment = QuadSegment::new(
            Vec2::new(10.0, 20.0),
            Vec2::new(30.0, 5.0),
            Vec2::new(50.0, 40.0),
        );
        let instance = CurveInstance::from_quad(&segment, 2.0);
        assert!(instance.size[0] > 0.0 && instance.size[1] > 0.0);
        for point in [instance.p0, instance.p1, instance.p2] {
            assert!(point[0] >= -0.001 && point[0] <= instance.size[0] + 0.001);
            assert!(point[1] >= -0.001 && point[1] <= instance.size[1] + 0.001);
        }
    }

    #[test]
    fn a_diagonal_curve_gets_a_tighter_box_than_an_axis_aligned_one() {
        let segment = QuadSegment::line(Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0));
        let instance = CurveInstance::from_quad(&segment, 2.0);
        let area = instance.size[0] * instance.size[1];
        assert!(
            area < 100.0 * 100.0 * 0.5,
            "the oriented box is {area} px², the axis-aligned one would be 10 000 px²"
        );
    }

    #[test]
    fn the_box_follows_the_curve() {
        let instance = CurveInstance::from_quad(
            &QuadSegment::line(Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0)),
            2.0,
        );
        assert!(instance.size[0] > 90.0);
        assert!(instance.size[1] < 10.0);
    }

    #[test]
    fn every_point_of_the_curve_lies_inside_the_box() {
        let instances = cubic_to_instances(
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 200.0),
            Vec2::new(200.0, 200.0),
            Vec2::new(300.0, 0.0),
            0.05,
            2.0,
        );
        assert!(!instances.is_empty());
        for instance in &instances {
            for point in [instance.p0, instance.p1, instance.p2] {
                assert!(point[0] >= -0.001 && point[0] <= instance.size[0] + 0.001);
                assert!(point[1] >= -0.001 && point[1] <= instance.size[1] + 0.001);
            }
        }
    }

    #[test]
    fn the_cubic_is_split_into_more_than_one_segment() {
        let instances = cubic_to_instances(
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 200.0),
            Vec2::new(200.0, 200.0),
            Vec2::new(300.0, 0.0),
            0.05,
            2.0,
        );
        assert!(
            instances.len() >= 2,
            "a cubic needs two quadratics at least"
        );
    }

    #[test]
    fn the_bounds_cover_the_control_polygon() {
        let (lo, hi) = cubic_bounds(
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 200.0),
            Vec2::new(200.0, 200.0),
            Vec2::new(300.0, 0.0),
        );
        assert_eq!(lo, Vec2::new(0.0, 0.0));
        assert_eq!(hi, Vec2::new(300.0, 200.0));
    }

    #[test]
    fn cubic_to_instances_into_reuses_buffer_and_matches_reference() {
        let curves = [
            (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, 0.05, 2.0),
            (
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(30.0, 0.0),
                0.05,
                1.5,
            ),
            (
                Vec2::new(0.0, 0.0),
                Vec2::new(60.0, 40.0),
                Vec2::new(140.0, 40.0),
                Vec2::new(200.0, 0.0),
                0.5,
                2.0,
            ),
            (
                Vec2::new(0.0, 0.0),
                Vec2::new(120.0, 200.0),
                Vec2::new(-60.0, 260.0),
                Vec2::new(80.0, 400.0),
                0.05,
                3.0,
            ),
            (
                Vec2::new(0.0, 0.0),
                Vec2::new(50.0, 120.0),
                Vec2::new(150.0, -40.0),
                Vec2::new(200.0, 80.0),
                -1.0,
                2.0,
            ),
        ];

        let mut reused = Vec::with_capacity(MAX_SEGMENTS as usize);
        reused.push(CurveInstance::default());
        let initial_ptr = reused.as_ptr();
        let initial_cap = reused.capacity();

        for (p0, p1, p2, p3, tol, width) in curves {
            let expected: Vec<CurveInstance> = cubic_to_quads(p0, p1, p2, p3, tol)
                .iter()
                .map(|seg| CurveInstance::from_quad(seg, width))
                .collect();
            cubic_to_instances_into(p0, p1, p2, p3, tol, width, &mut reused);
            assert_eq!(reused, expected);
            assert_eq!(reused.as_ptr(), initial_ptr);
            assert_eq!(reused.capacity(), initial_cap);
        }
    }
}
