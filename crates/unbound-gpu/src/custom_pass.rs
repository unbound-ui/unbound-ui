//! 自定义离屏 3D 视口渲染 Pass 协议、轨道相机约束与物理分辨率计算。
//!
//! 统一封装 `unbound-gpu` 离屏 3D 视口渲染管线的公共契约：
//! * [`ViewportId`]：多实例 3D 视口的稳定强类型标识；
//! * [`ViewportMsaa`] 与 [`ViewportDepthMode`]：采样数（1x / 4x MSAA）与深度模式（Standard / Reverse-Z）；
//! * [`ViewportCamera3D`] 与 [`ViewportCameraConstraints`]：带俯仰/距离钳制与视图平面平移的轨道相机；
//! * [`ViewportColorSpace`] 与 [`RenderTargetMode`]：离屏色彩空间与渲染目标托管模式；
//! * [`ViewportDeviceContext`] 与 [`ViewportFrameInfo`]：受控设备上下文与帧同步/Bindless 视图；
//! * [`ViewportRenderPassDesc`]、[`ViewportPrePassContext`]、[`ViewportPassContext`] 与 [`CustomViewportPass`]：两阶段自定义录制回调契约；
//! * [`ViewportReadback`]：离屏 RGBA8 像素回读结果载体。

use ash::vk;
use unbound_math::{Rect, Vec2};

use crate::device::{Gpu, GpuError, MemoryKind};

/// 3D 视口最小渲染分辨率缩放倍率（防止过低采样导致退化）。
pub const MIN_VIEWPORT_RENDER_SCALE: f32 = 0.25;

/// 3D 视口最大渲染分辨率缩放倍率（原生物理像素 1:1）。
pub const MAX_VIEWPORT_RENDER_SCALE: f32 = 1.0;

/// 3D 视口强类型唯一标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ViewportId(pub u64);

impl ViewportId {
    /// 以原始 `u64` 数值构造视口标识。
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// 返回底层原始 `u64` 数值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 离屏 3D 视口多重采样抗锯齿（MSAA）级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportMsaa {
    /// 单采样（关闭 MSAA）。
    #[default]
    X1,
    /// 4x MSAA（硬件不支持时由渲染器安全回退至 1x）。
    X4,
}

impl ViewportMsaa {
    /// 转换为 Vulkan `VkSampleCountFlags`。
    #[must_use]
    pub const fn vk_sample_count(self) -> vk::SampleCountFlags {
        match self {
            Self::X1 => vk::SampleCountFlags::TYPE_1,
            Self::X4 => vk::SampleCountFlags::TYPE_4,
        }
    }
}

/// 离屏 3D 视口深度缓冲约定模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportDepthMode {
    /// 标准深度范围 `[0.0, 1.0]`，远平面为 `1.0`。
    #[default]
    Standard,
    /// Reverse-Z 深度范围 `[1.0, 0.0]`，远平面为 `0.0`，显著提升远距离浮点精度。
    ReverseZ,
}

impl ViewportDepthMode {
    /// 返回对应深度模式下的清屏深度值。
    #[must_use]
    pub const fn clear_depth(self) -> f32 {
        match self {
            Self::Standard => 1.0,
            Self::ReverseZ => 0.0,
        }
    }
}

/// 3D 轨道相机的俯仰角与观察距离约束。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportCameraConstraints {
    /// 允许的最小俯仰角（弧度）。
    pub min_pitch_rad: f32,
    /// 允许的最大俯仰角（弧度）。
    pub max_pitch_rad: f32,
    /// 允许的最小相机距离。
    pub min_distance: f32,
    /// 允许的最大相机距离。
    pub max_distance: f32,
}

impl Default for ViewportCameraConstraints {
    fn default() -> Self {
        let limit = 89.0_f32.to_radians();
        Self {
            min_pitch_rad: -limit,
            max_pitch_rad: limit,
            min_distance: 0.01,
            max_distance: 100_000.0,
        }
    }
}

impl ViewportCameraConstraints {
    /// 按场景包围球半径与最小/最大距离倍率推导轨道相机约束。
    ///
    /// 当 `radius`、`min_factor` 或 `max_factor` 非正或非有限值时自动回退至安全正值。
    #[must_use]
    pub fn for_bounding_radius(radius: f32, min_factor: f32, max_factor: f32) -> Self {
        let safe_radius = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            1.0
        };
        let safe_min_factor = if min_factor.is_finite() && min_factor > 0.0 {
            min_factor
        } else {
            0.01
        };
        let safe_max_factor = if max_factor.is_finite() && max_factor > 0.0 {
            max_factor
        } else {
            100.0
        };
        let min_distance = (safe_radius * safe_min_factor).max(1e-4);
        let max_distance = (safe_radius * safe_max_factor).max(min_distance);
        Self {
            min_distance,
            max_distance,
            ..Self::default()
        }
    }

    /// 消毒俯仰角与距离上下界：过滤 `NaN`/非有限值/非正距离并修正倒置区间，防止 `f32::clamp` 触发 panic。
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let defaults = Self::default();
        let raw_min_pitch = if self.min_pitch_rad.is_finite() {
            self.min_pitch_rad
        } else {
            defaults.min_pitch_rad
        };
        let raw_max_pitch = if self.max_pitch_rad.is_finite() {
            self.max_pitch_rad
        } else {
            defaults.max_pitch_rad
        };
        let min_pitch_rad = raw_min_pitch.min(raw_max_pitch);
        let max_pitch_rad = raw_min_pitch.max(raw_max_pitch);

        let raw_min_dist = if self.min_distance.is_finite() && self.min_distance > 0.0 {
            self.min_distance
        } else {
            defaults.min_distance
        };
        let raw_max_dist = if self.max_distance.is_finite() && self.max_distance > 0.0 {
            self.max_distance
        } else {
            defaults.max_distance
        };
        let min_distance = raw_min_dist.min(raw_max_dist).max(1e-6);
        let max_distance = raw_min_dist.max(raw_max_dist).max(min_distance);

        Self {
            min_pitch_rad,
            max_pitch_rad,
            min_distance,
            max_distance,
        }
    }

    /// 按消毒后的俯仰约束安全钳制角度（自动处理 `NaN` 与上下界倒置）。
    #[must_use]
    fn clamp_pitch(self, pitch: f32) -> f32 {
        let safe = self.sanitized();
        if !pitch.is_finite() {
            return 0.0_f32.clamp(safe.min_pitch_rad, safe.max_pitch_rad);
        }
        pitch.clamp(safe.min_pitch_rad, safe.max_pitch_rad)
    }

    /// 按消毒后的距离约束安全钳制观察距离（自动处理 `NaN` 与上下界倒置）。
    #[must_use]
    fn clamp_distance(self, distance: f32) -> f32 {
        let safe = self.sanitized();
        if !distance.is_finite() {
            return safe.min_distance;
        }
        distance.clamp(safe.min_distance, safe.max_distance)
    }
}

