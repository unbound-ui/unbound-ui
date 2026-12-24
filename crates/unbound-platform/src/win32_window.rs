//! 原生 Win32 窗口句柄与操作封装。
//!
//! 替代 `winit::window::Window`，基于官方 `windows` crate（0.62.2）直接管理窗口状态、
//! 光标、IME 候选框位置、原生标题栏拖拽/边缘调整大小以及平滑关闭请求。

use std::cell::Cell;
use std::num::NonZeroIsize;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};

use crate::content_shield::{
    DwmCloakState, IconicPlaceholderSpec, WindowContentShieldControl, WindowContentShieldPolicy,
    invalidate_window_iconic_bitmaps, query_window_dwm_cloak_state, set_window_dwm_cloaked,
    set_window_iconic_representation,
};
#[cfg(not(windows))]
use crate::floating::Win32FullscreenSnapshot;
use crate::floating::{
    FloatingWindowCapabilities, FullscreenStateMachine, MonitorBounds, MonitorWorkArea,
};
use crate::resize::Extent;
use crate::window::{PlatformError, ScreenRect, WindowRegion};

/// 用于从后台线程唤醒 Win32 消息循环的自定义窗口消息。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const WM_APP_WAKE: u32 = 0x8001; // WM_APP + 1

/// 原生窗口唯一标识（对应 Win32 `HWND` 整数值）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub isize);

/// 窗口物理像素尺寸。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalSize {
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

impl From<Extent> for PhysicalSize {
    fn from(extent: Extent) -> Self {
        Self {
            width: extent.width,
            height: extent.height,
        }
    }
}

/// 窗口物理像素位置。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PhysicalPosition {
    pub x: i32,
    pub y: i32,
}

impl PhysicalPosition {
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// 窗口光标图标。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CursorIcon {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Crosshair,
    Move,
    NsResize,
    EwResize,
    NwseResize,
    NeswResize,
    NotAllowed,
    /// 隐藏光标（沉浸式视口静止自动隐藏时使用）。
    Hidden,
    /// 已注册的自定义 RGBA 位图光标 ID。
    Custom(u16),
}

impl CursorIcon {
    /// 自定义光标在原子 `u32` 编码中的高位标记。
    const CUSTOM_TAG: u32 = 0x1_0000;

    /// 将 [`CursorIcon`] 编码为原子 `u32`（标准光标占 `0..=11`，自定义光标为 `0x10000 | id`）。
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::Pointer => 1,
            Self::Text => 2,
            Self::Grab => 3,
            Self::Grabbing => 4,
            Self::Crosshair => 5,
            Self::Move => 6,
            Self::NsResize => 7,
            Self::EwResize => 8,
            Self::NwseResize => 9,
            Self::NeswResize => 10,
            Self::NotAllowed => 11,
            Self::Hidden => 12,
            Self::Custom(id) => Self::CUSTOM_TAG | (id as u32),
        }
    }

    /// 从原子 `u32` 编码还原 [`CursorIcon`]；未知编码安全回退至 [`Self::Default`]。
    #[must_use]
    pub const fn from_u32(raw: u32) -> Self {
        if (raw & 0xFFFF_0000) == Self::CUSTOM_TAG {
            return Self::Custom((raw & 0xFFFF) as u16);
        }
        match raw {
            1 => Self::Pointer,
            2 => Self::Text,
            3 => Self::Grab,
            4 => Self::Grabbing,
            5 => Self::Crosshair,
            6 => Self::Move,
            7 => Self::NsResize,
            8 => Self::EwResize,
            9 => Self::NwseResize,
            10 => Self::NeswResize,
            11 => Self::NotAllowed,
            12 => Self::Hidden,
            _ => Self::Default,
        }
    }
}

/// 窗口边缘调整方向。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeDirection {
    North,
    South,
    West,
    East,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

/// Win32 跨 DPI 程序化外框防覆写守卫的默认有效窗口期。
pub const DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL: Duration = Duration::from_millis(500);

/// `WM_DPICHANGED` 回调在评估一次性防覆写守卫后的外框处置决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DpiChangeBoundsDecision {
    /// 守卫未命中（未挂载、已消费、已主动失效或已超时），按系统默认采用 `suggested` 矩形。
    UseSystemSuggested,
    /// 守卫命中并已一次性消费：拒收系统 `suggested` 矩形，维持程序下发的目标外框。
    PreserveProgrammaticRect(ScreenRect),
}

/// Win32 跨 DPI 程序化原子改窗的一次性防覆写守卫。
///
/// 当程序主动调用 `set_outer_rect` 或带 `normal_bounds` 的退最大化落位跨越 DPI 边界时，
/// 系统会在同帧内触发 `WM_DPICHANGED` 并携带可能偏移的 `suggested` 矩形；本守卫确保
/// 仅在程序化下发后的短暂窗口内拦截这一次系统覆写，并在消费、超时或用户开始手动拖拽
/// （`WM_ENTERSIZEMOVE`）后立即恢复默认行为。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgrammaticBoundsGuard {
    armed: Option<(ScreenRect, Instant)>,
}

impl ProgrammaticBoundsGuard {
    /// 创建初始未挂载状态的防覆写守卫。
    #[must_use]
    pub const fn new() -> Self {
        Self { armed: None }
    }

    /// 挂载（或覆写刷新）一次性目标物理外框与挂载时间戳。
    pub fn arm(&mut self, target_rect: ScreenRect, now: Instant) {
        self.armed = Some((target_rect, now));
    }

    /// 主动失效当前守卫（例如进入用户手动拖拽 `WM_ENTERSIZEMOVE` 时调用）。
    pub fn invalidate(&mut self) {
        self.armed = None;
    }

    /// 在指定时刻与有效期下查询守卫是否处于有效挂载状态。
    #[must_use]
    pub fn is_armed_at(&self, now: Instant, ttl: Duration) -> bool {
        self.armed
            .is_some_and(|(_, armed_at)| now.saturating_duration_since(armed_at) <= ttl)
    }

    /// 响应 `WM_DPICHANGED` 并按一次性消费语义返回外框处置决策。
    pub fn on_dpi_changed(&mut self, now: Instant, ttl: Duration) -> DpiChangeBoundsDecision {
        let Some((target_rect, armed_at)) = self.armed.take() else {
            return DpiChangeBoundsDecision::UseSystemSuggested;
        };
        if now.saturating_duration_since(armed_at) <= ttl {
            DpiChangeBoundsDecision::PreserveProgrammaticRect(target_rect)
        } else {
            DpiChangeBoundsDecision::UseSystemSuggested
        }
    }
}

/// Win32 窗口逻辑尺寸约束状态（与 `WM_GETMINMAXINFO` 共享）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Win32WindowSizeConstraints {
    /// 最小逻辑宽度（`0` 表示不限制）。
    pub min_width: u32,
    /// 最小逻辑高度（`0` 表示不限制）。
    pub min_height: u32,
    /// 最大逻辑宽度（`None` 或 `Some(0)` 表示不限制）。
    pub max_width: Option<u32>,
    /// 最大逻辑高度（`None` 或 `Some(0)` 表示不限制）。
    pub max_height: Option<u32>,
}

impl Win32WindowSizeConstraints {
    /// 以给定的初始最小/最大逻辑尺寸构造约束。
    #[must_use]
    pub const fn new(
        min_width: u32,
        min_height: u32,
        max_width: Option<u32>,
        max_height: Option<u32>,
    ) -> Self {
        let max_w = match max_width {
            Some(w) if w > 0 => Some(w),
            _ => None,
        };
        let max_h = match max_height {
            Some(h) if h > 0 => Some(h),
            _ => None,
        };
        Self {
            min_width,
            min_height,
            max_width: max_w,
            max_height: max_h,
        }
    }

    /// 运行时更新最小逻辑尺寸（`None` 表示清除最小尺寸限制）。
    pub fn set_min_size(&mut self, min_size: Option<(u32, u32)>) {
        let (w, h) = min_size.unwrap_or((0, 0));
        self.min_width = w;
        self.min_height = h;
    }

    /// 运行时更新最大逻辑尺寸（`None` 表示清除最大尺寸限制；单轴 `0` 同样视为不限制）。
    pub fn set_max_size(&mut self, max_size: Option<(u32, u32)>) {
        match max_size {
            Some((w, h)) => {
                self.max_width = (w > 0).then_some(w);
                self.max_height = (h > 0).then_some(h);
            }
            None => {
                self.max_width = None;
                self.max_height = None;
            }
        }
    }
}

/// `WM_GETMINMAXINFO` 物理跟踪尺寸计算结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Win32MinMaxTrackSizes {
    /// 最小跟踪物理宽度（`None` 表示保留系统默认值）。
    pub min_track_x: Option<i32>,
    /// 最小跟踪物理高度（`None` 表示保留系统默认值）。
    pub min_track_y: Option<i32>,
    /// 最大跟踪物理宽度（`None` 表示保留系统默认值）。
    pub max_track_x: Option<i32>,
    /// 最大跟踪物理高度（`None` 表示保留系统默认值）。
    pub max_track_y: Option<i32>,
}

impl Win32MinMaxTrackSizes {
    /// 是否存在任一需要写入 `MINMAXINFO` 的约束项。
    #[must_use]
    pub const fn has_any(&self) -> bool {
        self.min_track_x.is_some()
            || self.min_track_y.is_some()
            || self.max_track_x.is_some()
            || self.max_track_y.is_some()
    }
}

/// 根据窗口逻辑 min/max 约束、当前 DPI 缩放因子与非客户区边框增量计算 `WM_GETMINMAXINFO` 物理跟踪尺寸。
///
/// - 无边框窗口（`decorations == false`）忽略非客户区增量；
/// - 非法或非正的 `scale_factor` 自动回退至 `1.0`；
/// - 若同时设置了最小与最大约束且最大值小于最小值，则将最大值钳制至不低于最小值。
#[must_use]
pub fn compute_win32_minmax_track_sizes(
    constraints: Win32WindowSizeConstraints,
    scale_factor: f64,
    decorations: bool,
    frame_extra_w: i32,
    frame_extra_h: i32,
) -> Win32MinMaxTrackSizes {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let extra_w = if decorations { frame_extra_w.max(0) } else { 0 };
    let extra_h = if decorations { frame_extra_h.max(0) } else { 0 };

    let min_track_x = (constraints.min_width > 0).then(|| {
        ((f64::from(constraints.min_width) * scale).round().max(1.0) as i32).saturating_add(extra_w)
    });
    let min_track_y = (constraints.min_height > 0).then(|| {
        ((f64::from(constraints.min_height) * scale).round().max(1.0) as i32)
            .saturating_add(extra_h)
    });

    let max_track_x = constraints.max_width.filter(|&w| w > 0).map(|w| {
        let raw = ((f64::from(w) * scale).round().max(1.0) as i32).saturating_add(extra_w);
        min_track_x.map_or(raw, |min_x| raw.max(min_x))
    });
    let max_track_y = constraints.max_height.filter(|&h| h > 0).map(|h| {
        let raw = ((f64::from(h) * scale).round().max(1.0) as i32).saturating_add(extra_h);
        min_track_y.map_or(raw, |min_y| raw.max(min_y))
    });

    Win32MinMaxTrackSizes {
        min_track_x,
        min_track_y,
        max_track_x,
        max_track_y,
    }
}

/// 根据 `AdjustWindowRectExForDpi`（或等效外框调整结果）计算非客户区边框宽高差值。
///
/// 无边框窗口（`decorated == false`）恒返回 `(0, 0)`；有装饰窗口返回外框与客户区宽高之差并钳制非负。
#[must_use]
pub const fn compute_non_client_frame_extra(
    decorated: bool,
    adjusted_rect: (i32, i32, i32, i32),
    client_size: (i32, i32),
) -> (i32, i32) {
    if !decorated {
        return (0, 0);
    }
    let outer_w = adjusted_rect.2.saturating_sub(adjusted_rect.0);
    let outer_h = adjusted_rect.3.saturating_sub(adjusted_rect.1);
    let extra_w = outer_w.saturating_sub(client_size.0);
    let extra_h = outer_h.saturating_sub(client_size.1);
    (
        if extra_w > 0 { extra_w } else { 0 },
        if extra_h > 0 { extra_h } else { 0 },
    )
}

/// 与 `wnd_proc` 共享的 Win32 窗口几何控制状态（尺寸约束 + 跨 DPI 防覆写守卫）。
#[derive(Debug, Default)]
pub(crate) struct Win32WindowGeometryControl {
    pub(crate) constraints: Win32WindowSizeConstraints,
    pub(crate) programmatic_bounds_guard: ProgrammaticBoundsGuard,
}

impl Win32WindowGeometryControl {
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) const fn new(constraints: Win32WindowSizeConstraints) -> Self {
        Self {
            constraints,
            programmatic_bounds_guard: ProgrammaticBoundsGuard::new(),
        }
    }
}

/// Win32 `SetLayeredWindowAttributes` / `GetLayeredWindowAttributes` 透明度属性标志位（`LWA_ALPHA`）。
pub const WIN32_LWA_ALPHA: u32 = 0x0000_0002;

/// Win32 分层窗口属性快照（保存进入保捕获视觉隐身前的 `GetLayeredWindowAttributes` 状态）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32LayeredAttributesSnapshot {
    /// 原始颜色键（`COLORREF`）。
    pub color_key: u32,
    /// 原始不透明度（`0..=255`）。
    pub alpha: u8,
    /// 原始分层属性标志位（`LWA_COLORKEY` / `LWA_ALPHA` 组合）。
    pub flags: u32,
}

/// Win32 保捕获视觉隐身前的窗口扩展样式与透明度快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32VisualStealthSnapshot {
    /// 进入视觉隐身前的 `GWL_EXSTYLE` 原始值。
    pub original_ex_style: u32,
    /// 若进入隐身前窗口已带有 `WS_EX_LAYERED` 且成功读取分层属性，则保留该快照。
    pub original_layered_attributes: Option<Win32LayeredAttributesSnapshot>,
    /// 进入视觉隐身前的显式鼠标穿透状态，用于退出时判断隐身期间是否被外部改写。
    pub initial_explicit_click_through: bool,
}

/// Win32 保捕获视觉隐身状态迁移指令。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Win32VisualStealthTransition {
    /// 目标状态与当前状态一致，幂等无操作。
    Noop,
    /// 进入保捕获视觉隐身：附加 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 并将透明度置为 `0`，
    /// 全程严禁调用 `ShowWindow(SW_HIDE)`，确保源窗 `SetCapture` 不断裂。
    EnterStealth {
        /// 需写入 `GWL_EXSTYLE` 的扩展样式值。
        target_ex_style: u32,
        /// 需写入 `SetLayeredWindowAttributes` 的透明度（固定为 `0`）。
        stealth_alpha: u8,
    },
    /// 退出保捕获视觉隐身并幂等还原扩展样式与透明度。
    ExitStealth {
        /// 需写回 `GWL_EXSTYLE` 的扩展样式值（尊重隐身期间的显式鼠标穿透切换）。
        restore_ex_style: u32,
        /// 还原后若窗口仍带有 `WS_EX_LAYERED`，需恢复的分层属性。
        restore_layered_attributes: Option<Win32LayeredAttributesSnapshot>,
        /// 退出隐身清除了临时附加的 `WS_EX_LAYERED` 时为 `true`，指示重刷无边框 DWM 帧材质。
        needs_dwm_frame_refresh: bool,
    },
}

/// Win32 保捕获视觉隐身、半透明跟随与显式鼠标穿透协同状态机（纯逻辑，无 OS 依赖，可跨平台单测）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32VisualStealthStateMachine {
    /// 进入保捕获透明/隐身前保存的原始扩展样式与透明度快照；`Some` 表示已临时接管分层样式。
    snapshot: Option<Win32VisualStealthSnapshot>,
    /// 外部调用方显式请求的鼠标穿透状态（独立于视觉隐身附加的临时穿透）。
    explicit_click_through: bool,
    /// 当前是否处于保捕获完全隐身态（`alpha = 0` + 穿透）。
    stealth: bool,
    /// 当前目标保捕获不透明度（`0..=255`，`255` 表示不施加半透明覆写）。
    opacity_u8: u8,
}

