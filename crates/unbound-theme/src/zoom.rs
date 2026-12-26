use unbound_math::clamp;

pub const MIN_APP_ZOOM: f32 = 1.0;

pub const MAX_APP_ZOOM: f32 = 3.5;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ZoomLayers {
    os_scale: f32,
    app_zoom: f32,
    canvas_zoom: f32,
}

impl Default for ZoomLayers {
    fn default() -> Self {
        Self::new(1.0, 1.0, 1.0)
    }
}

impl ZoomLayers {
    #[must_use]
    pub fn new(os_scale: f32, app_zoom: f32, canvas_zoom: f32) -> Self {
        Self {
            os_scale: positive(os_scale),
            app_zoom: positive(app_zoom),
            canvas_zoom: positive(canvas_zoom),
        }
    }

    #[must_use]
    pub const fn os_scale(self) -> f32 {
        self.os_scale
    }

    #[must_use]
    pub const fn app_zoom(self) -> f32 {
        self.app_zoom
    }

    #[must_use]
    pub const fn canvas_zoom(self) -> f32 {
        self.canvas_zoom
    }

    #[must_use]
    pub fn ui_scale(self) -> f32 {
        safe_scale_product(self.os_scale, self.app_zoom)
    }

    #[must_use]
    pub fn canvas_scale(self) -> f32 {
        safe_scale_product(self.os_scale, self.canvas_zoom)
    }

    #[must_use]
    pub fn physical_pixel(self) -> f32 {
        1.0 / self.ui_scale()
    }

    #[must_use]
    pub fn canvas_pixel(self) -> f32 {
        1.0 / self.canvas_scale()
    }

    #[must_use]
    pub fn to_physical(self, logical: f32) -> f32 {
        logical * self.ui_scale()
    }

    #[must_use]
    pub fn to_logical(self, physical: f32) -> f32 {
        physical / self.ui_scale()
    }

    #[must_use]
    pub fn world_to_physical(self, world: f32) -> f32 {
        world * self.canvas_scale()
    }

    #[must_use]
    pub fn physical_to_world(self, physical: f32) -> f32 {
        physical / self.canvas_scale()
    }

    #[must_use]
    pub fn clamped_app_zoom(&self) -> f32 {
        clamp(self.app_zoom, MIN_APP_ZOOM, MAX_APP_ZOOM)
    }

    #[must_use]
    pub fn clamped_canvas_zoom(&self) -> f32 {
        clamp(self.canvas_zoom, 0.1, 64.0)
    }
}

fn positive(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}

#[inline]
fn safe_scale_product(a: f32, b: f32) -> f32 {
    let prod = a * b;
    if !prod.is_finite() {
        f32::MAX
    } else if prod <= 0.0 {
        f32::MIN_POSITIVE
    } else {
        prod
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_APP_ZOOM, MIN_APP_ZOOM, ZoomLayers};

    #[test]
    fn the_three_layers_stay_orthogonal() {
        let layers = ZoomLayers::new(2.0, 1.5, 8.0);
        assert_eq!(layers.ui_scale(), 3.0);
        assert_eq!(layers.canvas_scale(), 16.0);
        assert_ne!(layers.ui_scale(), layers.canvas_scale());
    }

    #[test]
    fn a_static_pixel_snap_grid_scales_with_the_os_and_app_zoom_only() {
        let a = ZoomLayers::new(1.0, 1.0, 4.0);
        let b = ZoomLayers::new(2.0, 1.0, 4.0);
        assert_eq!(a.physical_pixel(), 1.0);
        assert_eq!(b.physical_pixel(), 0.5);
        assert_eq!(a.physical_pixel(), b.physical_pixel() * 2.0);
    }

    #[test]
    fn conversions_round_trip() {
        let layers = ZoomLayers::new(1.5, 1.25, 3.0);
        assert!((layers.to_logical(layers.to_physical(37.0)) - 37.0).abs() < 1e-3);
        assert!((layers.physical_to_world(layers.world_to_physical(12.5)) - 12.5).abs() < 1e-3);
    }

    #[test]
    fn degenerate_scales_fall_back_to_one() {
        let layers = ZoomLayers::new(0.0, -2.0, f32::NAN);
        assert_eq!(layers.os_scale(), 1.0);
        assert_eq!(layers.app_zoom(), 1.0);
        assert_eq!(layers.canvas_zoom(), 1.0);
    }

    #[test]
    fn user_zoom_is_clamped_to_a_usable_range() {
        let layers = ZoomLayers::new(1.0, 100.0, 1000.0);
        assert_eq!(layers.clamped_app_zoom(), MAX_APP_ZOOM);
        assert_eq!(layers.clamped_app_zoom(), 3.5);
        assert_eq!(layers.clamped_canvas_zoom(), 64.0);
        let small = ZoomLayers::new(1.0, 0.01, 0.001);
        assert_eq!(small.clamped_app_zoom(), MIN_APP_ZOOM);
        assert_eq!(small.clamped_app_zoom(), 1.0);
        assert_eq!(small.clamped_canvas_zoom(), 0.1);
        assert_eq!(ZoomLayers::new(1.0, 0.25, 1.0).clamped_app_zoom(), 1.0);
        assert_eq!(ZoomLayers::new(1.0, 2.5, 1.0).clamped_app_zoom(), 2.5);
        assert_eq!(ZoomLayers::new(1.0, 3.5, 1.0).clamped_app_zoom(), 3.5);
    }

    #[test]
    fn the_canvas_supports_the_documented_ten_to_sixty_four_hundred_percent() {
        let layers = ZoomLayers::new(1.0, 1.0, 64.0);
        assert_eq!(layers.clamped_canvas_zoom(), 64.0);
        assert_eq!(layers.clamped_canvas_zoom() * 100.0, 6400.0);
    }

    #[test]
    fn extreme_finite_scales_never_overflow_to_inf_or_underflow_to_zero() {
        let huge = ZoomLayers::new(1e30, 1e30, 1e30);
        assert!(huge.ui_scale().is_finite() && huge.ui_scale() > 0.0);
        assert!(huge.canvas_scale().is_finite() && huge.canvas_scale() > 0.0);
        assert!(huge.physical_pixel().is_finite());
        assert!(huge.canvas_pixel().is_finite());

        let tiny = ZoomLayers::new(1e-30, 1e-30, 1e-30);
        assert!(tiny.ui_scale().is_finite() && tiny.ui_scale() > 0.0);
        assert!(tiny.canvas_scale().is_finite() && tiny.canvas_scale() > 0.0);
        assert!(tiny.physical_pixel().is_finite());
        assert!(tiny.canvas_pixel().is_finite());
    }
}