/// 3D 视口相机投影模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ProjectionMode {
    /// 透视投影（默认）。
    #[default]
    Perspective,
    /// 正交投影。
    Orthographic,
}

/// World up-axis convention for 3D viewports, orbit cameras, view presets, and ground grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportUpAxis {
    /// Standard Y-up right-handed coordinates (+Y up, XZ ground plane).
    #[default]
    YUp,
    /// Engineering / CAD Z-up right-handed coordinates (+Z up, XY ground plane).
    ZUp,
}

/// 3D 视口六向标准预设视角。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewPreset {
    /// 正视图（沿 +Z 看向原点）。
    Front,
    /// 背视图（沿 -Z 看向原点）。
    Back,
    /// 左视图（沿 -X 看向原点）。
    Left,
    /// 右视图（沿 +X 看向原点）。
    Right,
    /// 俯视图（沿 +Y 看向原点）。
    Top,
    /// 仰视图（沿 -Y 看向原点）。
    Bottom,
}

impl ViewPreset {
    /// Returns `(orbit_yaw, orbit_pitch)` in radians for the default Y-up coordinate system.
    #[must_use]
    pub const fn yaw_pitch(self) -> (f32, f32) {
        self.yaw_pitch_for_axis(ViewportUpAxis::YUp)
    }

    /// Returns `(orbit_yaw, orbit_pitch)` in radians for the specified [`ViewportUpAxis`].
    ///
    /// Both `YUp` (+Y up, Front from +Z) and `ZUp` (+Z up, Front from -Y) share the same
    /// canonical yaw/pitch parameterization because [`ViewportCamera3D::basis_vectors`]
    /// maps `(yaw, pitch)` to the corresponding right-handed basis for each up axis.
    #[must_use]
    pub const fn yaw_pitch_for_axis(self, axis: ViewportUpAxis) -> (f32, f32) {
        let _ = axis;
        let top_pitch = 89.0_f32 * core::f32::consts::PI / 180.0;
        match self {
            Self::Front => (0.0, 0.0),
            Self::Back => (core::f32::consts::PI, 0.0),
            Self::Left => (-core::f32::consts::FRAC_PI_2, 0.0),
            Self::Right => (core::f32::consts::FRAC_PI_2, 0.0),
            Self::Top => (0.0, top_pitch),
            Self::Bottom => (0.0, -top_pitch),
        }
    }
}

/// 3D 视口轨道相机参数（用于 3D 模型/材质球预览与网格检视）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportCamera3D {
    /// 水平旋转角（弧度）。
    pub orbit_yaw: f32,
    /// 俯仰角（弧度，受 [`Self::constraints`] 钳制）。
    pub orbit_pitch: f32,
    /// 相机到目标点的距离（受 [`Self::constraints`] 钳制）。
    pub distance: f32,
    /// 观察目标中心点。
    pub target: [f32; 3],
    /// 垂直视场角（弧度）。
    pub fov_y_rad: f32,
    /// 近裁剪面。
    pub near: f32,
    /// 远裁剪面。
    pub far: f32,
    /// 投影模式（透视或正交）。
    pub projection: ProjectionMode,
    /// World up-axis convention (`YUp` by default, or `ZUp`).
    pub up_axis: ViewportUpAxis,
    /// 俯仰角与距离约束。
    pub constraints: ViewportCameraConstraints,
}

impl Default for ViewportCamera3D {
    fn default() -> Self {
        Self {
            orbit_yaw: 0.6,
            orbit_pitch: 0.35,
            distance: 3.5,
            target: [0.0, 0.0, 0.0],
            fov_y_rad: core::f32::consts::FRAC_PI_4,
            near: 0.05,
            far: 1000.0,
            projection: ProjectionMode::default(),
            up_axis: ViewportUpAxis::default(),
            constraints: ViewportCameraConstraints::default(),
        }
    }
}

impl ViewportCamera3D {
    /// 以链式风格绑定自定义约束并立即重钳制俯仰角与距离。
    #[must_use]
    pub fn with_constraints(mut self, c: ViewportCameraConstraints) -> Self {
        self.set_constraints(c);
        self
    }

    /// 更新轨道相机约束（先执行非有限值与倒置区间消毒），并立即重新钳制 `orbit_pitch` 与 `distance`。
    pub fn set_constraints(&mut self, c: ViewportCameraConstraints) {
        self.constraints = c.sanitized();
        self.orbit_pitch = self.constraints.clamp_pitch(self.orbit_pitch);
        self.distance = self.constraints.clamp_distance(self.distance);
    }

    /// 根据鼠标拖拽增量旋转轨道相机（俯仰角按约束钳制）。
    pub fn orbit(&mut self, delta: Vec2, sensitivity: f32) {
        self.orbit_yaw += delta.x * sensitivity;
        self.orbit_pitch = self
            .constraints
            .clamp_pitch(self.orbit_pitch + delta.y * sensitivity);
    }

    /// Sets the world up-axis convention using builder style.
    #[must_use]
    pub const fn with_up_axis(mut self, up_axis: ViewportUpAxis) -> Self {
        self.up_axis = up_axis;
        self
    }

    /// Updates the world up-axis convention in place.
    pub fn set_up_axis(&mut self, up_axis: ViewportUpAxis) {
        self.up_axis = up_axis;
    }

    /// Pans the orbit target along the active camera view-plane right and up vectors.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (right, up, _) = self.basis_vectors();

