//! 爆炸视图 3D 轨道相机模型与按层双通道射线求交器。
//!
//! 本模块在逻辑像素空间内定义爆炸视图的 3D 轨道相机（[`ExplodedCamera`]）、
//! 透视/正交 Reverse-Z 投影与射线逆投影，以及与渲染侧共用压实层表和可见层范围的
//! [`ExplodedRaycastResolver`]，为宿主活态事件路由与检查器 3D 悬停/拾取提供单一真相源。

#![forbid(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use unbound_math::{Rect, Vec2};

use crate::hit::{DEBUG_LAYER, HitLayer, HitRegion};

/// 透视模式垂直视场角（单位：度），抑制文字与 1px 描边透视拉伸畸变。
pub const EXPLODED_FOV_Y_DEG: f32 = 35.0;

/// 俯仰角下限（单位：度），防止万向节死锁。
pub const EXPLODED_PITCH_MIN_DEG: f32 = -85.0;

/// 俯仰角上限（单位：度），防止万向节死锁。
pub const EXPLODED_PITCH_MAX_DEG: f32 = 85.0;

/// 缩放倍率下限。
pub const EXPLODED_ZOOM_MIN: f32 = 0.25;

/// 缩放倍率上限。
pub const EXPLODED_ZOOM_MAX: f32 = 4.0;

/// 滚轮每格指数缩放步进倍率。
pub const EXPLODED_ZOOM_STEP: f32 = 1.12;

/// 平移偏移相对宿主内容区逻辑尺寸的钳制倍率（`±1.5x`）。
pub const EXPLODED_PAN_LIMIT_FACTOR: f32 = 1.5;

/// 层间距下限（逻辑像素，`0.0` 时平铺回单平面）。
pub const EXPLODED_Z_SPACING_MIN: f32 = 0.0;

/// 层间距上限（逻辑像素）。
pub const EXPLODED_Z_SPACING_MAX: f32 = 96.0;

/// 初次进入或复位时的自适应层间距上限（逻辑像素）。
pub const EXPLODED_Z_SPACING_DEFAULT_MAX: f32 = 24.0;

/// 初次进入或复位时的最大初始总层叠高度（逻辑像素）。
pub const EXPLODED_MAX_INITIAL_STACK_PX: f32 = 640.0;

/// 掠射角奇异保护阈值：`|ray_dir.z| < 1e-3` 视为近侧面死区。
pub const EXPLODED_GRAZING_Z_EPSILON: f32 = 1e-3;

/// 单平面锁面拖拽的视口外扩缓冲带倍率（`±2x`）。
pub const EXPLODED_LOCKED_PLANE_BUFFER_FACTOR: f32 = 2.0;

/// 轻量 3D 向量（逻辑像素空间，X 向右、Y 向下、+Z 朝向观察者）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    /// 零向量。
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// 构造三维向量。
    #[inline]
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// 转换为 `[f32; 3]` 数组。
    #[inline]
    #[must_use]
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    /// 从 `[f32; 3]` 数组构造。
    #[inline]
    #[must_use]
    pub const fn from_array(v: [f32; 3]) -> Self {
        Self {
            x: v[0],
            y: v[1],
            z: v[2],
        }
    }

    /// 是否全部分量均为有限浮点数。
    #[inline]
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// 向量点积。
    #[inline]
    #[must_use]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    /// 向量叉积。
    #[inline]
    #[must_use]
    pub fn cross(self, rhs: Self) -> Self {
        Self {
            x: self.y * rhs.z - self.z * rhs.y,
            y: self.z * rhs.x - self.x * rhs.z,
            z: self.x * rhs.y - self.y * rhs.x,
        }
    }

    /// 向量长度。
    #[inline]
    #[must_use]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// 单位化；退化零向量或非有限值时返回零向量。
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

    /// 标量缩放。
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

/// 爆炸视图投影模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplodedProjection {
    /// 透视投影（默认，`fov_y = 35°`）。
    #[default]
    Perspective,
    /// 正交投影（按等效视距零画面跳变切换）。
    Orthographic,
}

/// 爆炸视图高频预设视角。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplodedCameraPreset {
    /// 默认等轴测视角（`yaw = 32°`, `pitch = 24°`）。
    Iso,
    /// 正俯视视角（`yaw = 0°`, `pitch = 0°`）。
    Top,
    /// 近侧视视角（`yaw = 75°`, `pitch = 0°`，主动避开 `90°` 掠射死区）。
    Side,
}

