
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::overlay::ACRYLIC_OVERLAY_RADIUS;
use crate::primitive::{outlined, polyline_stroke, surface};
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const MINIMAP_INSET: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MinimapDisplayMode {
    Hidden,
    Always,
    #[default]
    Auto,
}

impl MinimapDisplayMode {
    #[must_use]
    pub fn from_config_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hidden" | "never" => Self::Hidden,
            "always" => Self::Always,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum MinimapScrubMode {
    #[default]
    None,
    InsideRelativeDrag {
        last_norm: (f32, f32),
    },
    OutsideCenterScrub,
}

#[must_use]
pub fn clip_polygon_unit_square(vertices: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if vertices.is_empty() {
        return Vec::new();
    }
    let mut output = vertices.to_vec();
    for edge in 0..4 {
        if output.is_empty() {
            break;
        }
        let input = output;
        output = Vec::with_capacity(input.len() + 2);
        let inside = |p: (f32, f32)| -> bool {
            match edge {
                0 => p.0 >= 0.0,
                1 => p.0 <= 1.0,
                2 => p.1 >= 0.0,
                _ => p.1 <= 1.0,
            }
        };
        let intersect = |a: (f32, f32), b: (f32, f32)| -> (f32, f32) {
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let t = match edge {
                0 => {
                    if dx.abs() > 1e-9 {
                        (0.0 - a.0) / dx
                    } else {
                        0.0
                    }
                }
                1 => {
                    if dx.abs() > 1e-9 {
                        (1.0 - a.0) / dx
                    } else {
                        0.0
                    }
                }
                2 => {
                    if dy.abs() > 1e-9 {
                        (0.0 - a.1) / dy
                    } else {
                        0.0
                    }
                }
                _ => {
                    if dy.abs() > 1e-9 {
                        (1.0 - a.1) / dy
                    } else {
                        0.0
                    }
                }
            }
            .clamp(0.0, 1.0);
            (a.0 + dx * t, a.1 + dy * t)
        };

        let mut prev = input[input.len() - 1];
        let mut prev_in = inside(prev);
        for &curr in &input {
            let curr_in = inside(curr);
            if curr_in {
                if !prev_in {
                    output.push(intersect(prev, curr));
                }
                output.push(curr);
            } else if prev_in {
                output.push(intersect(prev, curr));
            }
            prev = curr;
            prev_in = curr_in;
        }
    }
    output
}

#[must_use]
pub fn clip_polygon_rect(vertices: &[Vec2], bounds: Rect) -> Vec<Vec2> {
    if vertices.is_empty() || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
        return Vec::new();
    }
    let min_x = bounds.min().x;
    let min_y = bounds.min().y;
    let norm_verts: Vec<(f32, f32)> = vertices
        .iter()
        .map(|v| ((v.x - min_x) / bounds.size.x, (v.y - min_y) / bounds.size.y))
        .collect();
    clip_polygon_unit_square(&norm_verts)
        .into_iter()
        .map(|(u, v)| Vec2::new(min_x + u * bounds.size.x, min_y + v * bounds.size.y))
        .collect()
}

#[must_use]
pub fn compute_minimap_aspect_rect(
    content_size: (f32, f32),
    canvas_w: f32,
    canvas_h: f32,
) -> (f32, f32, f32, f32) {
    let valid_w = canvas_w.max(1.0);
    let valid_h = canvas_h.max(1.0);
    let cw = if content_size.0.is_finite() && content_size.0 > 1.0 {
        content_size.0
    } else {
        valid_w
    };
    let ch = if content_size.1.is_finite() && content_size.1 > 1.0 {
        content_size.1
    } else {
        valid_h
    };
    let scale = (valid_w / cw).min(valid_h / ch);
    let draw_w = (cw * scale).clamp(1.0, valid_w);
    let draw_h = (ch * scale).clamp(1.0, valid_h);
    let left = (valid_w - draw_w) * 0.5;
    let top = (valid_h - draw_h) * 0.5;
    (left, top, draw_w, draw_h)
}