        let scale = self.distance.max(1e-3);
        let rx = dx * scale;
        let ry = dy * scale;
        self.target[0] += right[0] * rx + up[0] * ry;
        self.target[1] += right[1] * rx + up[1] * ry;
        self.target[2] += right[2] * rx + up[2] * ry;
    }

    /// Adjusts orbit distance by `zoom_factor`, clamped to active constraints.
    pub fn dolly(&mut self, zoom_factor: f32) {
        self.distance = self.constraints.clamp_distance(self.distance * zoom_factor);
    }

    /// Computes the camera eye position in world space respecting `self.up_axis`.
    #[must_use]
    pub fn eye_position(&self) -> [f32; 3] {
        let (_, _, forward) = self.basis_vectors();
        [
            self.target[0] - forward[0] * self.distance,
            self.target[1] - forward[1] * self.distance,
            self.target[2] - forward[2] * self.distance,
        ]
    }

    /// 切换透视/正交投影模式并返回切换后的模式。
    pub fn toggle_projection(&mut self) -> ProjectionMode {
        self.projection = match self.projection {
            ProjectionMode::Perspective => ProjectionMode::Orthographic,
            ProjectionMode::Orthographic => ProjectionMode::Perspective,
        };
        self.projection
    }

    /// 显式设置投影模式。
    pub fn set_projection(&mut self, mode: ProjectionMode) {
        self.projection = mode;
    }

    /// 按包围盒最小/最大角点计算包围球，自动居中目标点并调整观察距离。
    pub fn focus_bounds(&mut self, min: [f32; 3], max: [f32; 3]) {
        let valid = min.iter().all(|v| v.is_finite()) && max.iter().all(|v| v.is_finite());
        if !valid {
            return;
        }
        let lo = [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])];
        let hi = [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])];
        let center = [
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ];
        let dx = hi[0] - lo[0];
        let dy = hi[1] - lo[1];
        let dz = hi[2] - lo[2];
        let radius = 0.5 * (dx * dx + dy * dy + dz * dz).sqrt();
        let safe_radius = if radius.is_finite() && radius > 1e-5 {
            radius
        } else {
            1.0
        };
        let half_fov = (self.fov_y_rad * 0.5).clamp(0.05, 1.5);
        let fit_distance = (safe_radius / half_fov.sin()) * 1.15;
        self.target = center;
        self.distance = self.constraints.clamp_distance(fit_distance);
    }

    /// Snaps the orbit camera immediately to the specified 6-axis view preset.
    pub fn snap_to_preset(&mut self, preset: ViewPreset) {
        let (yaw, pitch) = preset.yaw_pitch_for_axis(self.up_axis);
        self.orbit_yaw = yaw;
        self.orbit_pitch = self.constraints.clamp_pitch(pitch);
    }

    /// Smoothly interpolates toward the specified view preset by factor `t` in `[0.0, 1.0]`.
    pub fn interpolate_preset(&mut self, preset: ViewPreset, t: f32) -> bool {
        let (target_yaw, raw_target_pitch) = preset.yaw_pitch_for_axis(self.up_axis);
        let target_pitch = self.constraints.clamp_pitch(raw_target_pitch);
        let alpha = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            1.0
        };

        let two_pi = core::f32::consts::TAU;
        let mut dyaw = (target_yaw - self.orbit_yaw) % two_pi;
        if dyaw > core::f32::consts::PI {
            dyaw -= two_pi;
        } else if dyaw < -core::f32::consts::PI {
            dyaw += two_pi;
        }
        let dpitch = target_pitch - self.orbit_pitch;

        if dyaw.abs() < 1e-4 && dpitch.abs() < 1e-4 {
            self.orbit_yaw = target_yaw;
            self.orbit_pitch = target_pitch;
            return false;
        }

        self.orbit_yaw += dyaw * alpha;
        self.orbit_pitch = self
            .constraints
            .clamp_pitch(self.orbit_pitch + dpitch * alpha);
        true
    }

    /// Returns the camera's right-handed orthonormal world basis `(right, up, forward)`.
    #[must_use]
    pub fn basis_vectors(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let cp = self.orbit_pitch.cos();
        let sp = self.orbit_pitch.sin();
        let cy = self.orbit_yaw.cos();
        let sy = self.orbit_yaw.sin();
        match self.up_axis {
            ViewportUpAxis::YUp => {
                let right = [cy, 0.0, -sy];
                let up = [-sp * sy, cp, -sp * cy];
                let forward = [-cp * sy, -sp, -cp * cy];
                (right, up, forward)
            }
            ViewportUpAxis::ZUp => {
                let right = [cy, sy, 0.0];
                let up = [-sp * sy, sp * cy, cp];
                let forward = [-cp * sy, cp * cy, -sp];
                (right, up, forward)
            }
        }
    }

    /// 计算列主序右手系视图矩阵（`mat4`）。
    #[must_use]
    pub fn view_matrix(&self) -> [[f32; 4]; 4] {
        let eye = self.eye_position();
        let (s, u, f) = self.basis_vectors();
        [
            [s[0], u[0], -f[0], 0.0],
            [s[1], u[1], -f[1], 0.0],
            [s[2], u[2], -f[2], 0.0],
            [
                -(s[0] * eye[0] + s[1] * eye[1] + s[2] * eye[2]),
                -(u[0] * eye[0] + u[1] * eye[1] + u[2] * eye[2]),
                f[0] * eye[0] + f[1] * eye[1] + f[2] * eye[2],
                1.0,
            ],
        ]
    }

    /// 计算列主序 Vulkan NDC 投影矩阵（支持透视/正交与 Standard/Reverse-Z，Y 轴向下翻转）。
    #[must_use]
    pub fn projection_matrix(&self, aspect: f32, depth_mode: ViewportDepthMode) -> [[f32; 4]; 4] {
        let safe_aspect = if aspect.is_finite() && aspect > 1e-4 {
            aspect
        } else {
            1.0
        };
        let near = if self.near.is_finite() && self.near > 1e-4 {
            self.near
        } else {
            0.05
        };
        let far = if self.far.is_finite() && self.far > near + 1e-2 {
            self.far
        } else {
            near + 1000.0
        };
        let fov = if self.fov_y_rad.is_finite() {
            self.fov_y_rad.clamp(0.05, core::f32::consts::PI - 0.05)
        } else {
            core::f32::consts::FRAC_PI_4
        };
        let half_tan = (fov * 0.5).tan();

        match self.projection {
            ProjectionMode::Perspective => {
                let f = 1.0 / half_tan;
                let (m22, m32) = match depth_mode {
                    ViewportDepthMode::Standard => {
                        (far / (near - far), (near * far) / (near - far))
                    }
                    ViewportDepthMode::ReverseZ => {
                        (near / (far - near), (near * far) / (far - near))
                    }
                };
                [
                    [f / safe_aspect, 0.0, 0.0, 0.0],
                    [0.0, -f, 0.0, 0.0],
                    [0.0, 0.0, m22, -1.0],
                    [0.0, 0.0, m32, 0.0],
                ]
            }
            ProjectionMode::Orthographic => {
                let safe_dist = if self.distance.is_finite() && self.distance > 1e-4 {
                    self.distance
                } else {
                    1.0
                };
                let half_h = (safe_dist * half_tan).max(1e-4);
                let half_w = (half_h * safe_aspect).max(1e-4);
                // Center the orthographic depth range symmetrically around the target plane
                // (`z_view = -distance`) so geometry around the target is never clipped by
                // the near plane regardless of camera distance.
                let half_depth = (far * 0.5).max(safe_dist * 4.0).max(1.0);
                let inv_depth_span = 1.0 / (2.0 * half_depth);
                let (m22, m32) = match depth_mode {
                    ViewportDepthMode::Standard => {
                        (-inv_depth_span, (half_depth - safe_dist) * inv_depth_span)
                    }
                    ViewportDepthMode::ReverseZ => {
                        (inv_depth_span, (half_depth + safe_dist) * inv_depth_span)
                    }
                };
                [
                    [1.0 / half_w, 0.0, 0.0, 0.0],
                    [0.0, -1.0 / half_h, 0.0, 0.0],
                    [0.0, 0.0, m22, 0.0],
                    [0.0, 0.0, m32, 1.0],
                ]
            }
        }
    }

    /// 计算列主序 `projection * view` 联合矩阵。
    #[must_use]
    pub fn view_projection_matrix(
        &self,
        aspect: f32,
        depth_mode: ViewportDepthMode,
    ) -> [[f32; 4]; 4] {
        let p = self.projection_matrix(aspect, depth_mode);
        let v = self.view_matrix();
        let mut out = [[0.0_f32; 4]; 4];
        for col in 0..4 {
            for row in 0..4 {
                out[col][row] = p[0][row] * v[col][0]
                    + p[1][row] * v[col][1]
                    + p[2][row] * v[col][2]
                    + p[3][row] * v[col][3];
            }
        }
        out
    }
}

