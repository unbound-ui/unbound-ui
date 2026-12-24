//! 通用 2D 画布相机配置、正交相机动力学与世界⇄屏幕同帧互逆投影。
//!
//! 遵循 ADR-0063 契约：支持基于 `4096 × 4096` chunk 的大世界防抖坐标、缩放、
//! 绕视口中心旋转、水平/垂直镜像与 DPI 缩放，并提供与 `unbound-gpu::Camera::canvas`
//! 对齐的 GPU 相机转换及同帧互逆投影方法 `world_to_screen` / `screen_to_world`；
//! 同时提供统一的 2D 规范正交视图矩阵 $M(\theta, f_x, f_y) = R(\theta) \cdot S(s_x, s_y)$、
//! 光标锚定对数缩放与阻尼插值、45° 磁吸旋转与动态最小缩放下限。

use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::Camera;
use unbound_math::{CHUNK_SIZE, Rect, Vec2};

/// 常规最小缩放下限（5%）。
pub const DEFAULT_MIN_ZOOM: f32 = 0.05;

/// 绝对最小缩放下限（0.1%，面向超巨型画幅与低倍率防除零兜底）。
pub const ABSOLUTE_MIN_ZOOM: f32 = 0.001;

/// 键盘/按钮单次旋转步进角度（45°）。
pub const ROTATE_STEP_DEG: f32 = 45.0;

/// 旋转动画默认时长（秒，130ms 快阻尼）。
pub const ROTATE_ANIM_DURATION_SECS: f32 = 0.13;

/// 通用视口过渡默认时长（秒，180ms 同步平滑无晃动）。
pub const VIEWPORT_TRANSITION_DURATION_SECS: f32 = 0.18;

/// 中键自由旋转时对 45° 倍数的默认磁吸步进（度）。
pub const MIDDLE_ROTATE_SNAP_STEP_DEG: f32 = 45.0;

/// 中键自由旋转时对 45° 倍数的默认磁吸容差（±4°）。
pub const MIDDLE_ROTATE_SNAP_TOLERANCE_DEG: f32 = 4.0;

/// 按住 Shift 时中键旋转的强制步进角度（15°）。
pub const MIDDLE_ROTATE_SHIFT_STEP_DEG: f32 = 15.0;

/// 中键双击归零的时间阈值（毫秒）。
pub const MIDDLE_DOUBLE_CLICK_MS: u64 = 320;

/// 中键双击归零的最大指针位移（逻辑像素）。
pub const MIDDLE_DOUBLE_CLICK_MAX_DIST_PX: f32 = 6.0;

/// 根据内容尺寸与当前视口尺寸计算动态最小缩放下限。
///
/// - `fit_raw = (vw / content_w).min(vh / content_h)`；
/// - `by_fit_margin = fit_raw * 0.25`（适应窗口后仍可继续缩小至 1/4）；
/// - `by_min_pixels = 64.0 / content_w.max(content_h)`（保底屏幕可见边长不低于 64 逻辑像素）；
/// - 最终结果钳制于 `[ABSOLUTE_MIN_ZOOM, DEFAULT_MIN_ZOOM]` 区间。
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

/// 按倍率区间分级格式化缩放百分比数值（不含 `%` 后缀）：
/// - `>= 10%`：取整数（如 `100`、`25`、`10`）；
/// - `>= 1%` 且 `< 10%`：保留 1 位小数（如 `5.0`、`2.5`）；
/// - `< 1%`：保留 2 位小数（如 `0.85`、`0.10`）。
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

/// 按倍率区间分级格式化带 `%` 后缀的缩放百分比文本（如 `100%`、`4.2%`、`0.85%`）。
#[inline]
#[must_use]
pub fn format_zoom_percent(zoom: f32) -> String {
    format!("{}%", format_zoom_percent_value(zoom))
}

/// 规范化角度到 `[0.0, 360.0)`。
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

/// 计算从 `from_deg` 到 `to_deg` 的最短有符号角增量，落在 `(-180.0, 180.0]`。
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

/// 判断给定角度是否为 90° 的整数倍（允许浮点误差 `1e-3`）。
#[inline]
#[must_use]
pub fn is_right_angle_multiple(deg: f32) -> bool {
    let n = normalize_angle_360(deg);
    let rem = n % 90.0;
    rem <= 1e-3 || (90.0 - rem).abs() <= 1e-3
}