impl ExplodedCameraPreset {
    /// 返回预设对应的 `(yaw_deg, pitch_deg)`。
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

/// 宿主内容区逻辑空间内的 3D 射线。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedRay {
    /// 射线起点（宿主内容区逻辑像素坐标）。
    pub origin: Vec3,
    /// 单位方向向量（由相机指向场景）。
    pub dir: Vec3,
}

impl ExplodedRay {
    /// 判断射线是否处于掠射角奇异死区（`|dir.z| < 1e-3`）。
    #[inline]
    #[must_use]
    pub fn is_grazing(&self) -> bool {
        !self.dir.z.is_finite() || self.dir.z.abs() < EXPLODED_GRAZING_Z_EPSILON
    }

    /// 判断射线是否从背面（`-Z` 朝 `+Z`）观察图层堆叠。
    #[inline]
    #[must_use]
    pub fn is_back_facing(&self) -> bool {
        self.dir.z > 0.0
    }

    /// 计算射线与水平 Z 平面 `z = plane_z` 的交点。
    ///
    /// 强制校验 `|dir.z| >= 1e-3 && t > 0.0`，排除掠射平行射线与相机背后交点。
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

/// 逻辑像素空间 3D 轨道相机状态。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExplodedCamera {
    /// 偏航角（度），支持 `360°` 自由绕转，归一至 `[0.0, 360.0)`。
    pub yaw_deg: f32,
    /// 俯仰角（度），钳制于 `[-85.0, +85.0]`。
    pub pitch_deg: f32,
    /// 缩放倍率，钳制于 `[0.25, 4.0]`。
    pub zoom: f32,
    /// 相对宿主内容区中心的逻辑像素平移量（按视口尺寸 `±1.5x` 钳制）。
    pub pan_offset: Vec2,
    /// 轨道锚点 Z 高度（逻辑像素，默认 `0.0`）。
    pub target_z: f32,
    /// 相邻逻辑层的 Z 间距（逻辑像素，钳制于 `[0.0, 96.0]`）。
    pub z_spacing: f32,
    /// 透视模式垂直视场角（度，默认 `35.0`）。
    pub fov_y_deg: f32,
    /// 投影模式（透视 / 正交）。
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
    /// 按 `#1537` / `#1539` 公式计算初始自适应 `z_spacing`：`min(24.0, 640.0 / max(layer_count, 1))`。
    #[inline]
    #[must_use]
    pub fn adaptive_z_spacing(layer_count: usize) -> f32 {
        let count = layer_count.max(1) as f32;
        (EXPLODED_MAX_INITIAL_STACK_PX / count)
            .min(EXPLODED_Z_SPACING_DEFAULT_MAX)
            .clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX)
    }

    /// 切换至指定预设视角。
    pub fn apply_preset(&mut self, preset: ExplodedCameraPreset) {
        let (yaw_deg, pitch_deg) = preset.yaw_pitch_deg();
        self.yaw_deg = wrap_yaw_deg(yaw_deg);
        self.pitch_deg = clamp_pitch_deg(pitch_deg);
    }

    /// 一键复位至 `Iso` 视角、`zoom = 1.0`、`pan = (0, 0)` 并按层数重算自适应 `z_spacing`。
    pub fn reset(&mut self, layer_count: usize) {
        self.apply_preset(ExplodedCameraPreset::Iso);
        self.zoom = 1.0;
        self.pan_offset = Vec2::ZERO;
        self.target_z = 0.0;
        self.z_spacing = Self::adaptive_z_spacing(layer_count);
    }

    /// 闭式视口自适应：将 `target_z` 锚定到堆叠中点 `0.5 * max_z`，按当前 `yaw`/`pitch`
    /// 投影 `[0..W] × [0..H] × [0..max_z]` 8 个包围盒顶点，反算使全量顶点落入扣除上下 HUD
    /// 与边距后安全区内的缩放系数并应用（钳制于 `[0.25, 1.0]`）。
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

        // 将扣除上下 HUD 与边距后的安全区边界映射到 Vulkan NDC（Y 向下）。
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

                            // 确保顶点位于近平面（near = 1.0）前方。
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
                    // 预留极小浮点余量，避免边界顶点因舍入误差略微越出安全区。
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

    /// 增量轨道旋转（Yaw `360°` 自由绕转，Pitch 钳制在 `[-85°, +85°]`）。
    pub fn orbit_by(&mut self, delta_yaw_deg: f32, delta_pitch_deg: f32) {
        if delta_yaw_deg.is_finite() {
            self.yaw_deg = wrap_yaw_deg(self.yaw_deg + delta_yaw_deg);
        }
        if delta_pitch_deg.is_finite() {
            self.pitch_deg = clamp_pitch_deg(self.pitch_deg + delta_pitch_deg);
        }
    }

    /// 按滚轮格数执行指数缩放（每格 `1.12x`，钳制于 `[0.25, 4.0]`）。
    pub fn zoom_by_steps(&mut self, wheel_steps: f32) {
        if !wheel_steps.is_finite() {
            return;
        }
        let next = self.zoom * EXPLODED_ZOOM_STEP.powf(wheel_steps);
        self.set_zoom(next);
    }

    /// 设置缩放倍率（钳制于 `[0.25, 4.0]`）。
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(EXPLODED_ZOOM_MIN, EXPLODED_ZOOM_MAX);
        }
    }

    /// 在宿主内容区逻辑坐标下平移，并钳制在宿主尺寸 `±1.5x` 范围内。
    pub fn pan_by(&mut self, delta: Vec2, host_content_size: Vec2) {
        if delta.is_finite() {
            self.pan_offset += delta;
        }
        self.clamp_pan(host_content_size);
    }

    /// 将当前 `pan_offset` 钳制在宿主内容区逻辑尺寸 `±1.5x` 范围内。
    pub fn clamp_pan(&mut self, host_content_size: Vec2) {
        self.pan_offset = clamp_pan_offset(self.pan_offset, host_content_size);
    }

    /// 设置层间距（逻辑像素，钳制于 `[0.0, 96.0]`）。
    pub fn set_z_spacing(&mut self, spacing: f32) {
        if spacing.is_finite() {
            self.z_spacing = spacing.clamp(EXPLODED_Z_SPACING_MIN, EXPLODED_Z_SPACING_MAX);
        }
    }

    /// 切换投影模式（透视 / 正交）。
    pub fn set_projection(&mut self, projection: ExplodedProjection) {
        self.projection = projection;
    }

    /// 在透视与正交投影间切换。
    pub fn toggle_projection(&mut self) {
        self.projection = match self.projection {
            ExplodedProjection::Perspective => ExplodedProjection::Orthographic,
            ExplodedProjection::Orthographic => ExplodedProjection::Perspective,
        };
    }

    /// 返回逻辑空间轨道锚点（默认对齐 `host_content_size * 0.5 + clamped_pan`）。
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

    /// 计算当前等效视距 `cam_dist`，使 `zoom = 1.0` 时目标平面与 2D 视口 1:1 像素对齐。
    #[must_use]
    pub fn camera_distance(&self, host_content_size: Vec2) -> f32 {
        let size = sanitize_size(host_content_size);
        let half_h = (size.y * 0.5).max(1.0);
        let tan_half_fov = self.tan_half_fov();
        let zoom = self.sanitized_zoom();
        (half_h / tan_half_fov) / zoom
    }

    /// 计算正交投影半高 `cam_dist * tan(fov_y / 2)`，保证与透视模式在目标平面零画面跳变。
    #[must_use]
    pub fn ortho_half_height(&self, host_content_size: Vec2) -> f32 {
        self.camera_distance(host_content_size) * self.tan_half_fov()
    }

    /// 返回相机正交基 `(right, down, forward)`（`forward` 由相机指向轨道锚点）。
    #[must_use]
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let yaw = wrap_yaw_deg(self.yaw_deg).to_radians();
        let pitch = clamp_pitch_deg(self.pitch_deg).to_radians();
        let (sin_yaw, cos_yaw) = yaw.sin_cos();
        let (sin_pitch, cos_pitch) = pitch.sin_cos();

        // 相机相对锚点的单位偏移方向：yaw=0, pitch=0 时位于 +Z 侧看向 -Z。
        let offset_dir =
            Vec3::new(cos_pitch * sin_yaw, -sin_pitch, cos_pitch * cos_yaw).normalize();
        let forward = -offset_dir;
        let world_down = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_down).normalize();
        let down = right.cross(forward).normalize();
        (right, down, forward)
    }

    /// 返回相机在宿主内容区逻辑空间中的 3D 位置。
    #[must_use]
    pub fn position(&self, host_content_size: Vec2) -> Vec3 {
        let target = self.target(host_content_size);
        let (_, _, forward) = self.basis();
        let dist = self.camera_distance(host_content_size);
        target - forward.scale(dist)
    }

    /// 当前是否处于背面观察视角（相机位于 `-Z` 侧看向 `+Z`，此时低层更近）。
    #[inline]
    #[must_use]
    pub fn is_back_view(&self) -> bool {
        self.basis().2.z > 0.0
    }

    /// 当前相机主视轴是否处于近侧面掠射死区（`|forward.z| < 1e-3`）。
    #[inline]
    #[must_use]
    pub fn is_grazing_view(&self) -> bool {
        self.basis().2.z.abs() < EXPLODED_GRAZING_Z_EPSILON
    }

    /// 构造列主序 Reverse-Z `view_proj` 矩阵（匹配 Vulkan NDC：`x, y ∈ [-1, 1]` Y 向下，`z ∈ [0, 1]` 近 `1` 远 `0`）。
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

    /// 将宿主内容区本地 3D 点 `(host_point.x, host_point.y, plane_z)` 投影为全窗口逻辑坐标。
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

    /// 将宿主本地 2D 矩形在 `plane_z` 处的四个角点投影为全窗口 2D 屏幕外接框（AABB）。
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

    /// 从全窗口逻辑屏幕坐标 `screen_pos` 生成宿主内容区本地空间的 3D 射线。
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