impl Default for Win32VisualStealthStateMachine {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Win32VisualStealthStateMachine {
    /// 以指定的初始显式鼠标穿透状态构造状态机。
    #[must_use]
    pub const fn new(initial_click_through: bool) -> Self {
        Self {
            snapshot: None,
            explicit_click_through: initial_click_through,
            stealth: false,
            opacity_u8: 255,
        }
    }

    /// 当前是否处于保捕获视觉隐身态。
    #[must_use]
    pub const fn is_stealth(&self) -> bool {
        self.stealth
    }

    /// 当前是否处于任一保捕获分层覆写态（完全隐身或半透明跟随）。
    #[must_use]
    pub const fn is_layered_override_active(&self) -> bool {
        self.snapshot.is_some()
    }

    /// 当前目标保捕获不透明度（`0.0..=1.0`，默认 `1.0`）。
    #[must_use]
    pub fn visual_opacity(&self) -> f32 {
        f32::from(self.opacity_u8) / 255.0
    }

    /// 外部调用方显式设置的鼠标穿透开关状态。
    #[must_use]
    pub const fn is_explicit_click_through(&self) -> bool {
        self.explicit_click_through
    }

    /// 窗口当前实际生效的鼠标穿透状态（显式穿透或视觉隐身任一激活即为 `true`）。
    #[must_use]
    pub const fn effective_click_through(&self) -> bool {
        self.explicit_click_through || self.stealth
    }

    /// 读取当前保存的视觉隐身快照（仅在保捕获分层覆写态为 `Some`）。
    #[must_use]
    pub const fn snapshot(&self) -> Option<Win32VisualStealthSnapshot> {
        self.snapshot
    }

    /// 更新外部显式鼠标穿透开关；返回是否应立即下发至原生 `GWL_EXSTYLE`。
    ///
    /// 若窗口正处于保捕获视觉隐身或半透明态，则延迟至退出覆写态时统一生效，避免破坏分层样式。
    pub fn set_explicit_click_through(&mut self, click_through: bool) -> bool {
        self.explicit_click_through = click_through;
        !self.is_layered_override_active()
    }

    /// 切换保捕获视觉隐身状态，返回幂等迁移指令。
    pub fn set_stealth(
        &mut self,
        stealth: bool,
        current_ex_style: u32,
        current_layered_attributes: Option<Win32LayeredAttributesSnapshot>,
    ) -> Win32VisualStealthTransition {
        if self.stealth == stealth {
            return Win32VisualStealthTransition::Noop;
        }
        self.stealth = stealth;
        self.reconcile(current_ex_style, current_layered_attributes)
    }

    /// 更新保捕获半透明跟随不透明度（`0..=255`），返回幂等迁移指令。
    pub fn set_opacity_u8(
        &mut self,
        opacity_u8: u8,
        current_ex_style: u32,
        current_layered_attributes: Option<Win32LayeredAttributesSnapshot>,
    ) -> Win32VisualStealthTransition {
        if self.opacity_u8 == opacity_u8 {
            return Win32VisualStealthTransition::Noop;
        }
        self.opacity_u8 = opacity_u8;
        if self.stealth {
            // 处于完全隐身态时优先维持 `alpha = 0`，待退出隐身后再按 `opacity_u8` 收敛。
            return Win32VisualStealthTransition::Noop;
        }
        self.reconcile(current_ex_style, current_layered_attributes)
    }

    fn reconcile(
        &mut self,
        current_ex_style: u32,
        current_layered_attributes: Option<Win32LayeredAttributesSnapshot>,
    ) -> Win32VisualStealthTransition {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TRANSPARENT};

        if self.stealth || self.opacity_u8 < 255 {
            if self.snapshot.is_none() {
                let had_layered = (current_ex_style & WIN32_WS_EX_LAYERED) != 0;
                self.snapshot = Some(Win32VisualStealthSnapshot {
                    original_ex_style: current_ex_style,
                    original_layered_attributes: if had_layered {
                        current_layered_attributes
                    } else {
                        None
                    },
                    initial_explicit_click_through: self.explicit_click_through,
                });
            }
            let target_ex_style = if self.stealth || self.explicit_click_through {
                current_ex_style | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT
            } else {
                (current_ex_style | WIN32_WS_EX_LAYERED) & !WIN32_WS_EX_TRANSPARENT
            };
            let target_alpha = if self.stealth { 0 } else { self.opacity_u8 };
            return Win32VisualStealthTransition::EnterStealth {
                target_ex_style,
                stealth_alpha: target_alpha,
            };
        }

        let Some(snap) = self.snapshot.take() else {
            return Win32VisualStealthTransition::Noop;
        };

        let stealth_mask = WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        let restored_bits = if self.explicit_click_through == snap.initial_explicit_click_through {
            snap.original_ex_style
        } else if self.explicit_click_through {
            snap.original_ex_style | stealth_mask
        } else {
            snap.original_ex_style & !stealth_mask
        };
        // 仅按位还原 `WS_EX_LAYERED | WS_EX_TRANSPARENT`，保留覆写期间对 `WS_EX_TOPMOST` 等其他扩展样式位的实时修改。
        let restore_ex_style = (current_ex_style & !stealth_mask) | (restored_bits & stealth_mask);

        let keeps_layered = (restore_ex_style & WIN32_WS_EX_LAYERED) != 0;
        let restore_layered_attributes = if keeps_layered {
            Some(
                snap.original_layered_attributes
                    .unwrap_or(Win32LayeredAttributesSnapshot {
                        color_key: 0,
                        alpha: 255,
                        flags: WIN32_LWA_ALPHA,
                    }),
            )
        } else {
            None
        };

        Win32VisualStealthTransition::ExitStealth {
            restore_ex_style,
            restore_layered_attributes,
            needs_dwm_frame_refresh: !keeps_layered,
        }
    }

    /// DComp 无重定向位图模式下更新显式鼠标穿透开关，不触发 `WS_EX_LAYERED` 快照。
    pub fn set_explicit_click_through_dcomp(&mut self, click_through: bool) -> bool {
        self.explicit_click_through = click_through;
        self.effective_click_through()
    }

    /// DComp 无重定向位图模式下的视觉隐身切换：仅更新状态机并返回 `(effective_click_through, target_opacity)`，
    /// 不动态切换 `WS_EX_LAYERED`。
    pub fn set_stealth_dcomp(&mut self, stealth: bool) -> Option<(bool, f32)> {
        if self.stealth == stealth {
            return None;
        }
        self.stealth = stealth;
        let target_opacity = if stealth { 0.0 } else { self.visual_opacity() };
        Some((self.effective_click_through(), target_opacity))
    }

    /// DComp 无重定向位图模式下的透明度切换：仅更新状态机并返回需下发的不透明度，
    /// 隐身态下保持 `0.0` 不被覆写。
    pub fn set_opacity_u8_dcomp(&mut self, opacity_u8: u8) -> Option<f32> {
        if self.opacity_u8 == opacity_u8 {
            return None;
        }
        self.opacity_u8 = opacity_u8;
        if self.stealth {
            return None;
        }
        Some(self.visual_opacity())
    }
}

/// 为启用 `WS_EX_NOREDIRECTIONBITMAP` 的 DComp 窗口仅切换 `WS_EX_TRANSPARENT` 穿透位，
/// 保留其他扩展样式并绝不动态修改 `WS_EX_LAYERED`。
#[must_use]
pub const fn win32_dcomp_click_through_ex_style(current_ex_style: u32, click_through: bool) -> u32 {
    use crate::floating::WIN32_WS_EX_TRANSPARENT;
    if click_through {
        current_ex_style | WIN32_WS_EX_TRANSPARENT
    } else {
        current_ex_style & !WIN32_WS_EX_TRANSPARENT
    }
}

/// 原生 Win32 窗口句柄包装。
pub struct Window {
    hwnd: isize,
    hinstance: isize,
    decorated: bool,
    popup_id: Option<u64>,
    cursor: Arc<AtomicU32>,
    /// 与 `wnd_proc` 共享的鼠标穿透状态，用于 `WM_NCHITTEST` 即时返回 `HTTRANSPARENT`。
    click_through: Arc<AtomicBool>,
    /// 与 `wnd_proc` 共享的系统级真全屏状态标记。
    fullscreen: Arc<AtomicBool>,
    /// 与 `wnd_proc` 共享的尺寸约束与跨 DPI 防覆写守卫。
    geometry_control: Arc<Mutex<Win32WindowGeometryControl>>,
    /// 与 `wnd_proc` 共享的内容护盾策略、Cloak 状态与 Iconic 位图缓存。
    content_shield: Arc<Mutex<WindowContentShieldControl>>,
    /// 与 `wnd_proc` 共享的拖拽缩放不动边锚点位标志（[`crate::resize::ResizeAnchor`]）。
    resize_anchor: Arc<AtomicU8>,
    /// 窗口是否在 `CreateWindowExW` 创建时启用了 `WS_EX_NOREDIRECTIONBITMAP`（DComp 无重定向位图模式）。
    no_redirection_bitmap: bool,
    /// 与 `wnd_proc` / `FrameHitMetrics` 共享的 DirectComposition 轻量回调钩子槽。
    composition_hook: crate::resize::SharedWin32CompositionHook,
    /// 系统级真全屏状态机（保存全屏前的常规样式、外框与最大化状态）。
    fullscreen_state: Cell<FullscreenStateMachine>,
    /// 保捕获视觉隐身与显式鼠标穿透协同状态机。
    visual_stealth: Cell<Win32VisualStealthStateMachine>,
    /// 缓存最近一次同步到 Win32 的 IME 允许状态（`None` 表示尚未显式下发）。
    ime_allowed: Cell<Option<bool>>,
    /// 缓存正常（非最大化）窗口几何，用于最大化/还原时写入 `WINDOWPLACEMENT.rcNormalPosition`。
    normal_bounds_cache: Cell<Option<ScreenRect>>,
    redraw_requested: Arc<AtomicBool>,
    destroyed: Arc<AtomicBool>,
}