/// 预设视角平滑插值控制器（按帧步进 `dt_seconds` 驱动 [`ViewportCamera3D`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPresetTransition {
    /// 目标预设视角。
    pub target: ViewPreset,
    /// 指数衰减速率（1/秒，默认 `12.0`）。
    pub speed: f32,
    /// 是否正在过渡中。
    pub active: bool,
}

impl Default for CameraPresetTransition {
    fn default() -> Self {
        Self {
            target: ViewPreset::Front,
            speed: 12.0,
            active: false,
        }
    }
}

impl CameraPresetTransition {
    /// 返回当前是否处于预设视角过渡动画中。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 启动向指定预设视角的平滑过渡。
    pub fn start(&mut self, preset: ViewPreset) {
        self.target = preset;
        self.active = true;
    }

    /// 推进一帧过渡动画；若仍在过渡中返回 `true`，收敛后自动停止并返回 `false`。
    pub fn step(&mut self, camera: &mut ViewportCamera3D, dt_seconds: f32) -> bool {
        if !self.active {
            return false;
        }
        let dt = if dt_seconds.is_finite() && dt_seconds > 0.0 {
            dt_seconds
        } else {
            0.0
        };
        let rate = if self.speed.is_finite() && self.speed > 0.0 {
            self.speed
        } else {
            12.0
        };
        let t = 1.0 - (-rate * dt).exp();
        let still_active = camera.interpolate_preset(self.target, t);
        self.active = still_active;
        still_active
    }
}

/// 将视口渲染分辨率缩放倍率钳制至 `[0.25, 1.0]`（非有限值回退为 `1.0`）。
#[must_use]
pub fn clamp_render_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return MAX_VIEWPORT_RENDER_SCALE;
    }
    scale.clamp(MIN_VIEWPORT_RENDER_SCALE, MAX_VIEWPORT_RENDER_SCALE)
}

/// 按逻辑尺寸、有效 DPI 缩放与渲染分辨率倍率计算离屏物理像素尺寸。
///
/// 当宽、高或有效缩放非正/非有限，或取整后任意一维小于 `1` 像素时返回 `None`。
#[must_use]
pub fn compute_viewport_physical_extent(
    logical_width: f32,
    logical_height: f32,
    effective_scale: f32,
    render_scale: f32,
) -> Option<(u32, u32)> {
    if !logical_width.is_finite()
        || !logical_height.is_finite()
        || !effective_scale.is_finite()
        || logical_width <= 0.0
        || logical_height <= 0.0
        || effective_scale <= 0.0
    {
        return None;
    }
    let scale = effective_scale * clamp_render_scale(render_scale);
    let w = (logical_width * scale).round();
    let h = (logical_height * scale).round();
    if !w.is_finite() || !h.is_finite() || w < 1.0 || h < 1.0 {
        return None;
    }
    if w > u32::MAX as f32 || h > u32::MAX as f32 {
        return None;
    }
    Some((w as u32, h as u32))
}

/// 离屏 3D 视口颜色附件的色彩空间与像素格式契约。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportColorSpace {
    /// 默认路径：sRGB 编码的 `R8G8B8A8_UNORM` 离屏目标。
    ///
    /// 外部引擎在内部完成线性光照与色调映射后，经 `linear_to_srgb` 输出至该附件，
    /// 与主 UI 着色器默认 `flags: 0`（执行 `srgb_to_linear`）及 RGBA8 回读严格闭环。
    #[default]
    SrgbEncodedUnorm8,
    /// 预留扩展路径：线性空间 `R16G16B16A16_SFLOAT` HDR 离屏目标（供二期按需接入）。
    LinearRgba16F,
}

impl ViewportColorSpace {
    /// 返回该色彩空间契约对应的 Vulkan 图像格式。
    #[must_use]
    pub const fn vk_format(self) -> vk::Format {
        match self {
            Self::SrgbEncodedUnorm8 => vk::Format::R8G8B8A8_UNORM,
            Self::LinearRgba16F => vk::Format::R16G16B16A16_SFLOAT,
        }
    }
}

/// 离屏 3D 视口渲染目标的 Dynamic Rendering 托管模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RenderTargetMode {
    /// 默认宿主托管模式：宿主自动执行前置屏障、`cmd_begin_rendering`、调用 `record_pass`、
    /// `cmd_end_rendering` 及后置 `SHADER_READ_ONLY_OPTIMAL` 屏障。
    #[default]
    HostManaged,
    /// 外部渲染图模式（预留）：宿主跳过托管 `cmd_begin_rendering`/`cmd_end_rendering`，
    /// 将处于 `COLOR_ATTACHMENT_OPTIMAL` 布局的解析颜色与深度附件交由外部引擎自行录制多 Pass，
    /// 结束后由宿主统一转换至 `SHADER_READ_ONLY_OPTIMAL` 供 UI 采样。
    ExternalGraph,
}

/// 嵌入 UI 布局矩形中的自定义 3D 视口渲染 Pass 描述符。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRenderPassDesc {
    /// 视口唯一标识。
    pub viewport_id: ViewportId,
    /// 请求的多重采样级别（1x 或 4x MSAA）。
    pub sample_count: ViewportMsaa,
    /// 深度缓冲约定模式（Standard 或 Reverse-Z）。
    pub depth_mode: ViewportDepthMode,
    /// 离屏颜色附件色彩空间契约（默认 `SrgbEncodedUnorm8`）。
    pub color_space: ViewportColorSpace,
    /// 渲染目标 Dynamic Rendering 托管模式（默认 `HostManaged`）。
    pub target_mode: RenderTargetMode,
    /// 离屏颜色附件清屏色（RGBA，支持 `alpha = 0.0` 透明合成）。
    pub clear_color: [f32; 4],
    /// 相对物理分辨率的渲染缩放倍率（钳制至 `[0.25, 1.0]`）。
    pub render_scale: f32,
    /// UI 布局分配的屏幕矩形。
    pub bounds: Rect,
    /// 绑定的外部颜色纹理 Bindless 槽位。
    pub bindless_slot: u32,
    /// 3D 轨道相机参数。
    pub camera: ViewportCamera3D,
    /// 是否显示线框叠加。
    pub wireframe_overlay: bool,
    /// 是否显示世界坐标网格。
    pub show_grid: bool,
}

