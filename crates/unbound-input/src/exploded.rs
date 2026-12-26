#![forbid(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use unbound_math::{Rect, Vec2};

use crate::hit::{DEBUG_LAYER, HitLayer, HitRegion};

pub const EXPLODED_FOV_Y_DEG: f32 = 35.0;

pub const EXPLODED_PITCH_MIN_DEG: f32 = -85.0;

pub const EXPLODED_PITCH_MAX_DEG: f32 = 85.0;

pub const EXPLODED_ZOOM_MIN: f32 = 0.25;

pub const EXPLODED_ZOOM_MAX: f32 = 4.0;

pub const EXPLODED_ZOOM_STEP: f32 = 1.12;

pub const EXPLODED_PAN_LIMIT_FACTOR: f32 = 1.5;

pub const EXPLODED_Z_SPACING_MIN: f32 = 0.0;

pub const EXPLODED_Z_SPACING_MAX: f32 = 96.0;

pub const EXPLODED_Z_SPACING_DEFAULT_MAX: f32 = 24.0;

pub const EXPLODED_MAX_INITIAL_STACK_PX: f32 = 640.0;

pub const EXPLODED_GRAZING_Z_EPSILON: f32 = 1e-3;

pub const EXPLODED_LOCKED_PLANE_BUFFER_FACTOR: f32 = 2.0;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    #[inline]
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    #[must_use]
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    #[must_use]
    pub const fn from_array(v: [f32; 3]) -> Self {
        Self {
            x: v[0],
            y: v[1],
            z: v[2],
        }
    }

    #[inline]
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    #[inline]
    #[must_use]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    #[inline]
    #[must_use]
    pub fn cross(self, rhs: Self) -> Self {
        Self {
            x: self.y * rhs.z - self.z * rhs.y,
            y: self.z * rhs.x - self.x * rhs.z,
            z: self.x * rhs.y - self.y * rhs.x,
        }
    }

    #[inline]
    #[must_use]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline]
    #[must_use]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if !len.is_finite() || len <= 1e-12 {
            Self::ZERO
        } else {
            Self {
                x: self.x / len,
                y: self.y / len,
                z: self.z / len,
            }
        }
    }

    #[inline]
    #[must_use]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