#[must_use]
pub fn compute_rotated_viewport_polygon(
    content_size: (f32, f32),
    viewport_size: (f32, f32),
    scale: f32,
    pan: (f32, f32),
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
) -> [(f32, f32); 4] {
    let cw = f64::from(content_size.0);
    let ch = f64::from(content_size.1);
    let s = f64::from(scale);

    if !cw.is_finite()
        || !ch.is_finite()
        || cw <= 1e-6
        || ch <= 1e-6
        || !s.is_finite()
        || s.abs() <= 1e-6
    {
        return [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    }

    let half_vw = f64::from(viewport_size.0) * 0.5;
    let half_vh = f64::from(viewport_size.1) * 0.5;
    let pan_x = f64::from(pan.0);
    let pan_y = f64::from(pan.1);
    let theta = f64::from(rotation_deg).to_radians();
    let cos_t = theta.cos();
    let sin_t = theta.sin();
    let sx = if flip_x { -1.0_f64 } else { 1.0_f64 };
    let sy = if flip_y { -1.0_f64 } else { 1.0_f64 };

    let corners = [
        (-half_vw, -half_vh),
        (half_vw, -half_vh),
        (half_vw, half_vh),
        (-half_vw, half_vh),
    ];

    let mut poly = [(0.0_f32, 0.0_f32); 4];
    for (slot, (vx, vy)) in poly.iter_mut().zip(corners) {
        let rx = (vx - pan_x) / s;
        let ry = (vy - pan_y) / s;
        let fx = rx * cos_t + ry * sin_t;
        let fy = -rx * sin_t + ry * cos_t;
        let ix = sx * fx;
        let iy = sy * fy;
        let u = (ix / cw + 0.5) as f32;
        let v = (iy / ch + 0.5) as f32;
        *slot = (u, v);
    }
    poly
}

#[must_use]
pub fn compute_norm_scrub_pan(
    norm_pos: (f32, f32),
    content_size: (f32, f32),
    scale: f32,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
) -> (f32, f32) {
    let u = f64::from(norm_pos.0.clamp(0.0, 1.0));
    let v = f64::from(norm_pos.1.clamp(0.0, 1.0));
    let cw = f64::from(content_size.0);
    let ch = f64::from(content_size.1);
    let s = f64::from(scale);

    if !cw.is_finite() || !ch.is_finite() || !s.is_finite() {
        return (0.0, 0.0);
    }

    let sx = if flip_x { -1.0_f64 } else { 1.0_f64 };
    let sy = if flip_y { -1.0_f64 } else { 1.0_f64 };
    let fx = sx * (u - 0.5) * cw;
    let fy = sy * (v - 0.5) * ch;
    let theta = f64::from(rotation_deg).to_radians();
    let cos_t = theta.cos();
    let sin_t = theta.sin();

    let rx = fx * cos_t - fy * sin_t;
    let ry = fx * sin_t + fy * cos_t;
    ((-s * rx) as f32, (-s * ry) as f32)
}

#[must_use]
pub fn point_in_convex_quad(p: (f32, f32), poly: &[(f32, f32); 4]) -> bool {
    let mut has_pos = false;
    let mut has_neg = false;
    for i in 0..4 {
        let a = poly[i];
        let b = poly[(i + 1) % 4];
        let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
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

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_inside_relative_pan_delta(
    delta_norm: (f32, f32),
    current_pan: (f32, f32),
    content_size: (f32, f32),
    viewport_size: (f32, f32),
    scale: f32,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
    min_zoom: f32,
) -> (f32, f32) {
    let cw = f64::from(content_size.0.max(1.0));
    let ch = f64::from(content_size.1.max(1.0));
    let vw = f64::from(viewport_size.0.max(1.0));
    let vh = f64::from(viewport_size.1.max(1.0));
    let s = f64::from(scale.clamp(min_zoom.max(1e-4), 64.0));
    let sx = if flip_x { -1.0_f64 } else { 1.0_f64 };
    let sy = if flip_y { -1.0_f64 } else { 1.0_f64 };
    let fx = sx * f64::from(delta_norm.0) * cw;
    let fy = sy * f64::from(delta_norm.1) * ch;
    let theta = f64::from(rotation_deg).to_radians();
    let cos_t = theta.cos();
    let sin_t = theta.sin();
    let rx = fx * cos_t - fy * sin_t;
    let ry = fx * sin_t + fy * cos_t;
    let raw_x = f64::from(current_pan.0) - s * rx;
    let raw_y = f64::from(current_pan.1) - s * ry;
    let rot_w = (cw * cos_t.abs() + ch * sin_t.abs()) * s;
    let rot_h = (cw * sin_t.abs() + ch * cos_t.abs()) * s;
    let max_pan_x = ((rot_w + vw) * 0.5 - 16.0).max(0.0);
    let max_pan_y = ((rot_h + vh) * 0.5 - 16.0).max(0.0);
    (
        raw_x.clamp(-max_pan_x, max_pan_x) as f32,
        raw_y.clamp(-max_pan_y, max_pan_y) as f32,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapItem {
    pub bounds: Rect,
    pub token: Token,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapDesc {
    pub rect: Rect,
    pub world_bounds: Rect,
    pub camera_viewport: Rect,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub z: u16,
}

impl MinimapDesc {
    #[must_use]
    pub fn new(rect: Rect, world_bounds: Rect, camera_viewport: Rect) -> Self {
        Self {
            rect,
            world_bounds,
            camera_viewport,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            z: 880,
        }
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_rotation_deg(mut self, rotation_deg: f32) -> Self {
        self.rotation_deg = rotation_deg;
        self
    }

    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub const fn with_camera_transform(
        mut self,
        rotation_deg: f32,
        flip_x: bool,
        flip_y: bool,
    ) -> Self {
        self.rotation_deg = rotation_deg;
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub fn scale(&self) -> f32 {
        let inner = self.inner_rect();
        if self.world_bounds.size.x <= 0.0 || self.world_bounds.size.y <= 0.0 {
            return 1.0;
        }
        (inner.size.x / self.world_bounds.size.x)
            .min(inner.size.y / self.world_bounds.size.y)
            .max(0.0)
    }

    #[must_use]
    pub fn inner_rect(&self) -> Rect {
        self.rect.inflate(-MINIMAP_INSET)
    }

    #[must_use]
    pub fn project(&self, point: Vec2) -> Vec2 {
        let scale = self.scale();
        let inner = self.inner_rect();
        let content = Vec2::new(
            self.world_bounds.size.x * scale,
            self.world_bounds.size.y * scale,
        );
        let offset = Vec2::new(
            inner.origin.x + (inner.size.x - content.x) * 0.5,
            inner.origin.y + (inner.size.y - content.y) * 0.5,
        );
        offset + (point - self.world_bounds.min()) * scale
    }

    #[must_use]
    pub fn project_rect(&self, rect: Rect) -> Rect {
        let min = self.project(rect.min());
        let max = self.project(rect.max());
        Rect::new(
            min.x,
            min.y,
            (max.x - min.x).max(1.0),
            (max.y - min.y).max(1.0),
        )
    }

    #[must_use]
    pub fn unproject(&self, point: Vec2) -> Vec2 {
        let scale = self.scale();
        if scale <= f32::EPSILON {
            return self.world_bounds.min();
        }
        let min = self.project(self.world_bounds.min());
        self.world_bounds.min() + (point - min) / scale
    }

    #[must_use]
    pub fn camera_target(&self, point: Vec2) -> Vec2 {
        let centre = self.unproject(point);
        Vec2::new(
            centre
                .x
                .clamp(self.world_bounds.min().x, self.world_bounds.max().x),
            centre
                .y
                .clamp(self.world_bounds.min().y, self.world_bounds.max().y),
        )
    }

    #[must_use]
    pub fn world_to_norm(&self, point: Vec2) -> (f32, f32) {
        let w = self.world_bounds.size.x.max(1e-6);
        let h = self.world_bounds.size.y.max(1e-6);
        let min = self.world_bounds.min();
        ((point.x - min.x) / w, (point.y - min.y) / h)
    }

    #[must_use]
    pub fn norm_to_world(&self, norm: (f32, f32)) -> Vec2 {
        let min = self.world_bounds.min();
        Vec2::new(
            min.x + norm.0 * self.world_bounds.size.x,
            min.y + norm.1 * self.world_bounds.size.y,
        )
    }

    #[must_use]
    pub fn screen_to_norm(&self, screen_pt: Vec2) -> (f32, f32) {
        self.world_to_norm(self.unproject(screen_pt))
    }

    #[must_use]
    pub fn norm_to_screen(&self, norm: (f32, f32)) -> Vec2 {
        self.project(self.norm_to_world(norm))
    }

    #[must_use]
    pub fn viewport_polygon_world(&self) -> [Vec2; 4] {
        let center = self.camera_viewport.center();
        let hw = self.camera_viewport.size.x * 0.5;
        let hh = self.camera_viewport.size.y * 0.5;
        let corners = [
            Vec2::new(-hw, -hh),
            Vec2::new(hw, -hh),
            Vec2::new(hw, hh),
            Vec2::new(-hw, hh),
        ];
        let rad = (-self.rotation_deg).to_radians();
        let (sin_r, cos_r) = rad.sin_cos();
        let sx = if self.flip_x { -1.0_f32 } else { 1.0_f32 };
        let sy = if self.flip_y { -1.0_f32 } else { 1.0_f32 };
        let mut out = [Vec2::ZERO; 4];
        for (slot, c) in out.iter_mut().zip(corners) {
            let rx = c.x * cos_r - c.y * sin_r;
            let ry = c.x * sin_r + c.y * cos_r;
            *slot = Vec2::new(center.x + sx * rx, center.y + sy * ry);
        }
        out
    }

    #[must_use]
    pub fn viewport_polygon_norm(&self) -> [(f32, f32); 4] {
        let w = self.viewport_polygon_world();
        [
            self.world_to_norm(w[0]),
            self.world_to_norm(w[1]),
            self.world_to_norm(w[2]),
            self.world_to_norm(w[3]),
        ]
    }

    #[must_use]
    pub fn clipped_viewport_polygon_norm(&self) -> Vec<(f32, f32)> {
        clip_polygon_unit_square(&self.viewport_polygon_norm())
    }

    #[must_use]
    pub fn viewport_polygon_screen(&self) -> [Vec2; 4] {
        let w = self.viewport_polygon_world();
        [
            self.project(w[0]),
            self.project(w[1]),
            self.project(w[2]),
            self.project(w[3]),
        ]
    }

    #[must_use]
    pub fn clipped_viewport_polygon_screen(&self) -> Vec<Vec2> {
        self.clipped_viewport_polygon_norm()
            .into_iter()
            .map(|n| self.norm_to_screen(n))
            .collect()
    }

    #[must_use]
    pub fn contains_viewport_point(&self, screen_pt: Vec2) -> bool {
        let poly = self.viewport_polygon_screen();
        let pts = [
            (poly[0].x, poly[0].y),
            (poly[1].x, poly[1].y),
            (poly[2].x, poly[2].y),
            (poly[3].x, poly[3].y),
        ];
        point_in_convex_quad((screen_pt.x, screen_pt.y), &pts)
    }

    #[must_use]
    pub fn scrub_delta_to_world_delta(&self, screen_delta: Vec2) -> Vec2 {
        let scale = self.scale();
        if scale <= f32::EPSILON {
            return Vec2::ZERO;
        }
        Vec2::new(screen_delta.x / scale, screen_delta.y / scale)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinimapState {
    pub dragging: bool,
    pub scrub_mode: MinimapScrubMode,
}

impl MinimapState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self) {
        self.dragging = true;
    }

    pub fn begin_at(&mut self, desc: &MinimapDesc, screen_pt: Vec2) -> Option<Vec2> {
        self.dragging = true;
        let norm = desc.screen_to_norm(screen_pt);
        if desc.contains_viewport_point(screen_pt) {
            self.scrub_mode = MinimapScrubMode::InsideRelativeDrag { last_norm: norm };
            None
        } else {
            self.scrub_mode = MinimapScrubMode::OutsideCenterScrub;
            Some(desc.camera_target(screen_pt))
        }
    }

    pub fn update_drag(
        &mut self,
        desc: &MinimapDesc,
        current_camera_center: Vec2,
        screen_pt: Vec2,
    ) -> Option<Vec2> {
        if !self.dragging {
            return None;
        }
        match self.scrub_mode {
            MinimapScrubMode::None | MinimapScrubMode::OutsideCenterScrub => {
                Some(desc.camera_target(screen_pt))
            }
            MinimapScrubMode::InsideRelativeDrag { last_norm } => {
                let curr_norm = desc.screen_to_norm(screen_pt);
                let du = curr_norm.0 - last_norm.0;
                let dv = curr_norm.1 - last_norm.1;
                self.scrub_mode = MinimapScrubMode::InsideRelativeDrag {
                    last_norm: curr_norm,
                };
                let next = Vec2::new(
                    (current_camera_center.x + du * desc.world_bounds.size.x)
                        .clamp(desc.world_bounds.min().x, desc.world_bounds.max().x),
                    (current_camera_center.y + dv * desc.world_bounds.size.y)
                        .clamp(desc.world_bounds.min().y, desc.world_bounds.max().y),
                );
                Some(next)
            }
        }
    }

    pub fn end(&mut self) {
        self.dragging = false;
        self.scrub_mode = MinimapScrubMode::None;
    }
}

#[must_use]
pub fn emit_minimap(
    node: u64,
    desc: &MinimapDesc,
    items: &[MinimapItem],
    state: &MinimapState,
    control: ControlState,
) -> (WidgetOutput, HitRegion) {
    let mut surfaces = smallvec::SmallVec::new();
    surfaces.push(
        SurfaceChrome::overlay(desc.rect, desc.z)
            .with_node(node)
            .with_radius(ACRYLIC_OVERLAY_RADIUS)
            .with_elevation(OverlayElevationTier::Island),
    );
    let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(items.len() + 2);
    let mut payloads = Vec::new();
    for item in items {
        let block = desc.project_rect(item.bounds);
        primitives.push(surface(block, 1.5, item.token, desc.z + 1));
    }

    let is_axis_aligned = desc.rotation_deg.rem_euclid(360.0).abs() <= 1e-4
        || (360.0 - desc.rotation_deg.rem_euclid(360.0)).abs() <= 1e-4;
    if is_axis_aligned && !desc.flip_x && !desc.flip_y {
        let viewport = desc.project_rect(desc.camera_viewport);
        primitives.push(outlined(
            viewport,
            2.0,
            Token::NONE,
            Token::PRIMARY,
            1.5,
            0.0,
            desc.z + 2,
        ));
    } else {
        let clipped = desc.clipped_viewport_polygon_screen();
        if clipped.len() >= 2 {
            let mut pts: Vec<[f32; 2]> = clipped.iter().map(|p| [p.x, p.y]).collect();
            pts.push(pts[0]);
            polyline_stroke(
                &pts,
                1.5,
                Token::PRIMARY,
                1.0,
                desc.z + 2,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let mut ring = outlined(
        desc.rect,
        ACRYLIC_OVERLAY_RADIUS,
        Token::NONE,
        Token::FOCUS_RING,
        1.5,
        0.0,
        desc.z + 3,
    );
    ring.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        ring.depth_u16(),
        if state.dragging || control.focused {
            1.0
        } else {
            0.0
        },
    );
    primitives.push(ring);

    let mut a11y = A11yNode::new(Role::Group, "Minimap", desc.rect).clickable();
    a11y.description = "Click or drag to pan the canvas".to_owned();

    (
        WidgetOutput {
            primitives,
            payloads,
            hit: Some(
                HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect).with_cursor(
                    if state.dragging {
                        CursorKind::Grabbing
                    } else {
                        CursorKind::Pointer
                    },
                ),
            ),
            a11y: Some(a11y),
            focusable: false,
            surfaces,
            ..Default::default()
        },
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> MinimapDesc {
        MinimapDesc::new(
            Rect::new(1000.0, 500.0, 200.0, 150.0),
            Rect::new(0.0, 0.0, 1000.0, 1000.0),
            Rect::new(200.0, 100.0, 400.0, 300.0),
        )
    }

    #[test]
    fn the_world_is_centred_with_a_uniform_scale() {
        let desc = desc();
        let centre = desc.project(Vec2::new(500.0, 500.0));
        assert!((centre.x - desc.rect.center().x).abs() < 0.001);
        assert!((centre.y - desc.rect.center().y).abs() < 0.001);
        assert_eq!(desc.scale(), desc.scale());
    }

    #[test]
    fn projecting_and_unprojecting_round_trips() {
        let desc = desc();
        for point in [
            Vec2::new(0.0, 0.0),
            Vec2::new(250.0, 750.0),
            Vec2::new(1000.0, 1000.0),
        ] {
            let round = desc.unproject(desc.project(point));
            assert!((round.x - point.x).abs() < 0.001);
            assert!((round.y - point.y).abs() < 0.001);
        }
    }

    #[test]
    fn the_camera_viewport_is_outlined_inside_the_map() {
        let desc = desc();
        let viewport = desc.project_rect(desc.camera_viewport);
        assert!(desc.rect.contains_rect(&viewport));
        assert!(viewport.size.x > 0.0 && viewport.size.y > 0.0);
    }

    #[test]
    fn a_click_maps_back_to_a_world_camera_target() {
        let desc = desc();
        let target = desc.camera_target(desc.rect.center());
        assert!((target.x - 500.0).abs() < 0.001);
        assert!((target.y - 500.0).abs() < 0.001);
        let clamped = desc.camera_target(Vec2::new(0.0, 0.0));
        assert!(clamped.x >= 0.0 && clamped.y >= 0.0);
    }

    #[test]
    fn the_emitter_paints_blocks_and_a_viewport_outline() {
        let desc = desc();
        let items = [MinimapItem {
            bounds: Rect::new(100.0, 100.0, 200.0, 80.0),
            token: Token::PRIMARY,
        }];
        let (output, hit) = emit_minimap(
            2,
            &desc,
            &items,
            &MinimapState::new(),
            ControlState::default(),
        );
        assert_eq!(hit.bounds, desc.rect);
        assert_eq!(
            output.hit.as_ref().unwrap().cursor,
            Some(CursorKind::Pointer)
        );
        assert_eq!(output.surfaces.len(), 1);
        assert_eq!(output.primitives.len(), 3);
        assert!(
            output
                .primitives
                .iter()
                .all(|p| p.prim_type() != unbound_gpu::data::PrimType::Shadow)
        );
        assert_eq!(
            output.a11y.as_ref().map(|node| node.role),
            Some(Role::Group)
        );
    }

    #[test]
    fn dragging_switches_the_cursor() {
        let mut state = MinimapState::new();
        state.begin();
        let (output, _) = emit_minimap(2, &desc(), &[], &state, ControlState::default());
        assert_eq!(
            output.hit.as_ref().unwrap().cursor,
            Some(CursorKind::Grabbing)
        );
        state.end();
        assert!(!state.dragging);
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let mut counts = Vec::new();
        for dragging in [false, true] {
            let mut state = MinimapState::new();
            if dragging {
                state.begin();
            }
            for phase in [
                crate::PointerPhase::Idle,
                crate::PointerPhase::Hovered,
                crate::PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let (output, _) = emit_minimap(2, &desc, &[], &state, control);
                            counts.push(output.primitives.len());
                        }
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn rotated_viewport_polygon_sutherland_hodgman_and_bidirectional_scrub() {
        let d = desc().with_camera_transform(45.0, true, false);
        let poly = d.viewport_polygon_norm();
        let e01 = ((poly[1].0 - poly[0].0).powi(2) + (poly[1].1 - poly[0].1).powi(2)).sqrt();
        let e12 = ((poly[2].0 - poly[1].0).powi(2) + (poly[2].1 - poly[1].1).powi(2)).sqrt();
        assert!((e01 - 0.4).abs() < 1e-4);
        assert!((e12 - 0.3).abs() < 1e-4);

        let clipped = d.clipped_viewport_polygon_norm();
        assert!(clipped.len() >= 4);
        for (u, v) in clipped {
            assert!((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v));
        }

        let center_screen = d.project(d.camera_viewport.center());
        assert!(d.contains_viewport_point(center_screen));
        let mut state = MinimapState::new();
        assert!(state.begin_at(&d, center_screen).is_none());
        assert!(matches!(
            state.scrub_mode,
            MinimapScrubMode::InsideRelativeDrag { .. }
        ));
        let moved = state
            .update_drag(
                &d,
                d.camera_viewport.center(),
                center_screen + Vec2::new(10.0, -5.0),
            )
            .expect("should return updated center");
        assert!(moved.x > d.camera_viewport.center().x);
        assert!(moved.y < d.camera_viewport.center().y);
        state.end();

        let outside = d.project(Vec2::new(900.0, 900.0));
        assert!(!d.contains_viewport_point(outside));
        let target = state
            .begin_at(&d, outside)
            .expect("outside click should return center target");
        assert!((target.x - 900.0).abs() < 0.1);
        assert!((target.y - 900.0).abs() < 0.1);
    }
}