impl ViewportRenderPassDesc {
    /// 按指定 [`ViewportId`] 构造默认视口渲染 Pass 描述符。
    #[must_use]
    pub fn new(viewport_id: ViewportId) -> Self {
        Self {
            viewport_id,
            sample_count: ViewportMsaa::default(),
            depth_mode: ViewportDepthMode::default(),
            color_space: ViewportColorSpace::default(),
            target_mode: RenderTargetMode::default(),
            clear_color: [0.0, 0.0, 0.0, 1.0],
            render_scale: MAX_VIEWPORT_RENDER_SCALE,
            bounds: Rect::ZERO,
            bindless_slot: 0,
            camera: ViewportCamera3D::default(),
            wireframe_overlay: false,
            show_grid: false,
        }
    }

    /// 返回经过安全钳制后的渲染分辨率缩放倍率。
    #[must_use]
    pub fn clamped_render_scale(&self) -> f32 {
        clamp_render_scale(self.render_scale)
    }
}

/// 暴露给自定义 3D 视口 Pass 生命周期钩子的受控 Vulkan 设备上下文。
///
/// 仅开放创建管线、分配设备显存及加锁一次性命令提交所需的最小安全原语，
/// 严禁裸露图形队列句柄或 Swapchain，确保满足 Vulkan 外部同步契约。
pub struct ViewportDeviceContext<'a> {
    gpu: &'a Gpu,
    /// Vulkan 实例引用。
    pub instance: &'a ash::Instance,
    /// 物理设备句柄。
    pub physical: vk::PhysicalDevice,
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 物理设备属性与限额。
    pub properties: &'a vk::PhysicalDeviceProperties,
    /// 物理设备内存堆与类型属性。
    pub memory_properties: &'a vk::PhysicalDeviceMemoryProperties,
    /// 图形队列族索引。
    pub graphics_queue_family: u32,
    /// 宿主配置的在飞帧数量。
    pub frames_in_flight: usize,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局（`set = 1, binding = 1`）。
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl<'a> ViewportDeviceContext<'a> {
    /// 从内部 [`Gpu`] 与宿主 Bindless 描述符集布局构造受控设备上下文。
    #[must_use]
    pub(crate) fn new(gpu: &'a Gpu, bindless_set_layout: vk::DescriptorSetLayout) -> Self {
        Self {
            gpu,
            instance: &gpu.instance,
            physical: gpu.physical,
            device: &gpu.device,
            properties: &gpu.properties,
            memory_properties: &gpu.memory_properties,
            graphics_queue_family: gpu.families.graphics,
            frames_in_flight: gpu.frames_in_flight() as usize,
            khr_dynamic_rendering: &gpu.khr_dynamic_rendering,
            khr_synchronization2: &gpu.khr_synchronization2,
            bindless_set_layout,
        }
    }

    /// 按 Vulkan `memory_type_bits` 与目标内存类型查找兼容的内存类型索引。
    #[must_use]
    pub fn memory_type_index_for_bits(&self, bits: u32, kind: MemoryKind) -> Option<u32> {
        self.gpu.memory_type_index_for_bits(bits, kind)
    }

    /// 在宿主命令池锁与图形队列互斥锁保护下执行一次性命令录制、提交与同步等待。
    ///
    /// # Errors
    /// 透传闭包错误或底层 Vulkan 提交错误。
    pub fn with_single_time_cmd<R>(
        &self,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer) -> Result<R, GpuError>,
    ) -> Result<R, GpuError> {
        self.gpu
            .with_single_time(|cmd| record(&self.gpu.device, cmd))
    }
}

impl core::fmt::Debug for ViewportDeviceContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportDeviceContext")
            .field("physical", &self.physical)
            .field("graphics_queue_family", &self.graphics_queue_family)
            .field("frames_in_flight", &self.frames_in_flight)
            .field("bindless_set_layout", &self.bindless_set_layout)
            .finish_non_exhaustive()
    }
}

/// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportFrameInfo {
    /// 单调递增的渲染帧序号（从 `0` 开始）。
    pub frame_index: u64,
    /// 当前在飞帧环形槽位索引（`0..frames_in_flight`）。
    pub frame_slot: usize,
    /// 最近一次已知已完成 GPU 执行的帧代次（驱动外部延迟销毁队列与 Per-Frame Ring）。
    pub completed_generation: u64,
    /// 宿主只读 Bindless 描述符集（绑定 `set = 1, binding = 1` 的 `u_atlas_rgba` 纹理数组）。
    pub bindless_set: vk::DescriptorSet,
}

/// 自定义 3D 视口前置阶段（`pre_render`）录制上下文。
///
/// 该阶段在宿主开启主离屏 Dynamic Rendering Pass 之前执行，命令缓冲区处于 Pass 之外，
/// 允许外部渲染器录制 Shadow Map Pass、Compute 调度、环境预滤波与自定义 `cmd_pipeline_barrier2`。
pub struct ViewportPrePassContext<'a> {
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 当前正在录制的图形命令缓冲区（处于 Dynamic Rendering Pass 之外）。
    pub cmd: vk::CommandBuffer,
    /// 当前离屏渲染目标物理像素尺寸 `(width, height)`。
    pub extent: (u32, u32),
    /// 宿主离屏颜色附件格式。
    pub color_format: vk::Format,
    /// 宿主离屏深度附件格式（`D32_SFLOAT`）。
    pub depth_format: vk::Format,
    /// 实际生效的采样数（若硬件不支持 4x 则已回退至 1x）。
    pub sample_count: ViewportMsaa,
    /// 本帧同步的视口渲染 Pass 描述符。
    pub desc: &'a ViewportRenderPassDesc,
    /// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
    pub frame: ViewportFrameInfo,
    /// 宿主离屏 1x 解析颜色图像句柄。
    pub resolve_image: vk::Image,
    /// 宿主离屏 1x 解析颜色图像视图句柄。
    pub resolve_view: vk::ImageView,
    /// 宿主离屏深度图像句柄。
    pub depth_image: vk::Image,
    /// 宿主离屏深度图像视图句柄。
    pub depth_view: vk::ImageView,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局。
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl core::fmt::Debug for ViewportPrePassContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPrePassContext")
            .field("cmd", &self.cmd)
            .field("extent", &self.extent)
            .field("color_format", &self.color_format)
            .field("depth_format", &self.depth_format)
            .field("sample_count", &self.sample_count)
            .field("desc", &self.desc)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

