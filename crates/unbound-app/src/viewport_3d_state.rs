//! Authoritative 3D viewport state machine (`Viewport3DState`) and single-slot
//! surface texture handle (`MeshSurfaceTexture`) per ADR-0088.
//!
//! Provides a single source of truth for 3D camera pose, coordinate system (`YUp` / `ZUp`),
//! mesh shading parameters, preset transitions, turntable auto-rotation, dynamic render scale
//! during pointer drags, and reduced-motion-aware orbit inertia damping.

use unbound_gpu::{
    CameraPresetTransition, MeshAlphaMode, MeshSubmesh, MeshSurfaceTextureSlot, MeshViewportParams,
    ViewportCamera3D, ViewportId, clamp_render_scale,
};
use unbound_math::Vec2;
use unbound_widgets::{Viewport3DEvent, Viewport3DGesture, Viewport3DNavigationConfig};

use crate::{AppContext, AppEvent, ExternalTextureHandle};

/// Radians of orbit rotation per logical pixel of pointer drag.
const ORBIT_RAD_PER_PX: f32 = 0.008;

/// World-space pan multiplier per logical pixel of pointer drag (scaled by camera distance).
const PAN_UNITS_PER_PX: f32 = 0.0018;

/// Default turntable rotation speed in radians per second.
pub const DEFAULT_TURNTABLE_SPEED_RAD_PER_SEC: f32 = 0.45;

/// Nominal frame rate used to estimate angular velocity (rad/s) from per-move orbit deltas.
const INERTIA_VELOCITY_FPS: f32 = 60.0;

/// Maximum angular inertia velocity in radians per second.
const MAX_INERTIA_SPEED_RAD_PER_SEC: f32 = 8.0;

/// Squared angular speed threshold below which orbit inertia comes to rest.
const INERTIA_STOP_EPSILON_SQ: f32 = 1e-6;

/// Application-level single-slot surface texture binding using [`ExternalTextureHandle`].
///
/// Resolved to a Bindless [`MeshSurfaceTextureSlot`] when synced to the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MeshSurfaceTexture {
    /// No external surface texture bound.
    #[default]
    None,
    /// Samples an external RGBA texture at vertex UVs as surface albedo.
    Albedo(ExternalTextureHandle),
    /// Samples an external RGBA texture as a view-space normal MatCap sphere map.
    MatCap(ExternalTextureHandle),
}

/// 应用层多材质子网格描述符，使用逻辑 [`MeshSurfaceTexture`] 句柄，
/// 同步至 GPU 时由运行时自动将 [`ExternalTextureHandle`] 解析为 Bindless 槽位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshSubmeshMaterial {
    /// 起始索引偏移（`first_index`）。
    pub index_offset: u32,
    /// 本子网格绘制的索引数量（`index_count`）。
    pub index_count: u32,
    /// 表面基础色乘子（线性 RGBA）。
    pub base_color: [f32; 4],
    /// GGX 粗糙度（`[0.04, 1.0]`）。
    pub roughness: f32,
    /// GGX 金属度（`[0.0, 1.0]`）。
    pub metallic: f32,
    /// 逻辑单槽表面纹理句柄。
    pub surface_texture: MeshSurfaceTexture,
    /// Alpha 裁剪或混合模式（默认 `Opaque`）。
    pub alpha_mode: MeshAlphaMode,
    /// 是否双面渲染（`false` 时启用背面剔除）。
    pub double_sided: bool,
}

impl Default for MeshSubmeshMaterial {
    fn default() -> Self {
        Self {
            index_offset: 0,
            index_count: 0,
            base_color: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.45,
            metallic: 0.0,
            surface_texture: MeshSurfaceTexture::None,
            alpha_mode: MeshAlphaMode::Opaque,
            double_sided: true,
        }
    }
}

impl MeshSubmeshMaterial {
    /// 创建指定索引区间且使用默认材质参数的子网格描述符。
    #[must_use]
    pub const fn new(index_offset: u32, index_count: u32) -> Self {
        Self {
            index_offset,
            index_count,
            base_color: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.45,
            metallic: 0.0,
            surface_texture: MeshSurfaceTexture::None,
            alpha_mode: MeshAlphaMode::Opaque,
            double_sided: true,
        }
    }