/// 将 2D 向量应用规范正交视图矩阵 $M(\theta, f_x, f_y) = R(\theta) \cdot S(s_x, s_y)$（屏幕顺时针为正）。
#[inline]
#[must_use]
pub fn apply_ortho_view_matrix(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let sx = if flip_x { -v.x } else { v.x };
    let sy = if flip_y { -v.y } else { v.y };
    let rad = rotation_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    Vec2::new(sx * cos - sy * sin, sx * sin + sy * cos)
}

/// 将 2D 向量应用规范正交视图逆矩阵 $M^{-1}(\theta, f_x, f_y) = S(s_x, s_y) \cdot R(-\theta)$。
#[inline]
#[must_use]
pub fn apply_ortho_view_inverse(v: Vec2, rotation_deg: f32, flip_x: bool, flip_y: bool) -> Vec2 {
    let rad = (-rotation_deg).to_radians();
    let (sin, cos) = rad.sin_cos();
    let rx = v.x * cos - v.y * sin;
    let ry = v.x * sin + v.y * cos;
    Vec2::new(if flip_x { -rx } else { rx }, if flip_y { -ry } else { ry })
}

/// 计算任意旋转角度下轴对齐外接矩形尺寸 `(w*|cosθ| + h*|sinθ|, w*|sinθ| + h*|cosθ|)`。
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

/// 计算在任意旋转角度下 `Contain` 或 `Cover` 的精确适应倍率。
///
/// - `cover == false`（`Contain`）：使旋转后的内容外接矩形完整落入视口；
/// - `cover == true`（`Cover`）：按视口反向旋转投影跨度计算，使视口四角完整落入内容矩形内且无露边。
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

/// 视图旋转吸附计算结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RotationSnapResult {
    /// 最终输出角度（规范化至 `[0, 360)`）。
    pub angle_deg: f32,
    /// 是否命中磁吸或强制步进吸附。
    pub snapped: bool,
    /// 命中的吸附目标角度（未吸附时为 `None`）。
    pub snap_target_deg: Option<f32>,
}

/// 对自由旋转原始角度应用吸附规则：
/// - `shift_held == true`：强制锁定至最近 `15°` 倍数；
/// - `shift_held == false`：进入 `45°` 倍数的 `±4°` 容差带时磁吸至该 `45°` 倍数。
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

/// 计算方向性步进旋转吸附目标角，返回 `(target_deg, applied_delta_deg)`。
///
/// - 当 `steps == 0`、`step_deg <= 0.0` 或任一角度非有限数时，返回 `(normalize_angle_360(current_deg), 0.0)`；
/// - 当 `current_deg` 已落在 `step_deg` 网格点容差带（`1e-3°`）内时，按 `steps` 步进到目标网格点；
/// - 当 `current_deg` 位于网格点之间时，正向（`steps > 0`）吸附至下一个更大网格点并叠加余下步数，
///   负向（`steps < 0`）吸附至前一个更小网格点并叠加余下步数；
/// - 目标角由精确整数网格索引 `k * step_deg` 生成并规范化至 `[0.0, 360.0)`，避免浮点漂移。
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

/// 鼠标中键拖拽视图旋转会话状态（支持 45° 磁吸与双击归零）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MiddleRotateSessionState {
    /// 当前是否正处于中键拖拽旋转中。
    pub active: bool,
    /// 旋转圆心（视口中心逻辑坐标）。
    pub viewport_center: Vec2,
    /// 按下瞬间的光标相对圆心极角（度）。
    pub start_pointer_deg: f32,
    /// 按下瞬间的视图相机旋转角（度）。
    pub start_view_deg: f32,
    /// 按下瞬间的光标位置（用于区分双击归零与拖拽）。
    pub start_pointer_pos: Vec2,
    /// 本次会话是否已产生有效拖拽旋转。
    pub dragged: bool,
    /// 当前是否处于吸附命中态。
    pub snapped: bool,
    /// 当前显示角度（规范化 `[0, 360)`）。
    pub display_deg: f32,
    /// 上次中键点击时间戳（毫秒，用于检测双击归零）。
    pub last_click_ms: u64,
    /// 上次中键点击坐标。
    pub last_click_pos: Vec2,
}