/// 自定义 3D 视口 Pass 录制阶段的 Vulkan 上下文参数。
pub struct ViewportPassContext<'a> {
    /// Vulkan 逻辑设备引用。
    pub device: &'a ash::Device,
    /// 当前正在录制的图形命令缓冲区（`HostManaged` 模式下已处于 Dynamic Rendering Pass 内）。
    pub cmd: vk::CommandBuffer,
    /// 当前离屏渲染目标物理像素尺寸 `(width, height)`。
    pub extent: (u32, u32),
    /// 颜色附件格式（`R8G8B8A8_UNORM`）。
    pub color_format: vk::Format,
    /// 深度附件格式（`D32_SFLOAT`）。
    pub depth_format: vk::Format,
    /// 实际生效的采样数（若硬件不支持 4x 则已回退至 1x）。
    pub sample_count: ViewportMsaa,
    /// 本帧同步的视口渲染 Pass 描述符。
    pub desc: &'a ViewportRenderPassDesc,
    /// 当前帧同步代次与宿主只读 Bindless 描述符集视图。
    pub frame: ViewportFrameInfo,
    /// 宿主离屏 1x 解析颜色图像句柄。
    pub resolve_image: vk::Image,
    /// 宿主离屏 1x 解析颜色图像视图句柄。
    pub resolve_view: vk::ImageView,
    /// 可选 4x MSAA 颜色附件图像句柄（仅 `ViewportMsaa::X4` 时有效）。
    pub msaa_color_image: Option<vk::Image>,
    /// 可选 4x MSAA 颜色附件图像视图句柄（仅 `ViewportMsaa::X4` 时有效）。
    pub msaa_color_view: Option<vk::ImageView>,
    /// 宿主离屏深度图像句柄。
    pub depth_image: vk::Image,
    /// 宿主离屏深度图像视图句柄。
    pub depth_view: vk::ImageView,
    /// 动态渲染函数表（`vkCmdBeginRendering` / `vkCmdEndRendering`）。
    pub khr_dynamic_rendering: &'a ash::khr::dynamic_rendering::Device,
    /// Synchronization2 函数表（`vkCmdPipelineBarrier2`）。
    pub khr_synchronization2: &'a ash::khr::synchronization2::Device,
    /// 宿主只读 Bindless 描述符集布局。
    pub bindless_set_layout: vk::DescriptorSetLayout,
}

impl core::fmt::Debug for ViewportPassContext<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ViewportPassContext")
            .field("cmd", &self.cmd)
            .field("extent", &self.extent)
            .field("color_format", &self.color_format)
            .field("depth_format", &self.depth_format)
            .field("sample_count", &self.sample_count)
            .field("desc", &self.desc)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

/// 嵌入 `unbound-ui` 帧管线的自定义离屏 3D 视口渲染钩子。
pub trait CustomViewportPass: Send + Sync + core::fmt::Debug {
    /// 返回视口唯一标识。
    fn viewport_id(&self) -> ViewportId;

    /// 返回宿主注入的可选调试标签（用于 DevTools VRAM 盘点命名）。
    fn debug_label(&self) -> Option<&str> {
        None
    }

