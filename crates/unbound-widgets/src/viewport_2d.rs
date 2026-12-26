
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, PointerButton, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::pixel_inspector::{
    PixelInspectorDesc, PixelSample, emit_pixel_inspector_with_shaper,
};
use crate::primitive::{instance, outlined};
use crate::procedural_grid::{ProceduralGridDesc, emit_procedural_grid};
use crate::surface_fill::{CheckerboardDesc, emit_checkerboard};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const VIEWPORT_2D_DEFAULT_MIN_ZOOM: f32 = 0.05;
pub const VIEWPORT_2D_ABSOLUTE_MIN_ZOOM: f32 = 0.001;
pub const VIEWPORT_2D_DEFAULT_MAX_ZOOM: f32 = 64.0;
pub const VIEWPORT_2D_PIXEL_GRID_MIN_ZOOM: f32 = 8.0;
pub const VIEWPORT_2D_TRANSITION_SECS: f32 = 0.18;
pub const VIEWPORT_2D_DEFAULT_Z: u16 = 690;

#[inline]
#[must_use]
fn ortho_forward(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let sx = if flip_x { -v.x } else { v.x };
    let sy = if flip_y { -v.y } else { v.y };
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    Vec2::new(sx * cos - sy * sin, sx * sin + sy * cos)
}

#[inline]
#[must_use]
fn ortho_inverse(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let (sin, cos) = (-rotation_deg).to_radians().sin_cos();
    let rx = v.x * cos - v.y * sin;
    let ry = v.x * sin + v.y * cos;
    Vec2::new(if flip_x { -rx } else { rx }, if flip_y { -ry } else { ry })
}

#[must_use]
pub fn compute_pixel_grid_origin_offset(
    viewport_size: Vec2,
    center: Vec2,
    zoom: f32,
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
) -> Vec2 {
    let grid_spacing = zoom.max(1.0);
    let major_spacing = grid_spacing * 8.0;
    let scaled_center = Vec2::new(center.x * zoom, center.y * zoom);
    let rotated_center = ortho_forward(scaled_center, rotation_deg, flip_x, flip_y);
    let p_screen = Vec2::new(
        viewport_size.x * 0.5 - rotated_center.x,
        viewport_size.y * 0.5 - rotated_center.y,
    );
    let p_grid = ortho_inverse(p_screen, rotation_deg, false, false);
    let p_grid_mod = Vec2::new(
        p_grid.x.rem_euclid(major_spacing),
        p_grid.y.rem_euclid(major_spacing),
    );
    ortho_forward(p_grid_mod, rotation_deg, false, false)
}

#[inline]
#[must_use]
fn normalize_deg_360(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let m = deg.rem_euclid(360.0);
    if (m - 360.0).abs() <= 1e-5 || m.abs() <= 1e-5 {
        0.0
    } else {
        m
    }
}