/// 射线与某个逻辑层 Z 平面的交点结果（同时提供宿主本地坐标与全窗口坐标）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedPlaneHit {
    /// 命中的逻辑层号。
    pub layer: u16,
    /// 宿主内容区本地逻辑坐标 `host_p_2d`（用于 `UiWorld::world_rect`）。
    pub host_pos: Vec2,
    /// 全窗口逻辑坐标 `win_p_2d = host_p_2d + host_content_vp.origin`（用于 `Router::regions` 与 `scroll_areas`）。
    pub window_pos: Vec2,
    /// 沿射线方向的参数距离 `t > 0`。
    pub ray_t: f32,
}

/// 宿主事件通道（`HitRegion`）在爆炸视图中的单次射线命中结果。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedRegionHit<'a> {
    /// 命中的宿主 `HitRegion`（保证 `region.layer != DEBUG_LAYER`）。
    pub region: &'a HitRegion,
    /// 该区域在原始 `regions` 切片中的索引。
    pub region_index: usize,
    /// 交点所在的逻辑层与双坐标空间位置。
    pub plane: ExplodedPlaneHit,
}

/// 检查器双通道按层求交结果：在每层优先命中 `HitRegion`，否则命中该层可见节点。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ExplodedInspectorHit<T> {
    /// 命中当前层的宿主 `HitRegion`。
    HitRegion {
        region_index: usize,
        node: u64,
        plane: ExplodedPlaneHit,
    },
    /// 当前层无 `HitRegion` 命中，但命中了该层实际发射可见图元的节点。
    VisibleNode { node: T, plane: ExplodedPlaneHit },
}