    /// 返回初始或默认渲染 Pass 描述符。
    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        ViewportRenderPassDesc::new(self.viewport_id())
    }

    /// Pass 挂载至渲染器时触发，用于借助受控设备上下文创建管线与上传初始 GPU 资源。
    ///
    /// # Errors
    /// 当外部渲染器初始化 GPU 资源失败时返回 [`GpuError`]。
    fn on_attach(&mut self, _dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
        Ok(())
    }

    /// Pass 注销、替换、渲染器销毁或设备重建前确定性触发，用于释放外部持有的 Vulkan 资源。
    fn on_detach(&mut self, _dev: &ViewportDeviceContext<'_>) {}

    /// 上报外部渲染器当前占用的 GPU 显存总字节数（将汇总至宿主 VRAM 盘点）。
    fn vram_bytes(&self) -> u64 {
        0
    }

    /// 在宿主开启主离屏 Dynamic Rendering Pass 之前录制前置 Pass、Compute 调度或管线屏障。
    fn pre_render(&mut self, _ctx: &ViewportPrePassContext<'_>) {}

    /// 在离屏 3D 渲染阶段录制自定义绘制命令。
    ///
    /// * 当 `ctx.desc.target_mode` 为 [`RenderTargetMode::HostManaged`] 时，命令缓冲区已处于
    ///   宿主开启的 Dynamic Rendering Pass 内；
    /// * 当 `ctx.desc.target_mode` 为 [`RenderTargetMode::ExternalGraph`] 时，命令缓冲区处于
    ///   Pass 之外，由外部引擎自行起止 Dynamic Rendering 并将结果写入 `ctx.resolve_image`
    ///   （结束时保持 `COLOR_ATTACHMENT_OPTIMAL` 布局，由宿主统一转入 `SHADER_READ_ONLY_OPTIMAL`）。
    fn record_pass(&mut self, ctx: &ViewportPassContext<'_>);
}

/// 离屏 3D 视口颜色目标的 CPU RGBA8 像素回读结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewportReadback {
    /// 图像宽度（像素）。
    pub width: u32,
    /// 图像高度（像素）。
    pub height: u32,
    /// 单行字节步长（紧凑排列为 `width * 4`）。
    pub stride: u32,
    /// 紧凑排列的 RGBA8 像素字节数组。
    pub rgba8: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_id_msaa_and_depth_mode_helpers_match_contract() {
        let id = ViewportId::new(42);
        assert_eq!(id.raw(), 42);
        assert_eq!(ViewportId::default().raw(), 0);
        assert!(ViewportId::new(1) < ViewportId::new(2));

        assert_eq!(ViewportMsaa::default(), ViewportMsaa::X1);
        assert_eq!(
            ViewportMsaa::X1.vk_sample_count(),
            vk::SampleCountFlags::TYPE_1
        );
        assert_eq!(
            ViewportMsaa::X4.vk_sample_count(),
            vk::SampleCountFlags::TYPE_4
        );

        assert_eq!(ViewportDepthMode::default(), ViewportDepthMode::Standard);
        assert_eq!(ViewportDepthMode::Standard.clear_depth(), 1.0);
        assert_eq!(ViewportDepthMode::ReverseZ.clear_depth(), 0.0);

        assert_eq!(
            ViewportColorSpace::default(),
            ViewportColorSpace::SrgbEncodedUnorm8
        );
        assert_eq!(
            ViewportColorSpace::SrgbEncodedUnorm8.vk_format(),
            vk::Format::R8G8B8A8_UNORM
        );
        assert_eq!(
            ViewportColorSpace::LinearRgba16F.vk_format(),
            vk::Format::R16G16B16A16_SFLOAT
        );
        assert_eq!(RenderTargetMode::default(), RenderTargetMode::HostManaged);

        let desc = ViewportRenderPassDesc::new(id);
        assert_eq!(desc.color_space, ViewportColorSpace::SrgbEncodedUnorm8);
        assert_eq!(desc.target_mode, RenderTargetMode::HostManaged);
    }

    #[test]
    fn camera_orbit_dolly_and_custom_constraints_clamp_properly() {
        let mut cam = ViewportCamera3D::default();
        let default_limit = 89.0_f32.to_radians();
        cam.orbit(Vec2::new(1.5, 1000.0), 0.1);
        assert!((cam.orbit_pitch - default_limit).abs() < 1e-5);
        cam.orbit(Vec2::new(0.0, -2000.0), 0.1);
        assert!((cam.orbit_pitch + default_limit).abs() < 1e-5);

        cam.dolly(1e-9);
        assert!((cam.distance - 0.01).abs() < 1e-6);
        cam.dolly(1e12);
        assert!((cam.distance - 100_000.0).abs() < 1e-3);

        // 自定义约束必须立即重钳制当前俯仰与距离。
        let custom = ViewportCameraConstraints {
            min_pitch_rad: -0.5,
            max_pitch_rad: 0.4,
            min_distance: 2.0,
            max_distance: 10.0,
        };
        let clamped = cam.with_constraints(custom);
        assert!((clamped.orbit_pitch - (-0.5)).abs() < 1e-6);
        assert!((clamped.distance - 10.0).abs() < 1e-6);

        let mut cam2 = clamped;
        cam2.set_constraints(ViewportCameraConstraints {
            min_pitch_rad: 0.1,
            max_pitch_rad: 0.3,
            min_distance: 3.0,
            max_distance: 5.0,
        });
        assert!((cam2.orbit_pitch - 0.1).abs() < 1e-6);
        assert!((cam2.distance - 5.0).abs() < 1e-6);
    }

    #[test]
    fn camera_pan_moves_target_along_view_plane_basis() {
        // yaw = 0, pitch = 0 时相机在 +Z 看向原点：right = +X，up = +Y。
        let mut cam = ViewportCamera3D {
            orbit_yaw: 0.0,
            orbit_pitch: 0.0,
            distance: 4.0,
            target: [0.0, 0.0, 0.0],
            ..ViewportCamera3D::default()
        };
        cam.pan(0.5, -0.25);
        assert!((cam.target[0] - 2.0).abs() < 1e-5);
        assert!((cam.target[1] - (-1.0)).abs() < 1e-5);
        assert!(cam.target[2].abs() < 1e-5);

        // 旋转 90°（yaw = pi/2）时，相机在 +X 看向原点：right = -Z，up = +Y。
        let mut cam_rot = ViewportCamera3D {
            orbit_yaw: core::f32::consts::FRAC_PI_2,
            orbit_pitch: 0.0,
            distance: 2.0,
            target: [1.0, 2.0, 3.0],
            ..ViewportCamera3D::default()
        };
        cam_rot.pan(1.0, 0.5);
        assert!((cam_rot.target[0] - 1.0).abs() < 1e-5);
        assert!((cam_rot.target[1] - 3.0).abs() < 1e-5);
        assert!((cam_rot.target[2] - 1.0).abs() < 1e-5);

        let eye = cam_rot.eye_position();
        assert!(eye.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn constraints_for_bounding_radius_handles_valid_and_invalid_inputs() {
        let c = ViewportCameraConstraints::for_bounding_radius(5.0, 0.5, 10.0);
        assert!((c.min_distance - 2.5).abs() < 1e-5);
        assert!((c.max_distance - 50.0).abs() < 1e-5);

        // 非法或倒置倍率安全回退。
        let fallback = ViewportCameraConstraints::for_bounding_radius(f32::NAN, -1.0, 0.0);
        assert!(fallback.min_distance.is_finite() && fallback.min_distance > 0.0);
        assert!(fallback.max_distance >= fallback.min_distance);

        // `NaN`、无穷大与倒置约束在 `sanitized` / `set_constraints` / `orbit` / `dolly` 下不得 panic。
        let broken = ViewportCameraConstraints {
            min_pitch_rad: f32::NAN,
            max_pitch_rad: f32::INFINITY,
            min_distance: -5.0,
            max_distance: f32::NAN,
        };
        let sanitized = broken.sanitized();
        assert!(sanitized.min_pitch_rad.is_finite() && sanitized.max_pitch_rad.is_finite());
        assert!(sanitized.min_pitch_rad <= sanitized.max_pitch_rad);
        assert!(sanitized.min_distance.is_finite() && sanitized.min_distance > 0.0);
        assert!(
            sanitized.max_distance.is_finite() && sanitized.max_distance >= sanitized.min_distance
        );

        let mut cam = ViewportCamera3D::default().with_constraints(broken);
        cam.constraints = ViewportCameraConstraints {
            min_pitch_rad: 0.8,
            max_pitch_rad: -0.4,
            min_distance: 10.0,
            max_distance: 2.0,
        };
        cam.orbit(Vec2::new(1.0, f32::NAN), 0.1);
        cam.dolly(f32::NAN);
        assert!(cam.orbit_pitch.is_finite());
        assert!(cam.distance.is_finite() && cam.distance >= 2.0 && cam.distance <= 10.0);
    }

    #[test]
    fn clamp_render_scale_and_physical_extent_handle_edge_cases() {
        assert_eq!(clamp_render_scale(f32::NAN), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(f32::INFINITY), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(
            clamp_render_scale(f32::NEG_INFINITY),
            MAX_VIEWPORT_RENDER_SCALE
        );
        assert_eq!(clamp_render_scale(0.1), MIN_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(2.5), MAX_VIEWPORT_RENDER_SCALE);
        assert_eq!(clamp_render_scale(0.5), 0.5);

        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 2.0, 0.5),
            Some((100, 50))
        );
        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 1.5, f32::NAN),
            Some((150, 75))
        );
        assert_eq!(compute_viewport_physical_extent(0.0, 50.0, 1.0, 1.0), None);
        assert_eq!(
            compute_viewport_physical_extent(100.0, -10.0, 1.0, 1.0),
            None
        );
        assert_eq!(
            compute_viewport_physical_extent(100.0, 50.0, 0.0, 1.0),
            None
        );
        assert_eq!(
            compute_viewport_physical_extent(f32::NAN, 50.0, 1.0, 1.0),
            None
        );
        assert_eq!(compute_viewport_physical_extent(0.2, 50.0, 1.0, 0.25), None);

        let mut desc = ViewportRenderPassDesc::new(ViewportId::new(7));
        desc.render_scale = 0.1;
        assert_eq!(desc.clamped_render_scale(), MIN_VIEWPORT_RENDER_SCALE);
    }

    #[test]
    fn camera_projection_focus_bounds_and_preset_transition_work() {
        let mut cam = ViewportCamera3D::default();
        assert_eq!(cam.projection, ProjectionMode::Perspective);
        assert_eq!(cam.toggle_projection(), ProjectionMode::Orthographic);
        assert_eq!(cam.toggle_projection(), ProjectionMode::Perspective);

        cam.focus_bounds([-2.0, -2.0, -2.0], [4.0, 4.0, 4.0]);
        assert!((cam.target[0] - 1.0).abs() < 1e-5);
        assert!((cam.target[1] - 1.0).abs() < 1e-5);
        assert!((cam.target[2] - 1.0).abs() < 1e-5);
        assert!(cam.distance > 5.0);

        let mut transition = CameraPresetTransition::default();
        transition.start(ViewPreset::Right);
        assert!(transition.active);
        for _ in 0..120 {
            if !transition.step(&mut cam, 1.0 / 60.0) {
                break;
            }
        }
        assert!(!transition.active);
        let (right_yaw, right_pitch) = ViewPreset::Right.yaw_pitch();
        assert!((cam.orbit_yaw - right_yaw).abs() < 1e-3);
        assert!((cam.orbit_pitch - right_pitch).abs() < 1e-3);

        // 验证透视与正交矩阵在 Standard / Reverse-Z 下均输出有限值。
        for mode in [ProjectionMode::Perspective, ProjectionMode::Orthographic] {
            cam.set_projection(mode);
            for depth in [ViewportDepthMode::Standard, ViewportDepthMode::ReverseZ] {
                let vp = cam.view_projection_matrix(16.0 / 9.0, depth);
                assert!(vp.iter().flatten().all(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn z_up_camera_basis_presets_and_pan_are_right_handed_and_consistent() {
        let mut cam = ViewportCamera3D {
            orbit_yaw: 0.0,
            orbit_pitch: 0.0,
            distance: 4.0,
            target: [0.0, 0.0, 0.0],
            up_axis: ViewportUpAxis::ZUp,
            ..ViewportCamera3D::default()
        };

        // Front in ZUp looks from -Y toward +Y with +X right and +Z up.
        let (r, u, f) = cam.basis_vectors();
        assert!((r[0] - 1.0).abs() < 1e-5 && r[1].abs() < 1e-5 && r[2].abs() < 1e-5);
        assert!(u[0].abs() < 1e-5 && u[1].abs() < 1e-5 && (u[2] - 1.0).abs() < 1e-5);
        assert!(f[0].abs() < 1e-5 && (f[1] - 1.0).abs() < 1e-5 && f[2].abs() < 1e-5);

        let eye = cam.eye_position();
        assert!(eye[0].abs() < 1e-5 && (eye[1] + 4.0).abs() < 1e-5 && eye[2].abs() < 1e-5);

        // Pan moves along +X (right) and +Z (up) in ZUp Front view.
        cam.pan(0.5, 0.25);
        assert!((cam.target[0] - 2.0).abs() < 1e-5);
        assert!(cam.target[1].abs() < 1e-5);
        assert!((cam.target[2] - 1.0).abs() < 1e-5);

        // Top preset in ZUp places eye above +Z looking down -Z.
        cam.target = [0.0, 0.0, 0.0];
        cam.snap_to_preset(ViewPreset::Top);
        let top_eye = cam.eye_position();
        assert!(top_eye[2] > 3.9);

        // Right preset in ZUp places eye at +X looking toward -X.
        cam.snap_to_preset(ViewPreset::Right);
        let right_eye = cam.eye_position();
        assert!((right_eye[0] - 4.0).abs() < 1e-5 && right_eye[1].abs() < 1e-5);
    }

    #[test]
    fn orthographic_projection_matches_perspective_scale_at_target_and_avoids_near_clip() {
        let mut cam = ViewportCamera3D {
            orbit_yaw: 0.0,
            orbit_pitch: 0.0,
            distance: 2.0,
            target: [0.0, 0.0, 0.0],
            fov_y_rad: core::f32::consts::FRAC_PI_4,
            near: 0.05,
            far: 100.0,
            projection: ProjectionMode::Perspective,
            up_axis: ViewportUpAxis::YUp,
            ..ViewportCamera3D::default()
        };

        let project_point = |vp: [[f32; 4]; 4], pt: [f32; 3]| -> [f32; 3] {
            let x = vp[0][0] * pt[0] + vp[1][0] * pt[1] + vp[2][0] * pt[2] + vp[3][0];
            let y = vp[0][1] * pt[0] + vp[1][1] * pt[1] + vp[2][1] * pt[2] + vp[3][1];
            let z = vp[0][2] * pt[0] + vp[1][2] * pt[1] + vp[2][2] * pt[2] + vp[3][2];
            let w = vp[0][3] * pt[0] + vp[1][3] * pt[1] + vp[2][3] * pt[2] + vp[3][3];
            [x / w, y / w, z / w]
        };

        let target_offset_pt = [0.5, 0.5, 0.0];
        let vp_persp = cam.view_projection_matrix(1.0, ViewportDepthMode::Standard);
        let ndc_persp = project_point(vp_persp, target_offset_pt);

        cam.set_projection(ProjectionMode::Orthographic);
        for depth_mode in [ViewportDepthMode::Standard, ViewportDepthMode::ReverseZ] {
            let vp_ortho = cam.view_projection_matrix(1.0, depth_mode);
            let ndc_ortho = project_point(vp_ortho, target_offset_pt);
            // X and Y NDC at the target plane must match perspective 1:1.
            assert!((ndc_ortho[0] - ndc_persp[0]).abs() < 1e-5);
            assert!((ndc_ortho[1] - ndc_persp[1]).abs() < 1e-5);
            // Target plane sits at the center of the symmetric depth range (z_ndc == 0.5).
            assert!((ndc_ortho[2] - 0.5).abs() < 1e-5);

            // A point behind the eye (z = +5.0 when eye is at z = +2.0) must still stay inside [0, 1].
            let behind_eye_ndc = project_point(vp_ortho, [0.0, 0.0, 5.0]);
            assert!(
                behind_eye_ndc[2] > 0.0 && behind_eye_ndc[2] < 1.0,
                "ortho geometry behind eye must not clip: z_ndc = {}",
                behind_eye_ndc[2]
            );
        }
    }
}