#[must_use]
pub fn compute_viewport_2d_min_zoom(content_size: Vec2, viewport_size: Vec2) -> f32 {
    let cw = content_size.x.max(1.0);
    let ch = content_size.y.max(1.0);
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
    let fit_raw = (vw / cw).min(vh / ch);
    (fit_raw * 0.25)
        .max(64.0 / cw.max(ch))
        .clamp(VIEWPORT_2D_ABSOLUTE_MIN_ZOOM, VIEWPORT_2D_DEFAULT_MIN_ZOOM)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport2DSnapshot {
    pub center: Vec2,
    pub zoom: f32,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub fit_mode: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoomTransition {
    start_center: Vec2,
    target_center: Vec2,
    start_zoom: f32,
    target_zoom: f32,
    elapsed_secs: f32,
    duration_secs: f32,
}

impl ZoomTransition {
    fn step(&mut self, dt_sec: f32) -> (Vec2, f32, bool) {
        if !dt_sec.is_finite() || dt_sec <= 0.0 || self.duration_secs <= 1e-4 {
            return (self.target_center, self.target_zoom, true);
        }
        self.elapsed_secs = (self.elapsed_secs + dt_sec.clamp(0.0, 0.1)).min(self.duration_secs);
        let u = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        if u >= 1.0 - 1e-5 {
            return (self.target_center, self.target_zoom, true);
        }
        let s0 = self.start_zoom.max(1e-5);
        let s1 = self.target_zoom.max(1e-5);
        let zoom = (s0.ln() + (s1.ln() - s0.ln()) * eased).exp();
        let t_pos = if (s1 - s0).abs() > 1e-5 {
            let w_num = (1.0 / zoom) - (1.0 / s0);
            let w_den = (1.0 / s1) - (1.0 / s0);
            (w_num / w_den).clamp(0.0, 1.0)
        } else {
            eased
        };
        let pos = Vec2::new(
            self.start_center.x + (self.target_center.x - self.start_center.x) * t_pos,
            self.start_center.y + (self.target_center.y - self.start_center.y) * t_pos,
        );
        (pos, zoom, false)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Viewport2DController {
    pub content_size: Vec2,
    pub center: Vec2,
    pub zoom: f32,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub fit_mode: bool,
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub panning: bool,
    pub last_pan_pos: Option<Vec2>,
    pub hover_pos: Option<Vec2>,
    pub hovered_pixel: Option<PixelSample>,
    saved_100_snapshot: Option<Viewport2DSnapshot>,
    transition: Option<ZoomTransition>,
}

impl Default for Viewport2DController {
    fn default() -> Self {
        Self::new(Vec2::new(512.0, 512.0))
    }
}

impl Viewport2DController {
    #[must_use]
    pub fn new(content_size: Vec2) -> Self {
        Self {
            content_size: Vec2::new(content_size.x.max(1.0), content_size.y.max(1.0)),
            center: Vec2::ZERO,
            zoom: 1.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            fit_mode: false,
            min_zoom: VIEWPORT_2D_ABSOLUTE_MIN_ZOOM,
            max_zoom: VIEWPORT_2D_DEFAULT_MAX_ZOOM,
            panning: false,
            last_pan_pos: None,
            hover_pos: None,
            hovered_pixel: None,
            saved_100_snapshot: None,
            transition: None,
        }
    }

    pub fn sync_dynamic_min_zoom(&mut self, viewport_size: Vec2) {
        self.min_zoom = compute_viewport_2d_min_zoom(self.content_size, viewport_size);
        self.zoom = self.zoom.clamp(self.min_zoom, self.max_zoom);
    }

    #[inline]
    #[must_use]
    pub const fn is_one_to_one_active(&self) -> bool {
        self.saved_100_snapshot.is_some()
    }

    #[inline]
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.transition.is_some()
    }

    #[inline]
    #[must_use]
    pub fn should_show_pixel_grid(&self) -> bool {
        self.zoom > VIEWPORT_2D_PIXEL_GRID_MIN_ZOOM
    }

    #[inline]
    #[must_use]
    pub fn world_to_screen(&self, world_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let vp_center = viewport_rect.center();
        let rel = Vec2::new(
            (world_pt.x - self.center.x) * self.zoom,
            (world_pt.y - self.center.y) * self.zoom,
        );
        let mapped = ortho_forward(rel, self.rotation_deg, self.flip_x, self.flip_y);
        Vec2::new(vp_center.x + mapped.x, vp_center.y + mapped.y)
    }

    #[inline]
    #[must_use]
    pub fn screen_to_world(&self, screen_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(screen_pt.x - vp_center.x, screen_pt.y - vp_center.y);
        let inv = ortho_inverse(offset, self.rotation_deg, self.flip_x, self.flip_y);
        let z = self.zoom.max(1e-4);
        Vec2::new(self.center.x + inv.x / z, self.center.y + inv.y / z)
    }

    #[must_use]
    pub fn screen_to_pixel(&self, screen_pt: Vec2, viewport_rect: Rect) -> Option<(i32, i32)> {
        let world = self.screen_to_world(screen_pt, viewport_rect);
        let px = (world.x + self.content_size.x * 0.5).floor();
        let py = (world.y + self.content_size.y * 0.5).floor();
        if px >= 0.0 && py >= 0.0 && px < self.content_size.x && py < self.content_size.y {
            Some((px as i32, py as i32))
        } else {
            None
        }
    }

    pub fn update_hover(
        &mut self,
        screen_pt: Option<Vec2>,
        viewport_rect: Rect,
        sampled_rgba: Option<[u8; 4]>,
    ) {
        self.hover_pos = screen_pt;
        self.hovered_pixel = match (screen_pt, sampled_rgba) {
            (Some(pt), Some(rgba)) => self
                .screen_to_pixel(pt, viewport_rect)
                .map(|(x, y)| PixelSample::new(x, y, rgba)),
            _ => None,
        };
    }

    pub fn set_zoom_at_cursor(
        &mut self,
        screen_anchor: Vec2,
        viewport_rect: Rect,
        target_zoom: f32,
        policy: MotionPolicy,
    ) {
        let safe_zoom = if target_zoom.is_finite() {
            target_zoom.clamp(self.min_zoom, self.max_zoom)
        } else {
            return;
        };
        self.fit_mode = false;
        self.saved_100_snapshot = None;

        let world_under_cursor = self.screen_to_world(screen_anchor, viewport_rect);
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(screen_anchor.x - vp_center.x, screen_anchor.y - vp_center.y);
        let inv = ortho_inverse(offset, self.rotation_deg, self.flip_x, self.flip_y);
        let target_center = Vec2::new(
            world_under_cursor.x - inv.x / safe_zoom,
            world_under_cursor.y - inv.y / safe_zoom,
        );
        self.start_transition(
            target_center,
            safe_zoom,
            VIEWPORT_2D_TRANSITION_SECS,
            policy,
        );
    }

    pub fn zoom_by_factor_at_cursor(
        &mut self,
        screen_anchor: Vec2,
        viewport_rect: Rect,
        factor: f32,
        policy: MotionPolicy,
    ) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let base_zoom = self.transition.map_or(self.zoom, |t| t.target_zoom);
        self.set_zoom_at_cursor(
            screen_anchor,
            viewport_rect,
            base_zoom * factor,
            policy,
        );
    }

    pub fn begin_pan(&mut self, pointer_pos: Vec2) {
        self.panning = true;
        self.last_pan_pos = Some(pointer_pos);
        self.transition = None;
    }

    pub fn update_pan(&mut self, pointer_pos: Vec2) -> bool {
        if !self.panning {
            return false;
        }
        let Some(prev) = self.last_pan_pos else {
            self.last_pan_pos = Some(pointer_pos);
            return false;
        };
        let delta = Vec2::new(pointer_pos.x - prev.x, pointer_pos.y - prev.y);
        self.last_pan_pos = Some(pointer_pos);
        if delta.x.abs() <= 1e-5 && delta.y.abs() <= 1e-5 {
            return false;
        }
        self.pan_by_screen_delta(delta);
        true
    }

    pub fn end_pan(&mut self) {
        self.panning = false;
        self.last_pan_pos = None;
    }

    pub fn pan_by_screen_delta(&mut self, screen_delta: Vec2) {
        let inv = ortho_inverse(screen_delta, self.rotation_deg, self.flip_x, self.flip_y);
        let z = self.zoom.max(1e-4);
        self.center.x -= inv.x / z;
        self.center.y -= inv.y / z;
        self.fit_mode = false;
        self.saved_100_snapshot = None;
        self.transition = None;
    }

    pub fn rotate_by(&mut self, delta_deg: f32) {
        if delta_deg.is_finite() {
            self.rotation_deg = normalize_deg_360(self.rotation_deg + delta_deg);
            self.saved_100_snapshot = None;
        }
    }

    pub fn toggle_flip_x(&mut self) {
        self.flip_x = !self.flip_x;
        self.rotation_deg = normalize_deg_360(-self.rotation_deg);
        self.saved_100_snapshot = None;
    }

    pub fn toggle_flip_y(&mut self) {
        self.flip_y = !self.flip_y;
        self.rotation_deg = normalize_deg_360(-self.rotation_deg);
        self.saved_100_snapshot = None;
    }

    pub fn toggle_one_to_one(
        &mut self,
        cursor_in_viewport: Vec2,
        viewport_rect: Rect,
        policy: MotionPolicy,
    ) -> bool {
        if let Some(snapshot) = self.saved_100_snapshot.take() {
            self.rotation_deg = snapshot.rotation_deg;
            self.flip_x = snapshot.flip_x;
            self.flip_y = snapshot.flip_y;
            self.fit_mode = snapshot.fit_mode;
            self.start_transition(
                snapshot.center,
                snapshot.zoom,
                VIEWPORT_2D_TRANSITION_SECS,
                policy,
            );
            return false;
        }

        let snapshot = Viewport2DSnapshot {
            center: self.center,
            zoom: self.zoom,
            rotation_deg: self.rotation_deg,
            flip_x: self.flip_x,
            flip_y: self.flip_y,
            fit_mode: self.fit_mode,
        };
        let world_under_cursor = self.screen_to_world(cursor_in_viewport, viewport_rect);
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(
            cursor_in_viewport.x - vp_center.x,
            cursor_in_viewport.y - vp_center.y,
        );
        let inv = ortho_inverse(offset, self.rotation_deg, self.flip_x, self.flip_y);
        let target_center = Vec2::new(world_under_cursor.x - inv.x, world_under_cursor.y - inv.y);
        self.saved_100_snapshot = Some(snapshot);
        self.fit_mode = false;
        self.start_transition(
            target_center,
            1.0,
            VIEWPORT_2D_TRANSITION_SECS,
            policy,
        );
        true
    }

    pub fn fit_to_viewport(&mut self, viewport_rect: Rect, cover: bool, policy: MotionPolicy) {
        let rad = self.rotation_deg.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let bw = (self.content_size.x * c + self.content_size.y * s).max(1.0);
        let bh = (self.content_size.x * s + self.content_size.y * c).max(1.0);
        let vw = viewport_rect.width().max(1.0);
        let vh = viewport_rect.height().max(1.0);
        let fit_zoom = if cover {
            (vw / bw).max(vh / bh)
        } else {
            (vw / bw).min(vh / bh)
        }
        .clamp(self.min_zoom, self.max_zoom);
        self.fit_mode = !cover;
        self.saved_100_snapshot = None;
        self.start_transition(
            Vec2::ZERO,
            fit_zoom,
            VIEWPORT_2D_TRANSITION_SECS,
            policy,
        );
    }

    pub fn step(&mut self, dt_sec: f32, policy: MotionPolicy) -> bool {
        let Some(mut t) = self.transition else {
            return false;
        };
        if policy.should_snap_for(MotionCategory::Movement, false) {
            self.center = t.target_center;
            self.zoom = t.target_zoom;
            self.transition = None;
            return true;
        }
        let eff_dt = policy.effective_dt_for(MotionCategory::Movement, dt_sec);
        let (center, zoom, done) = t.step(eff_dt);
        self.center = center;
        self.zoom = zoom;
        self.transition = if done { None } else { Some(t) };
        true
    }

    pub fn handle_pointer_down(&mut self, button: PointerButton, pos: Vec2) -> bool {
        if button == PointerButton::Left {
            self.begin_pan(pos);
            return true;
        }
        false
    }

    fn start_transition(
        &mut self,
        target_center: Vec2,
        target_zoom: f32,
        duration_secs: f32,
        policy: MotionPolicy,
    ) {
        let safe_zoom = target_zoom.clamp(self.min_zoom, self.max_zoom);
        let close_pos = (self.center.x - target_center.x).abs() <= 0.25
            && (self.center.y - target_center.y).abs() <= 0.25;
        let close_zoom = (self.zoom - safe_zoom).abs() <= 1e-4 * safe_zoom.max(1.0);
        if policy.should_snap_for(MotionCategory::Movement, false)
            || duration_secs <= 1e-4
            || (close_pos && close_zoom)
        {
            self.center = target_center;
            self.zoom = safe_zoom;
            self.transition = None;
        } else {
            self.transition = Some(ZoomTransition {
                start_center: self.center,
                target_center,
                start_zoom: self.zoom.max(1e-4),
                target_zoom: safe_zoom,
                elapsed_secs: 0.0,
                duration_secs,
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Viewport2DDesc {
    pub rect: Rect,
    pub zoom: f32,
    pub center: Vec2,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub show_checkerboard: bool,
    pub checkerboard_cell_size: f32,
    pub checkerboard_colors: ([u8; 4], [u8; 4]),
    pub pixel_grid_threshold: f32,
    pub pixel_inspector: Option<PixelInspectorDesc>,
    pub radius: f32,
    pub label: String,
    pub z: u16,
}

impl Viewport2DDesc {
    #[must_use]
    pub fn from_controller(rect: Rect, controller: &Viewport2DController) -> Self {
        let inspector = controller.hovered_pixel.map(|sample| {
            let anchor = controller.hover_pos.unwrap_or_else(|| rect.center());
            let card_w = 188.0;
            let card_h = 28.0;
            let x = (anchor.x + 14.0).min((rect.max().x - card_w - 8.0).max(rect.origin.x + 8.0));
            let y = (anchor.y + 14.0).min((rect.max().y - card_h - 8.0).max(rect.origin.y + 8.0));
            PixelInspectorDesc::new(Rect::new(x, y, card_w, card_h))
                .with_sample(Some(sample))
                .with_zoom(controller.zoom)
                .with_z(VIEWPORT_2D_DEFAULT_Z + 10)
        });
        Self {
            rect,
            zoom: controller.zoom,
            center: controller.center,
            rotation_deg: controller.rotation_deg,
            flip_x: controller.flip_x,
            flip_y: controller.flip_y,
            show_checkerboard: true,
            checkerboard_cell_size: 8.0,
            checkerboard_colors: ([204, 204, 204, 255], [153, 153, 153, 255]),
            pixel_grid_threshold: VIEWPORT_2D_PIXEL_GRID_MIN_ZOOM,
            pixel_inspector: inspector,
            radius: 0.0,
            label: "2D Viewport".to_owned(),
            z: VIEWPORT_2D_DEFAULT_Z,
        }
    }

    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self::from_controller(rect, &Viewport2DController::default())
    }

    #[must_use]
    pub const fn with_checkerboard(mut self, show: bool) -> Self {
        self.show_checkerboard = show;
        self
    }

    #[must_use]
    pub const fn with_pixel_grid_threshold(mut self, threshold: f32) -> Self {
        self.pixel_grid_threshold = threshold;
        self
    }

    #[must_use]
    pub fn with_pixel_inspector(mut self, inspector: Option<PixelInspectorDesc>) -> Self {
        self.pixel_inspector = inspector;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[inline]
    #[must_use]
    pub fn pixel_grid_visible(&self) -> bool {
        self.zoom.is_finite() && self.zoom > self.pixel_grid_threshold
    }
}

fn append_sub_output(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
    sub: WidgetOutput,
) {
    let payload_base = payloads.len() as u32;
    let has_payloads = !sub.payloads.is_empty();
    for mut prim in sub.primitives {
        if has_payloads {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
        }
        primitives.push(prim);
    }
    payloads.extend(sub.payloads);
}

#[must_use]
pub fn emit_viewport_2d(
    node: u64,
    desc: &Viewport2DDesc,
    panning: bool,
    state: ControlState,
) -> (WidgetOutput, HitRegion) {
    emit_viewport_2d_with_shaper(node, desc, panning, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_viewport_2d_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &Viewport2DDesc,
    panning: bool,
    state: ControlState,
    mut shape: F,
) -> (WidgetOutput, HitRegion) {
    let mut primitives = Vec::with_capacity(10);
    let mut payloads = Vec::with_capacity(2);

    let checker_opacity: f32 = if desc.show_checkerboard { 1.0 } else { 0.0 };
    let checker_out = emit_checkerboard(
        &CheckerboardDesc::new(desc.rect)
            .with_cell_size(desc.checkerboard_cell_size)
            .with_colors(desc.checkerboard_colors.0, desc.checkerboard_colors.1)
            .with_radius(desc.radius)
            .with_opacity(checker_opacity.max(1e-4))
            .with_z(desc.z),
    );
    if !desc.show_checkerboard && !checker_out.primitives.is_empty() {
        let mut hidden_checker = checker_out;
        for p in &mut hidden_checker.primitives {
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, 0.0);
        }
        append_sub_output(&mut primitives, &mut payloads, hidden_checker);
    } else {
        append_sub_output(&mut primitives, &mut payloads, checker_out);
    }

    let grid_visible = desc.pixel_grid_visible();
    let grid_spacing = desc.zoom.max(1.0);
    let major_spacing = grid_spacing * 8.0;
    let grid_origin = compute_pixel_grid_origin_offset(
        desc.rect.size,
        desc.center,
        desc.zoom,
        desc.rotation_deg,
        desc.flip_x,
        desc.flip_y,
    );
    let mut grid_out = emit_procedural_grid(
        &ProceduralGridDesc::new(desc.rect)
            .with_origin_offset(grid_origin)
            .with_minor_spacing(grid_spacing)
            .with_major_spacing(major_spacing)
            .with_minor_rgba([255, 255, 255, 42])
            .with_major_rgba([255, 255, 255, 96])
            .with_rotation_deg(desc.rotation_deg)
            .with_radius(desc.radius)
            .with_opacity(1.0)
            .with_z(desc.z + 2),
    );
    if !grid_visible {
        for p in &mut grid_out.primitives {
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z + 2, 0.0);
        }
    }
    append_sub_output(&mut primitives, &mut payloads, grid_out);

    let border_token = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        match state.phase {
            PointerPhase::Hovered => Token::OUTLINE_STRONG,
            PointerPhase::Pressed => Token::ACCENT,
            PointerPhase::Idle => Token::OUTLINE,
        }
    };
    primitives.push(outlined(
        desc.rect,
        desc.radius,
        Token::NONE,
        border_token,
        1.0,
        0.0,
        desc.z + 3,
    ));
    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, desc.radius));

    let inspector_desc = desc.pixel_inspector.clone().unwrap_or_else(|| {
        PixelInspectorDesc::new(Rect::new(desc.rect.origin.x + 8.0, desc.rect.origin.y + 8.0, 188.0, 28.0))
            .with_visible(false)
            .with_z(desc.z + 10)
    });
    let inspector_out =
        emit_pixel_inspector_with_shaper(node, &inspector_desc, state, &mut shape);
    append_sub_output(&mut primitives, &mut payloads, inspector_out);

    if primitives.is_empty() {
        primitives.push(instance(
            desc.rect,
            [0.0; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            desc.z,
        ));
    }

    let cursor = if state.disabled {
        CursorKind::Default
    } else if panning {
        CursorKind::Grabbing
    } else if desc.pixel_inspector.is_some() {
        CursorKind::Crosshair
    } else {
        CursorKind::Grab
    };
    let hit = HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
        .with_shape(Shape::Rect)
        .with_cursor(cursor);

    let a11y = A11yNode::new(Role::Group, desc.label.clone(), desc.rect)
        .disabled(state.disabled)
        .clickable();

    (
        WidgetOutput {
            primitives,
            payloads,
            hit: Some(hit.clone()),
            a11y: Some(a11y),
            focusable: !state.disabled,
            focus_visual,
            ..WidgetOutput::default()
        },
        hit,
    )
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::PrimFlags;

    use super::*;

    #[test]
    fn checkerboard_flag_and_pixel_grid_above_800_percent() {
        let mut ctrl = Viewport2DController::new(Vec2::new(256.0, 256.0));
        let vp = Rect::new(0.0, 0.0, 800.0, 600.0);

        ctrl.zoom = 8.0;
        assert!(!ctrl.should_show_pixel_grid());
        let desc_800 = Viewport2DDesc::from_controller(vp, &ctrl);
        assert!(!desc_800.pixel_grid_visible());

        ctrl.zoom = 8.5;
        assert!(ctrl.should_show_pixel_grid());
        let desc_850 = Viewport2DDesc::from_controller(vp, &ctrl);
        assert!(desc_850.pixel_grid_visible());

        let (out, _) = emit_viewport_2d(10, &desc_850, false, ControlState::default());
        let first_flags = out.primitives[0].prim_type_and_flags >> 16;
        assert_ne!(first_flags & u32::from(PrimFlags::CHECKERBOARD.bits()), 0);
        assert_eq!(out.primitives[1].prim_type(), PrimType::ProceduralGrid);
        assert!(out.primitives[1].opacity() > 0.5);
    }

    #[test]
    fn viewport_2d_stable_primitive_count_across_24_states() {
        let ctrl = Viewport2DController::new(Vec2::new(512.0, 512.0));
        let desc = Viewport2DDesc::from_controller(Rect::new(0.0, 0.0, 640.0, 480.0), &ctrl);
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let (out, _) = emit_viewport_2d(42, &desc, false, state);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    fn periodic_phase_diff(a: f32, b: f32, period: f32) -> f32 {
        let diff = (a - b).rem_euclid(period);
        diff.min(period - diff)
    }

    #[test]
    fn pixel_grid_origin_offset_zero_phase_drift_and_no_major_jump_across_rotations() {
        let rect = Rect::new(24.0, 40.0, 800.0, 600.0);
        let rotations = [0.0_f32, 37.0, 90.0];
        let zooms = [10.0_f32, 16.0, 25.5];
        let centers = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(3.25, -5.75),
            Vec2::new(-17.4, 29.8),
        ];
        let probe_worlds = [
            Vec2::new(0.0, 0.0),
            Vec2::new(8.0, 0.0),
            Vec2::new(-16.0, 24.0),
            Vec2::new(3.5, -2.25),
        ];

        for rot in rotations {
            for zoom in zooms {
                let minor_spacing = zoom.max(1.0);
                let major_spacing = minor_spacing * 8.0;

                for center in centers {
                    let mut ctrl = Viewport2DController::new(Vec2::new(256.0, 256.0));
                    ctrl.zoom = zoom;
                    ctrl.center = center;
                    ctrl.rotation_deg = rot;

                    let p0 = compute_pixel_grid_origin_offset(
                        rect.size,
                        ctrl.center,
                        ctrl.zoom,
                        ctrl.rotation_deg,
                        ctrl.flip_x,
                        ctrl.flip_y,
                    );

                    for world in probe_worlds {
                        let screen = ctrl.world_to_screen(world, rect);
                        let v_local = Vec2::new(screen.x - rect.origin.x, screen.y - rect.origin.y);
                        let delta = Vec2::new(v_local.x - p0.x, v_local.y - p0.y);
                        let gp = ortho_inverse(delta, rot, false, false);

                        let expected_x = world.x * zoom;
                        let expected_y = world.y * zoom;

                        let major_err_x = periodic_phase_diff(gp.x, expected_x, major_spacing);
                        let major_err_y = periodic_phase_diff(gp.y, expected_y, major_spacing);
                        assert!(
                            major_err_x < 1e-2 && major_err_y < 1e-2,
                            "major phase drift at rot={rot}, zoom={zoom}, center={center:?}, world={world:?}: err=({major_err_x}, {major_err_y})"
                        );

                        let minor_err_x = periodic_phase_diff(gp.x, expected_x, minor_spacing);
                        let minor_err_y = periodic_phase_diff(gp.y, expected_y, minor_spacing);
                        assert!(
                            minor_err_x < 1e-2 && minor_err_y < 1e-2,
                            "minor phase drift at rot={rot}, zoom={zoom}, center={center:?}, world={world:?}: err=({minor_err_x}, {minor_err_y})"
                        );
                    }
                }

                for step in 0..=8 {
                    let mut ctrl = Viewport2DController::new(Vec2::new(256.0, 256.0));
                    ctrl.zoom = zoom;
                    ctrl.center = Vec2::new(step as f32, -(step as f32) * 0.5);
                    ctrl.rotation_deg = rot;

                    let p0 = compute_pixel_grid_origin_offset(
                        rect.size,
                        ctrl.center,
                        ctrl.zoom,
                        ctrl.rotation_deg,
                        ctrl.flip_x,
                        ctrl.flip_y,
                    );
                    let screen_major = ctrl.world_to_screen(Vec2::new(8.0, 0.0), rect);
                    let v_local = Vec2::new(
                        screen_major.x - rect.origin.x,
                        screen_major.y - rect.origin.y,
                    );
                    let gp = ortho_inverse(
                        Vec2::new(v_local.x - p0.x, v_local.y - p0.y),
                        rot,
                        false,
                        false,
                    );
                    let err_x = periodic_phase_diff(gp.x, 0.0, major_spacing);
                    let err_y = periodic_phase_diff(gp.y, 0.0, major_spacing);
                    assert!(
                        err_x < 1e-2 && err_y < 1e-2,
                        "major grid jumped at rot={rot}, zoom={zoom}, step={step}: err=({err_x}, {err_y})"
                    );
                }
            }
        }
    }
}