/// 面向爆炸视图按层求交的紧凑 CSR 索引（仅索引非 `DEBUG_LAYER` 区域）。
///
/// 在 20–30 层、数千 `HitRegion` 场景下，将每层求交复杂度从全量扫描降至仅扫描该层桶，
/// 确保单次射线求交稳定低于 `0.5ms`。常规 2D 模式下不构建该索引，保持零内存与零 CPU 开销。
#[derive(Clone, Debug, Default)]
pub struct ExplodedLayerIndex {
    /// `(layer_id, start, end)`，按 `layer_id` 严格升序排列。
    buckets: Vec<(u16, usize, usize)>,
    /// 指向原始 `regions` 切片的扁平索引数组。
    region_indices: Vec<usize>,
}

impl ExplodedLayerIndex {
    /// 从 `regions` 构建按 `exploded_layer` 分桶的扁平索引（自动跳过 `DEBUG_LAYER` 与 `receive_events == false`）。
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

    /// 返回指定逻辑层对应的原始 `regions` 索引切片（二分查找 `O(log L)`）。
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

    /// 返回索引中已去重升序排列的全部非空 `HitRegion` 层号。
    #[must_use]
    pub fn active_layers(&self) -> Vec<u16> {
        self.buckets.iter().map(|&(l, _, _)| l).collect()
    }
}

