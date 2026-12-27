
use accesskit::Role;
use serde::{Deserialize, Serialize};
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::Camera;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, PointerButton, Shape};
use unbound_math::{CHUNK_SIZE, Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::pixel_inspector::{
    PixelInspectorDesc, PixelSample, emit_pixel_inspector_with_shaper,
};
use crate::primitive::{instance, outlined};
use crate::procedural_grid::{ProceduralGridDesc, emit_procedural_grid};
use crate::surface_fill::{CheckerboardDesc, emit_checkerboard};
use crate::switch::CONTROL_LAYER;
use crate::viewport_stage::InteractionPolicy;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const VIEWPORT_2D_DEFAULT_MIN_ZOOM: f32 = 0.05;
pub const VIEWPORT_2D_ABSOLUTE_MIN_ZOOM: f32 = 0.001;
pub const VIEWPORT_2D_DEFAULT_MAX_ZOOM: f32 = 64.0;
pub const VIEWPORT_2D_PIXEL_GRID_MIN_ZOOM: f32 = 8.0;
pub const VIEWPORT_2D_TRANSITION_SECS: f32 = 0.18;
pub const VIEWPORT_2D_ROTATE_ANIM_SECS: f32 = 0.13;
pub const VIEWPORT_2D_DEFAULT_Z: u16 = 690;

#[inline]
#[must_use]
pub fn normalize_angle_360(deg: f32) -> f32 {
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

#[inline]
#[must_use]
pub fn shortest_angle_delta_deg(from_deg: f32, to_deg: f32) -> f32 {
    if !from_deg.is_finite() || !to_deg.is_finite() {
        return 0.0;
    }
    let mut diff = (to_deg - from_deg).rem_euclid(360.0);
    if diff > 180.0 {
        diff -= 360.0;
    }
    diff
}

#[inline]
#[must_use]
pub fn apply_ortho_view_matrix(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let sx = if flip_x { -v.x } else { v.x };
    let sy = if flip_y { -v.y } else { v.y };
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    Vec2::new(sx * cos - sy * sin, sx * sin + sy * cos)
}

#[inline]
#[must_use]
pub fn apply_ortho_view_inverse(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let (sin, cos) = (-rotation_deg).to_radians().sin_cos();
    let rx = v.x * cos - v.y * sin;
    let ry = v.x * sin + v.y * cos;
    Vec2::new(if flip_x { -rx } else { rx }, if flip_y { -ry } else { ry })
}

#[inline]
#[must_use]
pub fn compute_step_snap_rotation(current_deg: f32, steps: i32, step_deg: f32) -> (f32, f32) {
    const EPS: f64 = 1e-3;
    if steps == 0 || !step_deg.is_finite() || step_deg <= 0.0 || !current_deg.is_finite() {
        return (normalize_angle_360(current_deg), 0.0);
    }
    let cur = normalize_angle_360(current_deg);
    let cur64 = f64::from(cur);
    let step64 = f64::from(step_deg);
    let ratio = cur64 / step64;
    if !ratio.is_finite() || ratio.abs() >= (i64::MAX as f64 / 2.0) {
        return (cur, 0.0);
    }
    let rem = cur64 % step64;
    let on_grid = rem <= EPS || (step64 - rem) <= EPS;
    let base_k = if on_grid {
        ratio.round() as i64
    } else if steps > 0 {
        ratio.floor() as i64
    } else {
        ratio.ceil() as i64
    };
    let k = base_k.saturating_add(i64::from(steps));
    let raw_target = (k as f64) * step64;
    if !raw_target.is_finite() {
        return (cur, 0.0);
    }
    let applied_delta = (raw_target - cur64) as f32;
    let target_deg = normalize_angle_360(raw_target.rem_euclid(360.0) as f32);
    (target_deg, applied_delta)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitionCoordMode {
    #[default]
    WorldCenter,
    ScreenPan,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncViewportTransition {
    pub start_pos: Vec2,
    pub target_pos: Vec2,
    pub start_zoom: f32,
    pub target_zoom: f32,
    pub elapsed_secs: f32,
    pub duration_secs: f32,
}

impl SyncViewportTransition {
    #[must_use]
    pub fn step(&mut self, dt_sec: f32) -> (Vec2, f32, bool) {
        self.step_with_mode(dt_sec, TransitionCoordMode::WorldCenter)
    }

    #[must_use]
    pub fn step_screen_pan(&mut self, dt_sec: f32) -> (Vec2, f32, bool) {
        self.step_with_mode(dt_sec, TransitionCoordMode::ScreenPan)
    }

    #[must_use]
    pub fn step_with_mode(&mut self, dt_sec: f32, mode: TransitionCoordMode) -> (Vec2, f32, bool) {
        if !dt_sec.is_finite() || dt_sec <= 0.0 || self.duration_secs <= 1e-4 {
            return (self.target_pos, self.target_zoom, true);
        }
        self.elapsed_secs = (self.elapsed_secs + dt_sec.clamp(0.0, 0.1)).min(self.duration_secs);
        let u = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        let finished = u >= 1.0 - 1e-5;
        if finished {
            return (self.target_pos, self.target_zoom, true);
        }
        let s0 = self.start_zoom.max(1e-5);
        let s1 = self.target_zoom.max(1e-5);
        let zoom = (s0.ln() + (s1.ln() - s0.ln()) * eased).exp();
        let t_pos = match mode {
            TransitionCoordMode::WorldCenter => {
                if (s1 - s0).abs() > 1e-5 {
                    let w_num = (1.0 / zoom) - (1.0 / s0);
                    let w_den = (1.0 / s1) - (1.0 / s0);
                    (w_num / w_den).clamp(0.0, 1.0)
                } else {
                    eased
                }
            }
            TransitionCoordMode::ScreenPan => {
                if (s1 - s0).abs() > 1e-6 {
                    ((zoom - s0) / (s1 - s0)).clamp(0.0, 1.0)
                } else {
                    eased
                }
            }
        };
        let pos = Vec2::new(
            self.start_pos.x + (self.target_pos.x - self.start_pos.x) * t_pos,
            self.start_pos.y + (self.target_pos.y - self.start_pos.y) * t_pos,
        );
        (pos, zoom, false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncAngleTransition {
    pub start_deg: f32,
    pub delta_deg: f32,
    pub target_deg: f32,
    pub elapsed_secs: f32,
    pub duration_secs: f32,
}

impl SyncAngleTransition {
    #[must_use]
    pub fn step(&mut self, dt_sec: f32) -> (f32, bool) {
        if !dt_sec.is_finite() || dt_sec <= 0.0 || self.duration_secs <= 1e-4 {
            return (normalize_angle_360(self.target_deg), true);
        }
        self.elapsed_secs = (self.elapsed_secs + dt_sec.clamp(0.0, 0.1)).min(self.duration_secs);
        let u = (self.elapsed_secs / self.duration_secs).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - u).powi(3);
        let finished = u >= 1.0 - 1e-5;
        if finished {
            (normalize_angle_360(self.target_deg), true)
        } else {
            (
                normalize_angle_360(self.start_deg + self.delta_deg * eased),
                false,
            )
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CanvasCamera2D {
    pub chunk_id: [i32; 2],
    pub local_pos: Vec2,
    pub zoom: f32,
    pub rotation_rad: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub dpi_scale: f32,
    pub interaction: InteractionPolicy,
    pub viewport_transition: Option<SyncViewportTransition>,
    pub transition_mode: TransitionCoordMode,
    pub angle_transition: Option<SyncAngleTransition>,
}

pub type ViewportCamera2D = CanvasCamera2D;

impl Default for CanvasCamera2D {
    fn default() -> Self {
        Self {
            chunk_id: [0, 0],
            local_pos: Vec2::ZERO,
            zoom: 1.0,
            rotation_rad: 0.0,
            flip_x: false,
            flip_y: false,
            dpi_scale: 1.0,
            interaction: InteractionPolicy::ReadOnlyInspect,
            viewport_transition: None,
            transition_mode: TransitionCoordMode::WorldCenter,
            angle_transition: None,
        }
    }
}

impl CanvasCamera2D {
    #[must_use]
    pub const fn new(chunk_id: [i32; 2], local_pos: Vec2, zoom: f32, dpi_scale: f32) -> Self {
        Self {
            chunk_id,
            local_pos,
            zoom,
            rotation_rad: 0.0,
            flip_x: false,
            flip_y: false,
            dpi_scale,
            interaction: InteractionPolicy::ReadOnlyInspect,
            viewport_transition: None,
            transition_mode: TransitionCoordMode::WorldCenter,
            angle_transition: None,
        }
    }

    #[must_use]
    pub const fn with_chunk_local(chunk_id: [i32; 2], local_pos: Vec2) -> Self {
        Self::new(chunk_id, local_pos, 1.0, 1.0)
    }

    #[must_use]
    pub fn from_viewport_center(center: Vec2, zoom: f32) -> Self {
        let (chunk_id, local_pos) = Self::normalize_chunked([0, 0], center);
        Self::new(chunk_id, local_pos, zoom, 1.0)
    }

    #[must_use]
    pub const fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    #[must_use]
    pub fn with_rotation_deg(mut self, rotation_deg: f32) -> Self {
        self.rotation_rad = normalize_angle_360(rotation_deg).to_radians();
        self
    }

    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub const fn with_dpi_scale(mut self, dpi_scale: f32) -> Self {
        self.dpi_scale = dpi_scale;
        self
    }

    #[must_use]
    pub const fn with_interaction(mut self, interaction: InteractionPolicy) -> Self {
        self.interaction = interaction;
        self
    }

    #[inline]
    #[must_use]
    pub const fn interaction_policy(&self) -> InteractionPolicy {
        self.interaction
    }

    pub fn set_interaction(&mut self, interaction: InteractionPolicy) {
        self.interaction = interaction;
    }

    #[inline]
    #[must_use]
    pub const fn left_drag_pans(&self, space_held: bool) -> bool {
        self.interaction.left_drag_pans_viewport()
            || (space_held && self.interaction.space_left_drag_pans_viewport())
    }

    #[inline]
    #[must_use]
    pub const fn allows_element_transform(&self) -> bool {
        self.interaction.allows_element_transform()
    }

    pub fn pan_from_left_drag(&mut self, screen_delta: Vec2, space_held: bool) -> bool {
        if !self.left_drag_pans(space_held) {
            return false;
        }
        self.pan_by_screen_delta(screen_delta);
        true
    }

    #[must_use]
    pub fn normalize_chunked(chunk_id: [i32; 2], local_pos: Vec2) -> ([i32; 2], Vec2) {
        let chunk_f = f64::from(CHUNK_SIZE);
        let dx_chunks = (f64::from(local_pos.x) / chunk_f).floor();
        let dy_chunks = (f64::from(local_pos.y) / chunk_f).floor();

        let mut cx = i64::from(chunk_id[0]) + dx_chunks as i64;
        let mut cy = i64::from(chunk_id[1]) + dy_chunks as i64;
        let mut lx = (f64::from(local_pos.x) - dx_chunks * chunk_f) as f32;
        let mut ly = (f64::from(local_pos.y) - dy_chunks * chunk_f) as f32;

        if lx >= CHUNK_SIZE {
            cx += 1;
            lx = 0.0;
        }
        if ly >= CHUNK_SIZE {
            cy += 1;
            ly = 0.0;
        }

        (
            [
                cx.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                cy.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            ],
            Vec2::new(lx, ly),
        )
    }

    pub fn normalize(&mut self) {
        let (chunk_id, local_pos) = Self::normalize_chunked(self.chunk_id, self.local_pos);
        self.chunk_id = chunk_id;
        self.local_pos = local_pos;
    }

    #[inline]
    #[must_use]
    pub fn center(&self) -> Vec2 {
        let chunk_f = f64::from(CHUNK_SIZE);
        Vec2::new(
            (i64::from(self.chunk_id[0]) as f64 * chunk_f + f64::from(self.local_pos.x)) as f32,
            (i64::from(self.chunk_id[1]) as f64 * chunk_f + f64::from(self.local_pos.y)) as f32,
        )
    }

    pub fn set_center(&mut self, center: Vec2) {
        let safe_center = Vec2::new(
            if center.x.is_finite() { center.x } else { 0.0 },
            if center.y.is_finite() { center.y } else { 0.0 },
        );
        let (chunk_id, local_pos) = Self::normalize_chunked([0, 0], safe_center);
        self.chunk_id = chunk_id;
        self.local_pos = local_pos;
    }

    #[inline]
    #[must_use]
    pub fn effective_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }

    #[inline]
    #[must_use]
    pub fn effective_dpi_scale(&self) -> f32 {
        if self.dpi_scale.is_finite() && self.dpi_scale > 0.0 {
            self.dpi_scale
        } else {
            1.0
        }
    }

    #[inline]
    #[must_use]
    pub fn effective_rotation_rad(&self) -> f32 {
        if self.rotation_rad.is_finite() {
            self.rotation_rad
        } else {
            0.0
        }
    }

    #[inline]
    #[must_use]
    pub fn rotation_rad(&self) -> f32 {
        self.effective_rotation_rad()
    }

    #[inline]
    #[must_use]
    pub fn rotation_deg(&self) -> f32 {
        normalize_angle_360(self.effective_rotation_rad().to_degrees())
    }

    #[inline]
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.viewport_transition.is_some() || self.angle_transition.is_some()
    }

    #[inline]
    #[must_use]
    pub fn target_center(&self) -> Vec2 {
        self.viewport_transition
            .map_or_else(|| self.center(), |t| t.target_pos)
    }

    #[inline]
    #[must_use]
    pub fn target_zoom(&self) -> f32 {
        self.viewport_transition
            .map_or(self.zoom, |t| t.target_zoom)
    }

    #[inline]
    #[must_use]
    pub fn target_rotation_deg(&self) -> f32 {
        self.angle_transition
            .map_or_else(|| self.rotation_deg(), |t| t.target_deg)
    }

    pub fn rotate_screen_delta(&mut self, delta_rad: f32) {
        if delta_rad.is_finite() {
            self.rotation_rad = normalize_angle_360(
                self.effective_rotation_rad().to_degrees() + delta_rad.to_degrees(),
            )
            .to_radians();
            self.angle_transition = None;
        }
    }

    pub fn rotate_by(&mut self, delta_deg: f32, policy: MotionPolicy) {
        let target = normalize_angle_360(self.target_rotation_deg() + delta_deg);
        self.set_target_rotation(target, policy);
    }

    pub fn rotate_snap_step(&mut self, steps: i32, step_deg: f32, policy: MotionPolicy) -> f32 {
        let (target_deg, applied_delta) =
            compute_step_snap_rotation(self.target_rotation_deg(), steps, step_deg);
        if steps != 0 && applied_delta != 0.0 {
            self.set_target_rotation(target_deg, policy);
        }
        applied_delta
    }

    pub fn set_target_rotation(&mut self, target_deg: f32, policy: MotionPolicy) {
        let target = normalize_angle_360(target_deg);
        let current = self.rotation_deg();
        let diff = shortest_angle_delta_deg(current, target);
        if policy.should_snap_for(MotionCategory::Movement, false) || diff.abs() <= 1e-3 {
            self.rotation_rad = target.to_radians();
            self.angle_transition = None;
        } else {
            self.angle_transition = Some(SyncAngleTransition {
                start_deg: current,
                delta_deg: diff,
                target_deg: target,
                elapsed_secs: 0.0,
                duration_secs: VIEWPORT_2D_ROTATE_ANIM_SECS,
            });
        }
    }

    pub fn set_rotation_immediate(&mut self, deg: f32) {
        self.rotation_rad = normalize_angle_360(deg).to_radians();
        self.angle_transition = None;
    }

    pub fn toggle_flip_x(&mut self) {
        self.flip_x = !self.flip_x;
        self.rotation_rad =
            normalize_angle_360(-self.effective_rotation_rad().to_degrees()).to_radians();
        if let Some(ref mut t) = self.angle_transition {
            t.start_deg = normalize_angle_360(-t.start_deg);
            t.delta_deg = -t.delta_deg;
            t.target_deg = normalize_angle_360(-t.target_deg);
        }
    }

    pub fn toggle_flip_y(&mut self) {
        self.flip_y = !self.flip_y;
        self.rotation_rad =
            normalize_angle_360(-self.effective_rotation_rad().to_degrees()).to_radians();
        if let Some(ref mut t) = self.angle_transition {
            t.start_deg = normalize_angle_360(-t.start_deg);
            t.delta_deg = -t.delta_deg;
            t.target_deg = normalize_angle_360(-t.target_deg);
        }
    }

    pub fn transition_to(
        &mut self,
        target_center: Vec2,
        target_zoom: f32,
        duration_sec: f32,
        policy: MotionPolicy,
    ) {
        self.start_sync_transition(
            target_center,
            target_zoom,
            duration_sec,
            policy,
            TransitionCoordMode::WorldCenter,
        );
    }

    pub fn transition_to_screen_pan(
        &mut self,
        target_pan: Vec2,
        target_zoom: f32,
        duration_sec: f32,
        policy: MotionPolicy,
    ) {
        self.start_sync_transition(
            target_pan,
            target_zoom,
            duration_sec,
            policy,
            TransitionCoordMode::ScreenPan,
        );
    }

    pub fn redirect_transition(
        &mut self,
        target_pos: Vec2,
        target_zoom: f32,
        policy: MotionPolicy,
    ) {
        let Some(active) = self.viewport_transition else {
            return;
        };
        let remaining = (active.duration_secs - active.elapsed_secs).max(0.06);
        self.start_sync_transition(
            target_pos,
            target_zoom,
            remaining,
            policy,
            self.transition_mode,
        );
    }

    fn start_sync_transition(
        &mut self,
        target_pos: Vec2,
        target_zoom: f32,
        duration_sec: f32,
        policy: MotionPolicy,
        mode: TransitionCoordMode,
    ) {
        let safe_zoom = if target_zoom.is_finite() {
            target_zoom.max(1e-4)
        } else {
            1.0
        };
        let safe_pos = Vec2::new(
            if target_pos.x.is_finite() {
                target_pos.x
            } else {
                0.0
            },
            if target_pos.y.is_finite() {
                target_pos.y
            } else {
                0.0
            },
        );
        self.transition_mode = mode;
        let current_center = self.center();
        let pos_close = (current_center.x - safe_pos.x).abs() <= 0.25
            && (current_center.y - safe_pos.y).abs() <= 0.25;
        let zoom_close = (self.zoom - safe_zoom).abs() <= 1e-4 * safe_zoom.max(1.0);
        if policy.should_snap_for(MotionCategory::Movement, false)
            || duration_sec <= 1e-4
            || (pos_close && zoom_close)
        {
            self.set_center(safe_pos);
            self.zoom = safe_zoom;
            self.viewport_transition = None;
        } else {
            self.viewport_transition = Some(SyncViewportTransition {
                start_pos: current_center,
                target_pos: safe_pos,
                start_zoom: self.zoom.max(1e-4),
                target_zoom: safe_zoom,
                elapsed_secs: 0.0,
                duration_secs: duration_sec,
            });
        }
    }

    pub fn step_animations(&mut self, dt_sec: f32, policy: MotionPolicy) -> bool {
        let snap = policy.should_snap_for(MotionCategory::Movement, false);
        let eff_dt = policy.effective_dt_for(MotionCategory::Movement, dt_sec);
        let mut changed = false;
        if let Some(mut t) = self.viewport_transition {
            if snap {
                self.set_center(t.target_pos);
                self.zoom = t.target_zoom;
                self.viewport_transition = None;
                changed = true;
            } else {
                let (c, z, done) = t.step_with_mode(eff_dt, self.transition_mode);
                self.set_center(c);
                self.zoom = z;
                self.viewport_transition = if done { None } else { Some(t) };
                changed = true;
            }
        }
        if let Some(mut a) = self.angle_transition {
            if snap {
                self.rotation_rad = normalize_angle_360(a.target_deg).to_radians();
                self.angle_transition = None;
                changed = true;
            } else {
                let (deg, done) = a.step(eff_dt);
                self.rotation_rad = deg.to_radians();
                self.angle_transition = if done { None } else { Some(a) };
                changed = true;
            }
        }
        changed
    }

    pub fn zoom_at_anchor(
        &mut self,
        screen_anchor: Vec2,
        viewport_logical: Vec2,
        target_zoom: f32,
    ) {
        let safe_zoom = if target_zoom.is_finite() && target_zoom > 1e-4 {
            target_zoom
        } else {
            return;
        };
        let (world_chunk, world_local) = self.screen_to_world(screen_anchor, viewport_logical);
        let offset = Vec2::new(
            screen_anchor.x - viewport_logical.x * 0.5,
            screen_anchor.y - viewport_logical.y * 0.5,
        );
        let inv = apply_ortho_view_inverse(
            offset,
            self.rotation_deg(),
            self.flip_x,
            self.flip_y,
        );
        let new_local = Vec2::new(
            world_local.x - inv.x / safe_zoom,
            world_local.y - inv.y / safe_zoom,
        );
        let (norm_chunk, norm_local) = Self::normalize_chunked(world_chunk, new_local);
        self.chunk_id = norm_chunk;
        self.local_pos = norm_local;
        self.zoom = safe_zoom;
        self.viewport_transition = None;
    }

    #[must_use]
    pub fn anchor_zoom_target_center(
        &self,
        screen_anchor: Vec2,
        viewport_rect: Rect,
        target_zoom: f32,
    ) -> Vec2 {
        let world_under_cursor = self.screen_to_world_point_in_rect(screen_anchor, viewport_rect);
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(screen_anchor.x - vp_center.x, screen_anchor.y - vp_center.y);
        let inv = apply_ortho_view_inverse(offset, self.rotation_deg(), self.flip_x, self.flip_y);
        let z = target_zoom.max(1e-4);
        Vec2::new(
            world_under_cursor.x - inv.x / z,
            world_under_cursor.y - inv.y / z,
        )
    }

    pub fn zoom_at_rect_anchor(
        &mut self,
        screen_anchor: Vec2,
        viewport_rect: Rect,
        target_zoom: f32,
        duration_sec: f32,
        policy: MotionPolicy,
    ) {
        let target_center =
            self.anchor_zoom_target_center(screen_anchor, viewport_rect, target_zoom);
        self.transition_to(target_center, target_zoom, duration_sec, policy);
    }

    pub fn pan_by_screen_delta(&mut self, screen_delta: Vec2) {
        let inv = apply_ortho_view_inverse(
            screen_delta,
            self.rotation_deg(),
            self.flip_x,
            self.flip_y,
        );
        let z = self.effective_zoom();
        let new_local = Vec2::new(self.local_pos.x - inv.x / z, self.local_pos.y - inv.y / z);
        let (norm_chunk, norm_local) = Self::normalize_chunked(self.chunk_id, new_local);
        self.chunk_id = norm_chunk;
        self.local_pos = norm_local;
        self.viewport_transition = None;
    }

    pub fn apply_screen_pan_delta(&mut self, screen_delta: Vec2) {
        self.pan_by_screen_delta(screen_delta);
    }

    #[must_use]
    pub fn to_gpu_camera(&self) -> Camera {
        Camera::canvas(
            self.chunk_id,
            [self.local_pos.x, self.local_pos.y],
            self.effective_zoom(),
            self.effective_dpi_scale(),
        )
    }

    #[must_use]
    pub fn world_to_screen(
        &self,
        chunk_id: [i32; 2],
        local_pos: Vec2,
        viewport_logical: Vec2,
    ) -> Vec2 {
        let chunk_f = f64::from(CHUNK_SIZE);
        let rel_x = (i64::from(chunk_id[0]) - i64::from(self.chunk_id[0])) as f64 * chunk_f
            + (f64::from(local_pos.x) - f64::from(self.local_pos.x));
        let rel_y = (i64::from(chunk_id[1]) - i64::from(self.chunk_id[1])) as f64 * chunk_f
            + (f64::from(local_pos.y) - f64::from(self.local_pos.y));

        let fx = if self.flip_x { -rel_x } else { rel_x };
        let fy = if self.flip_y { -rel_y } else { rel_y };

        let (sin_r, cos_r) = f64::from(self.effective_rotation_rad()).sin_cos();
        let rx = fx * cos_r - fy * sin_r;
        let ry = fx * sin_r + fy * cos_r;

        let zoom = f64::from(self.effective_zoom());
        let sx = rx * zoom + f64::from(viewport_logical.x) * 0.5;
        let sy = ry * zoom + f64::from(viewport_logical.y) * 0.5;
        Vec2::new(sx as f32, sy as f32)
    }

    #[must_use]
    pub fn screen_to_world(
        &self,
        screen_logical: Vec2,
        viewport_logical: Vec2,
    ) -> ([i32; 2], Vec2) {
        let zoom = f64::from(self.effective_zoom());
        let sx = (f64::from(screen_logical.x) - f64::from(viewport_logical.x) * 0.5) / zoom;
        let sy = (f64::from(screen_logical.y) - f64::from(viewport_logical.y) * 0.5) / zoom;

        let (sin_r, cos_r) = f64::from(self.effective_rotation_rad()).sin_cos();
        let ux = sx * cos_r + sy * sin_r;
        let uy = -sx * sin_r + sy * cos_r;

        let rel_x = if self.flip_x { -ux } else { ux };
        let rel_y = if self.flip_y { -uy } else { uy };

        let chunk_f = f64::from(CHUNK_SIZE);
        let world_x = f64::from(self.local_pos.x) + rel_x;
        let world_y = f64::from(self.local_pos.y) + rel_y;
        let dx_chunks = (world_x / chunk_f).floor();
        let dy_chunks = (world_y / chunk_f).floor();

        let mut cx = i64::from(self.chunk_id[0]) + dx_chunks as i64;
        let mut cy = i64::from(self.chunk_id[1]) + dy_chunks as i64;
        let mut lx = (world_x - dx_chunks * chunk_f) as f32;
        let mut ly = (world_y - dy_chunks * chunk_f) as f32;

        if lx >= CHUNK_SIZE {
            cx += 1;
            lx = 0.0;
        }
        if ly >= CHUNK_SIZE {
            cy += 1;
            ly = 0.0;
        }

        (
            [
                cx.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                cy.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            ],
            Vec2::new(lx, ly),
        )
    }

    #[must_use]
    pub fn world_to_screen_physical(
        &self,
        chunk_id: [i32; 2],
        local_pos: Vec2,
        viewport_physical: Vec2,
    ) -> Vec2 {
        let dpi = self.effective_dpi_scale();
        let viewport_logical = Vec2::new(viewport_physical.x / dpi, viewport_physical.y / dpi);
        let logical = self.world_to_screen(chunk_id, local_pos, viewport_logical);
        Vec2::new(logical.x * dpi, logical.y * dpi)
    }

    #[must_use]
    pub fn screen_to_world_physical(
        &self,
        screen_physical: Vec2,
        viewport_physical: Vec2,
    ) -> ([i32; 2], Vec2) {
        let dpi = self.effective_dpi_scale();
        let screen_logical = Vec2::new(screen_physical.x / dpi, screen_physical.y / dpi);
        let viewport_logical = Vec2::new(viewport_physical.x / dpi, viewport_physical.y / dpi);
        self.screen_to_world(screen_logical, viewport_logical)
    }

    #[must_use]
    pub fn world_point_to_screen(&self, world_pos: Vec2, viewport_logical: Vec2) -> Vec2 {
        self.world_to_screen([0, 0], world_pos, viewport_logical)
    }

    #[must_use]
    pub fn screen_to_world_point(&self, screen_logical: Vec2, viewport_logical: Vec2) -> Vec2 {
        let (chunk_id, local_pos) = self.screen_to_world(screen_logical, viewport_logical);
        Vec2::new(
            chunk_id[0] as f32 * CHUNK_SIZE + local_pos.x,
            chunk_id[1] as f32 * CHUNK_SIZE + local_pos.y,
        )
    }

    #[inline]
    #[must_use]
    pub fn world_point_to_screen_in_rect(&self, world_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let local = self.world_point_to_screen(world_pt, viewport_rect.size);
        Vec2::new(viewport_rect.origin.x + local.x, viewport_rect.origin.y + local.y)
    }

    #[inline]
    #[must_use]
    pub fn screen_to_world_point_in_rect(&self, screen_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let local_screen = Vec2::new(
            screen_pt.x - viewport_rect.origin.x,
            screen_pt.y - viewport_rect.origin.y,
        );
        self.screen_to_world_point(local_screen, viewport_rect.size)
    }

    #[inline]
    #[must_use]
    pub fn world_rect_to_screen_unrotated_box(
        &self,
        world_rect: Rect,
        viewport_rect: Rect,
    ) -> Rect {
        let screen_center = self.world_point_to_screen_in_rect(world_rect.center(), viewport_rect);
        let z = self.effective_zoom();
        let sw = (world_rect.size.x * z).max(1.0);
        let sh = (world_rect.size.y * z).max(1.0);
        Rect::new(
            screen_center.x - sw * 0.5,
            screen_center.y - sh * 0.5,
            sw,
            sh,
        )
    }

    #[must_use]
    pub fn viewport_world_corners(&self, viewport_rect: Rect) -> [Vec2; 4] {
        [
            self.screen_to_world_point_in_rect(
                Vec2::new(viewport_rect.origin.x, viewport_rect.origin.y),
                viewport_rect,
            ),
            self.screen_to_world_point_in_rect(
                Vec2::new(
                    viewport_rect.origin.x + viewport_rect.size.x,
                    viewport_rect.origin.y,
                ),
                viewport_rect,
            ),
            self.screen_to_world_point_in_rect(
                Vec2::new(
                    viewport_rect.origin.x + viewport_rect.size.x,
                    viewport_rect.origin.y + viewport_rect.size.y,
                ),
                viewport_rect,
            ),
            self.screen_to_world_point_in_rect(
                Vec2::new(
                    viewport_rect.origin.x,
                    viewport_rect.origin.y + viewport_rect.size.y,
                ),
                viewport_rect,
            ),
        ]
    }

    #[must_use]
    pub fn viewport_world_bounds(&self, viewport_rect: Rect) -> Rect {
        let corners = self.viewport_world_corners(viewport_rect);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for c in corners {
            min_x = min_x.min(c.x);
            min_y = min_y.min(c.y);
            max_x = max_x.max(c.x);
            max_y = max_y.max(c.y);
        }
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    }
}

#[inline]
#[must_use]
fn ortho_forward(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    apply_ortho_view_matrix(v, rotation_deg, flip_x, flip_y)
}

#[inline]
#[must_use]
fn ortho_inverse(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    apply_ortho_view_inverse(v, rotation_deg, flip_x, flip_y)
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
    pub interaction: InteractionPolicy,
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
            interaction: InteractionPolicy::ReadOnlyInspect,
            saved_100_snapshot: None,
            transition: None,
        }
    }

    #[must_use]
    pub fn to_canvas_camera(&self, dpi_scale: f32) -> CanvasCamera2D {
        CanvasCamera2D::from_viewport_center(self.center, self.zoom)
            .with_rotation_deg(self.rotation_deg)
            .with_flip(self.flip_x, self.flip_y)
            .with_dpi_scale(dpi_scale)
            .with_interaction(self.interaction)
    }

    pub fn apply_canvas_camera(&mut self, camera: &CanvasCamera2D) {
        self.center = camera.center();
        self.zoom = camera.effective_zoom().clamp(self.min_zoom, self.max_zoom);
        self.rotation_deg = camera.rotation_deg();
        self.flip_x = camera.flip_x;
        self.flip_y = camera.flip_y;
        self.interaction = camera.interaction;
        self.fit_mode = false;
        self.saved_100_snapshot = None;
        self.transition = None;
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
        self.handle_pointer_down_with_modifiers(button, pos, false)
    }

    pub fn handle_pointer_down_with_modifiers(
        &mut self,
        button: PointerButton,
        pos: Vec2,
        space_held: bool,
    ) -> bool {
        if button == PointerButton::Left
            && (self.interaction.left_drag_pans_viewport()
                || (space_held && self.interaction.space_left_drag_pans_viewport()))
        {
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