    /// 设置基础色乘子（线性 RGBA）。
    #[must_use]
    pub const fn with_base_color(mut self, base_color: [f32; 4]) -> Self {
        self.base_color = base_color;
        self
    }

    /// 设置 GGX 粗糙度。
    #[must_use]
    pub const fn with_roughness(mut self, roughness: f32) -> Self {
        self.roughness = roughness;
        self
    }

    /// 设置 GGX 金属度。
    #[must_use]
    pub const fn with_metallic(mut self, metallic: f32) -> Self {
        self.metallic = metallic;
        self
    }

    /// 设置逻辑表面纹理句柄。
    #[must_use]
    pub const fn with_surface_texture(mut self, surface_texture: MeshSurfaceTexture) -> Self {
        self.surface_texture = surface_texture;
        self
    }

    /// 设置 Alpha 裁剪或混合模式。
    #[must_use]
    pub const fn with_alpha_mode(mut self, alpha_mode: MeshAlphaMode) -> Self {
        self.alpha_mode = alpha_mode;
        self
    }

    /// 设置是否双面渲染（`false` 为背面剔除）。
    #[must_use]
    pub const fn with_double_sided(mut self, double_sided: bool) -> Self {
        self.double_sided = double_sided;
        self
    }

    /// 通过外部纹理槽位解析闭包转换为 GPU 侧 [`MeshSubmesh`]。
    #[must_use]
    pub fn resolve_with<F>(&self, mut resolve_slot: F) -> MeshSubmesh
    where
        F: FnMut(ExternalTextureHandle) -> Option<u32>,
    {
        let surface_texture = match self.surface_texture {
            MeshSurfaceTexture::None => MeshSurfaceTextureSlot::None,
            MeshSurfaceTexture::Albedo(handle) => resolve_slot(handle)
                .map_or(MeshSurfaceTextureSlot::None, MeshSurfaceTextureSlot::Albedo),
            MeshSurfaceTexture::MatCap(handle) => resolve_slot(handle)
                .map_or(MeshSurfaceTextureSlot::None, MeshSurfaceTextureSlot::MatCap),
        };
        MeshSubmesh {
            index_offset: self.index_offset,
            index_count: self.index_count,
            base_color: self.base_color,
            roughness: self.roughness,
            metallic: self.metallic,
            surface_texture,
            alpha_mode: self.alpha_mode,
            double_sided: self.double_sided,
        }
    }
}

/// Authoritative state machine for a single 3D viewport.
///
/// Supports both:
/// - **Controlled mode**: intercept `AppEvent::Viewport3D` in `Application::reduce`, inspect or
///   modify as needed, then call [`Self::apply_event`] and [`Self::sync_to_context`].
/// - **Managed mode**: forward `AppEvent` directly to [`Self::managed_update`], which handles
///   `AppEvent::Viewport3D` and `AppEvent::Tick` and automatically syncs camera, shading params,
///   dynamic render scale, and navigation config to [`AppContext`].
#[derive(Debug, Clone, PartialEq)]
pub struct Viewport3DState {
    /// Target 3D viewport identifier.
    pub viewport_id: ViewportId,
    /// Current active orbit camera.
    pub camera: ViewportCamera3D,
    /// Baseline camera restored by [`Viewport3DEvent::ResetCamera`].
    pub default_camera: ViewportCamera3D,
    /// Optional scene AABB `(min, max)` used by [`Viewport3DEvent::FocusBounds`].
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Mesh shading, lighting, grid, wireframe, and up-axis parameters.
    pub params: MeshViewportParams,
    /// Optional high-level external texture handle resolved to a Bindless slot on sync.
    pub surface_texture: MeshSurfaceTexture,
    /// Pointer navigation preset, sensitivity, dynamic render scale, and inertia settings.
    pub navigation: Viewport3DNavigationConfig,
    /// Whether automatic turntable yaw rotation is active.
    pub turntable_enabled: bool,
    /// Turntable angular velocity in radians per second.
    pub turntable_speed_rad_per_sec: f32,
    /// Active smooth transition toward a 6-axis view preset.
    pub transition: Option<CameraPresetTransition>,
    /// Whether the user is currently dragging the viewport.
    pub is_interacting: bool,
    /// Active offscreen render resolution scale (`dynamic_render_scale` while dragging, `1.0` idle).
    pub active_render_scale: f32,
    /// Residual orbit angular velocity `[yaw_rad_s, pitch_rad_s]` for post-drag inertia damping.
    pub angular_velocity: [f32; 2],
    /// Cached reduced-motion preference synchronized on [`Self::tick`] / [`Self::managed_update`].
    pub reduced_motion: bool,
}