impl MiddleRotateSessionState {
    /// 开始中键旋转会话；若命中双击中键条件，则返回 `true` 提示调用方执行平滑归零。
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

    /// 推进中键拖拽旋转，返回实时 1:1 角度与吸附结果；若未激活或光标离圆心过近则返回 `None`。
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

    /// 结束中键旋转会话。
    pub fn end(&mut self) {
        self.active = false;
        self.snapped = false;
    }
}

/// 同步视口过渡的坐标系模式：区分世界坐标中心与屏幕像素平移。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransitionCoordMode {
    /// 世界坐标中心：按 `(1/zoom - 1/s0) / (1/s1 - 1/s0)` 插值，保持屏幕路径笔直。
    #[default]
    WorldCenter,
    /// 屏幕像素平移 `(pan_x, pan_y)`：按 `(zoom - s0) / (s1 - s0)` 插值，保证光标锚点全程零漂移。
    ScreenPan,
}

/// 同步平滑过渡片段（保证 `pos` 与 `log(zoom)` 同频收敛，杜绝弹簧+指数混用晃动）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncViewportTransition {
    /// 起始中心/平移位置。
    pub start_pos: Vec2,
    /// 目标中心/平移位置。
    pub target_pos: Vec2,
    /// 起始缩放倍率。
    pub start_zoom: f32,
    /// 目标缩放倍率。
    pub target_zoom: f32,
    /// 已流逝时间（秒）。
    pub elapsed_secs: f32,
    /// 总过渡时长（秒）。
    pub duration_secs: f32,
}

impl SyncViewportTransition {
    /// 以三次缓出曲线采样世界坐标中心与对数插值缩放；返回 `(center, zoom, finished)`。
    #[must_use]
    pub fn step(&mut self, dt_sec: f32) -> (Vec2, f32, bool) {
        self.step_with_mode(dt_sec, TransitionCoordMode::WorldCenter)
    }

    /// 面向屏幕像素平移 `(pan_x, pan_y)` 坐标系的同步过渡步进；返回 `(pan, zoom, finished)`。
    #[must_use]
    pub fn step_screen_pan(&mut self, dt_sec: f32) -> (Vec2, f32, bool) {
        self.step_with_mode(dt_sec, TransitionCoordMode::ScreenPan)
    }

    /// 按指定 [`TransitionCoordMode`] 采样当前中心/平移与对数插值缩放；返回 `(pos, zoom, finished)`。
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

/// 快速角度过渡片段（默认 130ms，沿最短圆弧插值，零过冲）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncAngleTransition {
    /// 起始角度（度）。
    pub start_deg: f32,
    /// 最短有符号角增量（度）。
    pub delta_deg: f32,
    /// 目标角度（度）。
    pub target_deg: f32,
    /// 已流逝时间（秒）。
    pub elapsed_secs: f32,
    /// 总过渡时长（秒）。
    pub duration_secs: f32,
}

impl SyncAngleTransition {
    /// 推进旋转动画；返回 `(current_deg, finished)`。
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

/// 共享统一平面 2D 视口相机（含缩放/旋转/镜像与同步阻尼动画）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportCamera2D {
    /// 相机中心世界坐标。
    pub center: Vec2,
    /// 缩放倍率（`1.0 == 100%`）。
    pub zoom: f32,
    /// 屏幕顺时针旋转角（度）。
    pub rotation_deg: f32,
    /// 水平镜像。
    pub flip_x: bool,
    /// 垂直镜像。
    pub flip_y: bool,
    /// 进行中的同步视口过渡。
    pub viewport_transition: Option<SyncViewportTransition>,
    /// 当前视口过渡坐标系模式。
    pub transition_mode: TransitionCoordMode,
    /// 进行中的角度过渡。
    pub angle_transition: Option<SyncAngleTransition>,
}

impl Default for ViewportCamera2D {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            zoom: 1.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            viewport_transition: None,
            transition_mode: TransitionCoordMode::WorldCenter,
            angle_transition: None,
        }
    }
}

