#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_math::{Affine2, Rect, Vec2};

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RoundedSlot {
    pub rect: Rect,
    pub radii: [f32; 4],
}

#[inline]
fn sanitize_radius(radius: f32) -> f32 {
    if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    }
}

#[must_use]
pub fn merge_line_rects(lines: &[Rect], radius: f32) -> Vec<RoundedSlot> {
    let radius = sanitize_radius(radius);
    let mut slots: Vec<RoundedSlot> = Vec::new();
    for rect in lines {
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 || !rect.is_finite() {
            continue;
        }
        if let Some(last) = slots.last_mut() {
            let spans_match = (last.rect.min().x - rect.min().x).abs() <= 0.5
                && (last.rect.max().x - rect.max().x).abs() <= 0.5;
            let below = rect.min().y >= last.rect.min().y - 0.5;
            let adjacent = (last.rect.max().y - rect.min().y).abs() <= 1.0;
            if spans_match && below && adjacent {
                let top = last.rect.min().y;
                let height = rect.max().y - top;
                if height > 0.0 {
                    last.rect = Rect::new(last.rect.origin.x, top, last.rect.size.x, height);
                    continue;
                }
            }
        }
        slots.push(RoundedSlot {
            rect: *rect,
            radii: [radius; 4],
        });
    }
    slots
}

#[must_use]
pub fn outline_polygon(slot: &RoundedSlot) -> Vec<Vec2> {
    const ARC_STEPS: usize = 6;
    const QUARTER: f32 = core::f32::consts::FRAC_PI_2;
    if !slot.rect.is_finite() {
        return Vec::new();
    }
    let min = slot.rect.min();
    let max = slot.rect.max();
    let r = [
        sanitize_radius(slot.radii[0]),
        sanitize_radius(slot.radii[1]),
        sanitize_radius(slot.radii[2]),
        sanitize_radius(slot.radii[3]),
    ];
    let corners = [
        (
            Vec2::new(min.x + r[0], min.y + r[0]),
            core::f32::consts::PI,
            r[0],
        ),
        (
            Vec2::new(max.x - r[1], min.y + r[1]),
            core::f32::consts::PI + QUARTER,
            r[1],
        ),
        (Vec2::new(max.x - r[2], max.y - r[2]), 0.0, r[2]),
        (Vec2::new(min.x + r[3], max.y - r[3]), QUARTER, r[3]),
    ];
    let mut points = Vec::with_capacity(ARC_STEPS * 4 + 4);
    for (centre, start, radius) in corners {
        if radius <= 0.0 {
            points.push(centre);
            continue;
        }
        for step in 0..=ARC_STEPS {
            let angle = start + QUARTER * (step as f32 / ARC_STEPS as f32);
            points.push(Vec2::new(
                centre.x + radius * angle.cos(),
                centre.y + radius * angle.sin(),
            ));
        }
    }
    points
}