impl core::ops::Add for Vec3 {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl core::ops::Sub for Vec3 {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl core::ops::Neg for Vec3 {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplodedProjection {
    #[default]
    Perspective,
    Orthographic,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplodedCameraPreset {
    Iso,
    Top,
    Side,
}

impl ExplodedCameraPreset {
    #[inline]
    #[must_use]
    pub const fn yaw_pitch_deg(self) -> (f32, f32) {
        match self {
            Self::Iso => (32.0, 24.0),
            Self::Top => (0.0, 0.0),
            Self::Side => (75.0, 0.0),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedRay {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl ExplodedRay {
    #[inline]
    #[must_use]
    pub fn is_grazing(&self) -> bool {
        !self.dir.z.is_finite() || self.dir.z.abs() < EXPLODED_GRAZING_Z_EPSILON
    }

    #[inline]
    #[must_use]
    pub fn is_back_facing(&self) -> bool {
        self.dir.z > 0.0
    }

    #[must_use]
    pub fn intersect_z_plane(&self, plane_z: f32) -> Option<(Vec2, f32)> {
        if !self.origin.is_finite() || !self.dir.is_finite() || !plane_z.is_finite() {
            return None;
        }
        if self.dir.z.abs() < EXPLODED_GRAZING_Z_EPSILON {
            return None;
        }
        let t = (plane_z - self.origin.z) / self.dir.z;
        if !t.is_finite() || t <= 0.0 {
            return None;
        }
        let x = self.origin.x + self.dir.x * t;
        let y = self.origin.y + self.dir.y * t;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some((Vec2::new(x, y), t))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExplodedCamera {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub zoom: f32,
    pub pan_offset: Vec2,
    pub target_z: f32,
    pub z_spacing: f32,
    pub fov_y_deg: f32,
    pub projection: ExplodedProjection,
}

impl Default for ExplodedCamera {
    fn default() -> Self {
        let (yaw_deg, pitch_deg) = ExplodedCameraPreset::Iso.yaw_pitch_deg();
        Self {
            yaw_deg,
            pitch_deg,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            target_z: 0.0,
            z_spacing: EXPLODED_Z_SPACING_DEFAULT_MAX,
            fov_y_deg: EXPLODED_FOV_Y_DEG,
            projection: ExplodedProjection::Perspective,
        }
    }
}

impl ExplodedCamera {
    #[inline]
    #[must_use]
    pub fn adaptive_z_spacing(layer_count: usize) -> f32 {
        let count = layer_count.max(1) as f32;
        (EXPLODED_MAX_INITIAL_STACK_PX / count)
            .min(EXPLODED_Z_SPACING_DEFAULT_MAX)
            .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX)
    }

    pub fn apply_preset(&mut self, preset: ExplodedCameraPreset) {
        let (yaw_deg, pitch_deg) = preset.yaw_pitch_deg();
        self.yaw_deg = wrap_yaw_deg(yaw_deg);
        self.pitch_deg = clamp_pitch_deg(pitch_deg);
    }

    pub fn reset(&mut self, layer_count: usize) {
        self.apply_preset(ExplodedCameraPreset::Iso);
        self.zoom = 1.0;
        self.pan_offset = Vec2::ZERO;
        self.target_z = 0.0;
        self.z_spacing = Self::adaptive_z_spacing(layer_count);
    }

    pub fn fit_to_stack(
        &mut self,
        host_vp_size: Vec2,
        max_z: f32,
        hud_top: f32,
        hud_bottom: f32,
        margin_ratio: f32,
    ) -> f32 {
        let size = sanitize_size(host_vp_size);
        let stack_z = if max_z.is_finite() && max_z > 0.0 {
            max_z
        } else {
            0.0
        };
        self.target_z = 0.5 * stack_z;

        let margin = if margin_ratio.is_finite() {
            margin_ratio.clamp(0.0, 0.45)
        } else {
            0.0
        };
        let top_hud = if hud_top.is_finite() && hud_top > 0.0 {
            hud_top
        } else {
            0.0
        };
        let bot_hud = if hud_bottom.is_finite() && hud_bottom > 0.0 {
            hud_bottom
        } else {
            0.0
        };

        let avail_h = (size.y - top_hud - bot_hud).max(1.0);
        let safe_top_y = top_hud + avail_h * margin;
        let safe_bot_y = size.y - bot_hud - avail_h * margin;

        let safe_ndc_x = (1.0 - 2.0 * margin).max(0.05);
        let safe_top_ndc = (1.0 - 2.0 * safe_top_y / size.y).max(0.05);
        let safe_bot_ndc = (2.0 * safe_bot_y / size.y - 1.0).max(0.05);

        let target = self.target(size);
        let (right, down, forward) = self.basis();
        let aspect = (size.x / size.y).max(1e-4);
        let tan_half_fov = self.tan_half_fov();
        let half_h_base = (size.y * 0.5).max(1.0);
        let base_dist = half_h_base / tan_half_fov;

        let xs = [0.0_f32, size.x];
        let ys = [0.0_f32, size.y];
        let zs = [0.0_f32, stack_z];

        let fitted_zoom = match self.projection {
            ExplodedProjection::Perspective => {
                let f = 1.0 / tan_half_fov;
                let sx = f / aspect;
                let sy = f;
                let mut required_dist = base_dist;
                for &x in &xs {
                    for &y in &ys {
                        for &z in &zs {
                            let v = Vec3::new(x, y, z) - target;
                            let r = v.dot(right);
                            let u = v.dot(down);
                            let fwd = v.dot(forward);

                            let min_front = 1.0 - fwd;
                            let req_x = if r.abs() > 1e-6 {
                                (sx * r.abs()) / safe_ndc_x - fwd
                            } else {
                                min_front
                            };
                            let req_y = if u < -1e-6 {
                                (sy * -u) / safe_top_ndc - fwd
                            } else if u > 1e-6 {
                                (sy * u) / safe_bot_ndc - fwd
                            } else {
                                min_front
                            };
                            required_dist = required_dist.max(min_front).max(req_x).max(req_y);
                        }
                    }
                }
                if required_dist > base_dist {
                    base_dist / (required_dist * (1.0 + 1e-4))
                } else {
                    1.0
                }
            }
            ExplodedProjection::Orthographic => {
                let half_w_base = (half_h_base * aspect).max(1e-4);
                let mut max_zoom = 1.0_f32;
                for &x in &xs {
                    for &y in &ys {
                        for &z in &zs {
                            let v = Vec3::new(x, y, z) - target;
                            let r = v.dot(right);
                            let u = v.dot(down);
                            if r.abs() > 1e-6 {
                                max_zoom = max_zoom.min((safe_ndc_x * half_w_base) / r.abs());
                            }
                            if u < -1e-6 {
                                max_zoom = max_zoom.min((safe_top_ndc * half_h_base) / -u);
                            } else if u > 1e-6 {
                                max_zoom = max_zoom.min((safe_bot_ndc * half_h_base) / u);
                            }
                        }
                    }
                }
                if max_zoom < 1.0 {
                    max_zoom / (1.0 + 1e-4)
                } else {
                    1.0
                }
            }
        };

        let clamped = if fitted_zoom.is_finite() {
            fitted_zoom.clamp(EXPLODED_ZOOM_MIN, 1.0)
        } else {
            1.0
        };
        self.zoom = clamped;
        clamped
    }

    pub fn orbit_by(&mut self, delta_yaw_deg: f32, delta_pitch_deg: f32) {
        if delta_yaw_deg.is_finite() {
            self.yaw_deg = wrap_yaw_deg(self.yaw_deg + delta_yaw_deg);
        }
        if delta_pitch_deg.is_finite() {
            self.pitch_deg = clamp_pitch_deg(self.pitch_deg + delta_pitch_deg);
        }
    }

    pub fn zoom_by_steps(&mut self, wheel_steps: f32) {
        if !wheel_steps.is_finite() {
            return;
        }
        let next = self.zoom * EXPLODED_ZOOM_STEP.powf(wheel_steps);
        self.set_zoom(next);
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(EXPLODED_ZOOM_MIN, EXPLODED_ZOOM_MAX);
        }
    }

    pub fn pan_by(&mut self, delta: Vec2, host_content_size: Vec2) {
        if delta.is_finite() {
            self.pan_offset += delta;
        }
        self.clamp_pan(host_content_size);
    }

    pub fn clamp_pan(&mut self, host_content_size: Vec2) {
        self.pan_offset = clamp_pan_offset(self.pan_offset, host_content_size);
    }

    pub fn set_z_spacing(&mut self, spacing: f32) {
        if spacing.is_finite() {
            self.z_spacing = spacing.clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX);
        }
    }

    pub fn set_projection(&mut self, projection: ExplodedProjection) {
        self.projection = projection;
    }

    pub fn toggle_projection(&mut self) {
        self.projection = match self.projection {
            ExplodedProjection::Perspective => ExplodedProjection::Orthographic,
            ExplodedProjection::Orthographic => ExplodedProjection::Perspective,
        };
    }

    #[must_use]
    pub fn target(&self, host_content_size: Vec2) -> Vec3 {
        let size = sanitize_size(host_content_size);
        let pan = clamp_pan_offset(self.pan_offset, size);
        let tz = if self.target_z.is_finite() {
            self.target_z
        } else {
            0.0
        };
        Vec3::new(size.x * 0.5 + pan.x, size.y * 0.5 + pan.y, tz)
    }

    #[must_use]
    pub fn camera_distance(&self, host_content_size: Vec2) -> f32 {
        let size = sanitize_size(host_content_size);
        let half_h = (size.y * 0.5).max(1.0);
        let tan_half_fov = self.tan_half_fov();
        let zoom = self.sanitized_zoom();
        (half_h / tan_half_fov) / zoom
    }

    #[must_use]
    pub fn ortho_half_height(&self, host_content_size: Vec2) -> f32 {
        self.camera_distance(host_content_size) * self.tan_half_fov()
    }

    #[must_use]
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let yaw = wrap_yaw_deg(self.yaw_deg).to_radians();
        let pitch = clamp_pitch_deg(self.pitch_deg).to_radians();
        let (sin_yaw, cos_yaw) = yaw.sin_cos();
        let (sin_pitch, cos_pitch) = pitch.sin_cos();

        let offset_dir =
            Vec3::new(cos_pitch * sin_yaw, -sin_pitch, cos_pitch * cos_yaw).normalize();
        let forward = -offset_dir;
        let world_down = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_down).normalize();
        let down = right.cross(forward).normalize();
        (right, down, forward)
    }

    #[must_use]
    pub fn position(&self, host_content_size: Vec2) -> Vec3 {
        let target = self.target(host_content_size);
        let (_, _, forward) = self.basis();
        let dist = self.camera_distance(host_content_size);
        target - forward.scale(dist)
    }

    #[inline]
    #[must_use]
    pub fn is_back_view(&self) -> bool {
        self.basis().2.z > 0.0
    }

    #[inline]
    #[must_use]
    pub fn is_grazing_view(&self) -> bool {
        self.basis().2.z.abs() < EXPLODED_GRAZING_Z_EPSILON
    }

    #[must_use]
    pub fn view_proj_matrix(&self, host_content_size: Vec2) -> [[f32; 4]; 4] {
        let size = sanitize_size(host_content_size);
        let aspect = (size.x / size.y).max(1e-4);
        let (right, down, forward) = self.basis();
        let cam_pos = self.position(size);
        let dist = self.camera_distance(size);

        let tx = -right.dot(cam_pos);
        let ty = -down.dot(cam_pos);
        let tz = -forward.dot(cam_pos);

        match self.projection {
            ExplodedProjection::Perspective => {
                let f = 1.0 / self.tan_half_fov();
                let sx = f / aspect;
                let sy = f;
                let near = 1.0_f32;
                let far = (dist * 20.0).max(65_536.0);
                let inv_range = 1.0 / (far - near);
                let a = -near * inv_range;
                let b = (near * far) * inv_range;

                [
                    [sx * right.x, sy * down.x, a * forward.x, forward.x],
                    [sx * right.y, sy * down.y, a * forward.y, forward.y],
                    [sx * right.z, sy * down.z, a * forward.z, forward.z],
                    [sx * tx, sy * ty, a * tz + b, tz],
                ]
            }
            ExplodedProjection::Orthographic => {
                let half_h = self.ortho_half_height(size).max(1e-4);
                let half_w = (half_h * aspect).max(1e-4);
                let inv_hw = 1.0 / half_w;
                let inv_hh = 1.0 / half_h;
                let half_depth = (dist * 20.0).max(65_536.0);
                let near = -half_depth;
                let far = half_depth;
                let inv_range = 1.0 / (far - near);
                let a = -inv_range;
                let b = far * inv_range;

                [
                    [inv_hw * right.x, inv_hh * down.x, a * forward.x, 0.0],
                    [inv_hw * right.y, inv_hh * down.y, a * forward.y, 0.0],
                    [inv_hw * right.z, inv_hh * down.z, a * forward.z, 0.0],
                    [inv_hw * tx, inv_hh * ty, a * tz + b, 1.0],
                ]
            }
        }
    }

    #[must_use]
    pub fn project_host_point(
        &self,
        host_point: Vec2,
        plane_z: f32,
        host_content_vp: Rect,
    ) -> Option<Vec2> {
        if !host_point.is_finite()
            || !plane_z.is_finite()
            || !host_content_vp.is_finite()
            || host_content_vp.size.x <= 0.0
            || host_content_vp.size.y <= 0.0
        {
            return None;
        }
        let vp = self.view_proj_matrix(host_content_vp.size);
        let clip = mul_mat4_vec4(vp, [host_point.x, host_point.y, plane_z, 1.0]);
        if !clip[3].is_finite() || clip[3] <= 1e-5 {
            return None;
        }
        let ndc_x = clip[0] / clip[3];
        let ndc_y = clip[1] / clip[3];
        if !ndc_x.is_finite() || !ndc_y.is_finite() {
            return None;
        }
        let sx = host_content_vp.origin.x + (ndc_x * 0.5 + 0.5) * host_content_vp.size.x;
        let sy = host_content_vp.origin.y + (ndc_y * 0.5 + 0.5) * host_content_vp.size.y;
        let out = Vec2::new(sx, sy);
        out.is_finite().then_some(out)
    }

    #[must_use]
    pub fn project_host_rect_aabb(
        &self,
        host_rect: Rect,
        plane_z: f32,
        host_content_vp: Rect,
    ) -> Option<Rect> {
        let corners = [
            host_rect.origin,
            Vec2::new(host_rect.max().x, host_rect.origin.y),
            host_rect.max(),
            Vec2::new(host_rect.origin.x, host_rect.max().y),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for corner in corners {
            let p = self.project_host_point(corner, plane_z, host_content_vp)?;
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
    }

    #[must_use]
    pub fn screen_ray(&self, screen_pos: Vec2, host_content_vp: Rect) -> Option<ExplodedRay> {
        if !screen_pos.is_finite()
            || !host_content_vp.is_finite()
            || host_content_vp.size.x <= 0.0
            || host_content_vp.size.y <= 0.0
        {
            return None;
        }
        let u = (screen_pos.x - host_content_vp.origin.x) / host_content_vp.size.x;
        let v = (screen_pos.y - host_content_vp.origin.y) / host_content_vp.size.y;
        let ndc_x = u * 2.0 - 1.0;
        let ndc_y = v * 2.0 - 1.0;

        let (right, down, forward) = self.basis();
        let cam_pos = self.position(host_content_vp.size);
        let aspect = (host_content_vp.size.x / host_content_vp.size.y).max(1e-4);

        match self.projection {
            ExplodedProjection::Perspective => {
                let tan_half_fov = self.tan_half_fov();
                let dir = (forward
                    + right.scale(ndc_x * aspect * tan_half_fov)
                    + down.scale(ndc_y * tan_half_fov))
                .normalize();
                if !dir.is_finite() || dir.length() <= 1e-6 {
                    return None;
                }
                Some(ExplodedRay {
                    origin: cam_pos,
                    dir,
                })
            }
            ExplodedProjection::Orthographic => {
                let half_h = self.ortho_half_height(host_content_vp.size);
                let half_w = half_h * aspect;
                let origin = cam_pos + right.scale(ndc_x * half_w) + down.scale(ndc_y * half_h);
                if !origin.is_finite() || !forward.is_finite() {
                    return None;
                }
                Some(ExplodedRay {
                    origin,
                    dir: forward,
                })
            }
        }
    }

    #[inline]
    fn sanitized_zoom(&self) -> f32 {
        if self.zoom.is_finite() {
            self.zoom.clamp(EXPLODED_ZOOM_MIN, EXPLODED_ZOOM_MAX)
        } else {
            1.0
        }
    }

    #[inline]
    fn sanitized_z_spacing(&self) -> f32 {
        if self.z_spacing.is_finite() {
            self.z_spacing
                .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX)
        } else {
            0.0
        }
    }

    #[inline]
    fn tan_half_fov(&self) -> f32 {
        let fov = if self.fov_y_deg.is_finite() {
            self.fov_y_deg.clamp(5.0, 120.0)
        } else {
            EXPLODED_FOV_Y_DEG
        };
        (fov.to_radians() * 0.5).tan().max(1e-4)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedPlaneHit {
    pub layer: u16,
    pub host_pos: Vec2,
    pub window_pos: Vec2,
    pub ray_t: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedRegionHit<'a> {
    pub region: &'a HitRegion,
    pub region_index: usize,
    pub plane: ExplodedPlaneHit,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ExplodedInspectorHit<T> {
    HitRegion {
        region_index: usize,
        node: u64,
        plane: ExplodedPlaneHit,
    },
    VisibleNode {
        node: T,
        plane: ExplodedPlaneHit,
    },
}

#[derive(Clone, Debug, Default)]
pub struct ExplodedLayerIndex {
    buckets: Vec<(u16, usize, usize)>,
    region_indices: Vec<usize>,
}

impl ExplodedLayerIndex {
    #[must_use]
    pub fn build(regions: &[HitRegion]) -> Self {
        let mut pairs: Vec<(u16, usize)> = regions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.layer != DEBUG_LAYER && r.receive_events)
            .map(|(idx, r)| (r.exploded_layer, idx))
            .collect();
        pairs.sort_unstable_by_key(|&(layer, idx)| (layer, idx));

        let mut buckets = Vec::new();
        let mut region_indices = Vec::with_capacity(pairs.len());
        let mut i = 0;
        while i < pairs.len() {
            let layer = pairs[i].0;
            let start = region_indices.len();
            while i < pairs.len() && pairs[i].0 == layer {
                region_indices.push(pairs[i].1);
                i += 1;
            }
            buckets.push((layer, start, region_indices.len()));
        }
        Self {
            buckets,
            region_indices,
        }
    }

    #[inline]
    #[must_use]
    pub fn layer_region_indices(&self, layer: u16) -> &[usize] {
        match self.buckets.binary_search_by_key(&layer, |&(l, _, _)| l) {
            Ok(pos) => {
                let (_, start, end) = self.buckets[pos];
                &self.region_indices[start..end]
            }
            Err(_) => &[],
        }
    }

    #[must_use]
    pub fn active_layers(&self) -> Vec<u16> {
        self.buckets.iter().map(|&(l, _, _)| l).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExplodedRaycastResolver {
    pub camera: ExplodedCamera,
    pub host_content_vp: Rect,
    active_layers: Vec<u16>,
    pub visible_layer_min: u16,
    pub visible_layer_max: u16,
}

impl ExplodedRaycastResolver {
    #[must_use]
    pub fn new(camera: ExplodedCamera, host_content_vp: Rect, mut active_layers: Vec<u16>) -> Self {
        active_layers.sort_unstable();
        active_layers.dedup();
        Self {
            camera,
            host_content_vp,
            active_layers,
            visible_layer_min: 0,
            visible_layer_max: u16::MAX,
        }
    }

    #[must_use]
    pub fn with_visible_layers(mut self, min: u16, max: u16) -> Self {
        self.visible_layer_min = min;
        self.visible_layer_max = max;
        self
    }

    pub fn set_visible_layers(&mut self, min: u16, max: u16) {
        self.visible_layer_min = min;
        self.visible_layer_max = max;
    }

    #[inline]
    #[must_use]
    pub fn active_layers(&self) -> &[u16] {
        &self.active_layers
    }

    pub fn set_active_layers(&mut self, mut active_layers: Vec<u16>) {
        active_layers.sort_unstable();
        active_layers.dedup();
        self.active_layers = active_layers;
    }

    #[inline]
    #[must_use]
    pub fn is_layer_visible(&self, layer: u16) -> bool {
        layer >= self.visible_layer_min && layer <= self.visible_layer_max
    }

    pub fn for_each_visible_layer_hit<T>(
        &self,
        screen_pos: Vec2,
        mut f: impl FnMut(ExplodedPlaneHit) -> Option<T>,
    ) -> Option<T> {
        if !self.host_content_vp.is_finite()
            || self.host_content_vp.size.x <= 0.0
            || self.host_content_vp.size.y <= 0.0
            || !self.host_content_vp.contains_point(screen_pos)
        {
            return None;
        }
        let ray = self.camera.screen_ray(screen_pos, self.host_content_vp)?;
        if ray.is_grazing() {
            return None;
        }
        let spacing = self.camera.sanitized_z_spacing();
        let host_bounds = Rect::new(
            0.0,
            0.0,
            self.host_content_vp.size.x,
            self.host_content_vp.size.y,
        );
        let host_offset = self.host_content_vp.origin;

        let mut visit_layer = |layer: u16| -> Option<T> {
            if !self.is_layer_visible(layer) {
                return None;
            }
            let plane_z = f32::from(layer) * spacing;
            let (host_pos, ray_t) = ray.intersect_z_plane(plane_z)?;
            if !host_bounds.contains_point(host_pos) {
                return None;
            }
            let window_pos = host_pos + host_offset;
            f(ExplodedPlaneHit {
                layer,
                host_pos,
                window_pos,
                ray_t,
            })
        };

        if ray.is_back_facing() {
            for &layer in &self.active_layers {
                if let Some(hit) = visit_layer(layer) {
                    return Some(hit);
                }
            }
        } else {
            for &layer in self.active_layers.iter().rev() {
                if let Some(hit) = visit_layer(layer) {
                    return Some(hit);
                }
            }
        }
        None
    }

    #[must_use]
    pub fn pick_host_region<'a>(
        &self,
        regions: &'a [HitRegion],
        index: Option<&ExplodedLayerIndex>,
        screen_pos: Vec2,
    ) -> Option<ExplodedRegionHit<'a>> {
        self.for_each_visible_layer_hit(screen_pos, |plane| {
            pick_best_region_on_layer(regions, index, plane)
        })
    }

    #[must_use]
    pub fn pick_host_stack<'a>(
        &self,
        regions: &'a [HitRegion],
        index: Option<&ExplodedLayerIndex>,
        screen_pos: Vec2,
    ) -> Vec<ExplodedRegionHit<'a>> {
        let mut stack = Vec::new();
        let _: Option<()> = self.for_each_visible_layer_hit(screen_pos, |plane| {
            collect_layer_hits_sorted(regions, index, plane, &mut stack);
            None
        });
        stack
    }

    #[must_use]
    pub fn pick_inspector_channel<T>(
        &self,
        regions: &[HitRegion],
        index: Option<&ExplodedLayerIndex>,
        screen_pos: Vec2,
        mut pick_visible_node_on_layer: impl FnMut(ExplodedPlaneHit) -> Option<T>,
    ) -> Option<ExplodedInspectorHit<T>> {
        self.for_each_visible_layer_hit(screen_pos, |plane| {
            if let Some(hit) = pick_best_region_on_layer(regions, index, plane) {
                return Some(ExplodedInspectorHit::HitRegion {
                    region_index: hit.region_index,
                    node: hit.region.node,
                    plane: hit.plane,
                });
            }
            pick_visible_node_on_layer(plane)
                .map(|node| ExplodedInspectorHit::VisibleNode { node, plane })
        })
    }

    #[must_use]
    pub fn intersect_locked_plane(
        &self,
        screen_pos: Vec2,
        locked_layer: u16,
        last_valid_host_pos: Option<Vec2>,
    ) -> Option<ExplodedPlaneHit> {
        if !self.host_content_vp.is_finite()
            || self.host_content_vp.size.x <= 0.0
            || self.host_content_vp.size.y <= 0.0
        {
            return None;
        }
        let host_size = self.host_content_vp.size;
        let host_offset = self.host_content_vp.origin;

        if let Some(ray) = self.camera.screen_ray(screen_pos, self.host_content_vp) {
            let plane_z = f32::from(locked_layer) * self.camera.sanitized_z_spacing();
            if let Some((raw_host_pos, ray_t)) = ray.intersect_z_plane(plane_z) {
                let host_pos = clamp_to_locked_buffer(raw_host_pos, host_size);
                return Some(ExplodedPlaneHit {
                    layer: locked_layer,
                    host_pos,
                    window_pos: host_pos + host_offset,
                    ray_t,
                });
            }
        }

        let fallback = last_valid_host_pos.filter(|p| p.is_finite())?;
        let host_pos = clamp_to_locked_buffer(fallback, host_size);
        Some(ExplodedPlaneHit {
            layer: locked_layer,
            host_pos,
            window_pos: host_pos + host_offset,
            ray_t: 0.0,
        })
    }
}

fn pick_best_region_on_layer<'a>(
    regions: &'a [HitRegion],
    index: Option<&ExplodedLayerIndex>,
    plane: ExplodedPlaneHit,
) -> Option<ExplodedRegionHit<'a>> {
    type RegionRank = (HitLayer, u32, u32, usize);
    let mut best: Option<(RegionRank, usize, &'a HitRegion)> = None;
    if let Some(idx) = index {
        for &region_idx in idx.layer_region_indices(plane.layer) {
            let Some(region) = regions.get(region_idx) else {
                continue;
            };
            if region.layer == DEBUG_LAYER || !region.hit(plane.window_pos) {
                continue;
            }
            let rank = region.rank(region_idx);
            if best.is_none_or(|(cur, _, _)| rank > cur) {
                best = Some((rank, region_idx, region));
            }
        }
    } else {
        for (region_idx, region) in regions.iter().enumerate() {
            if region.exploded_layer != plane.layer
                || region.layer == DEBUG_LAYER
                || !region.hit(plane.window_pos)
            {
                continue;
            }
            let rank = region.rank(region_idx);
            if best.is_none_or(|(cur, _, _)| rank > cur) {
                best = Some((rank, region_idx, region));
            }
        }
    }
    best.map(|(_, region_index, region)| ExplodedRegionHit {
        region,
        region_index,
        plane,
    })
}

fn collect_layer_hits_sorted<'a>(
    regions: &'a [HitRegion],
    index: Option<&ExplodedLayerIndex>,
    plane: ExplodedPlaneHit,
    out: &mut Vec<ExplodedRegionHit<'a>>,
) {
    let start = out.len();
    if let Some(idx) = index {
        for &region_idx in idx.layer_region_indices(plane.layer) {
            let Some(region) = regions.get(region_idx) else {
                continue;
            };
            if region.layer == DEBUG_LAYER || !region.hit(plane.window_pos) {
                continue;
            }
            out.push(ExplodedRegionHit {
                region,
                region_index: region_idx,
                plane,
            });
        }
    } else {
        for (region_idx, region) in regions.iter().enumerate() {
            if region.exploded_layer != plane.layer
                || region.layer == DEBUG_LAYER
                || !region.hit(plane.window_pos)
            {
                continue;
            }
            out.push(ExplodedRegionHit {
                region,
                region_index: region_idx,
                plane,
            });
        }
    }
    if out.len() - start > 1 {
        out[start..].sort_by_key(|h| core::cmp::Reverse(h.region.rank(h.region_index)));
    }
}

#[inline]
#[must_use]
pub fn mul_mat4_vec4(m: [[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2] + m[3][0] * v[3],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2] + m[3][1] * v[3],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2] + m[3][2] * v[3],
        m[0][3] * v[0] + m[1][3] * v[1] + m[2][3] * v[2] + m[3][3] * v[3],
    ]
}

#[inline]
fn clamp_to_locked_buffer(host_pos: Vec2, host_size: Vec2) -> Vec2 {
    let margin_x = host_size.x * EXPLODED_LOCKED_PLANE_BUFFER_FACTOR;
    let margin_y = host_size.y * EXPLODED_LOCKED_PLANE_BUFFER_FACTOR;
    Vec2::new(
        host_pos.x.clamp(-margin_x, host_size.x + margin_x),
        host_pos.y.clamp(-margin_y, host_size.y + margin_y),
    )
}

#[inline]
fn wrap_yaw_deg(yaw_deg: f32) -> f32 {
    if yaw_deg.is_finite() {
        yaw_deg.rem_euclid(360.0)
    } else {
        0.0
    }
}

#[inline]
fn clamp_pitch_deg(pitch_deg: f32) -> f32 {
    if pitch_deg.is_finite() {
        pitch_deg.clamp(EXPLODED_PITCH_MIN_DEG, EXPLODED_PITCH_MAX_DEG)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_size(size: Vec2) -> Vec2 {
    let w = if size.x.is_finite() && size.x > 0.0 {
        size.x
    } else {
        1.0
    };
    let h = if size.y.is_finite() && size.y > 0.0 {
        size.y
    } else {
        1.0
    };
    Vec2::new(w, h)
}

#[inline]
fn clamp_pan_offset(pan: Vec2, host_content_size: Vec2) -> Vec2 {
    let size = sanitize_size(host_content_size);
    let max_x = size.x * EXPLODED_PAN_LIMIT_FACTOR;
    let max_y = size.y * EXPLODED_PAN_LIMIT_FACTOR;
    let x = if pan.x.is_finite() {
        pan.x.clamp(-max_x, max_x)
    } else {
        0.0
    };
    let y = if pan.y.is_finite() {
        pan.y.clamp(-max_y, max_y)
    } else {
        0.0
    };
    Vec2::new(x, y)
}
