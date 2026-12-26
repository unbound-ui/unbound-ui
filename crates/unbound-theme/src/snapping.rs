use unbound_math::snap_to_pixel;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 64.0;

#[must_use]
pub fn snap_screen(value: f32) -> f32 {
    snap_to_pixel(value, 1.0)
}

#[must_use]
pub fn edge_screen(world: f32, camera: f32, zoom: f32, half_viewport: f32) -> f32 {
    (world - camera) * zoom + half_viewport
}

#[must_use]
pub fn edge_screen_snapped(
    world: f32,
    camera: f32,
    zoom: f32,
    half_viewport: f32,
    animated: bool,
) -> f32 {
    let screen = edge_screen(world, camera, zoom, half_viewport);
    if animated {
        screen
    } else {
        snap_screen(screen)
    }
}

#[must_use]
pub fn snap_error(world: f32, camera: f32, zoom: f32, half_viewport: f32) -> f32 {
    let ideal = edge_screen(world, camera, zoom, half_viewport);
    (snap_screen(ideal) - ideal).abs()
}

#[must_use]
pub fn jitter(world: f32, camera: f32, zoom: f32, half_viewport: f32) -> f32 {
    if !world.is_finite()
        || !camera.is_finite()
        || !zoom.is_finite()
        || zoom <= 0.0
        || !half_viewport.is_finite()
    {
        return 0.0;
    }
    let base = snap_screen(edge_screen(world, camera, zoom, half_viewport));
    if !base.is_finite() {
        return 0.0;
    }
    let mut worst = 0.0f32;
    for step in 1..=16 {
        let offset = step as f32 / 16.0;
        let moved = snap_screen(edge_screen(
            world,
            camera + offset / zoom,
            zoom,
            half_viewport,
        ));
        if moved.is_finite() {
            worst = worst.max((moved - base).abs());
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZOOMS: [f32; 6] = [0.1, 0.5, 1.0, 2.0, 8.0, 64.0];

    #[test]
    fn a_static_edge_lands_on_the_pixel_grid() {
        for zoom in ZOOMS {
            for step in 0..64 {
                let world = step as f32 * 0.37;
                let screen = edge_screen_snapped(world, 0.0, zoom, 256.0, false);
                assert!(
                    (screen - screen.round()).abs() < 1e-4,
                    "zoom {zoom}: {screen} is not on the grid"
                );
            }
        }
    }

    #[test]
    fn a_sub_pixel_camera_move_does_not_jitter_a_static_edge() {
        for zoom in ZOOMS {
            let jitter = jitter(123.0, 0.0, zoom, 256.0);
            assert!(
                jitter <= 1.0,
                "zoom {zoom}: the edge jittered by {jitter} px"
            );
        }
    }

    #[test]
    fn the_snapping_error_stays_below_half_a_pixel() {
        for zoom in ZOOMS {
            for step in 0..256 {
                let world = step as f32 * 1.7;
                let error = snap_error(world, 0.0, zoom, 256.0);
                assert!(
                    error <= 0.5 + 1e-4,
                    "zoom {zoom}: the snapping error is {error} px"
                );
            }
        }
    }

    #[test]
    fn an_animated_edge_keeps_its_sub_pixel_position() {
        let world = 123.456;
        let snapped = edge_screen_snapped(world, 0.0, 1.0, 256.0, true);
        let ideal = edge_screen(world, 0.0, 1.0, 256.0);
        assert_eq!(snapped, ideal);
        assert!(
            (snapped - snapped.round()).abs() > 1e-4,
            "the animated position must not be snapped"
        );
    }

    #[test]
    fn the_zoom_extremes_of_the_acceptance_table_are_covered() {
        assert_eq!(MIN_ZOOM, 0.1);
        assert_eq!(MAX_ZOOM * 100.0, 6400.0);
        let a = edge_screen(0.0, 0.0, MAX_ZOOM, 256.0);
        let b = edge_screen(0.0, 1.0 / MAX_ZOOM, MAX_ZOOM, 256.0);
        assert!((a - b - 1.0).abs() < 1e-4);
    }

    #[test]
    fn jitter_handles_zero_negative_and_non_finite_zoom_safely() {
        assert_eq!(jitter(123.0, 0.0, 0.0, 256.0), 0.0);
        assert_eq!(jitter(123.0, 0.0, -2.0, 256.0), 0.0);
        assert_eq!(jitter(123.0, 0.0, f32::NAN, 256.0), 0.0);
        assert_eq!(jitter(123.0, 0.0, f32::INFINITY, 256.0), 0.0);
        assert_eq!(jitter(f32::NAN, 0.0, 1.0, 256.0), 0.0);
    }
}
