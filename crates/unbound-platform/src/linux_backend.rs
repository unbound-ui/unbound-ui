//! Linux 显示协议后端探测、环境变量覆盖与 X11 越界浮层工作区策略（纯逻辑，跨平台可单测）。

use std::sync::{Mutex, OnceLock};

use crate::popup_host::clamp_popup_to_work_area;
use crate::win32_window::ResizeDirection;
use crate::window::{PlatformError, ScreenRect};

/// `UNBOUND_LINUX_BACKEND` 环境变量解析出的后端偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LinuxBackendPreference {
    /// 自动探测：优先 Wayland，连接失败或未配置时回退 X11。
    #[default]
    Auto,
    /// 强制使用 Wayland 后端。
    Wayland,
    /// 强制使用 X11 后端。
    X11,
}

/// 具体的 Linux 显示协议后端类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LinuxBackendKind {
    /// 原生 Wayland 后端。
    Wayland,
    /// 原生 X11（XCB / `x11rb`）后端。
    X11,
}

impl LinuxBackendKind {
    /// 人类可读的后端标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wayland => "wayland",
            Self::X11 => "x11",
        }
    }

    /// 该 Linux 后端是否支持客户端显式指定全局屏幕坐标定位。
    ///
    /// X11 返回 `true`；Wayland 返回 `false`（`xdg_toplevel` 协议不暴露全局屏幕坐标）。
    #[must_use]
    pub const fn supports_global_window_positioning(self) -> bool {
        match self {
            Self::X11 => true,
            Self::Wayland => false,
        }
    }
}

/// 进程环境变量快照（用于无头单测，无需篡改全局进程环境）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxDisplayEnv {
    /// `WAYLAND_DISPLAY` 环境变量值。
    pub wayland_display: Option<String>,
    /// `WAYLAND_SOCKET` 环境变量值。
    pub wayland_socket: Option<String>,
    /// `DISPLAY` 环境变量值。
    pub x11_display: Option<String>,
}

impl LinuxDisplayEnv {
    /// 从当前进程环境变量采集显示会话快照。
    #[must_use]
    pub fn from_process() -> Self {
        Self {
            wayland_display: std::env::var("WAYLAND_DISPLAY").ok(),
            wayland_socket: std::env::var("WAYLAND_SOCKET").ok(),
            x11_display: std::env::var("DISPLAY").ok(),
        }
    }

    fn has_wayland(&self) -> bool {
        self.wayland_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
            || self
                .wayland_socket
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
    }

    fn has_x11(&self) -> bool {
        self.x11_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
    }
}

/// 解析 `UNBOUND_LINUX_BACKEND` 环境变量。
///
/// 未设置、空串或 `auto`（大小写不敏感）返回 [`LinuxBackendPreference::Auto`]；
/// `wayland` / `x11` 对应强制选择；其余非法值返回包含合法取值说明的 [`PlatformError::EventLoop`]。
///
/// # Errors
/// 当传入值不在 `auto`、`wayland`、`x11` 范围内时返回 [`PlatformError::EventLoop`]。
pub fn parse_linux_backend_env(raw: Option<&str>) -> Result<LinuxBackendPreference, PlatformError> {
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(LinuxBackendPreference::Auto);
    };
    match value.to_ascii_lowercase().as_str() {
        "auto" => Ok(LinuxBackendPreference::Auto),
        "wayland" => Ok(LinuxBackendPreference::Wayland),
        "x11" => Ok(LinuxBackendPreference::X11),
        other => Err(PlatformError::EventLoop(format!(
            "invalid UNBOUND_LINUX_BACKEND='{other}'; expected one of: auto, wayland, x11"
        ))),
    }
}