impl Viewport3DState {
    /// Creates a new authoritative state machine for `viewport_id` with default camera and params.
    #[must_use]
    pub fn new(viewport_id: ViewportId) -> Self {
        let camera = ViewportCamera3D::default();
        Self {
            viewport_id,
            camera,
            default_camera: camera,
            bounds: None,
            params: MeshViewportParams::default(),
            surface_texture: MeshSurfaceTexture::None,
            navigation: Viewport3DNavigationConfig::default(),
            turntable_enabled: false,
            turntable_speed_rad_per_sec: DEFAULT_TURNTABLE_SPEED_RAD_PER_SEC,
            transition: None,
            is_interacting: false,
            active_render_scale: 1.0,
            angular_velocity: [0.0, 0.0],
            reduced_motion: false,
        }
    }

    /// Sets both the initial active camera and reset default camera, syncing `params.up_axis`.
    #[must_use]
    pub fn with_camera(mut self, camera: ViewportCamera3D) -> Self {
        self.camera = camera;
        self.default_camera = camera;
        self.params.up_axis = camera.up_axis;
        self
    }

    /// Sets the scene bounding box `(min, max)` used by [`Viewport3DEvent::FocusBounds`].
    #[must_use]
    pub fn with_bounds(mut self, min: [f32; 3], max: [f32; 3]) -> Self {
        self.bounds = Some((min, max));
        self
    }

    /// Sets initial mesh viewport parameters, syncing `camera.up_axis` and `default_camera.up_axis`.
    #[must_use]
    pub fn with_params(mut self, params: MeshViewportParams) -> Self {
        self.params = params;
        self.camera.set_up_axis(params.up_axis);
        self.default_camera.set_up_axis(params.up_axis);
        self
    }

    /// Sets the high-level single-slot surface texture handle.
    #[must_use]
    pub fn with_surface_texture(mut self, surface_texture: MeshSurfaceTexture) -> Self {
        self.set_surface_texture(surface_texture);
        self
    }

    /// Sets the navigation configuration.
    #[must_use]
    pub fn with_navigation(mut self, navigation: Viewport3DNavigationConfig) -> Self {
        self.navigation = navigation;
        self
    }

    /// Sets the turntable rotation speed in radians per second.
    #[must_use]
    pub fn with_turntable_speed(mut self, speed_rad_per_sec: f32) -> Self {
        if speed_rad_per_sec.is_finite() {
            self.turntable_speed_rad_per_sec = speed_rad_per_sec;
        }
        self
    }

    /// Updates the scene bounding box used by [`Viewport3DEvent::FocusBounds`].
    pub fn set_bounds(&mut self, bounds: Option<([f32; 3], [f32; 3])>) {
        self.bounds = bounds;
    }

    /// Updates the high-level single-slot surface texture handle.
    pub fn set_surface_texture(&mut self, surface_texture: MeshSurfaceTexture) {
        self.surface_texture = surface_texture;
        if surface_texture == MeshSurfaceTexture::None {
            self.params.surface_texture = MeshSurfaceTextureSlot::None;
        }
    }