/// 爆炸视图统一按层双通道射线求交器（宿主事件路由与检查器拾取的单一真相源）。
#[derive(Clone, Debug, PartialEq)]
pub struct ExplodedRaycastResolver {
    /// 当前逻辑像素空间 3D 轨道相机。
    pub camera: ExplodedCamera,
    /// 宿主内容区在全窗口逻辑坐标中的视口矩形（`origin = host_offset`，`size = host_content_size`）。
    pub host_content_vp: Rect,
    /// 与渲染侧共用的非空有序压实层号表（严格升序、无重复）。
    active_layers: Vec<u16>,
    /// 可见层范围下限（含，默认 `0`）。
    pub visible_layer_min: u16,
    /// 可见层范围上限（含，默认 `u16::MAX`）。
    pub visible_layer_max: u16,
}

impl ExplodedRaycastResolver {
    /// 构造统一按层射线求交器，内部自动对 `active_layers` 升序排序并去重。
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

    /// 链式设置可见层过滤范围 `min..=max`（与 `cull_exploded.comp` 同步跳过范围外层）。
    #[must_use]
    pub fn with_visible_layers(mut self, min: u16, max: u16) -> Self {
        self.visible_layer_min = min;
        self.visible_layer_max = max;
        self
    }

    /// 更新可见层过滤范围 `min..=max`。
    pub fn set_visible_layers(&mut self, min: u16, max: u16) {
        self.visible_layer_min = min;
        self.visible_layer_max = max;
    }

    /// 返回严格升序去重后的压实层表。
    #[inline]
    #[must_use]
    pub fn active_layers(&self) -> &[u16] {
        &self.active_layers
    }

    /// 替换压实层表（自动升序去重）。
    pub fn set_active_layers(&mut self, mut active_layers: Vec<u16>) {
        active_layers.sort_unstable();
        active_layers.dedup();
        self.active_layers = active_layers;
    }

    /// 判断 `layer` 是否位于当前可见层范围 `visible_layer_min..=visible_layer_max` 内。
    #[inline]
    #[must_use]
    pub fn is_layer_visible(&self, layer: u16) -> bool {
        layer >= self.visible_layer_min && layer <= self.visible_layer_max
    }

    /// 按视线方向由近及远遍历每个可见且与射线有效相交的逻辑层平面。
    ///
    /// - 仅在 `screen_pos` 位于 `host_content_vp` 内且射线非掠射死区时求交；
    /// - 正面观察（`ray.dir.z < 0`）按 `active_layers` 降序遍历，背面观察（`ray.dir.z > 0`）按升序遍历；
    /// - 自动跳过 `visible_layer_min..=visible_layer_max` 之外的层、相机背后（`t <= 0`）及交点落在
    ///   `host_content_vp.size` 之外的无效层；
    /// - 回调返回 `Some(value)` 时立即短路返回。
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

    /// 宿主真实事件通道：自近向远首个命中有效非 `DEBUG_LAYER` `HitRegion` 的层即返回。
    ///
    /// 层内维持原有 `(layer, z, order, index)` 优先级排序。传入 `index` 时按层桶直查，
    /// 保证 20–30 层数千区域场景单次耗时远低于 `0.5ms`。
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

    /// 宿主真实事件通道拾取栈：返回所有命中的非 `DEBUG_LAYER` `HitRegion`，
    /// 按视线由近及远逐层排列，同层内按 `(layer, z, order, index)` 降序排列。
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

    /// 检查器悬停/拾取通道：自近向远逐层联合判定——当前层优先命中 `HitRegion`，
    /// 若无则调用 `pick_visible_node_on_layer` 检测当前层实际发射了可见图元的节点。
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

    /// Pointer Capture 跨帧单平面锁定求交。
    ///
    /// 跳过多平面遍历，仅与起始锁定平面 `z = locked_layer * z_spacing` 求交：
    /// - 强制校验 `|ray_dir.z| >= 1e-3 && t > 0.0` 防止掠射角与相机背后奇异点；
    /// - 将合法交点钳制在 `host_content_vp` 外扩 `±2x` 缓冲带内，杜绝极端飞点；
    /// - 命中奇异条件时安全沿用 `last_valid_host_pos`（同样钳制在 `±2x` 内），绝不输出 `NaN`。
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

        // 掠射角或相机背后奇异回退：安全沿用上一有效锁定坐标。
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

/// 乘以列主序 4x4 矩阵与四维向量。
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