/// 根据后端偏好与显示会话环境变量推导按优先级排序的候选后端列表。
///
/// # Errors
/// 当处于 `Auto` 模式且 Wayland 与 X11 显示环境变量均为空时返回结构化错误。
pub fn select_linux_backend_order(
    pref: LinuxBackendPreference,
    env: &LinuxDisplayEnv,
) -> Result<Vec<LinuxBackendKind>, PlatformError> {
    match pref {
        LinuxBackendPreference::Wayland => Ok(vec![LinuxBackendKind::Wayland]),
        LinuxBackendPreference::X11 => Ok(vec![LinuxBackendKind::X11]),
        LinuxBackendPreference::Auto => {
            let mut order = Vec::with_capacity(2);
            if env.has_wayland() {
                order.push(LinuxBackendKind::Wayland);
            }
            if env.has_x11() {
                order.push(LinuxBackendKind::X11);
            }
            if order.is_empty() {
                return Err(PlatformError::EventLoop(
                    "no Linux display server detected (neither WAYLAND_DISPLAY/WAYLAND_SOCKET nor DISPLAY is set)".to_string(),
                ));
            }
            Ok(order)
        }
    }
}

static ACTIVE_LINUX_BACKEND: OnceLock<Mutex<Option<LinuxBackendKind>>> = OnceLock::new();

/// 记录当前进程正在运行的 Linux 显示后端（退出事件循环时清空）。
pub fn set_active_linux_backend(kind: Option<LinuxBackendKind>) {
    let lock = ACTIVE_LINUX_BACKEND.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = kind;
    }
}

/// 查询当前进程正在运行的 Linux 显示后端。
#[must_use]
pub fn active_linux_backend() -> Option<LinuxBackendKind> {
    let lock = ACTIVE_LINUX_BACKEND.get_or_init(|| Mutex::new(None));
    lock.lock().ok().and_then(|guard| *guard)
}

/// 结合锚点矩形与显示器工作区（兼容多屏负坐标），为 X11 越界弹出窗执行贴边翻转与工作区夹紧。
///
/// 策略与 Wayland `xdg_positioner` 及 Win32 浮层一致：
/// 1. 若弹出窗底边越出工作区且锚点上方可用空间更大，则沿垂直方向翻转至锚点上方；
/// 2. 若弹出窗右边越出工作区且锚点左侧可用空间更大，则沿水平方向翻转至锚点左侧；
/// 3. 最后调用 [`clamp_popup_to_work_area`] 保证弹出窗宽高不超过工作区且完整落在可见区域内。
#[must_use]
pub fn place_x11_popup_in_work_area(
    anchor_rect: Option<ScreenRect>,
    desired: ScreenRect,
    work_area: ScreenRect,
) -> ScreenRect {
    let mut rect = desired;
    if let Some(anchor) = anchor_rect {
        let work_left = i64::from(work_area.x);
        let work_top = i64::from(work_area.y);
        let work_right = work_left + i64::from(work_area.width);
        let work_bottom = work_top + i64::from(work_area.height);

        let desired_bottom = i64::from(rect.y) + i64::from(rect.height);
        if desired_bottom > work_bottom {
            let space_above = i64::from(anchor.y) - work_top;
            let space_below = work_bottom - (i64::from(anchor.y) + i64::from(anchor.height));
            if space_above > space_below {
                let flipped_y = i64::from(anchor.y) - i64::from(rect.height);
                rect.y = flipped_y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            }
        }

        let desired_right = i64::from(rect.x) + i64::from(rect.width);
        if desired_right > work_right {
            let space_left = i64::from(anchor.x) - work_left;
            let space_right = work_right - (i64::from(anchor.x) + i64::from(anchor.width));
            if space_left > space_right {
                let flipped_x = i64::from(anchor.x) - i64::from(rect.width);
                rect.x = flipped_x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            }
        }
    }
    clamp_popup_to_work_area(rect, work_area)
}

/// ICCCM `WM_SIZE_HINTS.flags`：`PMinSize`（最小尺寸提示位）。
pub const X11_WM_SIZE_HINT_P_MIN_SIZE: u32 = 1 << 4;

/// ICCCM `WM_SIZE_HINTS.flags`：`PMaxSize`（最大尺寸提示位）。
pub const X11_WM_SIZE_HINT_P_MAX_SIZE: u32 = 1 << 5;