    /// Updates the cached reduced-motion flag, immediately cancelling inertia and snapping active transitions if enabled.
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if reduced_motion {
            self.angular_velocity = [0.0, 0.0];
            if let Some(transition) = self.transition.take() {
                self.camera.snap_to_preset(transition.target);
            }
        }
    }

    /// Returns `true` if any continuous animation (preset transition, turntable, or inertia) requires ticking.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        if self.transition.is_some() {
            return true;
        }
        if self.turntable_enabled && !self.is_interacting && !self.reduced_motion {
            return true;
        }
        if !self.is_interacting
            && !self.reduced_motion
            && self.navigation.inertia_enabled
            && (self.angular_velocity[0] * self.angular_velocity[0]
                + self.angular_velocity[1] * self.angular_velocity[1])
                > INERTIA_STOP_EPSILON_SQ
        {
            return true;
        }
        false
    }

    /// Applies a single [`Viewport3DEvent`] to the state machine, returning `true` if state changed.
    pub fn apply_event(&mut self, event: &Viewport3DEvent) -> bool {
        match event {
            Viewport3DEvent::Gesture(gesture) => self.apply_gesture(*gesture),
            Viewport3DEvent::DragStart { .. } => {
                self.is_interacting = true;
                self.active_render_scale = clamp_render_scale(self.navigation.dynamic_render_scale);
                self.transition = None;
                self.turntable_enabled = false;
                self.angular_velocity = [0.0, 0.0];
                true
            }
            Viewport3DEvent::DragEnd => {
                let was_interacting = self.is_interacting;
                let prev_scale = self.active_render_scale;
                self.is_interacting = false;
                self.active_render_scale = 1.0;
                if !self.navigation.inertia_enabled || self.reduced_motion {
                    self.angular_velocity = [0.0, 0.0];
                }
                was_interacting || (prev_scale - 1.0).abs() > f32::EPSILON
            }
            Viewport3DEvent::FocusBounds => {
                self.transition = None;
                self.angular_velocity = [0.0, 0.0];
                if let Some((min, max)) = self.bounds {
                    self.camera.focus_bounds(min, max);
                } else {
                    self.camera.target = self.default_camera.target;
                    self.camera.distance = self.default_camera.distance;
                }
                true
            }
            Viewport3DEvent::ResetCamera => {
                let up_axis = self.camera.up_axis;
                self.camera = self.default_camera;
                self.camera.set_up_axis(up_axis);
                self.transition = None;
                self.angular_velocity = [0.0, 0.0];
                true
            }
            Viewport3DEvent::ToggleProjection => {
                let _ = self.camera.toggle_projection();
                true
            }
            Viewport3DEvent::SetProjection(mode) => {
                if self.camera.projection == *mode {
                    return false;
                }
                self.camera.set_projection(*mode);
                true
            }
            Viewport3DEvent::SnapPreset(preset) => {
                self.angular_velocity = [0.0, 0.0];
                if self.reduced_motion {
                    self.camera.snap_to_preset(*preset);
                    self.transition = None;
                } else {
                    let mut transition = self.transition.unwrap_or_default();
                    transition.start(*preset);
                    self.transition = Some(transition);
                }
                true
            }
            Viewport3DEvent::SetShadingMode(mode) => {
                if self.params.shading_mode == *mode {
                    return false;
                }
                self.params.shading_mode = *mode;
                true
            }
            Viewport3DEvent::ToggleGrid => {
                self.params.show_grid = !self.params.show_grid;
                true
            }
            Viewport3DEvent::SetShowGrid(show) => {
                if self.params.show_grid == *show {
                    return false;
                }
                self.params.show_grid = *show;
                true
            }
            Viewport3DEvent::ToggleAabb => {
                self.params.show_aabb = !self.params.show_aabb;
                true
            }
            Viewport3DEvent::SetShowAabb(show) => {
                if self.params.show_aabb == *show {
                    return false;
                }
                self.params.show_aabb = *show;
                true
            }
            Viewport3DEvent::ToggleTurntable => {
                self.turntable_enabled = !self.turntable_enabled;
                true
            }
            Viewport3DEvent::SetTurntable(enabled) => {
                if self.turntable_enabled == *enabled {
                    return false;
                }
                self.turntable_enabled = *enabled;
                true
            }
            Viewport3DEvent::SetUpAxis(axis) => {
                if self.camera.up_axis == *axis && self.params.up_axis == *axis {
                    return false;
                }
                self.camera.set_up_axis(*axis);
                self.default_camera.set_up_axis(*axis);
                self.params.up_axis = *axis;
                true
            }
            Viewport3DEvent::SetCameraPose {
                yaw,
                pitch,
                distance,
                target,
                fov_y_rad,
            } => {
                if !yaw.is_finite()
                    || !pitch.is_finite()
                    || !distance.is_finite()
                    || !fov_y_rad.is_finite()
                    || !target.iter().all(|v| v.is_finite())
                {
                    return false;
                }
                self.transition = None;
                self.angular_velocity = [0.0, 0.0];
                self.camera.orbit_yaw = *yaw;
                self.camera.orbit_pitch = *pitch;
                self.camera.distance = *distance;
                self.camera.target = *target;
                self.camera.fov_y_rad = fov_y_rad.clamp(0.05, core::f32::consts::PI - 0.05);
                // Re-apply active constraints to clamp pitch and distance safely.
                self.camera.set_constraints(self.camera.constraints);
                true
            }
            Viewport3DEvent::SetKeyLightDir(dir) => {
                if !dir.iter().all(|v| v.is_finite()) {
                    return false;
                }
                let len_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
                if len_sq <= 1e-8 {
                    return false;
                }
                let inv_len = len_sq.sqrt().recip();
                self.params.key_light_dir = [dir[0] * inv_len, dir[1] * inv_len, dir[2] * inv_len];
                true
            }
            Viewport3DEvent::SetRoughness(roughness) => {
                if !roughness.is_finite() {
                    return false;
                }
                self.params.roughness = roughness.clamp(0.04, 1.0);
                true
            }
            Viewport3DEvent::SetMetallic(metallic) => {
                if !metallic.is_finite() {
                    return false;
                }
                self.params.metallic = metallic.clamp(0.0, 1.0);
                true
            }
            Viewport3DEvent::SetWireframeColor(color) => {
                if !color.iter().all(|v| v.is_finite()) {
                    return false;
                }
                self.params.wireframe_color = *color;
                true
            }
            Viewport3DEvent::SetWireframeOpacity(opacity) => {
                if !opacity.is_finite() {
                    return false;
                }
                self.params.wireframe_opacity = opacity.clamp(0.0, 1.0);
                true
            }
            Viewport3DEvent::SetSurfaceTextureSlot(slot) => {
                self.surface_texture = MeshSurfaceTexture::None;
                if self.params.surface_texture == *slot {
                    return false;
                }
                self.params.surface_texture = *slot;
                true
            }
            Viewport3DEvent::SetNavigationConfig(config) => {
                self.navigation = *config;
                if self.is_interacting {
                    self.active_render_scale =
                        clamp_render_scale(self.navigation.dynamic_render_scale);
                }
                if !self.navigation.inertia_enabled {
                    self.angular_velocity = [0.0, 0.0];
                }
                true
            }
        }
    }

    fn apply_gesture(&mut self, gesture: Viewport3DGesture) -> bool {
        match gesture {
            Viewport3DGesture::OrbitDelta { dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
                    return false;
                }
                self.transition = None;
                self.camera.orbit(Vec2::new(-dx, dy), ORBIT_RAD_PER_PX);
                if self.navigation.inertia_enabled && !self.reduced_motion {
                    let vx = (-dx * ORBIT_RAD_PER_PX * INERTIA_VELOCITY_FPS).clamp(
                        -MAX_INERTIA_SPEED_RAD_PER_SEC,
                        MAX_INERTIA_SPEED_RAD_PER_SEC,
                    );
                    let vy = (dy * ORBIT_RAD_PER_PX * INERTIA_VELOCITY_FPS).clamp(
                        -MAX_INERTIA_SPEED_RAD_PER_SEC,
                        MAX_INERTIA_SPEED_RAD_PER_SEC,
                    );
                    self.angular_velocity = [vx, vy];
                } else {
                    self.angular_velocity = [0.0, 0.0];
                }
                true
            }
            Viewport3DGesture::PanDelta { dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
                    return false;
                }
                self.transition = None;
                self.angular_velocity = [0.0, 0.0];
                self.camera
                    .pan(-dx * PAN_UNITS_PER_PX, dy * PAN_UNITS_PER_PX);
                true
            }
            Viewport3DGesture::ZoomDelta { delta } => {
                if !delta.is_finite() || delta == 0.0 {
                    return false;
                }
                self.transition = None;
                let factor = 0.9_f32.powf(delta.clamp(-6.0, 6.0));
                self.camera.dolly(factor);
                true
            }
        }
    }

    /// Advances active preset transitions, turntable rotation, and orbit inertia damping.
    ///
    /// Returns `true` if the camera changed during this tick.
    pub fn tick(&mut self, dt_secs: f32, reduced_motion: bool) -> bool {
        self.reduced_motion = reduced_motion;
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs
        } else {
            0.0
        };
        let mut changed = false;

        if let Some(mut transition) = self.transition {
            if reduced_motion {
                self.camera.snap_to_preset(transition.target);
                self.transition = None;
                changed = true;
            } else if dt > 0.0 {
                let still_active = transition.step(&mut self.camera, dt);
                self.transition = if still_active { Some(transition) } else { None };
                changed = true;
            }
        }

        if self.turntable_enabled
            && !self.is_interacting
            && !reduced_motion
            && dt > 0.0
            && self.turntable_speed_rad_per_sec.is_finite()
            && self.turntable_speed_rad_per_sec.abs() > 1e-6
        {
            self.camera.orbit_yaw += self.turntable_speed_rad_per_sec * dt;
            changed = true;
        }

        if reduced_motion || !self.navigation.inertia_enabled {
            self.angular_velocity = [0.0, 0.0];
        } else if !self.is_interacting && dt > 0.0 {
            let speed_sq = self.angular_velocity[0] * self.angular_velocity[0]
                + self.angular_velocity[1] * self.angular_velocity[1];
            if speed_sq > INERTIA_STOP_EPSILON_SQ {
                self.camera.orbit(
                    Vec2::new(self.angular_velocity[0] * dt, self.angular_velocity[1] * dt),
                    1.0,
                );
                let damping = if self.navigation.inertia_damping.is_finite()
                    && self.navigation.inertia_damping > 0.0
                {
                    self.navigation.inertia_damping
                } else {
                    8.0
                };
                let decay = (-damping * dt).exp();
                self.angular_velocity[0] *= decay;
                self.angular_velocity[1] *= decay;
                let next_sq = self.angular_velocity[0] * self.angular_velocity[0]
                    + self.angular_velocity[1] * self.angular_velocity[1];
                if next_sq <= INERTIA_STOP_EPSILON_SQ {
                    self.angular_velocity = [0.0, 0.0];
                }
                changed = true;
            } else if self.angular_velocity != [0.0, 0.0] {
                self.angular_velocity = [0.0, 0.0];
            }
        }

        changed
    }

    /// Synchronizes camera, mesh parameters, optional surface texture, render scale, and
    /// navigation configuration to [`AppContext`].
    pub fn sync_to_context(&self, ctx: &mut AppContext) {
        ctx.update_viewport_camera(self.viewport_id, self.camera);
        ctx.update_viewport_mesh_params(self.viewport_id, self.params);
        if self.surface_texture != MeshSurfaceTexture::None {
            ctx.set_viewport_3d_surface_texture(self.viewport_id, self.surface_texture);
        }
        ctx.set_viewport_render_scale(self.viewport_id, self.active_render_scale);
        ctx.set_viewport_3d_navigation_config(self.viewport_id, self.navigation);
    }

    /// Managed update entry point: handles `AppEvent::Viewport3D` (matching `self.viewport_id`)
    /// and `AppEvent::Tick`, syncing updated state to `ctx` automatically.
    ///
    /// Returns `true` when state changed and was synced to `ctx`.
    pub fn managed_update(&mut self, event: &AppEvent, ctx: &mut AppContext) -> bool {
        let reduced_motion = ctx.reduced_motion();
        self.reduced_motion = reduced_motion;
        let changed = match event {
            AppEvent::Viewport3D {
                id,
                event: vp_event,
            } if *id == self.viewport_id => self.apply_event(vp_event),
            AppEvent::Tick { dt } => self.tick(*dt, reduced_motion),
            _ => false,
        };
        if changed {
            self.sync_to_context(ctx);
        }
        changed
    }
}