impl Window {
    #[cfg_attr(not(windows), allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        hwnd: isize,
        hinstance: isize,
        decorated: bool,
        cursor: Arc<AtomicU32>,
        click_through: Arc<AtomicBool>,
        fullscreen: Arc<AtomicBool>,
        geometry_control: Arc<Mutex<Win32WindowGeometryControl>>,
        redraw_requested: Arc<AtomicBool>,
        destroyed: Arc<AtomicBool>,
    ) -> Self {
        let initial_click_through = click_through.load(Ordering::Acquire);
        Self {
            hwnd,
            hinstance,
            decorated,
            popup_id: None,
            cursor,
            click_through,
            fullscreen,
            geometry_control,
            content_shield: Arc::new(Mutex::new(WindowContentShieldControl::default())),
            resize_anchor: Arc::new(AtomicU8::new(crate::resize::ResizeAnchor::NONE.to_bits())),
            no_redirection_bitmap: false,
            composition_hook: crate::resize::new_shared_composition_hook(),
            fullscreen_state: Cell::new(FullscreenStateMachine::default()),
            visual_stealth: Cell::new(Win32VisualStealthStateMachine::new(initial_click_through)),
            ime_allowed: Cell::new(None),
            normal_bounds_cache: Cell::new(None),
            redraw_requested,
            destroyed,
        }
    }

    /// 将当前窗口标记为指定业务浮层 ID 对应的原生弹出窗宿主。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn with_popup_id(mut self, popup_id: u64) -> Self {
        self.popup_id = Some(popup_id);
        self
    }

    /// 绑定与 `wnd_proc` 共享的内容护盾运行态容器。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn with_content_shield(
        mut self,
        content_shield: Arc<Mutex<WindowContentShieldControl>>,
    ) -> Self {
        self.content_shield = content_shield;
        self
    }

    /// 绑定与 `wnd_proc` 共享的拖拽缩放不动边锚点状态。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn with_resize_anchor(mut self, resize_anchor: Arc<AtomicU8>) -> Self {
        self.resize_anchor = resize_anchor;
        self
    }

    /// 标记当前窗口在 `CreateWindowExW` 创建时是否启用了 `WS_EX_NOREDIRECTIONBITMAP`。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn with_no_redirection_bitmap(mut self, enabled: bool) -> Self {
        self.no_redirection_bitmap = enabled;
        self
    }

    /// 绑定与 `wnd_proc` / `FrameHitMetrics` 共享的 DirectComposition 回调钩子槽。
    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn with_composition_hook(
        mut self,
        composition_hook: crate::resize::SharedWin32CompositionHook,
    ) -> Self {
        self.composition_hook = composition_hook;
        self
    }

    /// 查询当前窗口是否启用了 `WS_EX_NOREDIRECTIONBITMAP`。
    #[must_use]
    pub fn no_redirection_bitmap(&self) -> bool {
        self.no_redirection_bitmap
    }

    /// 安装或清除 DirectComposition 轻量回调钩子。
    pub fn set_composition_hook(&self, hook: Option<Arc<dyn crate::resize::Win32CompositionHook>>) {
        crate::resize::store_composition_hook(&self.composition_hook, hook);
    }

    /// 返回与 `wnd_proc` 共享的 DirectComposition 回调钩子槽句柄。
    #[must_use]
    pub fn composition_hook_slot(&self) -> crate::resize::SharedWin32CompositionHook {
        Arc::clone(&self.composition_hook)
    }

    /// 读取当前活跃的拖拽缩放不动边锚点。
    #[must_use]
    pub fn resize_anchor(&self) -> crate::resize::ResizeAnchor {
        crate::resize::ResizeAnchor::from_bits(self.resize_anchor.load(Ordering::Acquire))
    }

    /// 当前窗口是否为无激活越界原生弹出窗。
    #[must_use]
    pub fn is_popup(&self) -> bool {
        self.popup_id.is_some()
    }

    /// 若当前窗口为原生弹出窗，返回其绑定的业务浮层 ID。
    #[must_use]
    pub fn popup_id(&self) -> Option<u64> {
        self.popup_id
    }

    /// 返回窗口唯一标识。
    #[must_use]
    pub fn id(&self) -> WindowId {
        WindowId(self.hwnd)
    }

    /// 返回原生 Win32 `HWND`（以 `isize` 表示）。
    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// 获取当前选中的光标样式。
    #[must_use]
    pub fn current_cursor(&self) -> CursorIcon {
        CursorIcon::from_u32(self.cursor.load(Ordering::Acquire))
    }

    /// 获取客户区物理像素尺寸。
    #[must_use]
    pub fn inner_size(&self) -> PhysicalSize {
        #[cfg(windows)]
        {
            win32::client_size(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            PhysicalSize::new(1, 1)
        }
    }

    /// 获取客户区在屏幕坐标系中的物理矩形。
    ///
    /// 供依赖屏幕锚点的后景（例如按主屏壁纸取样的自绘纹理）使用；布局仍只消费逻辑视口。
    #[must_use]
    pub fn client_rect_on_screen(&self) -> ScreenRect {
        #[cfg(windows)]
        {
            win32::client_rect_on_screen(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            let size = self.inner_size();
            ScreenRect::new(0, 0, size.width, size.height)
        }
    }

    /// 获取窗口当前 DPI 缩放因子（`1.0` 对应 96 DPI）。
    #[must_use]
    pub fn scale_factor(&self) -> f64 {
        #[cfg(windows)]
        {
            win32::scale_factor(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            1.0
        }
    }

    /// 获取窗口所在显示器的垂直刷新率（Hz，已钳制至 `24.0..=1000.0`，查询失败时兜底 `60.0`）。
    #[must_use]
    pub fn refresh_rate_hz(&self) -> Option<f32> {
        #[cfg(windows)]
        {
            win32::refresh_rate_hz(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            Some(crate::pacing::DEFAULT_DISPLAY_REFRESH_HZ)
        }
    }

    /// 窗口当前是否可见。
    #[must_use]
    pub fn is_visible(&self) -> Option<bool> {
        #[cfg(windows)]
        {
            Some(win32::is_visible(self.hwnd))
        }
        #[cfg(not(windows))]
        {
            Some(true)
        }
    }

    /// 窗口当前是否处于最大化状态。
    #[must_use]
    pub fn is_maximized(&self) -> bool {
        #[cfg(windows)]
        {
            win32::is_maximized(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 窗口当前是否处于最小化状态。
    #[must_use]
    pub fn is_minimized(&self) -> bool {
        #[cfg(windows)]
        {
            win32::is_minimized(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 获取窗口外框左上角在屏幕物理坐标系中的位置。
    #[must_use]
    pub fn outer_position(&self) -> Option<(i32, i32)> {
        #[cfg(windows)]
        {
            win32::outer_position(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 获取窗口在非最大化普通状态下的外框矩形（Windows 下通过 `GetWindowPlacement` 查询）。
    ///
    /// 当窗口尚未可见或已处于最大化态且内部缓存持有显式记录的常规外框时，优先返回缓存，
    /// 防止隐藏延迟最大化预置路径中的 `SetWindowPos(..., work_rect)` 污染还原几何；
    /// 当窗口处于可见且非最大化态时，读取原生 `rcNormalPosition` 并同步刷新缓存。
    #[must_use]
    pub fn normal_bounds(&self) -> Option<ScreenRect> {
        #[cfg(windows)]
        {
            let cached = self.normal_bounds_cache.get();
            let visible = win32::is_visible(self.hwnd);
            let maximized = win32::is_maximized(self.hwnd);
            if (!visible || maximized) && cached.is_some() {
                return cached;
            }
            let native = win32::normal_bounds(self.hwnd);
            let (resolved, should_update_cache) =
                resolve_normal_bounds(visible, maximized, cached, native);
            if should_update_cache {
                self.normal_bounds_cache.set(resolved);
            }
            resolved
        }
        #[cfg(not(windows))]
        {
            self.normal_bounds_cache.get()
        }
    }

    /// 设置窗口外框左上角在屏幕物理坐标系中的位置。
    pub fn set_outer_position(&self, x: i32, y: i32) {
        #[cfg(windows)]
        win32::set_outer_position(self.hwnd, x, y);
        #[cfg(not(windows))]
        let _ = (x, y);
    }

    /// 设置窗口客户区物理像素尺寸。
    pub fn set_inner_size(&self, width: u32, height: u32) {
        #[cfg(windows)]
        win32::set_inner_size(self.hwnd, width, height);
        #[cfg(not(windows))]
        let _ = (width, height);
    }

    /// 恢复隐藏或最小化的窗口并将其激活置顶到前台。
    pub fn activate_foreground(&self) {
        #[cfg(windows)]
        win32::activate_foreground(self.hwnd);
    }

    /// 窗口是否使用系统原生装饰（标题栏与边框）。
    #[must_use]
    pub fn is_decorated(&self) -> bool {
        self.decorated
    }

    /// 设置窗口可见性。
    pub fn set_visible(&self, visible: bool) {
        #[cfg(windows)]
        win32::set_visible(self.hwnd, visible);
        #[cfg(not(windows))]
        let _ = visible;
    }

    /// 设置窗口可见性且不抢占前台焦点。
    pub fn set_visible_no_activate(&self, visible: bool) {
        #[cfg(windows)]
        win32::set_visible_no_activate(self.hwnd, visible);
        #[cfg(not(windows))]
        let _ = visible;
    }

    /// 运行时无闪烁切换窗口是否全局置顶。
    pub fn set_always_on_top(&self, topmost: bool) {
        #[cfg(windows)]
        win32::set_always_on_top(self.hwnd, topmost);
        #[cfg(not(windows))]
        let _ = topmost;
    }

    /// Returns whether this window currently has the `WS_EX_TOPMOST` style bit set.
    #[must_use]
    pub fn is_always_on_top(&self) -> bool {
        #[cfg(windows)]
        {
            win32::is_always_on_top(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 运行时无闪烁切换窗口鼠标穿透状态。
    pub fn set_click_through(&self, click_through: bool) {
        if self.no_redirection_bitmap {
            let mut sm = self.visual_stealth.get();
            let effective = sm.set_explicit_click_through_dcomp(click_through);
            self.visual_stealth.set(sm);
            self.click_through.store(effective, Ordering::Release);
            #[cfg(windows)]
            win32::set_dcomp_click_through(self.hwnd, effective);
            return;
        }
        let mut sm = self.visual_stealth.get();
        let apply_now = sm.set_explicit_click_through(click_through);
        self.visual_stealth.set(sm);
        self.click_through
            .store(sm.effective_click_through(), Ordering::Release);
        #[cfg(windows)]
        if apply_now {
            win32::set_click_through(self.hwnd, self.decorated, click_through);
        }
        #[cfg(not(windows))]
        let _ = apply_now;
    }

    /// 查询窗口当前是否显式启用了鼠标穿透开关。
    #[must_use]
    pub fn is_click_through(&self) -> bool {
        self.visual_stealth.get().is_explicit_click_through()
    }

    /// 切换保捕获视觉隐身状态（Win32 传统路径通过 `WS_EX_LAYERED` + `alpha=0` + `WS_EX_TRANSPARENT`，
    /// DComp 无重定向位图路径通过 `Win32CompositionHook::set_visual_opacity` + 仅 `WS_EX_TRANSPARENT`，
    /// 全程不调用 `SW_HIDE` 以保留源窗 `SetCapture`，且不耦合 `DWMWA_CLOAK`）。
    pub fn set_visual_stealth(&self, stealth: bool) {
        if self.no_redirection_bitmap {
            let mut sm = self.visual_stealth.get();
            let Some((effective_click_through, target_opacity)) = sm.set_stealth_dcomp(stealth)
            else {
                return;
            };
            self.visual_stealth.set(sm);
            self.click_through
                .store(effective_click_through, Ordering::Release);
            #[cfg(windows)]
            win32::set_dcomp_click_through(self.hwnd, effective_click_through);
            if let Some(hook) = crate::resize::load_composition_hook(&self.composition_hook) {
                hook.set_visual_opacity(target_opacity);
            }
            return;
        }
        let mut sm = self.visual_stealth.get();
        #[cfg(windows)]
        let (current_ex_style, current_layered_attrs) = if stealth != sm.is_stealth() {
            if !sm.is_layered_override_active() {
                win32::query_visual_stealth_inputs(self.hwnd)
            } else {
                (win32::query_ex_style(self.hwnd), None)
            }
        } else {
            (0, None)
        };
        #[cfg(not(windows))]
        let (current_ex_style, current_layered_attrs) = (0, None);

        let transition = sm.set_stealth(stealth, current_ex_style, current_layered_attrs);
        self.visual_stealth.set(sm);
        self.click_through
            .store(sm.effective_click_through(), Ordering::Release);
        #[cfg(windows)]
        win32::apply_visual_stealth_transition(self.hwnd, self.decorated, transition);
        #[cfg(not(windows))]
        let _ = transition;
    }

    /// 查询窗口当前是否处于保捕获视觉隐身状态。
    #[must_use]
    pub fn is_visual_stealth(&self) -> bool {
        self.visual_stealth.get().is_stealth()
    }

    /// 设置保捕获半透明跟随不透明度（`0.0..=1.0`，`1.0` 幂等还原原始样式与不透明度）。
    pub fn set_visual_opacity(&self, opacity: f32) {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let alpha_u8 = (clamped * 255.0).round().clamp(0.0, 255.0) as u8;
        if self.no_redirection_bitmap {
            let mut sm = self.visual_stealth.get();
            let target_opacity = sm.set_opacity_u8_dcomp(alpha_u8);
            self.visual_stealth.set(sm);
            if let Some(opacity) = target_opacity
                && let Some(hook) = crate::resize::load_composition_hook(&self.composition_hook)
            {
                hook.set_visual_opacity(opacity);
            }
            return;
        }
        let mut sm = self.visual_stealth.get();
        #[cfg(windows)]
        let (current_ex_style, current_layered_attrs) = if !sm.is_layered_override_active() {
            win32::query_visual_stealth_inputs(self.hwnd)
        } else {
            (win32::query_ex_style(self.hwnd), None)
        };
        #[cfg(not(windows))]
        let (current_ex_style, current_layered_attrs) = (0, None);

        let transition = sm.set_opacity_u8(alpha_u8, current_ex_style, current_layered_attrs);
        self.visual_stealth.set(sm);
        self.click_through
            .store(sm.effective_click_through(), Ordering::Release);
        #[cfg(windows)]
        win32::apply_visual_stealth_transition(self.hwnd, self.decorated, transition);
        #[cfg(not(windows))]
        let _ = transition;
    }

    /// 查询窗口当前保捕获不透明度（`0.0..=1.0`，默认 `1.0`）。
    #[must_use]
    pub fn visual_opacity(&self) -> f32 {
        self.visual_stealth.get().visual_opacity()
    }

    /// 设置原生窗口的物理像素裁剪区域；传入 `None` 时清除裁剪并恢复完整窗口外形。
    pub fn set_window_region(&self, region: Option<&WindowRegion>) {
        #[cfg(windows)]
        win32::set_window_region(self.hwnd, self.decorated, region);
        #[cfg(not(windows))]
        let _ = region;
    }

    /// 运行时动态更新窗口最小逻辑尺寸（`None` 表示取消最小尺寸限制）。
    pub fn set_min_size(&self, min_size: Option<(u32, u32)>) {
        if let Ok(mut ctrl) = self.geometry_control.lock() {
            ctrl.constraints.set_min_size(min_size);
        }
    }

    /// 运行时动态更新窗口最大逻辑尺寸（`None` 表示取消最大尺寸限制）。
    pub fn set_max_size(&self, max_size: Option<(u32, u32)>) {
        if let Ok(mut ctrl) = self.geometry_control.lock() {
            ctrl.constraints.set_max_size(max_size);
        }
    }

    /// 运行时设置窗口外框在屏幕坐标系中的物理矩形（不激活窗口）。
    ///
    /// 调用 `SetWindowPos` 前会挂载一次性 `programmatic_bounds_guard` 并在进入 Win32
    /// 调用前释放锁（避免同步重入 `WM_DPICHANGED` 死锁），防止跨 DPI 移动时被系统
    /// `suggested` 矩形覆写目标外框。
    pub fn set_outer_rect(&self, rect: ScreenRect) {
        if let Ok(mut ctrl) = self.geometry_control.lock() {
            ctrl.programmatic_bounds_guard.arm(rect, Instant::now());
        }
        #[cfg(windows)]
        win32::set_outer_rect(self.hwnd, rect);
    }

    /// 查询当前窗口后端的浮窗能力描述。
    #[must_use]
    pub fn capabilities(&self) -> FloatingWindowCapabilities {
        FloatingWindowCapabilities::win32_full()
    }

    /// 查询当前窗口所在显示器的工作区与 DPI 信息。
    #[must_use]
    pub fn work_area(&self) -> Option<MonitorWorkArea> {
        #[cfg(windows)]
        {
            win32::work_area_for_window(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// 查询当前窗口所在显示器的完整物理边界（`rcMonitor`）与工作区（`rcWork`）。
    #[must_use]
    pub fn monitor_bounds(&self) -> Option<MonitorBounds> {
        self.work_area().map(MonitorBounds::from)
    }

    /// 当前窗口是否处于系统级真全屏状态。
    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.load(Ordering::Acquire)
    }

    /// 切换系统级真全屏状态。
    ///
    /// 进入全屏前会记录常规外框、样式与最大化状态并切换无边框铺满所在显示器 `rcMonitor`；
    /// 退出全屏时无损还原进入前的样式、外框与最大化状态。
    pub fn set_fullscreen(&self, fullscreen: bool) {
        let mut sm = self.fullscreen_state.get();
        if fullscreen {
            if sm.is_fullscreen() {
                return;
            }
            #[cfg(windows)]
            {
                let Some((snapshot, monitor_rect)) = win32::capture_fullscreen_snapshot(self.hwnd)
                else {
                    return;
                };
                if let Some(transition) = sm.enter(snapshot, monitor_rect) {
                    self.fullscreen_state.set(sm);
                    self.fullscreen.store(true, Ordering::Release);
                    win32::apply_fullscreen_enter(self.hwnd, transition, snapshot.was_maximized);
                }
            }
            #[cfg(not(windows))]
            {
                let snapshot = Win32FullscreenSnapshot {
                    style: 0,
                    ex_style: 0,
                    was_maximized: false,
                    outer_rect: self.client_rect_on_screen(),
                };
                if sm.enter(snapshot, snapshot.outer_rect).is_some() {
                    self.fullscreen_state.set(sm);
                    self.fullscreen.store(true, Ordering::Release);
                }
            }
        } else if let Some(restore) = sm.exit() {
            self.fullscreen_state.set(sm);
            self.fullscreen.store(false, Ordering::Release);
            #[cfg(windows)]
            win32::apply_fullscreen_exit(self.hwnd, restore);
            #[cfg(not(windows))]
            let _ = restore;
        }
    }

    /// 最小化或恢复窗口。
    pub fn set_minimized(&self, minimized: bool) {
        #[cfg(windows)]
        win32::set_minimized(self.hwnd, minimized);
        #[cfg(not(windows))]
        let _ = minimized;
    }

    /// 显式记录或更新正常窗口几何（供后续最大化与还原保留 `rcNormalPosition`）。
    pub fn set_normal_bounds(&self, bounds: ScreenRect) {
        self.normal_bounds_cache.set(Some(bounds));
    }

    /// 最大化或恢复窗口（保留已记录的正常窗口几何）。
    pub fn set_maximized(&self, maximized: bool) {
        self.set_maximized_with_bounds(maximized, None);
    }

    /// 最大化或恢复窗口，并可显式同步 `WINDOWPLACEMENT.rcNormalPosition`。
    ///
    /// 退出最大化且携带目标 `normal_bounds` 时，同样提前挂载一次性
    /// `programmatic_bounds_guard`，防止跨 DPI 退最大化直落时被系统 `WM_DPICHANGED` 覆写。
    pub fn set_maximized_with_bounds(&self, maximized: bool, normal_bounds: Option<ScreenRect>) {
        let effective_normal = normal_bounds.or_else(|| self.normal_bounds_cache.get());
        if let Some(b) = normal_bounds {
            self.normal_bounds_cache.set(Some(b));
        }
        if !maximized
            && let Some(target_rect) = effective_normal
            && let Ok(mut ctrl) = self.geometry_control.lock()
        {
            ctrl.programmatic_bounds_guard
                .arm(target_rect, Instant::now());
        }
        #[cfg(windows)]
        win32::set_maximized_with_bounds(self.hwnd, maximized, effective_normal);
        #[cfg(not(windows))]
        let _ = (maximized, effective_normal);
    }

    /// 更新窗口标题（同步显示在任务栏与 Alt+Tab 切换器中）。
    pub fn set_title(&self, title: &str) {
        #[cfg(windows)]
        win32::set_title(self.hwnd, title);
        #[cfg(not(windows))]
        let _ = title;
    }

    /// 更新窗口光标样式。
    pub fn set_cursor(&self, cursor: CursorIcon) {
        self.cursor.store(cursor.to_u32(), Ordering::Release);
        #[cfg(windows)]
        win32::apply_cursor(cursor);
    }

    /// 请求在下一轮循环重绘一帧。
    pub fn request_redraw(&self) {
        self.redraw_requested.store(true, Ordering::Release);
        #[cfg(windows)]
        win32::wake_redraw(self.hwnd);
    }

    /// 向窗口投递原生 `WM_CLOSE`，走统一关闭流程。
    pub fn request_close(&self) {
        #[cfg(windows)]
        win32::post_close(self.hwnd);
    }

    /// 窗口是否已被销毁。
    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::Acquire)
    }

    /// 启动系统原生标题栏拖拽移动（支持 Aero Snap）。
    pub fn drag_window(&self) -> Result<(), PlatformError> {
        #[cfg(windows)]
        {
            win32::drag_window(self.hwnd);
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Err(PlatformError::Window(
                "drag_window is only supported on Windows".to_string(),
            ))
        }
    }

    /// 启动系统原生窗口边缘拖拽缩放。
    pub fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), PlatformError> {
        #[cfg(windows)]
        {
            win32::drag_resize_window(self.hwnd, direction);
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = direction;
            Err(PlatformError::Window(
                "drag_resize_window is only supported on Windows".to_string(),
            ))
        }
    }

    /// 在指定逻辑坐标处弹出 Win32 原生系统窗口菜单（还原 / 移动 / 大小 / 最小化 / 最大化 / 关闭）。
    ///
    /// 当 `logical_pos` 为 `None` 时回退至当前鼠标屏幕位置（若查询失败则回退至客户区左上角）。
    pub fn show_system_menu(&self, logical_pos: Option<(f32, f32)>) {
        #[cfg(windows)]
        show_system_menu_for_hwnd(win32::hwnd_from_isize(self.hwnd), logical_pos);
        #[cfg(not(windows))]
        let _ = logical_pos;
    }

    /// 启用或禁用输入法（IME）组合输入。
    pub fn set_ime_allowed(&self, allowed: bool) {
        if self.ime_allowed.get() == Some(allowed) {
            return;
        }
        self.ime_allowed.set(Some(allowed));
        #[cfg(windows)]
        win32::set_ime_allowed(self.hwnd, allowed);
    }

    /// 设置输入法候选框位置（物理像素坐标）。
    pub fn set_ime_cursor_area(&self, position: PhysicalPosition, size: PhysicalSize) {
        #[cfg(windows)]
        win32::set_ime_cursor_area(self.hwnd, position, size);
        #[cfg(not(windows))]
        let _ = (position, size);
    }

    /// 拖拽期显式启用原生窗口鼠标捕获（`SetCapture`），防止快速拖出客户区触发假性离窗中断。
    pub fn set_mouse_capture(&self) {
        #[cfg(windows)]
        win32::set_mouse_capture(self.hwnd);
    }

    /// 释放本窗口持有的原生鼠标捕获（`ReleaseCapture`）。
    pub fn release_mouse_capture(&self) {
        #[cfg(windows)]
        win32::release_mouse_capture(self.hwnd);
    }

    /// 查询当前窗口是否正持有原生鼠标捕获（`GetCapture() == hwnd`）。
    #[must_use]
    pub fn has_mouse_capture(&self) -> bool {
        #[cfg(windows)]
        {
            win32::has_mouse_capture(self.hwnd)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// 切换窗口的 `DWMWA_CLOAK` 视觉隐身状态（非 Windows 或无效句柄安全降级返回 `false`）。
    pub fn set_dwm_cloaked(&self, cloaked: bool) -> bool {
        let applied = set_window_dwm_cloaked(self.hwnd, cloaked);
        if let Ok(mut ctrl) = self.content_shield.lock() {
            ctrl.cloaked = cloaked;
        }
        applied
    }

    /// 查询窗口当前是否由框架施加了 `DWMWA_CLOAK` 隐身标记。
    #[must_use]
    pub fn is_dwm_cloaked(&self) -> bool {
        self.content_shield
            .lock()
            .map(|ctrl| ctrl.cloaked)
            .unwrap_or(false)
    }

    /// 向系统查询窗口当前的 `DWMWA_CLOAKED` 归因状态（区分 `APP`、`SHELL` 与 `INHERITED`）。
    #[must_use]
    pub fn query_dwm_cloak_state(&self) -> DwmCloakState {
        query_window_dwm_cloak_state(self.hwnd)
    }

    /// 设置窗口的自动内容护盾触发策略。
    pub fn set_content_shield_policy(&self, policy: WindowContentShieldPolicy) {
        if let Ok(mut ctrl) = self.content_shield.lock() {
            ctrl.policy = policy;
        }
    }

    /// 读取当前生效的自动内容护盾触发策略。
    #[must_use]
    pub fn content_shield_policy(&self) -> WindowContentShieldPolicy {
        self.content_shield
            .lock()
            .map(|ctrl| ctrl.policy)
            .unwrap_or_default()
    }

    /// 查询窗口是否已被标记为「解除 Cloak 前必须先完成干净帧呈像」。
    #[must_use]
    pub fn needs_clean_present_before_uncloak(&self) -> bool {
        self.content_shield
            .lock()
            .map(|ctrl| ctrl.needs_clean_present_before_uncloak)
            .unwrap_or(false)
    }

    /// 显式置位或清除「解除 Cloak 前必须先完成干净帧呈像」标记。
    pub fn set_needs_clean_present_before_uncloak(&self, needs: bool) {
        if let Ok(mut ctrl) = self.content_shield.lock() {
            ctrl.needs_clean_present_before_uncloak = needs;
        }
    }

    /// 启用或停用窗口的 DWM Iconic 自定义占位缩略图接管（并可选更新占位外观规格）。
    pub fn set_iconic_representation(
        &self,
        enabled: bool,
        spec: Option<IconicPlaceholderSpec>,
    ) -> bool {
        if let Ok(mut ctrl) = self.content_shield.lock() {
            if let Some(next_spec) = spec {
                ctrl.iconic_spec = next_spec;
            }
            ctrl.iconic_representation_enabled = enabled;
            if !enabled {
                ctrl.iconic_cache.clear();
            }
        }
        set_window_iconic_representation(self.hwnd, enabled)
    }

    /// 查询窗口当前是否启用了 DWM Iconic 自定义占位缩略图。
    #[must_use]
    pub fn is_iconic_representation_enabled(&self) -> bool {
        self.content_shield
            .lock()
            .map(|ctrl| ctrl.iconic_representation_enabled)
            .unwrap_or(false)
    }

    /// 更新 Iconic 占位缩略图外观规格；若当前已启用 Iconic 占位且规格变化，同步通知 DWM 失效旧缓存。
    pub fn set_iconic_placeholder_spec(&self, spec: IconicPlaceholderSpec) {
        let should_invalidate = if let Ok(mut ctrl) = self.content_shield.lock() {
            let changed = ctrl.iconic_spec != spec;
            ctrl.iconic_spec = spec;
            changed && ctrl.iconic_representation_enabled
        } else {
            false
        };
        if should_invalidate {
            let _ = invalidate_window_iconic_bitmaps(self.hwnd);
        }
    }

    /// 读取当前配置的 Iconic 占位缩略图外观规格。
    #[must_use]
    pub fn iconic_placeholder_spec(&self) -> IconicPlaceholderSpec {
        self.content_shield
            .lock()
            .map(|ctrl| ctrl.iconic_spec)
            .unwrap_or_default()
    }

    /// 主动通知 DWM 失效窗口的 Iconic 缩略图与实时预览位图缓存。
    pub fn invalidate_iconic_bitmaps(&self) -> bool {
        invalidate_window_iconic_bitmaps(self.hwnd)
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let Some(hwnd) = NonZeroIsize::new(self.hwnd) else {
            return Err(HandleError::Unavailable);
        };
        let mut handle = Win32WindowHandle::new(hwnd);
        handle.hinstance = NonZeroIsize::new(self.hinstance);
        let raw = RawWindowHandle::Win32(handle);
        // SAFETY: `self.hwnd` 在 `Window` 生命周期内为有效的 Win32 窗口句柄。
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = RawDisplayHandle::Windows(WindowsDisplayHandle::new());
        // SAFETY: Windows 显示句柄为空标记结构体，无生命周期约束。
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

#[cfg(windows)]
pub(crate) use win32::show_system_menu_for_hwnd;

#[cfg(windows)]
pub(crate) mod win32 {
    use super::*;
    use crate::floating::{
        Win32FullscreenRestore, Win32FullscreenSnapshot, Win32FullscreenTransition,
        win32_click_through_ex_style,
    };
    use crate::window::WindowRegionShape;
    use core::ffi::c_void;

    use ::windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
    use ::windows::Win32::Graphics::Gdi::{
        ALTERNATE, ClientToScreen, CombineRgn, CreatePolygonRgn, CreateRectRgn, DEVMODEW,
        DeleteObject, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetDC,
        GetDeviceCaps, GetMonitorInfoW, HDC, HGDIOBJ, HMONITOR, HRGN, InvalidateRect,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow, RGN_OR,
        ReleaseDC, SetWindowRgn, VREFRESH,
    };
    use ::windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use ::windows::Win32::UI::Input::Ime::{
        CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, HIMC, IACE_CHILDREN, IACE_DEFAULT,
        ImmAssociateContextEx, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow,
        ImmSetCompositionWindow,
    };
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        ReleaseCapture, SendInput, SetActiveWindow, SetCapture, VIRTUAL_KEY, VK_MENU,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, BringWindowToTop, CreateCaret,
        CreatePopupMenu, DestroyCaret, DestroyMenu, EnableMenuItem, GWL_EXSTYLE, GWL_STYLE,
        GetClientRect, GetCursorPos, GetForegroundWindow, GetLayeredWindowAttributes,
        GetSystemMenu, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect,
        GetWindowThreadProcessId, HCURSOR, HTCAPTION, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST,
        IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS,
        IDC_SIZENWSE, IDC_SIZEWE, IsIconic, IsWindowVisible, IsZoomed,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LoadCursorW, MF_BYCOMMAND, MF_ENABLED,
        MF_GRAYED, MF_SEPARATOR, MF_STRING, MONITORINFOF_PRIMARY, PostMessageW, SC_CLOSE,
        SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SW_HIDE, SW_MINIMIZE, SW_RESTORE,
        SW_SHOW, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetCaretPos, SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
        SetWindowPlacement, SetWindowPos, SetWindowTextW, ShowWindow, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, TrackPopupMenuEx, WINDOWPLACEMENT, WM_CLOSE, WM_NCLBUTTONDOWN, WM_NULL,
        WM_SYSCOMMAND, WMSZ_BOTTOM, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT, WMSZ_LEFT, WMSZ_RIGHT,
        WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WS_EX_LAYERED, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_THICKFRAME,
    };
    use ::windows::core::{BOOL, PCWSTR, w};

    #[inline]
    pub(crate) fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    /// 查询窗口所在显示器的垂直刷新率（Hz），钳制至 `24.0..=1000.0 Hz`（兜底 `60.0 Hz`）。
    ///
    /// 优先通过 `MonitorFromWindow` + `GetMonitorInfoW(MONITORINFOEXW)` +
    /// `EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS)` 精确读取当前窗口所在屏幕刷新率，
    /// 避免多屏异构刷新率下 `GetDeviceCaps(VREFRESH)` 退化为主屏数值。
    pub(crate) fn refresh_rate_hz(hwnd: isize) -> Option<f32> {
        let hwnd = hwnd_from_isize(hwnd);
        // SAFETY: `MonitorFromWindow` / `GetMonitorInfoW` / `EnumDisplaySettingsW` 均为只读查询，
        // `MONITORINFOEXW` 与 `DEVMODEW` 已正确填写结构体字节尺寸。
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if !monitor.0.is_null() {
                let mut mi = MONITORINFOEXW::default();
                mi.monitorInfo.cbSize = core::mem::size_of::<MONITORINFOEXW>() as u32;
                let mi_ptr = &raw mut mi.monitorInfo;
                if GetMonitorInfoW(monitor, mi_ptr).as_bool() {
                    let mut devmode = DEVMODEW {
                        dmSize: core::mem::size_of::<DEVMODEW>() as u16,
                        ..DEVMODEW::default()
                    };
                    if EnumDisplaySettingsW(
                        PCWSTR(mi.szDevice.as_ptr()),
                        ENUM_CURRENT_SETTINGS,
                        &mut devmode,
                    )
                    .as_bool()
                    {
                        if let Some(hz) = crate::pacing::clamp_display_refresh_hz(
                            devmode.dmDisplayFrequency as f32,
                        ) {
                            return Some(hz);
                        }
                    }
                }
            }
            let hdc = GetDC(Some(hwnd));
            if !hdc.is_invalid() {
                let hz = GetDeviceCaps(Some(hdc), VREFRESH);
                let _ = ReleaseDC(Some(hwnd), hdc);
                if let Some(clamped) = crate::pacing::clamp_display_refresh_hz(hz as f32) {
                    return Some(clamped);
                }
            }
        }
        Some(crate::pacing::DEFAULT_DISPLAY_REFRESH_HZ)
    }

    pub(crate) fn client_size(hwnd: isize) -> PhysicalSize {
        let hwnd = hwnd_from_isize(hwnd);
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return PhysicalSize::new(0, 0);
        }
        let mut rect = RECT::default();
        let ok = unsafe { GetClientRect(hwnd, &mut rect) };
        if ok.is_err() {
            return PhysicalSize::new(0, 0);
        }
        super::resolve_client_extent(false, rect.right - rect.left, rect.bottom - rect.top)
    }

    pub(crate) fn client_rect_on_screen(hwnd: isize) -> ScreenRect {
        let hwnd = hwnd_from_isize(hwnd);
        let mut rect = RECT::default();
        let ok = unsafe { GetClientRect(hwnd, &mut rect) };
        if ok.is_err() {
            return ScreenRect::new(0, 0, 1, 1);
        }
        // `GetClientRect` 的左上角始终是 (0, 0)，需要借助客户区原点的屏幕坐标补上位置。
        let mut origin = POINT { x: 0, y: 0 };
        let mapped = unsafe { ClientToScreen(hwnd, &mut origin) };
        if !mapped.as_bool() {
            return ScreenRect::new(0, 0, 1, 1);
        }
        ScreenRect::new(
            origin.x,
            origin.y,
            (rect.right - rect.left).max(1) as u32,
            (rect.bottom - rect.top).max(1) as u32,
        )
    }

    pub(crate) fn scale_factor(hwnd: isize) -> f64 {
        let dpi = unsafe { GetDpiForWindow(hwnd_from_isize(hwnd)) };
        if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 }
    }

    pub(crate) fn is_visible(hwnd: isize) -> bool {
        unsafe { IsWindowVisible(hwnd_from_isize(hwnd)).as_bool() }
    }

    pub(crate) fn is_maximized(hwnd: isize) -> bool {
        unsafe { IsZoomed(hwnd_from_isize(hwnd)).as_bool() }
    }

    pub(crate) fn is_minimized(hwnd: isize) -> bool {
        unsafe { IsIconic(hwnd_from_isize(hwnd)).as_bool() }
    }

    pub(crate) fn outer_position(hwnd: isize) -> Option<(i32, i32)> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd_from_isize(hwnd), &mut rect) }.is_ok() {
            Some((rect.left, rect.top))
        } else {
            None
        }
    }

    pub(crate) fn normal_bounds(hwnd: isize) -> Option<ScreenRect> {
        let mut placement = WINDOWPLACEMENT {
            length: core::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(hwnd_from_isize(hwnd), &mut placement) }.ok()?;
        let r = placement.rcNormalPosition;
        let width = (r.right - r.left).max(0) as u32;
        let height = (r.bottom - r.top).max(0) as u32;
        if width == 0 || height == 0 {
            return None;
        }
        Some(ScreenRect::new(r.left, r.top, width, height))
    }

    pub(crate) fn set_outer_position(hwnd: isize, x: i32, y: i32) {
        unsafe {
            let _ = SetWindowPos(
                hwnd_from_isize(hwnd),
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn set_inner_size(hwnd: isize, width: u32, height: u32) {
        let hwnd = hwnd_from_isize(hwnd);
        let mut win_rect = RECT::default();
        let mut client_rect = RECT::default();
        let (extra_w, extra_h) = if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_ok()
            && unsafe { GetClientRect(hwnd, &mut client_rect) }.is_ok()
        {
            let ww = win_rect.right - win_rect.left;
            let wh = win_rect.bottom - win_rect.top;
            let cw = client_rect.right - client_rect.left;
            let ch = client_rect.bottom - client_rect.top;
            ((ww - cw).max(0), (wh - ch).max(0))
        } else {
            (0, 0)
        };
        let outer_w = (width.max(1) as i32).saturating_add(extra_w);
        let outer_h = (height.max(1) as i32).saturating_add(extra_h);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                outer_w,
                outer_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn activate_foreground(hwnd: isize) {
        let hwnd = hwnd_from_isize(hwnd);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            let _ = BringWindowToTop(hwnd);
            if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
                return;
            }

            // 后台进程/托盘/全局钩子唤醒时可能受 Windows 前台锁拦截：
            // 先尝试临时附着当前前台窗口线程输入队列以完成前台交接。
            let fg_hwnd = GetForegroundWindow();
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg_hwnd.0.is_null() {
                GetWindowThreadProcessId(fg_hwnd, None)
            } else {
                0
            };
            if fg_tid != 0 && fg_tid != cur_tid {
                let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetActiveWindow(hwnd);
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
                if GetForegroundWindow() == hwnd {
                    return;
                }
            }

            // 若当前前台窗口处于更高完整性级别（UIPI 阻止 AttachThreadInput）或仍受前台锁限制，
            // 通过注入无副作用的 Alt 抬起事件 + 短暂 Z 序置顶抬升解锁前台切换权限。
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let alt_up = [INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(VK_MENU.0),
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }];
            let _ = SendInput(&alt_up, core::mem::size_of::<INPUT>() as i32);

            let was_topmost = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
            if !was_topmost {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_NOTOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetActiveWindow(hwnd);
        }
    }

    /// 枚举当前系统所有显示器的工作区物理矩形、DPI 缩放与主屏标记。
    pub(crate) fn enumerate_monitor_work_areas() -> Vec<crate::window::DisplayWorkArea> {
        unsafe extern "system" fn enum_proc(
            monitor: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            crate::crash_guard::guard_ffi_callback(
                "enum_proc",
                || format!("hmonitor=0x{:X}", monitor.0 as usize),
                || {
                    let out_ptr = lparam.0 as *mut Vec<crate::window::DisplayWorkArea>;
                    if out_ptr.is_null() {
                        return BOOL(0);
                    }
                    let mut mi = MONITORINFO {
                        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
                        let mut dpi_x: u32 = 96;
                        let mut dpi_y: u32 = 96;
                        let scale_factor = if unsafe {
                            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                        }
                        .is_ok()
                            && dpi_x > 0
                        {
                            f64::from(dpi_x) / 96.0
                        } else {
                            1.0
                        };
                        let area = crate::window::DisplayWorkArea {
                            x: mi.rcWork.left,
                            y: mi.rcWork.top,
                            width: (mi.rcWork.right - mi.rcWork.left).max(0),
                            height: (mi.rcWork.bottom - mi.rcWork.top).max(0),
                            scale_factor,
                            is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
                        };
                        // SAFETY: `out_ptr` 指向调用栈上独占的 `Vec<MonitorWorkArea>`，仅在本回调内同步写入。
                        unsafe {
                            (*out_ptr).push(area);
                        }
                    }
                    BOOL(1)
                },
                || BOOL(0),
            )
        }

        let mut areas = Vec::new();
        let lparam = LPARAM((&raw mut areas) as isize);
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(enum_proc), lparam);
        }
        areas
    }

    pub(crate) fn set_visible(hwnd: isize, visible: bool) {
        unsafe {
            let _ = ShowWindow(
                hwnd_from_isize(hwnd),
                if visible { SW_SHOW } else { SW_HIDE },
            );
        }
    }

    pub(crate) fn set_visible_no_activate(hwnd: isize, visible: bool) {
        unsafe {
            let _ = ShowWindow(
                hwnd_from_isize(hwnd),
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
    }

    pub(crate) fn set_always_on_top(hwnd: isize, topmost: bool) {
        let insert_after = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd_from_isize(hwnd),
                Some(insert_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn is_always_on_top(hwnd: isize) -> bool {
        let ex_style = unsafe { GetWindowLongPtrW(hwnd_from_isize(hwnd), GWL_EXSTYLE) } as u32;
        (ex_style & WS_EX_TOPMOST.0) != 0
    }

    pub(crate) fn set_dcomp_click_through(raw_hwnd: isize, click_through: bool) {
        if raw_hwnd == 0 {
            return;
        }
        let hwnd = hwnd_from_isize(raw_hwnd);
        // SAFETY: 已排除 `raw_hwnd == 0`，`hwnd` 指向当前进程持有的原生 DComp 窗口；
        // 仅切换 `WS_EX_TRANSPARENT` 穿透位，绝不修改 `WS_EX_LAYERED` 或 `DWMWA_CLOAK`。
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let updated = win32_dcomp_click_through_ex_style(current, click_through);
            if updated != current {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub(crate) fn set_click_through(raw_hwnd: isize, decorated: bool, click_through: bool) {
        if raw_hwnd == 0 {
            return;
        }
        let hwnd = hwnd_from_isize(raw_hwnd);
        unsafe {
            let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let had_layered = (current & WS_EX_LAYERED.0) != 0;
            let updated = win32_click_through_ex_style(current, click_through);
            let has_layered = (updated & WS_EX_LAYERED.0) != 0;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated as isize);
            if click_through && !had_layered && has_layered {
                // 动态首次附加 `WS_EX_LAYERED` 后必须显式写入 `alpha = 255`，
                // 避免阶段 1 临时活窗在开启穿透时因未初始化分层属性而不可见。
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            if !click_through && had_layered && !has_layered && !decorated {
                crate::win32_frame::refresh_borderless_dwm_frame(raw_hwnd);
            }
        }
    }

    pub(crate) fn query_ex_style(raw_hwnd: isize) -> u32 {
        if raw_hwnd == 0 {
            return 0;
        }
        let hwnd = hwnd_from_isize(raw_hwnd);
        // SAFETY: 已在入口排除了 `raw_hwnd == 0`，`hwnd` 指向当前进程持有的原生窗口，
        // 仅只读查询 `GWL_EXSTYLE` 扩展样式位。
        unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
    }

    pub(crate) fn query_visual_stealth_inputs(
        raw_hwnd: isize,
    ) -> (u32, Option<Win32LayeredAttributesSnapshot>) {
        if raw_hwnd == 0 {
            return (0, None);
        }
        let hwnd = hwnd_from_isize(raw_hwnd);
        // SAFETY: 已在入口排除了 `raw_hwnd == 0`，`hwnd` 为有效原生窗口句柄，
        // `color_key`/`alpha`/`flags` 均为当前栈帧有效可写局部变量。
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let layered_attrs = if (ex_style & WS_EX_LAYERED.0) != 0 {
                let mut color_key = COLORREF(0);
                let mut alpha: u8 = 255;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(
                    hwnd,
                    Some(&mut color_key),
                    Some(&mut alpha),
                    Some(&mut flags),
                )
                .is_ok()
                {
                    Some(Win32LayeredAttributesSnapshot {
                        color_key: color_key.0,
                        alpha,
                        flags: flags.0,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            (ex_style, layered_attrs)
        }
    }

    pub(crate) fn apply_visual_stealth_transition(
        raw_hwnd: isize,
        decorated: bool,
        transition: Win32VisualStealthTransition,
    ) {
        if raw_hwnd == 0 {
            return;
        }
        let hwnd = hwnd_from_isize(raw_hwnd);
        match transition {
            Win32VisualStealthTransition::Noop => {}
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style,
                stealth_alpha,
            } => {
                // SAFETY: 已在入口排除了 `raw_hwnd == 0`，在主线程同步更新目标窗口的
                // `GWL_EXSTYLE`、分层透明属性与 `SWP_FRAMECHANGED` 缓存；绝不调用 `ShowWindow(SW_HIDE)`。
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, target_ex_style as isize);
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), stealth_alpha, LWA_ALPHA);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style,
                restore_layered_attributes,
                needs_dwm_frame_refresh,
            } => {
                // SAFETY: 已在入口排除了 `raw_hwnd == 0`，`hwnd` 为当前有效原生窗口句柄；
                // 按序恢复分层属性与 `GWL_EXSTYLE`，先刷 `SWP_FRAMECHANGED` 再按需刷新无边框 DWM 后景并请求重绘。
                unsafe {
                    if let Some(attrs) = restore_layered_attributes {
                        let _ = SetLayeredWindowAttributes(
                            hwnd,
                            COLORREF(attrs.color_key),
                            attrs.alpha,
                            LAYERED_WINDOW_ATTRIBUTES_FLAGS(attrs.flags),
                        );
                    }
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, restore_ex_style as isize);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    if needs_dwm_frame_refresh && !decorated {
                        crate::win32_frame::refresh_borderless_dwm_frame(raw_hwnd);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
    }

    /// 清除 Win32 窗口的原生 GDI 裁剪区域，并在无边框模式下重刷 DWM 帧属性后请求客户区重绘。
    fn clear_window_region(raw_hwnd: isize, decorated: bool) {
        if raw_hwnd == 0 {
            return;
        }
        let plan = super::plan_clear_window_region(decorated);
        let hwnd = hwnd_from_isize(raw_hwnd);
        unsafe {
            // 传入 `bRedraw = false`，避免在 DWM 帧属性刷新前同步触发 GDI 非客户区重绘。
            let _ = SetWindowRgn(hwnd, None, plan.set_window_rgn_redraw);
        }
        match plan.frame_refresh {
            super::RegionClearFrameRefresh::DecoratedFrameChanged => unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            },
            super::RegionClearFrameRefresh::BorderlessDwmRefresh => {
                crate::win32_frame::refresh_borderless_dwm_frame(raw_hwnd);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, plan.invalidate_erase_bg);
        }
    }

    /// 设置 Win32 窗口的原生 GDI 裁剪区域（`SetWindowRgn`）。
    pub(crate) fn set_window_region(
        raw_hwnd: isize,
        decorated: bool,
        region: Option<&WindowRegion>,
    ) {
        if super::should_clear_window_region(region) {
            clear_window_region(raw_hwnd, decorated);
            return;
        }
        let Some(region) = region else {
            return;
        };
        let hwnd = hwnd_from_isize(raw_hwnd);

        // `SetWindowRgn` 以窗口外框左上角为原点，而上游传入的裁剪形状基于客户区物理坐标；
        // 无边框/最大化窗口常存在 7–8px 不可见非客户区边框，先将客户区原点换算为窗口外框偏移。
        let mut win_rect = RECT::default();
        let mut client_origin = POINT { x: 0, y: 0 };
        let offset = if unsafe {
            GetWindowRect(hwnd, &mut win_rect).is_ok()
                && ClientToScreen(hwnd, &mut client_origin).as_bool()
        } {
            super::client_to_window_region_offset(
                win_rect.left,
                win_rect.top,
                client_origin.x,
                client_origin.y,
            )
        } else {
            (0, 0)
        };

        let mut combined: Option<HRGN> = None;
        for shape in &region.shapes {
            let next = match shape {
                WindowRegionShape::Rect(rect) => {
                    let Some((left, top, right, bottom)) =
                        super::translate_region_rect_bounds(*rect, offset)
                    else {
                        continue;
                    };
                    unsafe { CreateRectRgn(left, top, right, bottom) }
                }
                WindowRegionShape::Polygon(points) => {
                    if points.len() < 3 {
                        continue;
                    }
                    let win_points: Vec<POINT> = points
                        .iter()
                        .map(|pt| {
                            let (x, y) = super::translate_region_point(pt.x, pt.y, offset);
                            POINT { x, y }
                        })
                        .collect();
                    unsafe { CreatePolygonRgn(&win_points, ALTERNATE) }
                }
            };
            if next.0.is_null() {
                continue;
            }
            if let Some(current) = combined {
                unsafe {
                    let _ = CombineRgn(Some(current), Some(current), Some(next), RGN_OR);
                    let _ = DeleteObject(HGDIOBJ(next.0));
                }
            } else {
                combined = Some(next);
            }
        }

        match combined {
            Some(rgn) => unsafe {
                // `SetWindowRgn` 成功时由系统接管 `HRGN` 所有权，不得再释放；
                // 仅在返回 `0`（失败）时手动 `DeleteObject` 防止 GDI 句柄泄漏。
                if SetWindowRgn(hwnd, Some(rgn), true) == 0 {
                    let _ = DeleteObject(HGDIOBJ(rgn.0));
                }
            },
            None => {
                clear_window_region(raw_hwnd, decorated);
            }
        }
    }

    /// 采集进入系统级真全屏前的常规样式、外框与目标显示器 `rcMonitor`。
    pub(crate) fn capture_fullscreen_snapshot(
        hwnd: isize,
    ) -> Option<(Win32FullscreenSnapshot, ScreenRect)> {
        let raw_hwnd = hwnd_from_isize(hwnd);
        let style = unsafe { GetWindowLongPtrW(raw_hwnd, GWL_STYLE) } as u32;
        let ex_style = unsafe { GetWindowLongPtrW(raw_hwnd, GWL_EXSTYLE) } as u32;
        let was_maximized = unsafe { IsZoomed(raw_hwnd) }.as_bool();
        let outer_rect = if was_maximized {
            normal_bounds(hwnd)
        } else {
            None
        }
        .or_else(|| {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(raw_hwnd, &mut rect) }.is_ok() {
                Some(ScreenRect::new(
                    rect.left,
                    rect.top,
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                ))
            } else {
                None
            }
        })?;
        let monitor_rect = work_area_for_window(hwnd)
            .map(|m| m.monitor_bounds)
            .unwrap_or(outer_rect);
        Some((
            Win32FullscreenSnapshot {
                style,
                ex_style,
                was_maximized,
                outer_rect,
            },
            monitor_rect,
        ))
    }

    /// 应用 Win32 系统级真全屏：切换无边框样式并铺满目标显示器完整边界 `rcMonitor`。
    pub(crate) fn apply_fullscreen_enter(
        hwnd: isize,
        transition: Win32FullscreenTransition,
        was_maximized: bool,
    ) {
        let hwnd = hwnd_from_isize(hwnd);
        let rect = transition.target_rect;
        unsafe {
            if was_maximized {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            SetWindowLongPtrW(hwnd, GWL_STYLE, transition.style as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, transition.ex_style as isize);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                rect.x,
                rect.y,
                rect.width.max(1) as i32,
                rect.height.max(1) as i32,
                SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
        }
    }

    /// 退出 Win32 系统级真全屏：无损还原进入前的常规样式、外框矩形与最大化状态。
    pub(crate) fn apply_fullscreen_exit(hwnd: isize, restore: Win32FullscreenRestore) {
        let hwnd = hwnd_from_isize(hwnd);
        let rect = restore.outer_rect;
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, restore.style as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, restore.ex_style as isize);
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.x,
                rect.y,
                rect.width.max(1) as i32,
                rect.height.max(1) as i32,
                SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
            if restore.was_maximized {
                let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            }
        }
    }

    pub(crate) fn set_outer_rect(hwnd: isize, rect: ScreenRect) {
        unsafe {
            let _ = SetWindowPos(
                hwnd_from_isize(hwnd),
                None,
                rect.x,
                rect.y,
                rect.width.max(1) as i32,
                rect.height.max(1) as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn work_area_for_window(hwnd: isize) -> Option<MonitorWorkArea> {
        let hmonitor =
            unsafe { MonitorFromWindow(hwnd_from_isize(hwnd), MONITOR_DEFAULTTONEAREST) };
        if hmonitor.is_invalid() {
            return None;
        }
        crate::floating::win32_monitors::query_hmonitor(hmonitor)
    }

    pub(crate) fn set_minimized(hwnd: isize, minimized: bool) {
        unsafe {
            let _ = ShowWindow(
                hwnd_from_isize(hwnd),
                if minimized { SW_MINIMIZE } else { SW_RESTORE },
            );
        }
    }

    pub(crate) fn set_maximized_with_bounds(
        hwnd: isize,
        maximized: bool,
        normal_bounds: Option<ScreenRect>,
    ) {
        let hwnd = hwnd_from_isize(hwnd);
        let mut placement = WINDOWPLACEMENT {
            length: core::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(hwnd, &mut placement) }.is_ok() {
            if let Some(bounds) = normal_bounds {
                let (left, top, right, bottom) = super::placement_rect_from_bounds(bounds);
                placement.rcNormalPosition = RECT {
                    left,
                    top,
                    right,
                    bottom,
                };
            } else if maximized && !unsafe { IsZoomed(hwnd).as_bool() } {
                let mut cur = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut cur) }.is_ok()
                    && cur.right > cur.left
                    && cur.bottom > cur.top
                {
                    placement.rcNormalPosition = cur;
                }
            }
            placement.showCmd = if maximized {
                SW_SHOWMAXIMIZED.0 as u32
            } else {
                SW_SHOWNORMAL.0 as u32
            };
            let _ = unsafe { SetWindowPlacement(hwnd, &placement) };
            return;
        }
        unsafe {
            let _ = ShowWindow(
                hwnd,
                if maximized {
                    SW_SHOWMAXIMIZED
                } else {
                    SW_RESTORE
                },
            );
        }
    }

    pub(crate) fn set_title(hwnd: isize, title: &str) {
        let wide: Vec<u16> = title.encode_utf16().chain(core::iter::once(0)).collect();
        unsafe {
            let _ = SetWindowTextW(hwnd_from_isize(hwnd), PCWSTR(wide.as_ptr()));
        }
    }

    pub(crate) fn apply_cursor(cursor: CursorIcon) {
        if matches!(cursor, CursorIcon::Hidden) {
            // SAFETY: 向 Win32 `SetCursor` 传入 `None`（NULL）以隐藏客户区光标。
            unsafe {
                let _ = SetCursor(None);
            }
            return;
        }
        if let CursorIcon::Custom(id) = cursor {
            if let Some(raw) = crate::custom_cursor::lookup_or_create_win32_hcursor(id) {
                // SAFETY: `raw` 由进程级自定义光标注册表持有并经 `CreateIconIndirect` 创建。
                unsafe {
                    let _ = SetCursor(Some(HCURSOR(raw as *mut c_void)));
                }
                return;
            }
        }
        let id: PCWSTR = match cursor {
            CursorIcon::Default | CursorIcon::Hidden | CursorIcon::Custom(_) => IDC_ARROW,
            CursorIcon::Pointer | CursorIcon::Grab | CursorIcon::Grabbing => IDC_HAND,
            CursorIcon::Text => IDC_IBEAM,
            CursorIcon::Crosshair => IDC_CROSS,
            CursorIcon::Move => IDC_SIZEALL,
            CursorIcon::NsResize => IDC_SIZENS,
            CursorIcon::EwResize => IDC_SIZEWE,
            CursorIcon::NwseResize => IDC_SIZENWSE,
            CursorIcon::NeswResize => IDC_SIZENESW,
            CursorIcon::NotAllowed => IDC_NO,
        };
        unsafe {
            if let Ok(hcursor) = LoadCursorW(None, id) {
                let _ = SetCursor(Some(hcursor));
            }
        }
    }

    pub(crate) fn wake_redraw(hwnd: isize) {
        unsafe {
            let _ = PostMessageW(
                Some(hwnd_from_isize(hwnd)),
                WM_APP_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(crate) fn post_close(hwnd: isize) {
        unsafe {
            let _ = PostMessageW(Some(hwnd_from_isize(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub(crate) fn set_mouse_capture(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            let _ = SetCapture(hwnd_from_isize(hwnd));
        }
    }

    pub(crate) fn release_mouse_capture(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            if GetCapture() == hwnd_from_isize(hwnd) {
                let _ = ReleaseCapture();
            }
        }
    }

    pub(crate) fn has_mouse_capture(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        unsafe { GetCapture() == hwnd_from_isize(hwnd) }
    }

    fn packed_cursor_lparam() -> LPARAM {
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let x = (pt.x as i16 as u16) as isize;
        let y = ((pt.y as i16 as u16) as isize) << 16;
        LPARAM(x | y)
    }

    pub(crate) fn drag_window(hwnd: isize) {
        unsafe {
            let lparam = packed_cursor_lparam();
            let _ = ReleaseCapture();
            let _ = PostMessageW(
                Some(hwnd_from_isize(hwnd)),
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                lparam,
            );
        }
    }

    pub(crate) fn drag_resize_window(hwnd: isize, direction: ResizeDirection) {
        let wmsz = match direction {
            ResizeDirection::North => WMSZ_TOP,
            ResizeDirection::South => WMSZ_BOTTOM,
            ResizeDirection::West => WMSZ_LEFT,
            ResizeDirection::East => WMSZ_RIGHT,
            ResizeDirection::NorthWest => WMSZ_TOPLEFT,
            ResizeDirection::NorthEast => WMSZ_TOPRIGHT,
            ResizeDirection::SouthWest => WMSZ_BOTTOMLEFT,
            ResizeDirection::SouthEast => WMSZ_BOTTOMRIGHT,
        };
        unsafe {
            let lparam = packed_cursor_lparam();
            let _ = ReleaseCapture();
            let _ = PostMessageW(
                Some(hwnd_from_isize(hwnd)),
                WM_SYSCOMMAND,
                WPARAM((SC_SIZE as usize) + (wmsz as usize)),
                lparam,
            );
        }
    }

    /// 在指定逻辑坐标处为目标 `HWND` 弹出原生系统窗口菜单并转发选中命令至 `WM_SYSCOMMAND`。
    ///
    /// 若窗口带有 `WS_SYSMENU`，直接复用 `GetSystemMenu` 返回的系统菜单；
    /// 若为无边框窗口（显式移除 `WS_SYSMENU` 以防止 DWM 绘制重复系统按钮），
    /// 则动态创建临时 `CreatePopupMenu` 填充标准系统命令并在关闭后销毁，不改动窗口样式位。
    pub(crate) fn show_system_menu_for_hwnd(hwnd: HWND, logical_pos: Option<(f32, f32)>) {
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let is_zoomed = IsZoomed(hwnd).as_bool();
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let can_resize = (style & WS_THICKFRAME.0) != 0;
            let can_maximize = (style & WS_MAXIMIZEBOX.0) != 0;
            let can_minimize = (style & WS_MINIMIZEBOX.0) != 0;

            let sys_menu = GetSystemMenu(hwnd, false);
            let (hmenu, owned_popup) = if !sys_menu.is_invalid() {
                let menu_flag =
                    |enabled: bool| MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED };
                let _ = EnableMenuItem(sys_menu, SC_RESTORE, menu_flag(is_zoomed));
                let _ = EnableMenuItem(sys_menu, SC_MOVE, menu_flag(!is_zoomed));
                let _ = EnableMenuItem(sys_menu, SC_SIZE, menu_flag(!is_zoomed && can_resize));
                let _ = EnableMenuItem(sys_menu, SC_MINIMIZE, menu_flag(can_minimize));
                let _ =
                    EnableMenuItem(sys_menu, SC_MAXIMIZE, menu_flag(!is_zoomed && can_maximize));
                (sys_menu, false)
            } else {
                let Ok(popup) = CreatePopupMenu() else {
                    return;
                };
                let item_flags =
                    |enabled: bool| MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED };
                let _ = AppendMenuW(
                    popup,
                    item_flags(is_zoomed),
                    SC_RESTORE as usize,
                    w!("&Restore"),
                );
                let _ = AppendMenuW(popup, item_flags(!is_zoomed), SC_MOVE as usize, w!("&Move"));
                let _ = AppendMenuW(
                    popup,
                    item_flags(!is_zoomed && can_resize),
                    SC_SIZE as usize,
                    w!("&Size"),
                );
                let _ = AppendMenuW(
                    popup,
                    item_flags(can_minimize),
                    SC_MINIMIZE as usize,
                    w!("Mi&nimize"),
                );
                let _ = AppendMenuW(
                    popup,
                    item_flags(!is_zoomed && can_maximize),
                    SC_MAXIMIZE as usize,
                    w!("Ma&ximize"),
                );
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(
                    popup,
                    MF_STRING | MF_ENABLED,
                    SC_CLOSE as usize,
                    w!("&Close\tAlt+F4"),
                );
                (popup, true)
            };

            let mut pt = POINT::default();
            let positioned = if let Some((lx, ly)) = logical_pos {
                let scale = scale_factor(hwnd.0 as isize);
                pt.x = (f64::from(lx) * scale).round() as i32;
                pt.y = (f64::from(ly) * scale).round() as i32;
                ClientToScreen(hwnd, &mut pt).as_bool()
            } else {
                GetCursorPos(&mut pt).is_ok() || ClientToScreen(hwnd, &mut pt).as_bool()
            };
            if !positioned {
                if owned_popup {
                    let _ = DestroyMenu(hmenu);
                }
                return;
            }

            let _ = SetForegroundWindow(hwnd);
            let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON).0;
            let cmd = TrackPopupMenuEx(hmenu, flags, pt.x, pt.y, hwnd, None);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            if owned_popup {
                let _ = DestroyMenu(hmenu);
            }
            if cmd.0 > 0 {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(cmd.0 as u32 as usize),
                    LPARAM(0),
                );
            }
        }
    }

    pub(crate) fn set_ime_allowed(hwnd: isize, allowed: bool) {
        unsafe {
            let hwnd = hwnd_from_isize(hwnd);
            // 与 winit 的 Windows 后端保持一致：启用时关联线程默认输入上下文，
            // 禁用时用 IACE_CHILDREN 把上下文从本窗口摘掉（但保留线程级上下文）。
            //
            // 注意不能用 dwFlags = 0：那不是“解除关联”，而是“什么都不做”，
            // 会让禁用形同虚设；也不能顺手 ImmSetOpenStatus(true)，
            // 那会盖掉用户用 Shift / Ctrl+Space 切换的中英文状态。
            let flags = if allowed { IACE_DEFAULT } else { IACE_CHILDREN };
            let associated = ImmAssociateContextEx(hwnd, HIMC(core::ptr::null_mut()), flags);
            ime_trace(format!(
                "associate ime allowed={allowed} flags=0x{flags:X} result={associated:?} err={:?}",
                ::windows::Win32::Foundation::GetLastError()
            ));
            if allowed {
                // 组合窗位置属于“上一次会话”的状态，重新启用后要重新上报。
                IME_APPLIED.with(|cell| cell.set(None));
            } else {
                destroy_win32_caret();
            }
        }
    }

    /// 输入法诊断日志（临时）。
    fn ime_trace(message: impl core::fmt::Display) {
        if std::env::var_os("UNBOUND_IME_TRACE").is_none()
            && !std::env::temp_dir().join("unbound-ime.trace").exists()
        {
            return;
        }
        use std::io::Write;
        let path = std::env::temp_dir().join("unbound-ime.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{message}");
        }
    }

    thread_local! {
        /// 宿主最近一次上报的插入符：客户区物理像素 (x, y, 宽, 高)。
        static IME_CARET: core::cell::Cell<Option<(i32, i32, u32, u32)>> =
            const { core::cell::Cell::new(None) };
        /// 已经写入 IMM 的插入符区域；与 `IME_CARET` 相同则跳过重复调用。
        static IME_APPLIED: core::cell::Cell<Option<(i32, i32, u32, u32)>> =
            const { core::cell::Cell::new(None) };
        /// 当前线程已创建的 Win32 系统 Caret 尺寸签名 `(hwnd, height)`。
        static CARET_SIZE: core::cell::Cell<Option<(isize, i32)>> =
            const { core::cell::Cell::new(None) };
    }

    /// 销毁当前线程上的 Win32 系统 Caret（输入框失焦或窗口失去焦点时调用）。
    pub(crate) fn destroy_win32_caret() {
        if CARET_SIZE.with(|cell| cell.take()).is_some() {
            unsafe {
                let _ = DestroyCaret();
            }
        }
    }

    fn sync_win32_caret(hwnd: HWND, x: i32, y: i32, height: u32) {
        unsafe {
            if GetFocus() != hwnd {
                return;
            }
            let (_, _, _, caret_h) = super::caret_rect_from_area(x, y, 1, height);
            let key = (hwnd.0 as isize, caret_h);
            if CARET_SIZE.with(|cell| cell.get()) != Some(key)
                && CreateCaret(hwnd, None, 1, caret_h).is_ok()
            {
                CARET_SIZE.with(|cell| cell.set(Some(key)));
            }
            let _ = SetCaretPos(x, y);
        }
    }

    /// 宿主最近一次上报的插入符（客户区坐标，物理像素）与行高。
    ///
    /// 自绘组合串的应用要用它回答 `IMR_QUERYCHARPOSITION`，否则候选窗无法锚定。
    pub(crate) fn ime_caret_client() -> Option<(i32, i32, u32)> {
        IME_CARET
            .with(|cell| cell.get())
            .map(|(x, y, _, h)| (x, y, h))
    }

    /// 组合开始时重新应用组合窗 / 候选窗位置。
    ///
    /// 输入法在每次组合开始时重新建立自己的 UI，因此即使区域没变也要再写一次。
    pub(crate) fn reapply_ime_area(hwnd: isize) {
        let Some(area) = IME_CARET.with(|cell| cell.get()) else {
            return;
        };
        apply_ime_area(hwnd_from_isize(hwnd), area);
        IME_APPLIED.with(|cell| cell.set(Some(area)));
    }

    fn apply_ime_area(hwnd: HWND, area: (i32, i32, u32, u32)) {
        let (x, y, width, height) = area;
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.is_invalid() {
                return;
            }
            let bottom = y + height as i32;
            let rc_area = RECT {
                left: x,
                top: y,
                right: x + width as i32,
                bottom,
            };
            let comp = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: POINT { x, y: bottom },
                rcArea: rc_area,
            };
            let _ = ImmSetCompositionWindow(himc, &comp);

            let cand = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: POINT { x, y: bottom },
                rcArea: rc_area,
            };
            let _ = ImmSetCandidateWindow(himc, &cand);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    pub(crate) fn set_ime_cursor_area(hwnd: isize, position: PhysicalPosition, size: PhysicalSize) {
        let area = (position.x, position.y, size.width, size.height);
        IME_CARET.with(|cell| cell.set(Some(area)));
        let raw_hwnd = hwnd_from_isize(hwnd);
        // 同步 Win32 系统 Caret 位置供无障碍与第三方输入法查询（不调用 ShowCaret，避免遮挡 GPU 自绘光标）。
        sync_win32_caret(raw_hwnd, position.x, position.y, size.height);
        // 只在区域真正变化时才写 IMM。宿主每个事件后都会重报插入符，
        // 若每帧无条件调 ImmSetCompositionWindow，输入法会持续重排、重绘，
        // 表现为 WM_IME_NOTIFY / IMR_QUERYCHARPOSITION 无休止循环。
        if IME_APPLIED.with(|cell| cell.get()) == Some(area) {
            return;
        }
        apply_ime_area(raw_hwnd, area);
        IME_APPLIED.with(|cell| cell.set(Some(area)));
    }
}

/// 将 [`ScreenRect`] 换算为 Win32 `WINDOWPLACEMENT.rcNormalPosition` 的 `(left, top, right, bottom)`。
#[cfg(any(target_os = "windows", test))]
#[inline]
pub(crate) fn placement_rect_from_bounds(bounds: ScreenRect) -> (i32, i32, i32, i32) {
    let w = i32::try_from(bounds.width.max(1)).unwrap_or(i32::MAX / 2);
    let h = i32::try_from(bounds.height.max(1)).unwrap_or(i32::MAX / 2);
    (
        bounds.x,
        bounds.y,
        bounds.x.saturating_add(w),
        bounds.y.saturating_add(h),
    )
}

/// 将输入法光标区域规范化为 Win32 `CreateCaret` / `SetCaretPos` 几何 `(x, y, width, height)`。
#[cfg(any(target_os = "windows", test))]
#[inline]
pub(crate) fn caret_rect_from_area(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> (i32, i32, i32, i32) {
    let w = i32::try_from(width.max(1)).unwrap_or(1);
    let h = i32::try_from(height.max(1)).unwrap_or(16);
    (x, y, w, h)
}

/// 将平台客户区矩形与最小化状态归一化为物理像素尺寸：
/// 窗口处于最小化图标态（`IsIconic`）或客户区为空时严格返回 `(0, 0)`，
/// 避免把最小化过渡态尺寸钳制为非零值并误触发交换链重建或视口缩框。
#[cfg(any(windows, test))]
#[must_use]
pub(crate) const fn resolve_client_extent(
    is_iconic: bool,
    rect_width: i32,
    rect_height: i32,
) -> PhysicalSize {
    if is_iconic || rect_width <= 0 || rect_height <= 0 {
        PhysicalSize::new(0, 0)
    } else {
        PhysicalSize::new(rect_width as u32, rect_height as u32)
    }
}

/// 将 [`crate::window::WindowRegionRect`] 规范化为 Win32 `CreateRectRgn` 所需的
/// `(left, top, right, bottom)`；空矩形返回 `None`，右/下边界采用无符号饱和加法防止 `i32::MAX` 溢出。
/// 计算客户区左上角相对于窗口外框左上角的物理像素偏移 `(offset_x, offset_y)`。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn client_to_window_region_offset(
    window_left: i32,
    window_top: i32,
    client_screen_x: i32,
    client_screen_y: i32,
) -> (i32, i32) {
    (
        client_screen_x.saturating_sub(window_left),
        client_screen_y.saturating_sub(window_top),
    )
}

/// 将 [`crate::window::WindowRegionRect`] 规范化为 Win32 `CreateRectRgn` 所需的
/// `(left, top, right, bottom)`；空矩形返回 `None`，右/下边界采用无符号饱和加法防止 `i32::MAX` 溢出。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn win32_region_rect_bounds(
    rect: crate::window::WindowRegionRect,
) -> Option<(i32, i32, i32, i32)> {
    if rect.is_empty() {
        None
    } else {
        Some((
            rect.x,
            rect.y,
            rect.x.saturating_add_unsigned(rect.width),
            rect.y.saturating_add_unsigned(rect.height),
        ))
    }
}

/// 将客户区物理坐标矩形平移 `(offset_x, offset_y)` 至窗口外框坐标系并规范化为 `CreateRectRgn` 边界。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn translate_region_rect_bounds(
    rect: crate::window::WindowRegionRect,
    offset: (i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let Some((raw_left, raw_top, _, _)) = win32_region_rect_bounds(rect) else {
        return None;
    };
    let left = raw_left.saturating_add(offset.0);
    let top = raw_top.saturating_add(offset.1);
    Some((
        left,
        top,
        left.saturating_add_unsigned(rect.width),
        top.saturating_add_unsigned(rect.height),
    ))
}

/// 将客户区物理坐标点平移 `(offset_x, offset_y)` 至窗口外框坐标系（饱和防溢出）。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn translate_region_point(x: i32, y: i32, offset: (i32, i32)) -> (i32, i32) {
    (x.saturating_add(offset.0), y.saturating_add(offset.1))
}

/// 解析窗口应上报的常规（非最大化）外框，并返回是否应将原生结果回写至缓存。
///
/// 隐藏延迟最大化预置路径会在显窗前调用 `SetWindowPos(..., work_rect)`，导致 Win32 内核
/// 覆写 `WINDOWPLACEMENT.rcNormalPosition`。因此当窗口尚未可见或已处于最大化态、且缓存
/// 已持有显式常规外框时优先返回缓存；仅在可见且非最大化态读取原生值并刷新缓存。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn resolve_normal_bounds(
    visible: bool,
    maximized: bool,
    cached: Option<ScreenRect>,
    native: Option<ScreenRect>,
) -> (Option<ScreenRect>, bool) {
    if (!visible || maximized) && cached.is_some() {
        return (cached, false);
    }
    if native.is_some() {
        return (native, true);
    }
    (cached, false)
}

/// `set_window_region(None)` 或空裁剪区域触发清理时的帧刷新策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum RegionClearFrameRefresh {
    /// 带原生系统装饰的窗口：通过 `SetWindowPos(..., SWP_FRAMECHANGED)` 通知系统重算非客户区。
    DecoratedFrameChanged,
    /// 无边框窗口：通过 `refresh_borderless_dwm_frame` 重刷 DWM 圆角、帧扩展与后景材质。
    BorderlessDwmRefresh,
}

/// 清除原生 GDI 窗口裁剪区域的执行计划契约。
///
/// 回归护栏约束：
/// - `set_window_rgn_redraw` 必须为 `false`，避免在刷新 DWM 帧属性前同步触发经典 GDI 非客户区绘制；
/// - `invalidate_erase_bg` 必须为 `false`，仅请求客户区重绘而不执行 GDI 背景擦除。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) struct WindowRegionClearPlan {
    /// 传入 `SetWindowRgn(hwnd, None, bRedraw)` 的重绘标志。
    pub(crate) set_window_rgn_redraw: bool,
    /// 清除区域后的框架刷新路径（区分原生装饰窗口与无边框 DWM 窗口）。
    pub(crate) frame_refresh: RegionClearFrameRefresh,
    /// 传入 `InvalidateRect(Some(hwnd), None, bErase)` 的擦除背景标志。
    pub(crate) invalidate_erase_bg: bool,
}

/// 生成清除窗口裁剪区域的执行计划。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) const fn plan_clear_window_region(decorated: bool) -> WindowRegionClearPlan {
    WindowRegionClearPlan {
        set_window_rgn_redraw: false,
        frame_refresh: if decorated {
            RegionClearFrameRefresh::DecoratedFrameChanged
        } else {
            RegionClearFrameRefresh::BorderlessDwmRefresh
        },
        invalidate_erase_bg: false,
    }
}

/// 判定给定裁剪区域是否为空或无有效图元（应走区域清除路径）。
#[cfg(any(windows, test))]
#[must_use]
#[inline]
pub(crate) fn should_clear_window_region(region: Option<&WindowRegion>) -> bool {
    region.is_none_or(WindowRegion::is_empty)
}

#[cfg(test)]
mod tests {
    #[test]
    fn resolve_client_extent_returns_zero_when_iconic_or_empty() {
        assert_eq!(
            resolve_client_extent(true, 194, 32),
            PhysicalSize::new(0, 0)
        );
        assert_eq!(resolve_client_extent(false, 0, 0), PhysicalSize::new(0, 0));
        assert_eq!(
            resolve_client_extent(false, -10, 400),
            PhysicalSize::new(0, 0)
        );
        assert_eq!(
            resolve_client_extent(false, 1920, 1080),
            PhysicalSize::new(1920, 1080)
        );
    }

    use super::*;

    #[test]
    fn placement_rect_preserves_normal_bounds() {
        let bounds = ScreenRect::new(-120, 40, 1280, 720);
        assert_eq!(placement_rect_from_bounds(bounds), (-120, 40, 1160, 760));
    }

    #[test]
    fn caret_rect_clamps_zero_height() {
        assert_eq!(caret_rect_from_area(10, 20, 0, 0), (10, 20, 1, 1));
        assert_eq!(caret_rect_from_area(10, 20, 2, 24), (10, 20, 2, 24));
    }

    #[test]
    fn win32_region_rect_bounds_filters_empty_and_saturates_overflow() {
        use crate::window::WindowRegionRect;

        // 零宽、零高、双零均返回 None（跳过空 GDI 区域创建）。
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(10, 20, 0, 50)),
            None
        );
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(10, 20, 50, 0)),
            None
        );
        assert_eq!(win32_region_rect_bounds(WindowRegionRect::default()), None);

        // 常规正坐标与跨越原点的负坐标。
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(10, 20, 300, 150)),
            Some((10, 20, 310, 170))
        );
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(-50, -30, 120, 80)),
            Some((-50, -30, 70, 50))
        );

        // 极值与 i32::MAX 饱和运算，严禁有符号整数回绕。
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(
                i32::MIN,
                i32::MIN,
                u32::MAX,
                u32::MAX
            )),
            Some((i32::MIN, i32::MIN, i32::MAX, i32::MAX))
        );
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(i32::MAX - 10, 100, 100, u32::MAX)),
            Some((i32::MAX - 10, 100, i32::MAX, i32::MAX))
        );
        assert_eq!(
            win32_region_rect_bounds(WindowRegionRect::new(i32::MAX, i32::MAX, 1, 1)),
            Some((i32::MAX, i32::MAX, i32::MAX, i32::MAX))
        );
    }

    #[test]
    fn client_to_window_region_offset_translates_rect_and_polygon_points() {
        use crate::window::WindowRegionRect;

        // 模拟无边框/最大化状态下 8px 非客户区边框（窗口外框位于 (-8, -8)，客户区原点位于 (0, 0)）。
        let offset = client_to_window_region_offset(-8, -8, 0, 0);
        assert_eq!(offset, (8, 8));

        assert_eq!(
            translate_region_rect_bounds(WindowRegionRect::new(0, 0, 1920, 1080), offset),
            Some((8, 8, 1928, 1088))
        );
        assert_eq!(
            translate_region_rect_bounds(WindowRegionRect::new(100, 50, 0, 40), offset),
            None
        );
        assert_eq!(translate_region_point(12, 34, offset), (20, 42));

        // 负坐标副屏与 7px 细边框场景。
        let secondary_offset = client_to_window_region_offset(-1927, 93, -1920, 100);
        assert_eq!(secondary_offset, (7, 7));
        assert_eq!(
            translate_region_rect_bounds(WindowRegionRect::new(10, 20, 300, 200), secondary_offset),
            Some((17, 27, 317, 227))
        );

        // 零偏移与饱和保护。
        assert_eq!(client_to_window_region_offset(100, 200, 100, 200), (0, 0));
        assert_eq!(
            translate_region_point(i32::MAX - 2, i32::MIN + 2, (8, -8)),
            (i32::MAX, i32::MIN)
        );
    }

    #[test]
    fn resolve_normal_bounds_protects_cached_bounds_across_all_state_combinations() {
        let cached = ScreenRect::new(160, 90, 1280, 720);
        let work_area = ScreenRect::new(0, 0, 2560, 1400);
        let real_native = ScreenRect::new(220, 120, 1440, 900);

        // 隐藏 + 最大化（延迟显窗预置）：必须返回缓存且不回写，防止整屏 work_area 污染常规外框。
        assert_eq!(
            resolve_normal_bounds(false, true, Some(cached), Some(work_area)),
            (Some(cached), false)
        );
        // 隐藏 + 非最大化：尚未显窗时同样优先保留已记录缓存，不被中间定位覆写。
        assert_eq!(
            resolve_normal_bounds(false, false, Some(cached), Some(work_area)),
            (Some(cached), false)
        );
        // 可见 + 最大化：保持缓存中的常规外框，不回写。
        assert_eq!(
            resolve_normal_bounds(true, true, Some(cached), Some(work_area)),
            (Some(cached), false)
        );
        // 可见 + 非最大化：采用真实 native 外框并要求回写刷新缓存。
        assert_eq!(
            resolve_normal_bounds(true, false, Some(cached), Some(real_native)),
            (Some(real_native), true)
        );

        // 缓存为空时，任意可见/最大化组合均回退至 native 并触发缓存回写。
        for (visible, maximized) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(
                resolve_normal_bounds(visible, maximized, None, Some(real_native)),
                (Some(real_native), true),
                "cache=None must fall back to native for visible={visible}, maximized={maximized}"
            );
        }

        // native 为空时，任意组合均回退至缓存且不覆写；两者皆空返回 (None, false)。
        for (visible, maximized) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(
                resolve_normal_bounds(visible, maximized, Some(cached), None),
                (Some(cached), false),
                "native=None must keep cache for visible={visible}, maximized={maximized}"
            );
            assert_eq!(
                resolve_normal_bounds(visible, maximized, None, None),
                (None, false),
                "both None must return (None, false) for visible={visible}, maximized={maximized}"
            );
        }
    }

    #[test]
    fn window_normal_bounds_cache_and_null_region_clear_are_headless_safe() {
        let make_window = |decorated: bool| {
            Window::new(
                0,
                0,
                decorated,
                Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
                Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            )
        };

        let borderless = make_window(false);
        assert_eq!(borderless.normal_bounds(), None);

        let initial = ScreenRect::new(100, 60, 1200, 800);
        borderless.set_normal_bounds(initial);
        assert_eq!(borderless.normal_bounds(), Some(initial));

        let updated = ScreenRect::new(240, 140, 1080, 720);
        borderless.set_normal_bounds(updated);
        assert_eq!(borderless.normal_bounds(), Some(updated));

        // 空句柄下清理裁剪区域在无边框与装饰窗口下均应安全无 panic。
        borderless.set_window_region(None);
        let decorated = make_window(true);
        decorated.set_window_region(None);
    }

    #[test]
    fn window_region_clear_plan_suppresses_gdi_redraw_and_routes_frame_refresh() {
        // 无边框窗口清除区域必须禁用 SetWindowRgn/InvalidateRect 的 GDI 重绘并走 DWM 帧重刷。
        assert_eq!(
            plan_clear_window_region(false),
            WindowRegionClearPlan {
                set_window_rgn_redraw: false,
                frame_refresh: RegionClearFrameRefresh::BorderlessDwmRefresh,
                invalidate_erase_bg: false,
            }
        );
        // 原生装饰窗口清除区域走 SWP_FRAMECHANGED，同时同样抑制前置 GDI 重绘与背景擦除。
        assert_eq!(
            plan_clear_window_region(true),
            WindowRegionClearPlan {
                set_window_rgn_redraw: false,
                frame_refresh: RegionClearFrameRefresh::DecoratedFrameChanged,
                invalidate_erase_bg: false,
            }
        );
    }

    #[test]
    fn should_clear_window_region_handles_none_empty_and_valid_shapes() {
        use crate::window::{WindowRegionPoint, WindowRegionRect, WindowRegionShape};

        assert!(should_clear_window_region(None));
        assert!(should_clear_window_region(Some(&WindowRegion::default())));

        let degenerate_rects = WindowRegion::from_rects([
            WindowRegionRect::new(0, 0, 0, 100),
            WindowRegionRect::new(10, 20, 100, 0),
        ]);
        assert!(should_clear_window_region(Some(&degenerate_rects)));

        let degenerate_polygon = WindowRegion::from_shapes([WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(0, 0),
            WindowRegionPoint::new(10, 10),
        ])]);
        assert!(should_clear_window_region(Some(&degenerate_polygon)));

        let valid_rect = WindowRegion::from_rects([WindowRegionRect::new(0, 0, 320, 180)]);
        assert!(!should_clear_window_region(Some(&valid_rect)));

        let valid_polygon = WindowRegion::from_shapes([WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(0, 0),
            WindowRegionPoint::new(100, 0),
            WindowRegionPoint::new(100, 100),
        ])]);
        assert!(!should_clear_window_region(Some(&valid_polygon)));
    }

    #[test]
    fn programmatic_bounds_guard_consumes_once_expires_and_invalidates_cleanly() {
        let mut guard = ProgrammaticBoundsGuard::new();
        let t0 = Instant::now();
        let target = ScreenRect::new(1920, 120, 1440, 900);

        // 未挂载时默认采用系统 suggested 矩形
        assert!(!guard.is_armed_at(t0, DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL));
        assert_eq!(
            guard.on_dpi_changed(t0, DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL),
            DpiChangeBoundsDecision::UseSystemSuggested
        );

        // 挂载后在有效期内首次 WM_DPICHANGED 命中并拒收 suggested
        guard.arm(target, t0);
        assert!(guard.is_armed_at(
            t0 + Duration::from_millis(50),
            DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
        ));
        assert_eq!(
            guard.on_dpi_changed(
                t0 + Duration::from_millis(50),
                DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
            ),
            DpiChangeBoundsDecision::PreserveProgrammaticRect(target)
        );

        // 消费后立即恢复默认行为，避免干扰后续用户拖拽跨屏
        assert!(!guard.is_armed_at(
            t0 + Duration::from_millis(51),
            DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
        ));
        assert_eq!(
            guard.on_dpi_changed(
                t0 + Duration::from_millis(51),
                DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
            ),
            DpiChangeBoundsDecision::UseSystemSuggested
        );

        // 超过 TTL 后自动失效并恢复系统 suggested 行为
        guard.arm(target, t0);
        assert_eq!(
            guard.on_dpi_changed(
                t0 + DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL + Duration::from_millis(1),
                DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
            ),
            DpiChangeBoundsDecision::UseSystemSuggested
        );

        // 手动拖拽（WM_ENTERSIZEMOVE）主动失效后不拦截 DPI 变更
        guard.arm(target, t0);
        guard.invalidate();
        assert_eq!(
            guard.on_dpi_changed(
                t0 + Duration::from_millis(5),
                DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL
            ),
            DpiChangeBoundsDecision::UseSystemSuggested
        );
    }

    #[test]
    fn compute_win32_minmax_track_sizes_scales_constraints_and_frame_deltas() {
        // 有装饰窗口：按 DPI 缩放并叠加非客户区边框增量
        let decorated = compute_win32_minmax_track_sizes(
            Win32WindowSizeConstraints::new(640, 400, Some(1600), Some(1000)),
            1.5,
            true,
            16,
            39,
        );
        assert_eq!(
            decorated,
            Win32MinMaxTrackSizes {
                min_track_x: Some(960 + 16),
                min_track_y: Some(600 + 39),
                max_track_x: Some(2400 + 16),
                max_track_y: Some(1500 + 39),
            }
        );
        assert!(decorated.has_any());

        // 无边框窗口：严格忽略非客户区边框增量
        let borderless = compute_win32_minmax_track_sizes(
            Win32WindowSizeConstraints::new(640, 400, Some(1200), None),
            2.0,
            false,
            16,
            39,
        );
        assert_eq!(
            borderless,
            Win32MinMaxTrackSizes {
                min_track_x: Some(1280),
                min_track_y: Some(800),
                max_track_x: Some(2400),
                max_track_y: None,
            }
        );

        // max 小于 min 时钳制到不低于 min，且无约束时 has_any 为 false
        let clamped = compute_win32_minmax_track_sizes(
            Win32WindowSizeConstraints::new(800, 600, Some(500), Some(400)),
            1.0,
            false,
            0,
            0,
        );
        assert_eq!(clamped.max_track_x, clamped.min_track_x);
        assert_eq!(clamped.max_track_y, clamped.min_track_y);

        let empty = compute_win32_minmax_track_sizes(
            Win32WindowSizeConstraints::default(),
            1.0,
            true,
            16,
            39,
        );
        assert!(!empty.has_any());
    }

    #[test]
    fn compute_non_client_frame_extra_handles_decorated_and_borderless_across_dpi() {
        // 无边框窗口恒为零差值
        assert_eq!(
            compute_non_client_frame_extra(false, (-8, -31, 8, 8), (0, 0)),
            (0, 0)
        );
        // 96 DPI 有装饰窗口：左右各 8px，上 31px，下 8px -> (16, 39)
        assert_eq!(
            compute_non_client_frame_extra(true, (-8, -31, 8, 8), (0, 0)),
            (16, 39)
        );
        // 144 DPI（150%）有装饰窗口：边框与标题栏增厚
        assert_eq!(
            compute_non_client_frame_extra(true, (-12, -46, 12, 12), (0, 0)),
            (24, 58)
        );
    }

    #[test]
    fn window_runtime_constraints_and_programmatic_guard_arming_work_in_headless() {
        let geometry = Arc::new(Mutex::new(Win32WindowGeometryControl::new(
            Win32WindowSizeConstraints::new(320, 240, None, None),
        )));
        let win = Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&geometry),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );

        win.set_min_size(Some((640, 400)));
        win.set_max_size(Some((1920, 1080)));
        {
            let ctrl = geometry.lock().unwrap();
            assert_eq!(
                ctrl.constraints,
                Win32WindowSizeConstraints::new(640, 400, Some(1920), Some(1080))
            );
        }

        // 清除上限与下限
        win.set_max_size(None);
        win.set_min_size(None);
        {
            let ctrl = geometry.lock().unwrap();
            assert_eq!(ctrl.constraints, Win32WindowSizeConstraints::default());
        }

        // set_outer_rect 应挂载一次性防覆写守卫
        let rect_a = ScreenRect::new(2000, 100, 1280, 720);
        win.set_outer_rect(rect_a);
        {
            let mut ctrl = geometry.lock().unwrap();
            assert_eq!(
                ctrl.programmatic_bounds_guard
                    .on_dpi_changed(Instant::now(), DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL),
                DpiChangeBoundsDecision::PreserveProgrammaticRect(rect_a)
            );
        }

        // 退出最大化并传入 normal_bounds 时应挂载一次性防覆写守卫
        let rect_b = ScreenRect::new(-1600, 80, 1024, 768);
        win.set_maximized_with_bounds(false, Some(rect_b));
        {
            let mut ctrl = geometry.lock().unwrap();
            assert_eq!(
                ctrl.programmatic_bounds_guard
                    .on_dpi_changed(Instant::now(), DEFAULT_PROGRAMMATIC_BOUNDS_GUARD_TTL),
                DpiChangeBoundsDecision::PreserveProgrammaticRect(rect_b)
            );
        }
    }

    #[test]
    fn win32_visual_stealth_roundtrip_is_idempotent_without_style_leaks() {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT};

        let base_ex = 0x0000_0100 | WIN32_WS_EX_TOPMOST;
        let mut sm = Win32VisualStealthStateMachine::new(false);
        assert!(!sm.is_stealth());
        assert!(!sm.is_explicit_click_through());
        assert!(!sm.effective_click_through());

        // 退出未激活的隐身态应为幂等 Noop。
        assert_eq!(
            sm.set_stealth(false, base_ex, None),
            Win32VisualStealthTransition::Noop
        );

        for _ in 0..3 {
            let enter = sm.set_stealth(true, base_ex, None);
            assert_eq!(
                enter,
                Win32VisualStealthTransition::EnterStealth {
                    target_ex_style: base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
                    stealth_alpha: 0,
                }
            );
            assert!(sm.is_stealth());
            assert!(sm.effective_click_through());
            assert!(!sm.is_explicit_click_through());

            // 重复开启隐身态不得覆盖快照，必须返回 Noop。
            assert_eq!(
                sm.set_stealth(
                    true,
                    base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
                    Some(Win32LayeredAttributesSnapshot {
                        color_key: 0,
                        alpha: 0,
                        flags: WIN32_LWA_ALPHA,
                    }),
                ),
                Win32VisualStealthTransition::Noop
            );

            // 退出隐身态必须 100% 还原原始扩展样式且不残留 LAYERED/TRANSPARENT。
            let exit = sm.set_stealth(
                false,
                base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
                None,
            );
            assert_eq!(
                exit,
                Win32VisualStealthTransition::ExitStealth {
                    restore_ex_style: base_ex,
                    restore_layered_attributes: None,
                    needs_dwm_frame_refresh: true,
                }
            );
            assert!(!sm.is_stealth());
            assert!(!sm.effective_click_through());
            assert!(sm.snapshot().is_none());
            assert_eq!(
                sm.set_stealth(false, base_ex, None),
                Win32VisualStealthTransition::Noop
            );
        }
    }

    #[test]
    fn win32_visual_stealth_preserves_existing_layered_alpha_and_explicit_click_through() {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TRANSPARENT};

        // 1. 原本已带 WS_EX_LAYERED 与自定义透明度的窗口：退出后应精确还原原 alpha 与 color_key。
        let layered_ex = 0x0000_0200 | WIN32_WS_EX_LAYERED;
        let orig_attrs = Win32LayeredAttributesSnapshot {
            color_key: 0x0011_2233,
            alpha: 185,
            flags: WIN32_LWA_ALPHA,
        };
        let mut sm = Win32VisualStealthStateMachine::new(false);
        assert_eq!(
            sm.set_stealth(true, layered_ex, Some(orig_attrs)),
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style: layered_ex | WIN32_WS_EX_TRANSPARENT,
                stealth_alpha: 0,
            }
        );
        assert_eq!(
            sm.set_stealth(false, layered_ex | WIN32_WS_EX_TRANSPARENT, None),
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style: layered_ex,
                restore_layered_attributes: Some(orig_attrs),
                needs_dwm_frame_refresh: false,
            }
        );

        // 2. 阶段 1 临时活窗原本开启了显式鼠标穿透，隐身期间落定并关闭穿透：
        //    关闭穿透在隐身期间延迟应用，退出隐身时一次性清掉 LAYERED/TRANSPARENT。
        let base_ex = 0x0000_0100;
        let ct_ex = base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        let mut sm_ct = Win32VisualStealthStateMachine::new(true);
        assert!(sm_ct.is_explicit_click_through());
        assert!(sm_ct.effective_click_through());
        assert_eq!(
            sm_ct.set_stealth(true, ct_ex, None),
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style: ct_ex,
                stealth_alpha: 0,
            }
        );
        // 隐身期间关闭显式穿透应延迟生效（返回 false），且当前仍保持有效穿透。
        assert!(!sm_ct.set_explicit_click_through(false));
        assert!(!sm_ct.is_explicit_click_through());
        assert!(sm_ct.effective_click_through());
        // 退出隐身时应同时清掉 LAYERED 与 TRANSPARENT，不残留穿透或 0 透明。
        assert_eq!(
            sm_ct.set_stealth(false, ct_ex, None),
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style: base_ex,
                restore_layered_attributes: None,
                needs_dwm_frame_refresh: true,
            }
        );
        assert!(!sm_ct.effective_click_through());
    }

    #[test]
    fn win32_window_headless_visual_stealth_and_click_through_sync_atomic() {
        let click_through = Arc::new(AtomicBool::new(false));
        let win = Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::clone(&click_through),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );

        assert!(!win.is_click_through());
        assert!(!win.is_visual_stealth());
        assert!(!click_through.load(Ordering::Acquire));

        // 开启保捕获视觉隐身：共享 `click_through` 原子位同步置 true（供 WM_NCHITTEST 穿透），
        // 但显式穿透开关保持 false。
        win.set_visual_stealth(true);
        assert!(win.is_visual_stealth());
        assert!(!win.is_click_through());
        assert!(click_through.load(Ordering::Acquire));

        // 关闭视觉隐身后原子位立即恢复 false。
        win.set_visual_stealth(false);
        assert!(!win.is_visual_stealth());
        assert!(!click_through.load(Ordering::Acquire));

        // 独立鼠标穿透开关可单独开启与清除。
        win.set_click_through(true);
        assert!(win.is_click_through());
        assert!(click_through.load(Ordering::Acquire));
        win.set_click_through(false);
        assert!(!win.is_click_through());
        assert!(!click_through.load(Ordering::Acquire));
    }

    #[test]
    fn win32_visual_stealth_exit_preserves_other_ex_style_bits_modified_during_stealth() {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT};

        // 场景 A：隐身期间通过 set_always_on_top 新增 WS_EX_TOPMOST，退出隐身必须保留该位，
        // 仅按位清理 WS_EX_LAYERED 与 WS_EX_TRANSPARENT。
        let base_ex = 0x0000_0100;
        let mut sm = Win32VisualStealthStateMachine::new(false);
        let enter = sm.set_stealth(true, base_ex, None);
        assert_eq!(
            enter,
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style: base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
                stealth_alpha: 0,
            }
        );
        let current_with_topmost =
            base_ex | WIN32_WS_EX_TOPMOST | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        assert_eq!(
            sm.set_stealth(false, current_with_topmost, None),
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style: base_ex | WIN32_WS_EX_TOPMOST,
                restore_layered_attributes: None,
                needs_dwm_frame_refresh: true,
            }
        );

        // 场景 B：进入隐身前带有 WS_EX_TOPMOST，隐身期间取消置顶，退出隐身不得回滚恢复置顶位。
        let topmost_ex = base_ex | WIN32_WS_EX_TOPMOST;
        let _ = sm.set_stealth(true, topmost_ex, None);
        let current_without_topmost = base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        assert_eq!(
            sm.set_stealth(false, current_without_topmost, None),
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style: base_ex,
                restore_layered_attributes: None,
                needs_dwm_frame_refresh: true,
            }
        );
    }

    #[test]
    fn win32_visual_opacity_and_stealth_roundtrip_is_idempotent() {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TRANSPARENT};

        let base_ex = 0x0000_0100;
        let mut sm = Win32VisualStealthStateMachine::new(false);

        // 1. 拖拽预览期间进入半透明跟随（0.65 -> alpha = 166）：叠加 WS_EX_LAYERED 但不加 WS_EX_TRANSPARENT。
        let dim = sm.set_opacity_u8(166, base_ex, None);
        assert_eq!(
            dim,
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style: base_ex | WIN32_WS_EX_LAYERED,
                stealth_alpha: 166,
            }
        );
        assert!((sm.visual_opacity() - (166.0 / 255.0)).abs() < 1e-3);

        // 2. 幂等重复写入 166 必须为 Noop。
        assert_eq!(
            sm.set_opacity_u8(166, base_ex | WIN32_WS_EX_LAYERED, None),
            Win32VisualStealthTransition::Noop
        );

        // 3. 半透明态再叠视觉隐身（stealth = true）：优先降为 alpha = 0 + WS_EX_TRANSPARENT。
        let stealth = sm.set_stealth(true, base_ex | WIN32_WS_EX_LAYERED, None);
        assert_eq!(
            stealth,
            Win32VisualStealthTransition::EnterStealth {
                target_ex_style: base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
                stealth_alpha: 0,
            }
        );

        // 4. 退出视觉隐身且同步恢复不透明度 255（1.0）：必须干净剥离 WS_EX_LAYERED 与 WS_EX_TRANSPARENT。
        let _ = sm.set_opacity_u8(
            255,
            base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
            None,
        );
        let exit = sm.set_stealth(
            false,
            base_ex | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT,
            None,
        );
        assert_eq!(
            exit,
            Win32VisualStealthTransition::ExitStealth {
                restore_ex_style: base_ex,
                restore_layered_attributes: None,
                needs_dwm_frame_refresh: true,
            }
        );
        assert_eq!(sm.visual_opacity(), 1.0);
        assert_eq!(
            sm.set_opacity_u8(255, base_ex, None),
            Win32VisualStealthTransition::Noop
        );
    }

    #[test]
    fn dcomp_click_through_ex_style_never_touches_ws_ex_layered() {
        use crate::floating::{WIN32_WS_EX_LAYERED, WIN32_WS_EX_TOPMOST, WIN32_WS_EX_TRANSPARENT};

        const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;
        let base = WS_EX_NOREDIRECTIONBITMAP | WIN32_WS_EX_TOPMOST;

        let enabled = win32_dcomp_click_through_ex_style(base, true);
        assert_eq!(enabled, base | WIN32_WS_EX_TRANSPARENT);
        assert_eq!(enabled & WIN32_WS_EX_LAYERED, 0);

        let disabled = win32_dcomp_click_through_ex_style(enabled, false);
        assert_eq!(disabled, base);
        assert_eq!(disabled & WIN32_WS_EX_LAYERED, 0);

        // 即使原本带 WS_EX_LAYERED，也绝不清除或修改该位。
        let with_layered = base | WIN32_WS_EX_LAYERED;
        assert_eq!(
            win32_dcomp_click_through_ex_style(with_layered, true),
            with_layered | WIN32_WS_EX_TRANSPARENT
        );
        assert_eq!(
            win32_dcomp_click_through_ex_style(with_layered | WIN32_WS_EX_TRANSPARENT, false),
            with_layered
        );
    }

    #[test]
    fn dcomp_stealth_and_opacity_route_to_composition_hook() {
        #[derive(Default)]
        struct RecordingHook {
            opacities: Mutex<Vec<f32>>,
        }

        impl crate::resize::Win32CompositionHook for RecordingHook {
            fn set_visual_offset(&self, _dx: f32, _dy: f32) {}
            fn set_visual_opacity(&self, opacity: f32) {
                self.opacities.lock().unwrap().push(opacity);
            }
        }

        let click_through = Arc::new(AtomicBool::new(false));
        let win = Window::new(
            0,
            0,
            false,
            Arc::new(AtomicU32::new(CursorIcon::Default.to_u32())),
            Arc::clone(&click_through),
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Win32WindowGeometryControl::default())),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        )
        .with_no_redirection_bitmap(true);

        let hook = Arc::new(RecordingHook::default());
        win.set_composition_hook(Some(hook.clone()));

        assert!(win.no_redirection_bitmap());

        // 半透明 -> 回调收到目标透明度，不触发点击穿透。
        win.set_visual_opacity(0.5);
        assert!(!click_through.load(Ordering::Acquire));

        // 隐身 -> 回调收到 0.0，点击穿透开启；重复隐身幂等跳过。
        win.set_visual_stealth(true);
        win.set_visual_stealth(true);
        assert!(click_through.load(Ordering::Acquire));
        assert!(win.is_visual_stealth());

        // 隐身期间改透明度不覆盖 0.0。
        win.set_visual_opacity(0.75);
        assert!(win.is_visual_stealth());

        // 退出隐身 -> 恢复为隐身期间记录的透明度，且退出隐身穿透。
        win.set_visual_stealth(false);
        assert!(!click_through.load(Ordering::Acquire));
        assert!(!win.is_visual_stealth());

        let recorded = hook.opacities.lock().unwrap().clone();
        assert_eq!(recorded.len(), 3);
        assert!((recorded[0] - (128.0 / 255.0)).abs() < 1e-4);
        assert_eq!(recorded[1], 0.0);
        assert!((recorded[2] - (191.0 / 255.0)).abs() < 1e-4);
    }
}