/// 将窗口逻辑 min/max 尺寸约束编码为 ICCCM 18 字（32-bit）`WM_NORMAL_HINTS`（`WM_SIZE_HINTS`）载荷。
///
/// - 字段布局严格遵循 ICCCM 4.1.2.3：`[flags, x, y, w, h, min_w, min_h, max_w, max_h, ...]`；
/// - 仅当对应约束有效（`> 0`）时置位 `PMinSize` / `PMaxSize`；
/// - 单轴指定上限而另一轴为 `None` 时，无上限轴填充 `i32::MAX as u32`；
/// - 若同时启用最小与最大约束且上限小于下限，则将上限钳制至不低于下限。
#[must_use]
pub fn encode_x11_wm_normal_hints(
    min_width: u32,
    min_height: u32,
    max_width: Option<u32>,
    max_height: Option<u32>,
    scale_factor: f64,
) -> [u32; 18] {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let mut hints = [0u32; 18];
    let mut flags = 0u32;

    let mut phys_min_w = 0u32;
    let mut phys_min_h = 0u32;
    if min_width > 0 || min_height > 0 {
        flags |= X11_WM_SIZE_HINT_P_MIN_SIZE;
        phys_min_w = if min_width > 0 {
            (f64::from(min_width) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        } else {
            1
        };
        phys_min_h = if min_height > 0 {
            (f64::from(min_height) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        } else {
            1
        };
        hints[5] = phys_min_w;
        hints[6] = phys_min_h;
    }

    let eff_max_w = max_width.filter(|&w| w > 0);
    let eff_max_h = max_height.filter(|&h| h > 0);
    if eff_max_w.is_some() || eff_max_h.is_some() {
        flags |= X11_WM_SIZE_HINT_P_MAX_SIZE;
        let raw_max_w = eff_max_w.map_or(i32::MAX as u32, |w| {
            (f64::from(w) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        });
        let raw_max_h = eff_max_h.map_or(i32::MAX as u32, |h| {
            (f64::from(h) * scale)
                .round()
                .clamp(1.0, f64::from(i32::MAX)) as u32
        });
        hints[7] = raw_max_w.max(phys_min_w);
        hints[8] = raw_max_h.max(phys_min_h);
    }

    hints[0] = flags;
    hints
}

/// 根据起始窗口矩形、拖拽边缘方向、指针位移 `(dx, dy)` 与最小/最大尺寸计算实时交互缩放后的目标矩形。
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_interactive_resize_rect_clamped(
    start: ScreenRect,
    dir: ResizeDirection,
    dx: i32,
    dy: i32,
    min_w: u32,
    min_h: u32,
    max_w: Option<u32>,
    max_h: Option<u32>,
) -> ScreenRect {
    let min_w = i64::from(min_w.max(1));
    let min_h = i64::from(min_h.max(1));
    let max_w = max_w.filter(|&w| w > 0).map(|w| i64::from(w).max(min_w));
    let max_h = max_h.filter(|&h| h > 0).map(|h| i64::from(h).max(min_h));

    let mut left = i64::from(start.x);
    let mut top = i64::from(start.y);
    let mut right = left + i64::from(start.width.max(1));
    let mut bottom = top + i64::from(start.height.max(1));

    let clamp_east = |r: i64, l: i64| {
        let lo = l + min_w;
        let clamped = r.max(lo);
        max_w.map_or(clamped, |mw| clamped.min(l + mw))
    };
    let clamp_south = |b: i64, t: i64| {
        let lo = t + min_h;
        let clamped = b.max(lo);
        max_h.map_or(clamped, |mh| clamped.min(t + mh))
    };
    let clamp_west = |l: i64, r: i64| {
        let hi = r - min_w;
        let clamped = l.min(hi);
        max_w.map_or(clamped, |mw| clamped.max(r - mw))
    };
    let clamp_north = |t: i64, b: i64| {
        let hi = b - min_h;
        let clamped = t.min(hi);
        max_h.map_or(clamped, |mh| clamped.max(b - mh))
    };

    match dir {
        ResizeDirection::East => {
            right = clamp_east(right + i64::from(dx), left);
        }
        ResizeDirection::South => {
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
        ResizeDirection::SouthEast => {
            right = clamp_east(right + i64::from(dx), left);
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
        ResizeDirection::West => {
            left = clamp_west(left + i64::from(dx), right);
        }
        ResizeDirection::North => {
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::NorthWest => {
            left = clamp_west(left + i64::from(dx), right);
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::NorthEast => {
            right = clamp_east(right + i64::from(dx), left);
            top = clamp_north(top + i64::from(dy), bottom);
        }
        ResizeDirection::SouthWest => {
            left = clamp_west(left + i64::from(dx), right);
            bottom = clamp_south(bottom + i64::from(dy), top);
        }
    }

    ScreenRect::new(
        left.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        top.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        (right - left).clamp(1, i64::from(u32::MAX)) as u32,
        (bottom - top).clamp(1, i64::from(u32::MAX)) as u32,
    )
}

/// 根据起始窗口矩形、拖拽边缘方向、指针位移 `(dx, dy)` 与最小尺寸计算实时交互缩放后的目标矩形。
///
/// 供 X11 即时 `grab_pointer + configure_window` 缩放以及 Wayland（WSLg Weston 忽略
/// `xdg_toplevel::resize` 时）客户端回退缩放共用。
#[must_use]
pub fn compute_interactive_resize_rect(
    start: ScreenRect,
    dir: ResizeDirection,
    dx: i32,
    dy: i32,
    min_w: u32,
    min_h: u32,
) -> ScreenRect {
    compute_interactive_resize_rect_clamped(start, dir, dx, dy, min_w, min_h, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_linux_backend_env_accepts_valid_values_and_rejects_invalid() {
        assert_eq!(
            parse_linux_backend_env(None).expect("default"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("  ")).expect("empty"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("AUTO")).expect("auto"),
            LinuxBackendPreference::Auto
        );
        assert_eq!(
            parse_linux_backend_env(Some("Wayland")).expect("wayland"),
            LinuxBackendPreference::Wayland
        );
        assert_eq!(
            parse_linux_backend_env(Some("x11")).expect("x11"),
            LinuxBackendPreference::X11
        );
        let err = parse_linux_backend_env(Some("mir")).expect_err("invalid backend must error");
        assert!(err.to_string().contains("UNBOUND_LINUX_BACKEND"));
    }

    #[test]
    fn select_linux_backend_order_prioritizes_wayland_then_x11_in_auto_mode() {
        let both = LinuxDisplayEnv {
            wayland_display: Some("wayland-0".into()),
            wayland_socket: None,
            x11_display: Some(":0".into()),
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &both).unwrap(),
            vec![LinuxBackendKind::Wayland, LinuxBackendKind::X11]
        );

        let x11_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: None,
            x11_display: Some(":1".into()),
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &x11_only).unwrap(),
            vec![LinuxBackendKind::X11]
        );

        let wayland_socket_only = LinuxDisplayEnv {
            wayland_display: None,
            wayland_socket: Some("3".into()),
            x11_display: None,
        };
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::Auto, &wayland_socket_only).unwrap(),
            vec![LinuxBackendKind::Wayland]
        );

        // 显式覆盖不受环境变量约束
        let empty = LinuxDisplayEnv::default();
        assert_eq!(
            select_linux_backend_order(LinuxBackendPreference::X11, &empty).unwrap(),
            vec![LinuxBackendKind::X11]
        );
        assert!(select_linux_backend_order(LinuxBackendPreference::Auto, &empty).is_err());
    }

    #[test]
    fn x11_popup_placement_flips_and_clamps_on_negative_coordinate_secondary_monitor() {
        // 左侧辅屏工作区：[-1920, 0) × [0, 1040)
        let work_area = ScreenRect::new(-1920, 0, 1920, 1040);
        // 锚点靠近辅屏底边与右边
        let anchor = ScreenRect::new(-160, 960, 120, 32);
        let desired = ScreenRect::new(-160, 992, 240, 200);
        let placed = place_x11_popup_in_work_area(Some(anchor), desired, work_area);

        // 应当向上翻转至 960 - 200 = 760，且完整留在 [-1920, 0) × [0, 1040) 内
        assert_eq!(placed.y, 760);
        assert!(placed.x >= work_area.x);
        assert!(placed.x + placed.width as i32 <= work_area.x + work_area.width as i32);
        assert!(placed.y >= work_area.y);
        assert!(placed.y + placed.height as i32 <= work_area.y + work_area.height as i32);
    }

    #[test]
    fn interactive_resize_rect_clamps_to_minimum_size_for_all_edges() {
        let start = ScreenRect::new(100, 200, 800, 600);
        // 右下角拉大
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::SouthEast, 120, 80, 400, 300),
            ScreenRect::new(100, 200, 920, 680)
        );
        // 左上角收缩超过最小尺寸时右/底边保持锚定
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::NorthWest, 600, 500, 400, 300),
            ScreenRect::new(500, 500, 400, 300)
        );
        // 仅右边缘向左收缩钳制到最小宽
        assert_eq!(
            compute_interactive_resize_rect(start, ResizeDirection::East, -700, 50, 400, 300),
            ScreenRect::new(100, 200, 400, 600)
        );
    }

    #[test]
    fn x11_wm_normal_hints_encoding_covers_min_max_scaling_and_clearing() {
        // 同时设置 min 与 max 并按 1.5x DPI 缩放
        let both = encode_x11_wm_normal_hints(640, 400, Some(1600), Some(1000), 1.5);
        assert_eq!(
            both[0],
            X11_WM_SIZE_HINT_P_MIN_SIZE | X11_WM_SIZE_HINT_P_MAX_SIZE
        );
        assert_eq!(both[5], 960);
        assert_eq!(both[6], 600);
        assert_eq!(both[7], 2400);
        assert_eq!(both[8], 1500);

        // 仅设置 min 时不置位 PMaxSize
        let min_only = encode_x11_wm_normal_hints(320, 240, None, None, 1.0);
        assert_eq!(min_only[0], X11_WM_SIZE_HINT_P_MIN_SIZE);
        assert_eq!(min_only[5], 320);
        assert_eq!(min_only[6], 240);
        assert_eq!(min_only[7], 0);
        assert_eq!(min_only[8], 0);

        // 单轴设置 max 且另一轴无上限，同时验证 max < min 钳制
        let partial_max = encode_x11_wm_normal_hints(800, 600, Some(500), None, 1.0);
        assert_eq!(
            partial_max[0],
            X11_WM_SIZE_HINT_P_MIN_SIZE | X11_WM_SIZE_HINT_P_MAX_SIZE
        );
        assert_eq!(partial_max[7], 800);
        assert_eq!(partial_max[8], i32::MAX as u32);

        // 全清除后 flags 与尺寸均为 0
        let cleared = encode_x11_wm_normal_hints(0, 0, None, None, 1.0);
        assert_eq!(cleared, [0u32; 18]);
    }

    #[test]
    fn linux_backend_global_positioning_capability_matches_protocol() {
        assert!(LinuxBackendKind::X11.supports_global_window_positioning());
        assert!(!LinuxBackendKind::Wayland.supports_global_window_positioning());
    }

    #[test]
    fn interactive_resize_rect_clamped_respects_max_bounds() {
        let start = ScreenRect::new(100, 200, 800, 600);
        assert_eq!(
            compute_interactive_resize_rect_clamped(
                start,
                ResizeDirection::SouthEast,
                1000,
                1000,
                400,
                300,
                Some(1200),
                Some(900),
            ),
            ScreenRect::new(100, 200, 1200, 900)
        );
        assert_eq!(
            compute_interactive_resize_rect_clamped(
                start,
                ResizeDirection::NorthWest,
                -1000,
                -1000,
                400,
                300,
                Some(1000),
                Some(800),
            ),
            ScreenRect::new(-100, 0, 1000, 800)
        );
    }
}
