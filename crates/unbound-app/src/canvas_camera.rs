use unbound_math::Vec2;
pub use unbound_widgets::viewport_2d::{
    CanvasCamera2D, SyncAngleTransition, SyncViewportTransition, TransitionCoordMode,
    ViewportCamera2D, apply_ortho_view_inverse, apply_ortho_view_matrix,
    compute_step_snap_rotation, normalize_angle_360, shortest_angle_delta_deg,
};

pub const DEFAULT_MIN_ZOOM: f32 = 0.05;

pub const ABSOLUTE_MIN_ZOOM: f32 = 0.001;

pub const ROTATE_STEP_DEG: f32 = 45.0;

pub const ROTATE_ANIM_DURATION_SECS: f32 = 0.13;

pub const VIEWPORT_TRANSITION_DURATION_SECS: f32 = 0.18;

pub const MIDDLE_ROTATE_SNAP_STEP_DEG: f32 = 45.0;

pub const MIDDLE_ROTATE_SNAP_TOLERANCE_DEG: f32 = 4.0;

pub const MIDDLE_ROTATE_SHIFT_STEP_DEG: f32 = 15.0;

pub const MIDDLE_DOUBLE_CLICK_MS: u64 = 320;

pub const MIDDLE_DOUBLE_CLICK_MAX_DIST_PX: f32 = 6.0;

#[inline]
#[must_use]
pub fn compute_dynamic_min_zoom(content_size: (u32, u32), viewport_size: Vec2) -> f32 {
    let content_w = (content_size.0.max(1)) as f32;
    let content_h = (content_size.1.max(1)) as f32;
    let vw = if viewport_size.x.is_finite() && viewport_size.x > 1.0 {
        viewport_size.x
    } else {
        1.0
    };
    let vh = if viewport_size.y.is_finite() && viewport_size.y > 1.0 {
        viewport_size.y
    } else {
        1.0
    };
    let fit_raw = (vw / content_w).min(vh / content_h);
    let by_fit_margin = fit_raw * 0.25;
    let by_min_pixels = 64.0 / content_w.max(content_h);
    by_fit_margin
        .max(by_min_pixels)
        .clamp(ABSOLUTE_MIN_ZOOM, DEFAULT_MIN_ZOOM)
}

#[inline]
#[must_use]
pub fn format_zoom_percent_value(zoom: f32) -> String {
    let pct = if zoom.is_finite() {
        (zoom * 100.0).max(0.0)
    } else {
        0.0
    };
    if pct >= 10.0 {
        format!("{pct:.0}")
    } else if pct >= 1.0 {
        format!("{pct:.1}")
    } else {
        format!("{pct:.2}")
    }
}

#[inline]
#[must_use]
pub fn format_zoom_percent(zoom: f32) -> String {
    format!("{}%", format_zoom_percent_value(zoom))
}

#[inline]
#[must_use]
pub fn is_right_angle_multiple(deg: f32) -> bool {
    let n = normalize_angle_360(deg);
    let rem = n % 90.0;
    rem <= 1e-3 || (90.0 - rem).abs() <= 1e-3
}

#[inline]
#[must_use]
pub fn rotated_bounding_size(size: (f32, f32), rotation_deg: f32) -> (f32, f32) {
    let w = size.0.max(1.0);
    let h = size.1.max(1.0);
    let rad = rotation_deg.to_radians();
    let c = rad.cos().abs();
    let s = rad.sin().abs();
    ((w * c + h * s).max(1.0), (w * s + h * c).max(1.0))
}