#[must_use]
pub fn ime_cursor_area(caret: Rect, camera: &Affine2, dpi: f32, window: Vec2) -> Rect {
    if !caret.is_finite() {
        return Rect::new(0.0, 0.0, 1.0, 1.0);
    }
    let transformed = camera.transform_rect_bounds(&caret);
    if !transformed.is_finite() {
        return Rect::new(0.0, 0.0, 1.0, 1.0);
    }
    let scale = if dpi.is_finite() {
        dpi.clamp(0.1, 16.0)
    } else {
        1.0
    };
    let win_w = if window.x.is_finite() {
        window.x.max(0.0)
    } else {
        0.0
    };
    let win_h = if window.y.is_finite() {
        window.y.max(0.0)
    } else {
        0.0
    };
    let x = (transformed.origin.x * scale).round();
    let y = (transformed.origin.y * scale).round();
    let right = (transformed.max().x * scale).round();
    let bottom = (transformed.max().y * scale).round();
    let width = (right - x).max(1.0);
    let height = (bottom - y).max(1.0);
    let max_x = (win_w - width).max(0.0);
    let max_y = (win_h - height).max(0.0);
    Rect::new(x.clamp(0.0, max_x), y.clamp(0.0, max_y), width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn three_stacked_lines_merge_into_one_capsule() {
        let lines = [
            rect(10.0, 0.0, 100.0, 20.0),
            rect(10.0, 20.0, 100.0, 20.0),
            rect(10.0, 40.0, 100.0, 20.0),
        ];
        let slots = merge_line_rects(&lines, 6.0);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].rect, rect(10.0, 0.0, 100.0, 60.0));
        assert_eq!(slots[0].radii, [6.0, 6.0, 6.0, 6.0]);
    }

    #[test]
    fn a_wrapped_selection_with_uneven_spans_keeps_two_slots() {
        let lines = [rect(0.0, 0.0, 200.0, 20.0), rect(0.0, 20.0, 80.0, 20.0)];
        let slots = merge_line_rects(&lines, 4.0);
        assert_eq!(slots.len(), 2, "an L-shape must not become one rectangle");
    }

    #[test]
    fn a_gap_splits_the_run() {
        let lines = [rect(0.0, 0.0, 100.0, 20.0), rect(0.0, 200.0, 100.0, 20.0)];
        let slots = merge_line_rects(&lines, 4.0);
        assert_eq!(slots.len(), 2, "far apart lines must not merge");
    }

    #[test]
    fn non_overlapping_columns_do_not_merge() {
        let lines = [rect(0.0, 0.0, 40.0, 20.0), rect(200.0, 20.0, 40.0, 20.0)];
        let slots = merge_line_rects(&lines, 4.0);
        assert_eq!(slots.len(), 2);
    }

    #[test]
    fn an_empty_rect_is_ignored() {
        let slots = merge_line_rects(&[rect(0.0, 0.0, 0.0, 20.0)], 4.0);
        assert!(slots.is_empty());
    }

    #[test]
    fn the_outline_starts_at_the_top_left_and_closes() {
        let slot = RoundedSlot {
            rect: rect(0.0, 0.0, 100.0, 50.0),
            radii: [8.0; 4],
        };
        let points = outline_polygon(&slot);
        assert!(points.len() >= 16, "{}", points.len());
        assert!(points[0].x <= 0.0 + 8.0);
        assert!(points[0].y >= 0.0);
        for point in &points {
            assert!(point.x >= -0.01 && point.x <= 100.01);
            assert!(point.y >= -0.01 && point.y <= 50.01);
        }
    }

    #[test]
    fn a_square_corner_emits_the_exact_corner() {
        let slot = RoundedSlot {
            rect: rect(10.0, 20.0, 30.0, 40.0),
            radii: [0.0; 4],
        };
        let points = outline_polygon(&slot);
        assert_eq!(points.len(), 4, "a square slot is a quad");
        assert!(points.contains(&Vec2::new(10.0, 20.0)));
        assert!(points.contains(&Vec2::new(40.0, 60.0)));
    }

    #[test]
    fn ime_area_tracks_the_camera_zoom_and_dpi() {
        let caret = rect(10.0, 20.0, 2.0, 20.0);
        let camera = Affine2 {
            m00: 2.0,
            m10: 0.0,
            m01: 0.0,
            m11: 2.0,
            tx: 100.0,
            ty: 50.0,
        };
        let area = ime_cursor_area(caret, &camera, 2.0, Vec2::new(1920.0, 1080.0));
        assert_eq!(area.origin, Vec2::new(240.0, 180.0));
        assert_eq!(area.size, Vec2::new(8.0, 80.0));
    }

    #[test]
    fn ime_area_is_clamped_inside_the_window() {
        let caret = rect(5000.0, 5000.0, 2.0, 20.0);
        let camera = Affine2::IDENTITY;
        let area = ime_cursor_area(caret, &camera, 1.0, Vec2::new(800.0, 600.0));
        assert!(area.max().x <= 800.0 + 0.01);
        assert!(area.max().y <= 600.0 + 0.01);
    }

    #[test]
    fn ime_area_has_a_minimum_extent() {
        let caret = rect(0.0, 0.0, 0.0, 0.0);
        let camera = Affine2::IDENTITY;
        let area = ime_cursor_area(caret, &camera, 1.0, Vec2::new(800.0, 600.0));
        assert!(area.size.x >= 1.0);
        assert!(area.size.y >= 1.0);
    }

    #[test]
    fn ime_area_is_not_larger_than_the_caret() {
        let caret = rect(10.4, 20.6, 2.0, 20.0);
        let camera = Affine2::IDENTITY;
        let area = ime_cursor_area(caret, &camera, 1.0, Vec2::new(800.0, 600.0));
        assert!(
            area.size.x <= caret.size.x + 1.0,
            "the width must not exceed the caret's: {} vs {}",
            area.size.x,
            caret.size.x
        );
        assert!(
            area.size.y <= caret.size.y + 1.0,
            "the height must not exceed the caret's: {} vs {}",
            area.size.y,
            caret.size.y
        );
    }

    #[test]
    fn merging_lines_never_produces_a_negative_height() {
        let above = rect(0.0, 0.0, 20.0, 5.0);
        let below = rect(0.0, 5.0, 20.0, 5.0);
        let slots = merge_line_rects(&[below, above], 4.0);
        for slot in &slots {
            assert!(
                slot.rect.size.y >= 0.0,
                "a merged slot must not have a negative height: {:?}",
                slot.rect
            );
        }
    }

    #[test]
    fn selection_helpers_handle_non_finite_inputs_gracefully() {
        let slots = merge_line_rects(&[rect(0.0, 0.0, 50.0, 20.0)], f32::NAN);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].radii, [0.0; 4]);

        let bad_slot = RoundedSlot {
            rect: rect(f32::NAN, 0.0, 10.0, 10.0),
            radii: [f32::INFINITY; 4],
        };
        assert!(outline_polygon(&bad_slot).is_empty());

        let good_rect_bad_radii = RoundedSlot {
            rect: rect(0.0, 0.0, 40.0, 20.0),
            radii: [f32::NAN, -3.0, f32::INFINITY, 0.0],
        };
        let poly = outline_polygon(&good_rect_bad_radii);
        assert_eq!(poly.len(), 4);
        assert!(poly.iter().all(|p| p.x.is_finite() && p.y.is_finite()));

        let area = ime_cursor_area(
            rect(f32::NAN, 10.0, 2.0, 16.0),
            &Affine2::IDENTITY,
            f32::NAN,
            Vec2::new(f32::INFINITY, f32::NAN),
        );
        assert!(area.is_finite());
        assert!(area.size.x >= 1.0 && area.size.y >= 1.0);

        let area2 = ime_cursor_area(
            rect(10.0, 10.0, 2.0, 16.0),
            &Affine2::IDENTITY,
            f32::INFINITY,
            Vec2::new(f32::NAN, 600.0),
        );
        assert!(area2.is_finite());
    }
}