impl ViewportCamera2D {
    /// 当前是否仍有未完成的平滑动画。
    #[inline]
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.viewport_transition.is_some() || self.angle_transition.is_some()
    }

    /// 获取目标中心（有进行中过渡时返回目标值，否则返回当前值）。
    #[inline]
    #[must_use]
    pub fn target_center(&self) -> Vec2 {
        self.viewport_transition
            .map_or(self.center, |t| t.target_pos)
    }

    /// 获取目标缩放（有进行中过渡时返回目标值，否则返回当前值）。
    #[inline]
    #[must_use]
    pub fn target_zoom(&self) -> f32 {
        self.viewport_transition
            .map_or(self.zoom, |t| t.target_zoom)
    }

    /// 获取目标旋转角度（有进行中过渡时返回目标值，否则返回当前值）。
    #[inline]
    #[must_use]
    pub fn target_rotation_deg(&self) -> f32 {
        self.angle_transition
            .map_or(self.rotation_deg, |t| t.target_deg)
    }

    /// 屏幕视觉顺时针旋转增量（例如 `+45.0` 或 `-45.0`），带 130ms 快速平滑动画。
    pub fn rotate_by(&mut self, delta_deg: f32, policy: MotionPolicy) {
        let target = normalize_angle_360(self.target_rotation_deg() + delta_deg);
        self.set_target_rotation(target, policy);
    }

    /// 按 `step_deg` 网格执行方向性步进旋转吸附，并返回实际施加的有符号角增量（度）。
    ///
    /// 基于 [`Self::target_rotation_deg`] 推导目标角，确保在 130ms 旋转动画进行期间连按可正确累积；
    /// 当 `steps == 0` 或有效增量为 `0.0` 时不触发无意义动画。
    pub fn rotate_snap_step(&mut self, steps: i32, step_deg: f32, policy: MotionPolicy) -> f32 {
        let (target_deg, applied_delta) =
            compute_step_snap_rotation(self.target_rotation_deg(), steps, step_deg);
        if steps != 0 && applied_delta != 0.0 {
            self.set_target_rotation(target_deg, policy);
        }
        applied_delta
    }

    /// 设定目标旋转角度（沿最短圆弧 130ms 平滑过渡；`reduced_motion` 时瞬切）。
    pub fn set_target_rotation(&mut self, target_deg: f32, policy: MotionPolicy) {
        let target = normalize_angle_360(target_deg);
        let diff = shortest_angle_delta_deg(self.rotation_deg, target);
        if policy.should_snap_for(MotionCategory::Movement, false) || diff.abs() <= 1e-3 {
            self.rotation_deg = target;
            self.angle_transition = None;
        } else {
            self.angle_transition = Some(SyncAngleTransition {
                start_deg: self.rotation_deg,
                delta_deg: diff,
                target_deg: target,
                elapsed_secs: 0.0,
                duration_secs: ROTATE_ANIM_DURATION_SECS,
            });
        }
    }

    /// 实时 1:1 设置旋转角度（供鼠标中键拖拽使用，取消进行中的旋转补间）。
    pub fn set_rotation_immediate(&mut self, deg: f32) {
        self.rotation_deg = normalize_angle_360(deg);
        self.angle_transition = None;
    }

    /// 屏幕视觉水平镜像（始终沿当前屏幕竖直中轴左右翻转）。
    ///
    /// 数学依据：$S(-1, 1) \cdot R(\theta) \cdot S(s_x, s_y) = R(-\theta) \cdot S(-s_x, s_y)$。
    pub fn toggle_flip_x(&mut self) {
        self.flip_x = !self.flip_x;
        self.rotation_deg = normalize_angle_360(-self.rotation_deg);
        if let Some(ref mut t) = self.angle_transition {
            t.start_deg = normalize_angle_360(-t.start_deg);
            t.delta_deg = -t.delta_deg;
            t.target_deg = normalize_angle_360(-t.target_deg);
        }
    }

    /// 屏幕视觉垂直镜像（始终沿当前屏幕水平中轴上下翻转）。
    ///
    /// 数学依据：$S(1, -1) \cdot R(\theta) \cdot S(s_x, s_y) = R(-\theta) \cdot S(s_x, -s_y)$。
    pub fn toggle_flip_y(&mut self) {
        self.flip_y = !self.flip_y;
        self.rotation_deg = normalize_angle_360(-self.rotation_deg);
        if let Some(ref mut t) = self.angle_transition {
            t.start_deg = normalize_angle_360(-t.start_deg);
            t.delta_deg = -t.delta_deg;
            t.target_deg = normalize_angle_360(-t.target_deg);
        }
    }

    /// 启动同步无晃动的 `(center, zoom)` 平滑过渡（世界坐标中心模式）；`reduced_motion` 时立即吸附。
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

    /// 启动面向屏幕像素平移 `(pan_x, pan_y)` 坐标系的同步无漂移平滑过渡；`reduced_motion` 时立即吸附。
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

    /// 在视口过渡进行中时平滑重定向目标 `(pos, zoom)`（保留剩余时长，防止 Resize 瞬移）。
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
        let pos_close = (self.center.x - safe_pos.x).abs() <= 0.25
            && (self.center.y - safe_pos.y).abs() <= 0.25;
        let zoom_close = (self.zoom - safe_zoom).abs() <= 1e-4 * safe_zoom.max(1.0);
        if policy.should_snap_for(MotionCategory::Movement, false)
            || duration_sec <= 1e-4
            || (pos_close && zoom_close)
        {
            self.center = safe_pos;
            self.zoom = safe_zoom;
            self.viewport_transition = None;
        } else {
            self.viewport_transition = Some(SyncViewportTransition {
                start_pos: self.center,
                target_pos: safe_pos,
                start_zoom: self.zoom.max(1e-4),
                target_zoom: safe_zoom,
                elapsed_secs: 0.0,
                duration_secs: duration_sec,
            });
        }
    }

    /// 以屏幕坐标 `screen_anchor` 为锚点计算缩放到 `target_zoom` 后的目标相机中心，保证锚点下世界点零漂移。
    #[must_use]
    pub fn anchor_zoom_target_center(
        &self,
        screen_anchor: Vec2,
        viewport_rect: Rect,
        target_zoom: f32,
    ) -> Vec2 {
        let world_under_cursor = self.screen_to_world(screen_anchor, viewport_rect);
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(screen_anchor.x - vp_center.x, screen_anchor.y - vp_center.y);
        let inv = apply_ortho_view_inverse(offset, self.rotation_deg, self.flip_x, self.flip_y);
        let z = target_zoom.max(1e-4);
        Vec2::new(
            world_under_cursor.x - inv.x / z,
            world_under_cursor.y - inv.y / z,
        )
    }

    /// 以屏幕坐标 `screen_anchor` 为锚点执行缩放（支持阻尼过渡或瞬切）。
    pub fn zoom_at_anchor(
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

    /// 将屏幕拖拽增量 `(dx, dy)` 转换为世界空间平移并直接施加到当前相机（实时跟手）。
    pub fn apply_screen_pan_delta(&mut self, screen_delta: Vec2) {
        let inv =
            apply_ortho_view_inverse(screen_delta, self.rotation_deg, self.flip_x, self.flip_y);
        let z = self.zoom.max(1e-4);
        self.center.x -= inv.x / z;
        self.center.y -= inv.y / z;
        self.viewport_transition = None;
    }

    /// 推进所有活跃的平滑动画；返回本帧是否发生了状态变化。
    pub fn step_animations(&mut self, dt_sec: f32, policy: MotionPolicy) -> bool {
        let snap = policy.should_snap_for(MotionCategory::Movement, false);
        let eff_dt = policy.effective_dt_for(MotionCategory::Movement, dt_sec);
        let mut changed = false;
        if let Some(mut t) = self.viewport_transition {
            if snap {
                self.center = t.target_pos;
                self.zoom = t.target_zoom;
                self.viewport_transition = None;
                changed = true;
            } else {
                let (c, z, done) = t.step_with_mode(eff_dt, self.transition_mode);
                self.center = c;
                self.zoom = z;
                self.viewport_transition = if done { None } else { Some(t) };
                changed = true;
            }
        }
        if let Some(mut a) = self.angle_transition {
            if snap {
                self.rotation_deg = normalize_angle_360(a.target_deg);
                self.angle_transition = None;
                changed = true;
            } else {
                let (deg, done) = a.step(eff_dt);
                self.rotation_deg = deg;
                self.angle_transition = if done { None } else { Some(a) };
                changed = true;
            }
        }
        changed
    }

    /// 世界坐标点 -> 屏幕逻辑坐标点。
    #[inline]
    #[must_use]
    pub fn world_to_screen(&self, world_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let vp_center = viewport_rect.center();
        let rel = Vec2::new(
            (world_pt.x - self.center.x) * self.zoom,
            (world_pt.y - self.center.y) * self.zoom,
        );
        let mapped = apply_ortho_view_matrix(rel, self.rotation_deg, self.flip_x, self.flip_y);
        Vec2::new(vp_center.x + mapped.x, vp_center.y + mapped.y)
    }

    /// 屏幕逻辑坐标点 -> 世界坐标点（与 `world_to_screen` 严格互逆）。
    #[inline]
    #[must_use]
    pub fn screen_to_world(&self, screen_pt: Vec2, viewport_rect: Rect) -> Vec2 {
        let vp_center = viewport_rect.center();
        let offset = Vec2::new(screen_pt.x - vp_center.x, screen_pt.y - vp_center.y);
        let inv = apply_ortho_view_inverse(offset, self.rotation_deg, self.flip_x, self.flip_y);
        let z = self.zoom.max(1e-4);
        Vec2::new(self.center.x + inv.x / z, self.center.y + inv.y / z)
    }

    /// 将世界矩形投影为未旋转屏幕布局盒（中心已按相机矩阵投影，尺寸为 `world_size * zoom`）。
    #[inline]
    #[must_use]
    pub fn world_rect_to_screen_unrotated_box(
        &self,
        world_rect: Rect,
        viewport_rect: Rect,
    ) -> Rect {
        let screen_center = self.world_to_screen(world_rect.center(), viewport_rect);
        let sw = (world_rect.size.x * self.zoom).max(1.0);
        let sh = (world_rect.size.y * self.zoom).max(1.0);
        Rect::new(
            screen_center.x - sw * 0.5,
            screen_center.y - sh * 0.5,
            sw,
            sh,
        )
    }

    /// 返回屏幕视口四个角点（顺时针：左上、右上、右下、左下）在世界空间中的精确坐标。
    #[must_use]
    pub fn viewport_world_corners(&self, viewport_rect: Rect) -> [Vec2; 4] {
        [
            self.screen_to_world(
                Vec2::new(viewport_rect.origin.x, viewport_rect.origin.y),
                viewport_rect,
            ),
            self.screen_to_world(
                Vec2::new(
                    viewport_rect.origin.x + viewport_rect.size.x,
                    viewport_rect.origin.y,
                ),
                viewport_rect,
            ),
            self.screen_to_world(
                Vec2::new(
                    viewport_rect.origin.x + viewport_rect.size.x,
                    viewport_rect.origin.y + viewport_rect.size.y,
                ),
                viewport_rect,
            ),
            self.screen_to_world(
                Vec2::new(
                    viewport_rect.origin.x,
                    viewport_rect.origin.y + viewport_rect.size.y,
                ),
                viewport_rect,
            ),
        ]
    }

    /// 计算屏幕视口在世界空间中的轴对齐外接矩形（供任意旋转+镜像下的精确可见性裁剪）。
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

    /// 旋转弧度。
    #[inline]
    #[must_use]
    pub fn rotation_rad(&self) -> f32 {
        self.rotation_deg.to_radians()
    }
}