#[inline]
#[must_use]
pub fn compute_rotated_fit_zoom(
    content_world_size: (f32, f32),
    viewport_size: (f32, f32),
    rotation_deg: f32,
    cover: bool,
    min_zoom: f32,
    max_zoom: f32,
) -> f32 {
    let w = content_world_size.0.max(1.0);
    let h = content_world_size.1.max(1.0);
    let vw = viewport_size.0.max(1.0);
    let vh = viewport_size.1.max(1.0);
    let raw = if cover {
        let rad = rotation_deg.to_radians();
        let cos_a = rad.cos().abs();
        let sin_a = rad.sin().abs();
        let proj_vw = vw * cos_a + vh * sin_a;
        let proj_vh = vw * sin_a + vh * cos_a;
        (proj_vw / w).max(proj_vh / h)
    } else {
        let (bw, bh) = rotated_bounding_size((w, h), rotation_deg);
        (vw / bw).min(vh / bh)
    };
    raw.clamp(min_zoom, max_zoom)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RotationSnapResult {
    pub angle_deg: f32,
    pub snapped: bool,
    pub snap_target_deg: Option<f32>,
}

#[must_use]
pub fn compute_rotation_snap(raw_deg: f32, shift_held: bool) -> RotationSnapResult {
    let norm = normalize_angle_360(raw_deg);
    if shift_held {
        let snapped = normalize_angle_360(
            (norm / MIDDLE_ROTATE_SHIFT_STEP_DEG).round() * MIDDLE_ROTATE_SHIFT_STEP_DEG,
        );
        return RotationSnapResult {
            angle_deg: snapped,
            snapped: true,
            snap_target_deg: Some(snapped),
        };
    }
    let nearest = (norm / MIDDLE_ROTATE_SNAP_STEP_DEG).round() * MIDDLE_ROTATE_SNAP_STEP_DEG;
    let delta = shortest_angle_delta_deg(norm, nearest).abs();
    if delta <= MIDDLE_ROTATE_SNAP_TOLERANCE_DEG {
        let snapped = normalize_angle_360(nearest);
        RotationSnapResult {
            angle_deg: snapped,
            snapped: true,
            snap_target_deg: Some(snapped),
        }
    } else {
        RotationSnapResult {
            angle_deg: norm,
            snapped: false,
            snap_target_deg: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MiddleRotateSessionState {
    pub active: bool,
    pub viewport_center: Vec2,
    pub start_pointer_deg: f32,
    pub start_view_deg: f32,
    pub start_pointer_pos: Vec2,
    pub dragged: bool,
    pub snapped: bool,
    pub display_deg: f32,
    pub last_click_ms: u64,
    pub last_click_pos: Vec2,
}

impl MiddleRotateSessionState {
    pub fn begin(
        &mut self,
        pointer_pos: Vec2,
        viewport_center: Vec2,
        current_rotation_deg: f32,
        now_ms: u64,
    ) -> bool {
        let dx_click = pointer_pos.x - self.last_click_pos.x;
        let dy_click = pointer_pos.y - self.last_click_pos.y;
        let is_double_click = self.last_click_ms > 0
            && now_ms.saturating_sub(self.last_click_ms) <= MIDDLE_DOUBLE_CLICK_MS
            && (dx_click * dx_click + dy_click * dy_click).sqrt()
                <= MIDDLE_DOUBLE_CLICK_MAX_DIST_PX;

        self.last_click_ms = now_ms;
        self.last_click_pos = pointer_pos;

        if is_double_click {
            self.active = false;
            self.dragged = false;
            self.snapped = false;
            self.last_click_ms = 0;
            return true;
        }

        let start_angle = (pointer_pos.y - viewport_center.y)
            .atan2(pointer_pos.x - viewport_center.x)
            .to_degrees();
        self.active = true;
        self.viewport_center = viewport_center;
        self.start_pointer_deg = start_angle;
        self.start_view_deg = normalize_angle_360(current_rotation_deg);
        self.start_pointer_pos = pointer_pos;
        self.dragged = false;
        self.snapped = false;
        self.display_deg = self.start_view_deg;
        false
    }

    pub fn update(&mut self, pointer_pos: Vec2, shift_held: bool) -> Option<RotationSnapResult> {
        if !self.active {
            return None;
        }
        let vx = pointer_pos.x - self.viewport_center.x;
        let vy = pointer_pos.y - self.viewport_center.y;
        if vx * vx + vy * vy < 9.0 {
            return None;
        }
        let move_dx = pointer_pos.x - self.start_pointer_pos.x;
        let move_dy = pointer_pos.y - self.start_pointer_pos.y;
        if (move_dx * move_dx + move_dy * move_dy).sqrt() > 2.0 {
            self.dragged = true;
        }
        let cur_angle = vy.atan2(vx).to_degrees();
        let delta = shortest_angle_delta_deg(self.start_pointer_deg, cur_angle);
        let raw_deg = self.start_view_deg + delta;
        let res = compute_rotation_snap(raw_deg, shift_held);
        self.snapped = res.snapped;
        self.display_deg = res.angle_deg;
        Some(res)
    }

    pub fn end(&mut self) {
        self.active = false;
        self.snapped = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;
    use unbound_gpu::Camera;
    use unbound_math::Rect;

    #[test]
    fn world_and_screen_roundtrip_across_chunks_rotation_and_flips() {
        let cam = CanvasCamera2D::new([3, -2], Vec2::new(1250.5, 3100.25), 1.75, 2.0)
            .with_rotation_rad(0.42)
            .with_flip(true, false);
        let viewport = Vec2::new(1280.0, 720.0);

        let target_chunk = [4, -1];
        let target_local = Vec2::new(512.0, 128.0);
        let screen = cam.world_to_screen(target_chunk, target_local, viewport);
        let (back_chunk, back_local) = cam.screen_to_world(screen, viewport);

        assert_eq!(back_chunk, target_chunk);
        assert!((back_local.x - target_local.x).abs() < 1e-2);
        assert!((back_local.y - target_local.y).abs() < 1e-2);

        let phys_vp = Vec2::new(2560.0, 1440.0);
        let screen_phys = cam.world_to_screen_physical(target_chunk, target_local, phys_vp);
        assert!((screen_phys.x - screen.x * 2.0).abs() < 1e-2);
        assert!((screen_phys.y - screen.y * 2.0).abs() < 1e-2);
        let (back_phys_chunk, back_phys_local) = cam.screen_to_world_physical(screen_phys, phys_vp);
        assert_eq!(back_phys_chunk, target_chunk);
        assert!((back_phys_local.x - target_local.x).abs() < 1e-2);
        assert!((back_phys_local.y - target_local.y).abs() < 1e-2);
    }

    #[test]
    fn to_gpu_camera_matches_canvas_constructor_and_sanitizes_invalid_values() {
        let cam = CanvasCamera2D::new([-1, 2], Vec2::new(100.0, 200.0), 2.5, 1.5);
        let gpu = cam.to_gpu_camera();
        assert_eq!(gpu, Camera::canvas([-1, 2], [100.0, 200.0], 2.5, 1.5));

        let invalid = CanvasCamera2D::new([0, 0], Vec2::ZERO, -3.0, 0.0);
        let gpu_safe = invalid.to_gpu_camera();
        assert_eq!(gpu_safe, Camera::canvas([0, 0], [0.0, 0.0], 1.0, 1.0));
    }

    #[test]
    fn viewport_camera_2d_ortho_roundtrip_and_anchor_zoom_zero_drift() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let anchor = Vec2::new(815.0, 230.0);
        for &deg in &[0.0_f32, 45.0, 135.0, 225.0, 317.5] {
            for &fx in &[false, true] {
                for &fy in &[false, true] {
                    let mut cam =
                        ViewportCamera2D::from_viewport_center(Vec2::new(340.0, -120.0), 1.25)
                            .with_rotation_deg(deg)
                            .with_flip(fx, fy);
                    let world_before = cam.screen_to_world_point_in_rect(anchor, vp);
                    cam.zoom_at_rect_anchor(anchor, vp, 3.5, 0.0, MotionPolicy::reduced());
                    let screen_after = cam.world_point_to_screen_in_rect(world_before, vp);
                    assert!(
                        (screen_after.x - anchor.x).abs() < 1e-2
                            && (screen_after.y - anchor.y).abs() < 1e-2,
                        "deg={deg} fx={fx} fy={fy}"
                    );
                }
            }
        }
    }

    #[test]
    fn rotation_snap_45_and_shift_15_and_double_click_reset() {
        assert_eq!(compute_rotation_snap(42.5, false).angle_deg, 45.0);
        assert!(compute_rotation_snap(42.5, false).snapped);
        assert!(!compute_rotation_snap(30.0, false).snapped);
        assert_eq!(compute_rotation_snap(22.0, true).angle_deg, 15.0);
        assert_eq!(compute_rotation_snap(23.0, true).angle_deg, 30.0);

        let mut sess = MiddleRotateSessionState::default();
        let center = Vec2::new(500.0, 500.0);
        assert!(!sess.begin(Vec2::new(600.0, 500.0), center, 0.0, 1000));
        sess.end();
        assert!(sess.begin(Vec2::new(601.0, 500.0), center, 45.0, 1200));
    }

    #[test]
    fn dynamic_min_zoom_scales_with_content_and_respects_bounds() {
        let vp = Vec2::new(1280.0, 720.0);
        let normal = compute_dynamic_min_zoom((2000, 1500), vp);
        assert!((normal - DEFAULT_MIN_ZOOM).abs() < 1e-6);

        let large = compute_dynamic_min_zoom((40_000, 30_000), vp);
        assert!(large < DEFAULT_MIN_ZOOM);
        assert!((large - 0.006).abs() < 1e-5);

        let huge = compute_dynamic_min_zoom((200_000, 200_000), vp);
        assert!((huge - ABSOLUTE_MIN_ZOOM).abs() < 1e-6);
    }

    #[test]
    fn screen_pan_sync_transition_preserves_anchor_without_drift() {
        let anchor = Vec2::new(260.0, -145.0);
        let pan0 = Vec2::new(80.0, -40.0);
        let s0 = 0.6_f32;
        let s1 = 2.4_f32;
        let pan1 = Vec2::new(
            anchor.x + (pan0.x - anchor.x) * (s1 / s0),
            anchor.y + (pan0.y - anchor.y) * (s1 / s0),
        );

        let mut cam = ViewportCamera2D::from_viewport_center(pan0, s0);
        cam.transition_to_screen_pan(pan1, s1, 0.18, MotionPolicy::normal());
        for _ in 0..30 {
            cam.step_animations(0.01, MotionPolicy::normal());
            let expected = Vec2::new(
                anchor.x + (pan0.x - anchor.x) * (cam.zoom / s0),
                anchor.y + (pan0.y - anchor.y) * (cam.zoom / s0),
            );
            let center = cam.center();
            assert!((center.x - expected.x).abs() < 1e-3);
            assert!((center.y - expected.y).abs() < 1e-3);
        }
        assert!(!cam.is_animating());
    }

    #[test]
    fn step_snap_rotation_directional_snapping_from_arbitrary_angles() {
        let (t1, d1) = compute_step_snap_rotation(10.0, 1, 45.0);
        assert!((t1 - 45.0).abs() < 1e-4 && (d1 - 35.0).abs() < 1e-4);

        let (t2, d2) = compute_step_snap_rotation(10.0, -1, 45.0);
        assert!((t2 - 0.0).abs() < 1e-4 && (d2 - (-10.0)).abs() < 1e-4);

        let (t3, d3) = compute_step_snap_rotation(40.0, 1, 45.0);
        assert!((t3 - 45.0).abs() < 1e-4 && (d3 - 5.0).abs() < 1e-4);

        let (t4, d4) = compute_step_snap_rotation(40.0, -1, 45.0);
        assert!((t4 - 0.0).abs() < 1e-4 && (d4 - (-40.0)).abs() < 1e-4);
    }

    #[test]
    fn step_snap_rotation_wraps_across_zero_360_seam() {
        let (t1, d1) = compute_step_snap_rotation(350.0, 1, 45.0);
        assert!((t1 - 0.0).abs() < 1e-4 && (d1 - 10.0).abs() < 1e-4);

        let (t2, d2) = compute_step_snap_rotation(350.0, -1, 45.0);
        assert!((t2 - 315.0).abs() < 1e-4 && (d2 - (-35.0)).abs() < 1e-4);
    }

    #[test]
    fn step_snap_rotation_advances_normally_when_already_on_grid() {
        let (t1, d1) = compute_step_snap_rotation(0.0, 1, 45.0);
        assert!((t1 - 45.0).abs() < 1e-4 && (d1 - 45.0).abs() < 1e-4);

        let (t2, d2) = compute_step_snap_rotation(0.0, -1, 45.0);
        assert!((t2 - 315.0).abs() < 1e-4 && (d2 - (-45.0)).abs() < 1e-4);

        let (t3, d3) = compute_step_snap_rotation(45.0, 1, 45.0);
        assert!((t3 - 90.0).abs() < 1e-4 && (d3 - 45.0).abs() < 1e-4);

        let (t4, d4) = compute_step_snap_rotation(45.0, -1, 45.0);
        assert!((t4 - 0.0).abs() < 1e-4 && (d4 - (-45.0)).abs() < 1e-4);
    }

    #[test]
    fn step_snap_rotation_tolerance_boundary_does_not_swallow_input() {
        let (t1, d1) = compute_step_snap_rotation(44.9999, 1, 45.0);
        assert!((t1 - 90.0).abs() < 1e-4 && (d1 - 45.0001).abs() < 1e-3);

        let (t2, d2) = compute_step_snap_rotation(45.0001, -1, 45.0);
        assert!((t2 - 0.0).abs() < 1e-4 && (d2 - (-45.0001)).abs() < 1e-3);

        let (t3, d3) = compute_step_snap_rotation(359.9999, 1, 45.0);
        assert!((t3 - 45.0).abs() < 1e-4 && (d3 - 45.0001).abs() < 1e-3);

        let (t4, d4) = compute_step_snap_rotation(0.0001, -1, 45.0);
        assert!((t4 - 315.0).abs() < 1e-4 && (d4 - (-45.0001)).abs() < 1e-3);
    }

    #[test]
    fn step_snap_rotation_multi_step_and_invalid_inputs() {
        let (t1, d1) = compute_step_snap_rotation(10.0, 2, 45.0);
        assert!((t1 - 90.0).abs() < 1e-4 && (d1 - 80.0).abs() < 1e-4);

        let (t2, d2) = compute_step_snap_rotation(10.0, -2, 45.0);
        assert!((t2 - 315.0).abs() < 1e-4 && (d2 - (-55.0)).abs() < 1e-4);

        assert_eq!(compute_step_snap_rotation(10.0, 0, 45.0), (10.0, 0.0));
        assert_eq!(compute_step_snap_rotation(10.0, 1, 0.0), (10.0, 0.0));
        assert_eq!(compute_step_snap_rotation(10.0, 1, -45.0), (10.0, 0.0));
        assert_eq!(compute_step_snap_rotation(10.0, 1, f32::NAN), (10.0, 0.0));
        assert_eq!(
            compute_step_snap_rotation(10.0, 1, f32::INFINITY),
            (10.0, 0.0)
        );
        assert_eq!(compute_step_snap_rotation(f32::NAN, 1, 45.0), (0.0, 0.0));
        assert_eq!(
            compute_step_snap_rotation(f32::INFINITY, 1, 45.0),
            (0.0, 0.0)
        );
    }

    #[test]
    fn viewport_camera_2d_rotate_snap_step_accumulates_during_animation() {
        let mut cam = ViewportCamera2D::default().with_rotation_deg(10.0);

        assert_eq!(cam.rotate_snap_step(0, 45.0, MotionPolicy::normal()), 0.0);
        assert!(!cam.is_animating());
        assert_eq!(cam.rotate_snap_step(1, -15.0, MotionPolicy::normal()), 0.0);
        assert!(!cam.is_animating());

        let d1 = cam.rotate_snap_step(1, 45.0, MotionPolicy::normal());
        assert!((d1 - 35.0).abs() < 1e-4);
        assert!((cam.target_rotation_deg() - 45.0).abs() < 1e-4);
        assert!(cam.is_animating());

        cam.step_animations(0.05, MotionPolicy::normal());
        assert!(cam.is_animating());
        let d2 = cam.rotate_snap_step(1, 45.0, MotionPolicy::normal());
        assert!((d2 - 45.0).abs() < 1e-4);
        assert!((cam.target_rotation_deg() - 90.0).abs() < 1e-4);
        assert!(cam.is_animating());

        cam.step_animations(0.1, MotionPolicy::normal());
        cam.step_animations(0.1, MotionPolicy::normal());
        assert!(!cam.is_animating());
        assert!((cam.rotation_deg() - 90.0).abs() < 1e-4);
    }

    #[test]
    fn compute_rotated_fit_zoom_cover_keeps_all_viewport_corners_inside_content_tightly() {
        let cases = [
            ((1600.0_f32, 900.0_f32), (1280.0_f32, 720.0_f32)),
            ((900.0, 1600.0), (1280.0, 720.0)),
            ((1000.0, 1000.0), (1280.0, 720.0)),
            ((1200.0, 800.0), (720.0, 1280.0)),
        ];
        let angles = [0.0_f32, 30.0, 45.0, 90.0, 135.0, 217.5, -37.0];

        for &(content_size, viewport_size) in &cases {
            let (w, h) = content_size;
            let (vw, vh) = viewport_size;
            let half_w = w * 0.5;
            let half_h = h * 0.5;
            let vp_corners = [
                Vec2::new(-vw * 0.5, -vh * 0.5),
                Vec2::new(vw * 0.5, -vh * 0.5),
                Vec2::new(vw * 0.5, vh * 0.5),
                Vec2::new(-vw * 0.5, vh * 0.5),
            ];

            for &deg in &angles {
                let zoom =
                    compute_rotated_fit_zoom(content_size, viewport_size, deg, true, 0.001, 100.0);
                let mut max_ratio = 0.0_f32;
                for &corner in &vp_corners {
                    let inv = apply_ortho_view_inverse(corner, deg, false, false);
                    let local = Vec2::new(inv.x / zoom, inv.y / zoom);
                    assert!(
                        local.x.abs() <= half_w + 1e-3 && local.y.abs() <= half_h + 1e-3,
                        "cover corner out of bounds: content={content_size:?} viewport={viewport_size:?} deg={deg} zoom={zoom} local={local:?}"
                    );
                    max_ratio = max_ratio.max((local.x.abs() / half_w).max(local.y.abs() / half_h));
                }
                assert!(
                    (max_ratio - 1.0).abs() < 1e-4,
                    "cover zoom should touch at least one content boundary: content={content_size:?} viewport={viewport_size:?} deg={deg} max_ratio={max_ratio}"
                );
            }
        }
    }

    #[test]
    fn compute_rotated_fit_zoom_contain_preserves_aabb_fit_and_respects_clamp() {
        let content_size = (1600.0_f32, 900.0_f32);
        let viewport_size = (1280.0_f32, 720.0_f32);
        let (w, h) = content_size;
        let (vw, vh) = viewport_size;
        let half_vw = vw * 0.5;
        let half_vh = vh * 0.5;
        let content_corners = [
            Vec2::new(-w * 0.5, -h * 0.5),
            Vec2::new(w * 0.5, -h * 0.5),
            Vec2::new(w * 0.5, h * 0.5),
            Vec2::new(-w * 0.5, h * 0.5),
        ];

        for &deg in &[0.0_f32, 30.0, 45.0, 90.0, 135.0, 217.5] {
            let zoom =
                compute_rotated_fit_zoom(content_size, viewport_size, deg, false, 0.001, 100.0);
            let mut max_ratio = 0.0_f32;
            for &corner in &content_corners {
                let rot = apply_ortho_view_matrix(corner, deg, false, false);
                let screen = Vec2::new(rot.x * zoom, rot.y * zoom);
                assert!(
                    screen.x.abs() <= half_vw + 1e-3 && screen.y.abs() <= half_vh + 1e-3,
                    "contain corner out of viewport: deg={deg} zoom={zoom} screen={screen:?}"
                );
                max_ratio = max_ratio.max((screen.x.abs() / half_vw).max(screen.y.abs() / half_vh));
            }
            assert!(
                (max_ratio - 1.0).abs() < 1e-4,
                "contain zoom should touch at least one viewport edge: deg={deg} max_ratio={max_ratio}"
            );
        }

        let clamped_min =
            compute_rotated_fit_zoom(content_size, viewport_size, 45.0, false, 2.0, 10.0);
        assert!((clamped_min - 2.0).abs() < 1e-6);
        let clamped_max =
            compute_rotated_fit_zoom(content_size, viewport_size, 45.0, true, 0.1, 0.5);
        assert!((clamped_max - 0.5).abs() < 1e-6);
    }

    #[test]
    fn compute_step_snap_rotation_handles_extreme_steps_and_tiny_step_without_overflow() {
        let (deg_max, delta_max) = compute_step_snap_rotation(45.0, i32::MAX, 15.0);
        assert!(deg_max.is_finite() && (0.0..360.0).contains(&deg_max));
        assert!(delta_max.is_finite());

        let (deg_min, delta_min) = compute_step_snap_rotation(45.0, i32::MIN, 15.0);
        assert!(deg_min.is_finite() && (0.0..360.0).contains(&deg_min));
        assert!(delta_min.is_finite());

        let (deg_tiny, delta_tiny) = compute_step_snap_rotation(90.0, 1, f32::MIN_POSITIVE);
        assert!(deg_tiny.is_finite() && (0.0..360.0).contains(&deg_tiny));
        assert!(delta_tiny.is_finite());
    }
}