/// 通用 2D 无限画布相机配置。
///
/// 约定：`(chunk_id, local_pos)` 表示映射到视口**中心**的世界坐标点。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CanvasCamera2D {
    /// 相机中心所在的世界 chunk ID（每块 `CHUNK_SIZE = 4096.0` 逻辑单位）。
    pub chunk_id: [i32; 2],
    /// 相机中心在 `chunk_id` 内的局部世界坐标。
    pub local_pos: Vec2,
    /// 画布缩放倍率（`1.0 == 100%`）。
    pub zoom: f32,
    /// 绕视口中心的旋转角（弧度，在 2D Y-down 屏幕坐标系中顺时针为正）。
    pub rotation_rad: f32,
    /// 水平镜像翻转。
    pub flip_x: bool,
    /// 垂直镜像翻转。
    pub flip_y: bool,
    /// 操作系统 DPI × 应用缩放比。
    pub dpi_scale: f32,
}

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
        }
    }
}

impl CanvasCamera2D {
    /// 构造指定 chunked 焦点、缩放倍率与 DPI 缩放的画布相机。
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
        }
    }

    /// 构造默认缩放与旋转的 chunked 画布相机。
    #[must_use]
    pub const fn with_chunk_local(chunk_id: [i32; 2], local_pos: Vec2) -> Self {
        Self::new(chunk_id, local_pos, 1.0, 1.0)
    }

    /// 设置缩放倍率。
    #[must_use]
    pub const fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    /// 设置绕视口中心的旋转角（弧度）。
    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    /// 设置水平/垂直镜像翻转。
    #[must_use]
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    /// 设置 DPI 缩放比。
    #[must_use]
    pub const fn with_dpi_scale(mut self, dpi_scale: f32) -> Self {
        self.dpi_scale = dpi_scale;
        self
    }

    /// 将 `(chunk_id, local_pos)` 归一化为 `local_pos ∈ [0, CHUNK_SIZE)` 的规范 chunked 坐标。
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

    /// 就地归一化当前相机焦点坐标到 `[0, CHUNK_SIZE)` 区间。
    pub fn normalize(&mut self) {
        let (chunk_id, local_pos) = Self::normalize_chunked(self.chunk_id, self.local_pos);
        self.chunk_id = chunk_id;
        self.local_pos = local_pos;
    }

    /// 返回经过有限性与正值保护的有效缩放倍率。
    #[inline]
    #[must_use]
    pub fn effective_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }

    /// 返回经过有限性与正值保护的有效 DPI 缩放比。
    #[inline]
    #[must_use]
    pub fn effective_dpi_scale(&self) -> f32 {
        if self.dpi_scale.is_finite() && self.dpi_scale > 0.0 {
            self.dpi_scale
        } else {
            1.0
        }
    }

    /// 返回经过有限性保护的旋转角（弧度）。
    #[inline]
    #[must_use]
    pub fn effective_rotation_rad(&self) -> f32 {
        if self.rotation_rad.is_finite() {
            self.rotation_rad
        } else {
            0.0
        }
    }

    /// 屏幕视觉顺时针旋转增量（弧度）。
    pub fn rotate_screen_delta(&mut self, delta_rad: f32) {
        if delta_rad.is_finite() {
            self.rotation_rad = normalize_angle_360(
                self.effective_rotation_rad().to_degrees() + delta_rad.to_degrees(),
            )
            .to_radians();
        }
    }

    /// 屏幕视觉水平镜像（始终沿当前屏幕竖直中轴左右翻转）。
    pub fn toggle_flip_x(&mut self) {
        self.flip_x = !self.flip_x;
        self.rotation_rad = -self.effective_rotation_rad();
    }

    /// 屏幕视觉垂直镜像（始终沿当前屏幕水平中轴上下翻转）。
    pub fn toggle_flip_y(&mut self) {
        self.flip_y = !self.flip_y;
        self.rotation_rad = -self.effective_rotation_rad();
    }

    /// 以屏幕逻辑坐标 `screen_anchor` 为锚点缩放到 `target_zoom`，保持光标下世界点零漂移。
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
            self.effective_rotation_rad().to_degrees(),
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
    }

    /// 将屏幕拖拽增量 `(dx, dy)` 转换为 chunked 世界平移并应用到相机焦点。
    pub fn pan_by_screen_delta(&mut self, screen_delta: Vec2) {
        let inv = apply_ortho_view_inverse(
            screen_delta,
            self.effective_rotation_rad().to_degrees(),
            self.flip_x,
            self.flip_y,
        );
        let z = self.effective_zoom();
        let new_local = Vec2::new(self.local_pos.x - inv.x / z, self.local_pos.y - inv.y / z);
        let (norm_chunk, norm_local) = Self::normalize_chunked(self.chunk_id, new_local);
        self.chunk_id = norm_chunk;
        self.local_pos = norm_local;
    }

    /// 转换为 [`unbound_gpu::Camera::canvas`] 供 `PassLayer::Canvas` 渲染通道使用。
    #[must_use]
    pub fn to_gpu_camera(&self) -> Camera {
        Camera::canvas(
            self.chunk_id,
            [self.local_pos.x, self.local_pos.y],
            self.effective_zoom(),
            self.effective_dpi_scale(),
        )
    }

    /// 将 chunked 世界坐标投影到逻辑像素屏幕坐标（与 `viewport_logical` 中心对齐）。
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

    /// 将逻辑像素屏幕坐标反投影回归一化后的 chunked 世界坐标 `(chunk_id, local_pos)`。
    ///
    /// 与 [`Self::world_to_screen`] 在同一相机状态下互为精确逆变换。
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

    /// 将 chunked 世界坐标投影到物理像素屏幕坐标（按 `dpi_scale` 缩放）。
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

    /// 将物理像素屏幕坐标反投影回归一化后的 chunked 世界坐标。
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

    /// 便捷方法：将 `[0, 0]` chunk 下的平面世界坐标投影到逻辑像素屏幕坐标。
    #[must_use]
    pub fn world_point_to_screen(&self, world_pos: Vec2, viewport_logical: Vec2) -> Vec2 {
        self.world_to_screen([0, 0], world_pos, viewport_logical)
    }

    /// 便捷方法：将逻辑像素屏幕坐标反投影为 `[0, 0]` chunk 下的平面世界坐标。
    #[must_use]
    pub fn screen_to_world_point(&self, screen_logical: Vec2, viewport_logical: Vec2) -> Vec2 {
        let (chunk_id, local_pos) = self.screen_to_world(screen_logical, viewport_logical);
        Vec2::new(
            chunk_id[0] as f32 * CHUNK_SIZE + local_pos.x,
            chunk_id[1] as f32 * CHUNK_SIZE + local_pos.y,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;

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
                    let mut cam = ViewportCamera2D {
                        center: Vec2::new(340.0, -120.0),
                        zoom: 1.25,
                        rotation_deg: deg,
                        flip_x: fx,
                        flip_y: fy,
                        ..Default::default()
                    };
                    let world_before = cam.screen_to_world(anchor, vp);
                    cam.zoom_at_anchor(anchor, vp, 3.5, 0.0, MotionPolicy::reduced());
                    let screen_after = cam.world_to_screen(world_before, vp);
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

        let mut cam = ViewportCamera2D {
            center: pan0,
            zoom: s0,
            ..Default::default()
        };
        cam.transition_to_screen_pan(pan1, s1, 0.18, MotionPolicy::normal());
        for _ in 0..30 {
            cam.step_animations(0.01, MotionPolicy::normal());
            let expected = Vec2::new(
                anchor.x + (pan0.x - anchor.x) * (cam.zoom / s0),
                anchor.y + (pan0.y - anchor.y) * (cam.zoom / s0),
            );
            assert!((cam.center.x - expected.x).abs() < 1e-3);
            assert!((cam.center.y - expected.y).abs() < 1e-3);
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
        let mut cam = ViewportCamera2D {
            rotation_deg: 10.0,
            ..Default::default()
        };

        // 零步数或非法步进不应触发动画。
        assert_eq!(cam.rotate_snap_step(0, 45.0, MotionPolicy::normal()), 0.0);
        assert!(!cam.is_animating());
        assert_eq!(cam.rotate_snap_step(1, -15.0, MotionPolicy::normal()), 0.0);
        assert!(!cam.is_animating());

        // 从 10° 首次 +1：吸附至 45°，返回 +35°。
        let d1 = cam.rotate_snap_step(1, 45.0, MotionPolicy::normal());
        assert!((d1 - 35.0).abs() < 1e-4);
        assert!((cam.target_rotation_deg() - 45.0).abs() < 1e-4);
        assert!(cam.is_animating());

        // 动画进行中途连按 +1：基于 target_rotation_deg (45°) 累积至 90°，返回 +45°。
        cam.step_animations(0.05, MotionPolicy::normal());
        assert!(cam.is_animating());
        let d2 = cam.rotate_snap_step(1, 45.0, MotionPolicy::normal());
        assert!((d2 - 45.0).abs() < 1e-4);
        assert!((cam.target_rotation_deg() - 90.0).abs() < 1e-4);
        assert!(cam.is_animating());

        // 动画收敛至精确目标角 90°。
        cam.step_animations(0.1, MotionPolicy::normal());
        cam.step_animations(0.1, MotionPolicy::normal());
        assert!(!cam.is_animating());
        assert!((cam.rotation_deg - 90.0).abs() < 1e-4);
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

        // 验证上下界截断。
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
