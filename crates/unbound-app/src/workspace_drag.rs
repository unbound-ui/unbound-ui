//! 框架唯一工作区拖拽协调器（[`WorkspaceDragCoordinator`]）、单一权威实时停靠状态机
//! （[`LiveTabDragSession`]）与 `16ms` 异常中断看门狗（ADR-0050 / ADR-0054 / ADR-0067）。
//!
//! 本模块将标签拖拽、色彩组拖拽、整窗标题栏实时停靠、分屏分隔条拖动与非工作区幽灵窗驱动收口至单一协调器：
//! 1. **单一权威实时停靠状态机（[`LiveTabDragSession`]）**：
//!    - 同组与跨组标签栏重排/吸回严格 `0ms` 即时改树；
//!    - 超出撕出阈值立即拆出 100% 不透明无激活真窗跟随光标，试停期间隐藏复用而非销毁交换链；
//!    - 内容区全域四象限分屏与 `Alt` 嵌套按 `DragPolicy::live_dock_dwell_ms`（默认 `80ms`，可配 `0ms`）
//!      叠加 `12dp` 退出滞回带与冻结 `BaselineHitSnapshot` 实时改树；
//!    - 整窗标题栏拖拽经由 [`WorkspaceDragCoordinator::begin_live_whole_window_drag`] 直接合流。
//! 2. **`16ms` 异常中断看门狗（[`DragWatchdog`]）**：
//!    - 覆盖 `Esc`、左键拖动中点击右键取消、`WM_CAPTURECHANGED`、左键物理松手补漏、
//!      目标副窗中途关闭、锁屏/DPI 突变、`SplitResizeDrag` 失焦立即回滚及 `Alt+Tab` 双分流。

use std::fmt;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use unbound_anim::MotionPolicy;
use unbound_math::Rect;
use unbound_platform::{
    GhostPurpose, MonitorWorkArea, NativePlatformDragProbe, PlatformDragProbe, ScreenRect,
    WindowConfig, WindowId as PlatformWindowId, WindowLaunchToken, WindowRole, ZOrderHitTarget,
    ZOrderProbeFilter,
};
use unbound_widgets::{DragFeedbackHudLayout, DragFeedbackHudSpec};
use unbound_workspace::{
    ActiveDragKind, BaselineHitSnapshot, ColorGroupId, DockDragModifiers, DragConflict, DragPolicy,
    DragSessionArbitrator, GroupMergePreview, LayoutRect, LiveDockIndicator, LiveTabDragAction,
    LiveTabDragError, LiveTabDragPhase, LiveTabDragSession, LiveTabDragStartParams,
    LiveTabDragStep, LiveWindowEntry, NodeId as WorkspaceNodeId, OsTopmostWindowHint, Point2D,
    SlotId, SlowDragDropOutcome, SnapshotLayoutMetrics, WindowId as WorkspaceWindowId, Workspace,
    WorkspaceError,
};

use crate::{Application, MultiWindowCoordinator};

/// 异常中断看门狗默认轮询周期（`16ms`）。
pub const DEFAULT_WATCHDOG_INTERVAL_MS: u64 = 16;

fn sanitize_dpi_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

/// 单个显示器的物理屏幕坐标与统一逻辑桌面坐标（dp）之间的双向映射记录。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorDpiMapping {
    /// 显示器完整物理像素边界（`ScreenPx`）。
    pub physical_bounds: ScreenRect,
    /// 显示器在统一逻辑桌面坐标系中的连续无重叠边界（`LogicalDp`）。
    pub logical_bounds: LayoutRect,
    /// 显示器有效 DPI 缩放系数（支持 `1.0` / `1.25` / `1.5` / `2.0` 等任意混合缩放）。
    pub scale_factor: f64,
    /// 是否为主显示器。
    pub is_primary: bool,
}

/// 应用层多窗拖拽桥接使用的逐显示器与逐窗口 `ScreenPx ↔ LogicalDp` 显式换算器。
///
/// 保持 `unbound-workspace` 内部严格为纯逻辑 `dp` 坐标，在所有进出平台外框定位、
/// 建窗初始位置与跨屏光标桥接的边界处执行显式换算，消除混合 DPI（如 `100% + 200%`）
/// 跨屏拼接时的坐标断层与取整漂移。
#[derive(Clone, Debug, PartialEq)]
pub struct DragDpiConverter {
    monitors: Vec<MonitorDpiMapping>,
    window_scales: FxHashMap<WorkspaceWindowId, f64>,
    fallback_scale: f64,
}

impl Default for DragDpiConverter {
    fn default() -> Self {
        Self::from_uniform_scale(1.0)
    }
}

impl DragDpiConverter {
    /// 使用全局统一缩放系数构造换算器（适用于单屏或无显示器拓扑信息的无头场景）。
    #[must_use]
    pub fn from_uniform_scale(scale: f64) -> Self {
        Self {
            monitors: Vec::new(),
            window_scales: FxHashMap::default(),
            fallback_scale: sanitize_dpi_scale(scale),
        }
    }

    /// 根据平台多显示器物理边界与逐屏 DPI 缩放构造无缝拼接的双向坐标换算器。
    #[must_use]
    pub fn from_monitors(monitors: &[MonitorWorkArea]) -> Self {
        if monitors.is_empty() {
            return Self::default();
        }
        let n = monitors.len();
        let primary_idx = monitors.iter().position(|m| m.is_primary).unwrap_or(0);
        let mut placed: Vec<Option<MonitorDpiMapping>> = vec![None; n];

        let primary = monitors[primary_idx];
        let p_scale = sanitize_dpi_scale(primary.scale_factor);
        let p_pb = primary.monitor_bounds;
        let p_lb = LayoutRect::new(
            f64::from(p_pb.x) / p_scale,
            f64::from(p_pb.y) / p_scale,
            f64::from(p_pb.width.max(1)) / p_scale,
            f64::from(p_pb.height.max(1)) / p_scale,
        );
        placed[primary_idx] = Some(MonitorDpiMapping {
            physical_bounds: p_pb,
            logical_bounds: p_lb,
            scale_factor: p_scale,
            is_primary: primary.is_primary,
        });

        // 从主屏出发按物理接缝 BFS 排列相邻显示器，保证跨屏边界连续无重叠。
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(primary_idx);
        const SEAM_TOLERANCE_PX: i64 = 2;

        while let Some(anchor_idx) = queue.pop_front() {
            let Some(anchor) = placed[anchor_idx] else {
                continue;
            };
            let a_pb = anchor.physical_bounds;
            let a_lb = anchor.logical_bounds;
            let a_left = i64::from(a_pb.x);
            let a_right = a_left + i64::from(a_pb.width.max(1));
            let a_top = i64::from(a_pb.y);
            let a_bottom = a_top + i64::from(a_pb.height.max(1));

            for (idx, mon) in monitors.iter().enumerate() {
                if placed[idx].is_some() {
                    continue;
                }
                let m_pb = mon.monitor_bounds;
                let m_scale = sanitize_dpi_scale(mon.scale_factor);
                let m_lw = f64::from(m_pb.width.max(1)) / m_scale;
                let m_lh = f64::from(m_pb.height.max(1)) / m_scale;
                let m_left = i64::from(m_pb.x);
                let m_right = m_left + i64::from(m_pb.width.max(1));
                let m_top = i64::from(m_pb.y);
                let m_bottom = m_top + i64::from(m_pb.height.max(1));

                let y_overlap = m_top < a_bottom && m_bottom > a_top;
                let x_overlap = m_left < a_right && m_right > a_left;

                let logical_origin = if y_overlap && (m_left - a_right).abs() <= SEAM_TOLERANCE_PX {
                    Some((
                        a_lb.x + a_lb.width,
                        a_lb.y + (m_top - a_top) as f64 / anchor.scale_factor,
                    ))
                } else if y_overlap && (m_right - a_left).abs() <= SEAM_TOLERANCE_PX {
                    Some((
                        a_lb.x - m_lw,
                        a_lb.y + (m_top - a_top) as f64 / anchor.scale_factor,
                    ))
                } else if x_overlap && (m_top - a_bottom).abs() <= SEAM_TOLERANCE_PX {
                    Some((
                        a_lb.x + (m_left - a_left) as f64 / anchor.scale_factor,
                        a_lb.y + a_lb.height,
                    ))
                } else if x_overlap && (m_bottom - a_top).abs() <= SEAM_TOLERANCE_PX {
                    Some((
                        a_lb.x + (m_left - a_left) as f64 / anchor.scale_factor,
                        a_lb.y - m_lh,
                    ))
                } else {
                    None
                };

                if let Some((lx, ly)) = logical_origin {
                    placed[idx] = Some(MonitorDpiMapping {
                        physical_bounds: m_pb,
                        logical_bounds: LayoutRect::new(lx, ly, m_lw, m_lh),
                        scale_factor: m_scale,
                        is_primary: mon.is_primary,
                    });
                    queue.push_back(idx);
                }
            }
        }

        // 未与主屏连通的孤立显示器按主屏缩放相对偏移兜底放置。
        let mut mappings = Vec::with_capacity(n);
        for (idx, mon) in monitors.iter().enumerate() {
            if let Some(mapping) = placed[idx] {
                mappings.push(mapping);
            } else {
                let m_pb = mon.monitor_bounds;
                let m_scale = sanitize_dpi_scale(mon.scale_factor);
                let lx = p_lb.x + (f64::from(m_pb.x) - f64::from(p_pb.x)) / p_scale;
                let ly = p_lb.y + (f64::from(m_pb.y) - f64::from(p_pb.y)) / p_scale;
                mappings.push(MonitorDpiMapping {
                    physical_bounds: m_pb,
                    logical_bounds: LayoutRect::new(
                        lx,
                        ly,
                        f64::from(m_pb.width.max(1)) / m_scale,
                        f64::from(m_pb.height.max(1)) / m_scale,
                    ),
                    scale_factor: m_scale,
                    is_primary: mon.is_primary,
                });
            }
        }

        Self {
            monitors: mappings,
            window_scales: FxHashMap::default(),
            fallback_scale: p_scale,
        }
    }

    /// 绑定指定工作区窗口的 DPI 缩放系数（供无多屏拓扑信息时的逐窗口换算回落）。
    #[must_use]
    pub fn with_window_scale(mut self, window_id: WorkspaceWindowId, scale: f64) -> Self {
        self.set_window_scale(window_id, scale);
        self
    }

    /// 更新指定工作区窗口的 DPI 缩放系数。
    pub fn set_window_scale(&mut self, window_id: WorkspaceWindowId, scale: f64) {
        self.window_scales
            .insert(window_id, sanitize_dpi_scale(scale));
    }

    /// 返回当前全部显示器映射表。
    #[must_use]
    pub fn monitors(&self) -> &[MonitorDpiMapping] {
        &self.monitors
    }

    fn select_monitor_for_screen_px(&self, pt: Point2D) -> Option<&MonitorDpiMapping> {
        if self.monitors.is_empty() {
            return None;
        }
        if let Some(hit) = self.monitors.iter().find(|m| {
            let b = m.physical_bounds;
            pt.x >= f64::from(b.x)
                && pt.x < f64::from(b.x) + f64::from(b.width.max(1))
                && pt.y >= f64::from(b.y)
                && pt.y < f64::from(b.y) + f64::from(b.height.max(1))
        }) {
            return Some(hit);
        }
        self.monitors.iter().min_by(|a, b| {
            let dist_sq = |m: &MonitorDpiMapping| {
                let r = m.physical_bounds;
                let min_x = f64::from(r.x);
                let max_x = min_x + f64::from(r.width.max(1));
                let min_y = f64::from(r.y);
                let max_y = min_y + f64::from(r.height.max(1));
                let dx = if pt.x < min_x {
                    min_x - pt.x
                } else if pt.x > max_x {
                    pt.x - max_x
                } else {
                    0.0
                };
                let dy = if pt.y < min_y {
                    min_y - pt.y
                } else if pt.y > max_y {
                    pt.y - max_y
                } else {
                    0.0
                };
                dx * dx + dy * dy
            };
            dist_sq(a).total_cmp(&dist_sq(b))
        })
    }

    fn select_monitor_for_logical_dp(&self, pt: Point2D) -> Option<&MonitorDpiMapping> {
        if self.monitors.is_empty() {
            return None;
        }
        if let Some(hit) = self.monitors.iter().find(|m| {
            let r = m.logical_bounds;
            pt.x >= r.x && pt.x < r.x + r.width && pt.y >= r.y && pt.y < r.y + r.height
        }) {
            return Some(hit);
        }
        self.monitors.iter().min_by(|a, b| {
            let dist_sq = |m: &MonitorDpiMapping| {
                let r = m.logical_bounds;
                let dx = if pt.x < r.x {
                    r.x - pt.x
                } else if pt.x > r.x + r.width {
                    pt.x - (r.x + r.width)
                } else {
                    0.0
                };
                let dy = if pt.y < r.y {
                    r.y - pt.y
                } else if pt.y > r.y + r.height {
                    pt.y - (r.y + r.height)
                } else {
                    0.0
                };
                dx * dx + dy * dy
            };
            dist_sq(a).total_cmp(&dist_sq(b))
        })
    }

    /// 查询物理屏幕坐标点所在显示器的有效 DPI 缩放系数。
    #[must_use]
    pub fn scale_for_screen_px(&self, screen_px: Point2D) -> f64 {
        self.select_monitor_for_screen_px(screen_px)
            .map_or(self.fallback_scale, |m| m.scale_factor)
    }

    /// 查询逻辑坐标点所在显示器的有效 DPI 缩放系数。
    #[must_use]
    pub fn scale_for_logical_dp(&self, logical_dp: Point2D) -> f64 {
        self.select_monitor_for_logical_dp(logical_dp)
            .map_or(self.fallback_scale, |m| m.scale_factor)
    }

    /// 将屏幕物理像素点（`ScreenPx`）显式换算为统一逻辑桌面坐标（`LogicalDp`）。
    #[must_use]
    pub fn screen_px_to_logical_dp(&self, screen_px: Point2D) -> Point2D {
        if let Some(mon) = self.select_monitor_for_screen_px(screen_px) {
            Point2D::new(
                mon.logical_bounds.x
                    + (screen_px.x - f64::from(mon.physical_bounds.x)) / mon.scale_factor,
                mon.logical_bounds.y
                    + (screen_px.y - f64::from(mon.physical_bounds.y)) / mon.scale_factor,
            )
        } else {
            Point2D::new(
                screen_px.x / self.fallback_scale,
                screen_px.y / self.fallback_scale,
            )
        }
    }

    /// 将统一逻辑桌面坐标（`LogicalDp`）显式换算为屏幕物理像素点（`ScreenPx`）。
    #[must_use]
    pub fn logical_dp_to_screen_px(&self, logical_dp: Point2D) -> Point2D {
        if let Some(mon) = self.select_monitor_for_logical_dp(logical_dp) {
            Point2D::new(
                f64::from(mon.physical_bounds.x)
                    + (logical_dp.x - mon.logical_bounds.x) * mon.scale_factor,
                f64::from(mon.physical_bounds.y)
                    + (logical_dp.y - mon.logical_bounds.y) * mon.scale_factor,
            )
        } else {
            Point2D::new(
                logical_dp.x * self.fallback_scale,
                logical_dp.y * self.fallback_scale,
            )
        }
    }

    /// 将屏幕物理像素外框矩形（`ScreenRect`）显式换算为统一逻辑桌面矩形（`LayoutRect`）。
    #[must_use]
    pub fn screen_rect_to_logical_rect(&self, rect: ScreenRect) -> LayoutRect {
        let center = Point2D::new(
            f64::from(rect.x) + f64::from(rect.width) * 0.5,
            f64::from(rect.y) + f64::from(rect.height) * 0.5,
        );
        if let Some(mon) = self.select_monitor_for_screen_px(center) {
            LayoutRect::new(
                mon.logical_bounds.x
                    + (f64::from(rect.x) - f64::from(mon.physical_bounds.x)) / mon.scale_factor,
                mon.logical_bounds.y
                    + (f64::from(rect.y) - f64::from(mon.physical_bounds.y)) / mon.scale_factor,
                f64::from(rect.width) / mon.scale_factor,
                f64::from(rect.height) / mon.scale_factor,
            )
        } else {
            LayoutRect::new(
                f64::from(rect.x) / self.fallback_scale,
                f64::from(rect.y) / self.fallback_scale,
                f64::from(rect.width) / self.fallback_scale,
                f64::from(rect.height) / self.fallback_scale,
            )
        }
    }

    /// 将统一逻辑桌面矩形（`LayoutRect`）显式换算为平台物理像素外框（`ScreenRect`）。
    ///
    /// 按矩形中心点定位目标显示器并以该显示器单一缩放比换算整窗原点与尺寸，
    /// 保证跨屏接缝处窗口外框与光标抓握偏移误差恒定 `<= 1px`。
    #[must_use]
    pub fn logical_rect_to_screen_rect(&self, rect: LayoutRect) -> ScreenRect {
        self.logical_rect_to_screen_rect_for_window(None, rect)
    }

    /// 结合可选窗口标识将统一逻辑桌面矩形换算为平台物理像素外框（多屏拓扑优先，单屏/无头按逐窗缩放回落）。
    #[must_use]
    pub fn logical_rect_to_screen_rect_for_window(
        &self,
        window_id: Option<WorkspaceWindowId>,
        rect: LayoutRect,
    ) -> ScreenRect {
        let center = Point2D::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        if let Some(mon) = self.select_monitor_for_logical_dp(center) {
            let x = f64::from(mon.physical_bounds.x)
                + (rect.x - mon.logical_bounds.x) * mon.scale_factor;
            let y = f64::from(mon.physical_bounds.y)
                + (rect.y - mon.logical_bounds.y) * mon.scale_factor;
            let w = (rect.width * mon.scale_factor).round().max(1.0) as u32;
            let h = (rect.height * mon.scale_factor).round().max(1.0) as u32;
            ScreenRect::new(x.round() as i32, y.round() as i32, w, h)
        } else {
            let scale = window_id
                .and_then(|id| self.window_scales.get(&id).copied())
                .unwrap_or(self.fallback_scale);
            ScreenRect::new(
                (rect.x * scale).round() as i32,
                (rect.y * scale).round() as i32,
                (rect.width * scale).round().max(1.0) as u32,
                (rect.height * scale).round().max(1.0) as u32,
            )
        }
    }
}

/// 从 [`MultiWindowCoordinator`] 构造当前帧有效的混合 DPI 坐标换算器。
///
/// 当真实桌面未注入 `headless_work_areas` 时，优先采用 `preferred_window` 的真实缩放系数，
/// 其次按最小 `WorkspaceWindowId` 确定性回退（杜绝 `FxHashMap` 遍历随机性），并为尚未注册的
/// `new_window_id` 显式绑定该缩放系数。
fn build_dpi_converter_from_coordinator<A: Application>(
    coordinator: &MultiWindowCoordinator<A>,
    window_map: &FxHashMap<WorkspaceWindowId, PlatformWindowId>,
    preferred_window: Option<WorkspaceWindowId>,
    new_window_id: Option<WorkspaceWindowId>,
) -> DragDpiConverter {
    let monitors = coordinator.headless_work_areas();
    let fallback_scale = preferred_window
        .and_then(|wid| window_map.get(&wid).copied())
        .and_then(|plat_id| coordinator.window_os_scale(plat_id))
        .or_else(|| {
            window_map
                .iter()
                .filter_map(|(&ws_id, &plat_id)| {
                    coordinator
                        .window_os_scale(plat_id)
                        .map(|scale| (ws_id.raw(), scale))
                })
                .min_by_key(|(raw_id, _)| *raw_id)
                .map(|(_, scale)| scale)
        })
        .map_or(1.0, f64::from);
    let mut converter = if !monitors.is_empty() {
        DragDpiConverter::from_monitors(monitors)
    } else {
        DragDpiConverter::from_uniform_scale(fallback_scale)
    };
    for (&ws_id, &plat_id) in window_map {
        if let Some(scale) = coordinator.window_os_scale(plat_id) {
            converter.set_window_scale(ws_id, f64::from(scale));
        }
    }
    if let Some(new_ws_id) = new_window_id
        && !window_map.contains_key(&new_ws_id)
        && monitors.is_empty()
    {
        converter.set_window_scale(new_ws_id, fallback_scale);
    }
    converter
}

/// 拖出瞬间捕获的源视图真实帧 RGBA8 像素快照（供外部宿主可选使用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TearOutFrameSnapshot {
    /// 快照像素宽度（px）。
    pub width: u32,
    /// 快照像素高度（px）。
    pub height: u32,
    /// RGBA8 紧凑像素缓冲（长度应不少于 `width * height * 4`）。
    pub rgba: Vec<u8>,
}

impl TearOutFrameSnapshot {
    /// 构造并校验 RGBA8 帧快照；当尺寸为 0 或缓冲长度不足时返回 `None`。
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if expected == 0 || rgba.len() < expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// 拖拽过程中的实时修饰键状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceDragModifiers {
    /// 是否按住 `Ctrl` 键（复制模式；单例目标自动退化为移动）。
    pub ctrl: bool,
    /// 是否按住 `Alt` 键（嵌套工作台停靠模式）。
    pub alt: bool,
    /// 是否按住 `Shift` 键。
    pub shift: bool,
}

impl WorkspaceDragModifiers {
    /// 转换为底层停靠会话使用的 [`DockDragModifiers`]。
    #[must_use]
    pub const fn to_dock_modifiers(self) -> DockDragModifiers {
        DockDragModifiers { alt: self.alt }
    }
}

/// 参与多窗实时停靠会话的单个窗口描述。
#[derive(Clone, Debug)]
pub struct WorkspaceWindowDescriptor {
    /// 窗口唯一标识。
    pub window_id: WorkspaceWindowId,
    /// 是否为主窗口。
    pub is_main_window: bool,
    /// 窗口在统一逻辑坐标系下的外框矩形（dp）。
    pub bounds: LayoutRect,
    /// 窗口当前工作区快照。
    pub workspace: Workspace,
    /// 窗口布局度量（标签栏高度与嵌套内缩）。
    pub metrics: SnapshotLayoutMetrics,
    /// 可选的 OS 原生窗口句柄（Windows `HWND` / X11 `Window`，供 OS Z 序短路校验）。
    pub native_handle: Option<isize>,
    /// 当前窗口是否接受停靠落点（默认为 `true`；为 `false` 时作为实体拒收窗阻断穿透）。
    pub accepts_dock_drop: bool,
}

impl WorkspaceWindowDescriptor {
    /// 构造标准窗口描述。
    #[must_use]
    pub fn new(
        window_id: WorkspaceWindowId,
        is_main_window: bool,
        bounds: LayoutRect,
        workspace: Workspace,
        metrics: SnapshotLayoutMetrics,
    ) -> Self {
        Self {
            window_id,
            is_main_window,
            bounds,
            workspace,
            metrics,
            native_handle: None,
            accepts_dock_drop: true,
        }
    }

    /// 绑定 OS 原生窗口句柄（用于 OS 顶层 Z 序探测与遮挡短路）。
    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }

    /// 设置当前窗口是否接受停靠落点（`false` 时不生成停靠候选且阻断后方窗穿透）。
    #[must_use]
    pub const fn with_accepts_dock_drop(mut self, accepts_dock_drop: bool) -> Self {
        self.accepts_dock_drop = accepts_dock_drop;
        self
    }

    /// 转换为实时停靠引擎使用的 [`LiveWindowEntry`]。
    #[must_use]
    pub fn into_live_entry(self) -> LiveWindowEntry {
        LiveWindowEntry::new(
            self.window_id,
            self.is_main_window,
            self.bounds,
            self.workspace,
            self.metrics,
        )
        .with_native_handle(self.native_handle)
        .with_accepts_dock_drop(self.accepts_dock_drop)
    }
}

/// 框架唯一拖拽协调器下发给非工作区幽灵窗宿主的结构化指令（供 ADR-0105 `DragProxy` 使用）。
#[derive(Clone, Debug, PartialEq)]
pub struct GhostWindowDirective {
    /// 强类型幽灵窗用途（`DragProxy`）。
    pub purpose: GhostPurpose,
    /// 是否显示。
    pub visible: bool,
    /// 目标屏幕逻辑矩形（dp）。
    pub rect: LayoutRect,
    /// 幽灵窗标题。
    pub title: String,
    /// 关联的无焦点拖拽反馈胶囊规格。
    pub hud_spec: Option<DragFeedbackHudSpec>,
    /// 编译后的胶囊布局。
    pub hud_layout: Option<DragFeedbackHudLayout>,
    /// 可选真实帧像素快照。
    pub snapshot: Option<TearOutFrameSnapshot>,
}

/// 标题栏空白区拖动的分流结论（ADR-0054 / ADR-0067）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarDragAction {
    /// 仅剩单窗时：交由 OS 原生移动，保留系统贴边分屏与 Snap Layout。
    OsNativeMove,
    /// 存在多个工作区窗口时：走应用内指针捕获并直连 `LiveTabDragSession::begin_whole_window` 实时停靠。
    LiveWholeWindowDock,
}

/// `Alt+Tab` 或焦点切换的目标分类。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusSwitchTarget {
    /// 焦点未切换，仍停留在当前窗口。
    #[default]
    SameWindow,
    /// 焦点切换至本应用的其他存活窗口（Tab/整窗/数据拖拽均保持存活）。
    AppWindow(WorkspaceWindowId),
    /// 焦点切换至第三方外部程序（数据拖拽保持存活；Tab/整窗松手安全取消回滚）。
    ExternalProcess,
}

/// 拖拽被异常看门狗中断并回滚的具体原因。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragCancelReason {
    /// 用户按下 `Esc` 键取消。
    EscapeKey,
    /// 左键拖动期间点击鼠标右键取消。
    RightButtonCancel,
    /// 收到 `WM_CAPTURECHANGED` 失去原生指针捕获。
    CaptureLost,
    /// `16ms` 轮询检测到物理左键已松手（补漏丢弃的 `WM_LBUTTONUP`）。
    PhysicalButtonReleased,
    /// 来源窗口或目标副窗在拖拽中途被关闭。
    TargetWindowClosed(WorkspaceWindowId),
    /// 系统发生锁屏。
    ScreenLocked,
    /// 显示器 DPI 缩放比发生突变。
    DpiChanged {
        /// 起拖时基准 DPI 缩放比。
        previous: f32,
        /// 突变后的当前 DPI 缩放比。
        current: f32,
    },
    /// `SplitResizeDrag` 期间窗口失焦，立即回滚分屏权重。
    SplitResizeFocusLost,
    /// `Alt+Tab` 切换至第三方外部程序后松手，安全取消并回滚。
    AltTabExternalCancel,
}

/// `16ms` 异常中断看门狗单次轮询输入。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatchdogTickInput {
    /// 当前单调时间戳（毫秒）。
    pub now_ms: u64,
    /// 是否按下 `Esc`。
    pub escape_pressed: bool,
    /// 左键拖动中是否点击了右键。
    pub right_button_clicked: bool,
    /// 是否收到 `WM_CAPTURECHANGED`。
    pub capture_lost: bool,
    /// 物理左键当前是否仍处于按下状态（默认 `true`）。
    pub left_button_physically_down: bool,
    /// 若某窗口中途关闭，传入被关闭窗口标识。
    pub closed_window: Option<WorkspaceWindowId>,
    /// 系统是否锁屏。
    pub screen_locked: bool,
    /// 当前显示器 DPI 缩放比（若变化超过容差则触发取消）。
    pub dpi_scale: Option<f32>,
    /// 当前焦点切换状态（驱动 `Alt+Tab` 双分流与 `SplitResizeDrag` 失焦回滚）。
    pub focus_switch: FocusSwitchTarget,
}

impl WatchdogTickInput {
    /// 构造一切正常的看门狗采样输入（默认物理左键按住、无异常信号）。
    #[must_use]
    pub const fn healthy(now_ms: u64) -> Self {
        Self {
            now_ms,
            escape_pressed: false,
            right_button_clicked: false,
            capture_lost: false,
            left_button_physically_down: true,
            closed_window: None,
            screen_locked: false,
            dpi_scale: None,
            focus_switch: FocusSwitchTarget::SameWindow,
        }
    }
}

/// 看门狗单次巡检裁决结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WatchdogVerdict {
    /// 拖拽会话健康，继续保持存活。
    KeepAlive,
    /// 检测到异常中断，立即取消并回滚至冻结基准态。
    CancelAndRollback(DragCancelReason),
}

/// `16ms` 异常中断看门狗状态机。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragWatchdog {
    interval_ms: u64,
    last_poll_ms: u64,
    baseline_dpi_scale: f32,
    external_focus_tainted: bool,
}

impl Default for DragWatchdog {
    fn default() -> Self {
        Self::new(DEFAULT_WATCHDOG_INTERVAL_MS)
    }
}

impl DragWatchdog {
    /// 以指定轮询周期（默认 `16ms`）构造看门狗。
    #[must_use]
    pub const fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms: if interval_ms == 0 {
                DEFAULT_WATCHDOG_INTERVAL_MS
            } else {
                interval_ms
            },
            last_poll_ms: 0,
            baseline_dpi_scale: 1.0,
            external_focus_tainted: false,
        }
    }

    /// 返回看门狗轮询周期（毫秒，默认 `16`）。
    #[must_use]
    pub const fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    /// 重置看门狗基准状态（每次开启新拖拽会话时调用）。
    pub fn arm(&mut self, now_ms: u64, dpi_scale: f32) {
        self.last_poll_ms = now_ms;
        self.baseline_dpi_scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale
        } else {
            1.0
        };
        self.external_focus_tainted = false;
    }

    /// 清除看门狗状态（拖拽结束或取消时调用）。
    pub fn disarm(&mut self) {
        self.external_focus_tainted = false;
    }

    /// 当前是否因 `Alt+Tab` 切至第三方进程而被标记为松手安全取消态。
    #[must_use]
    pub const fn is_external_focus_tainted(&self) -> bool {
        self.external_focus_tainted
    }

    /// 判断距上次巡检是否已到达 `16ms` 轮询窗口。
    #[must_use]
    pub const fn should_poll(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_poll_ms) >= self.interval_ms
    }

    /// 执行异常中断巡检，覆盖全部 8 类异常与 `Alt+Tab` 双分流规则。
    pub fn poll(
        &mut self,
        active: ActiveDragKind,
        source_window: Option<WorkspaceWindowId>,
        target_window: Option<WorkspaceWindowId>,
        input: WatchdogTickInput,
    ) -> WatchdogVerdict {
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }

        // 1. Esc 键立即取消。
        if input.escape_pressed {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::EscapeKey);
        }

        // 2. 左键拖动中点击右键立即取消。
        if input.right_button_clicked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::RightButtonCancel);
        }

        // 3. WM_CAPTURECHANGED 失去捕获立即取消。
        if input.capture_lost {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost);
        }

        // 4. 锁屏立即取消。
        if input.screen_locked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::ScreenLocked);
        }

        // 5. DPI 突变立即取消。
        if let Some(current_dpi) = input.dpi_scale
            && current_dpi.is_finite()
            && current_dpi > 0.0
            && (current_dpi - self.baseline_dpi_scale).abs() > 1e-3
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::DpiChanged {
                previous: self.baseline_dpi_scale,
                current: current_dpi,
            });
        }

        // 6. 来源窗口或目标副窗中途关闭立即取消。
        if let Some(closed_id) = input.closed_window
            && (source_window == Some(closed_id) || target_window == Some(closed_id))
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(
                closed_id,
            ));
        }

        // 7. SplitResizeDrag 与 MarqueeSelect 任何失焦均立即回滚，绝不保留半拖分隔条或卡框。
        if matches!(
            active,
            ActiveDragKind::SplitResizeDrag { .. }
                | ActiveDragKind::MarqueeSelect { .. }
                | ActiveDragKind::ItemReorder { .. }
        ) && input.focus_switch != FocusSwitchTarget::SameWindow
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost);
        }

        // 8. Alt+Tab 焦点切换双分流：
        // - 切至本应用其他窗口：清除外部污染标记，保持存活；
        // - 切至第三方程序：DataDrag 保持存活以支持跨程序投递；TabDrag / WindowDrag 标记污染，松手安全取消回滚。
        match input.focus_switch {
            FocusSwitchTarget::SameWindow | FocusSwitchTarget::AppWindow(_) => {
                self.external_focus_tainted = false;
            }
            FocusSwitchTarget::ExternalProcess => {
                if matches!(
                    active,
                    ActiveDragKind::TabDrag { .. } | ActiveDragKind::WindowDrag { .. }
                ) {
                    self.external_focus_tainted = true;
                }
            }
        }

        // 16ms 左键物理松手补漏（若已被第三方 Alt+Tab 污染则以 AltTabExternalCancel 归因）。
        if self.should_poll(input.now_ms) {
            self.last_poll_ms = input.now_ms;
            if !input.left_button_physically_down {
                if self.external_focus_tainted {
                    return WatchdogVerdict::CancelAndRollback(
                        DragCancelReason::AltTabExternalCancel,
                    );
                }
                return WatchdogVerdict::CancelAndRollback(
                    DragCancelReason::PhysicalButtonReleased,
                );
            }
        } else if self.external_focus_tainted && !input.left_button_physically_down {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::AltTabExternalCancel);
        }

        WatchdogVerdict::KeepAlive
    }
}

/// 活跃分屏分隔条拖拽内部会话状态（供看门狗失焦立即回滚）。
#[derive(Clone, Debug)]
struct ActiveSplitResizeSession {
    window_id: WorkspaceWindowId,
    split_id: WorkspaceNodeId,
    divider_index: usize,
    baseline_weights: Vec<f64>,
    preview_weights: Vec<f64>,
}

/// 框架唯一工作区拖拽协调器。
///
/// 统一驱动进程级 [`DragSessionArbitrator`]、单一权威实时停靠状态机 [`LiveTabDragSession`]
/// （覆盖标签页、色彩组与整窗标题栏停靠）、分屏分隔条回滚、非工作区 `GhostPurpose::DragProxy`
/// 与 `16ms` 异常中断看门狗（[`DragWatchdog`]）。
pub struct WorkspaceDragCoordinator {
    arbitrator: DragSessionArbitrator,
    /// 进程级防误触拖拽守卫会话（与 `arbitrator`、`watchdog` 同步原子清零）。
    drag_guard: unbound_workspace::DragGuardSession,
    motion_policy: MotionPolicy,
    monitor_bounds: Vec<Rect>,
    watchdog: DragWatchdog,
    /// OS 顶层窗口 Z 序探测后端（默认真实平台，支持测试注入 `VirtualPlatformDnD`）。
    drag_probe: Arc<dyn PlatformDragProbe>,
    /// 拖拽期间需排除在 OS Z 序探测之外的原生句柄（源窗、拆出临时窗、幽灵窗与隐藏复用窗）。
    excluded_native_handles: Vec<isize>,
    /// 当前活跃拖拽会话中动态绑定的阶段 1 临时活窗原生句柄（提交或取消时自动清理）。
    bound_ephemeral_native_handles: FxHashMap<WorkspaceWindowId, isize>,
    /// 逻辑 `dp` 与物理 `screen_px` 双向换算器（专供未显式传物理像素时换算 OS Z 序探测点）。
    dpi_converter: DragDpiConverter,
    /// 调用方是否通过 [`Self::set_dpi_converter`] 显式注入了多屏/自定义 DPI 换算器。
    has_explicit_dpi_converter: bool,
    live_tab_drag: Option<LiveTabDragSession>,
    last_live_rollback: Option<LiveTabDragStep>,
    /// 最近一次实时停靠提交或取消回滚后的最终多窗工作区快照（含松手写入的 1 条原子撤销记录）。
    last_live_windows: Vec<LiveWindowEntry>,
    /// 最近一次实时拖拽提交由慢拖状态机结算出的结果。
    last_slow_drag_outcome: Option<SlowDragDropOutcome>,
    /// 最近一次实时拖拽提交通过慢拖新建色彩组产生的组标识。
    last_created_color_group_id: Option<ColorGroupId>,
    split_resize: Option<ActiveSplitResizeSession>,
    last_ghost_directive: Option<GhostWindowDirective>,
    last_cancel_reason: Option<DragCancelReason>,
    tear_out_snapshot: Option<TearOutFrameSnapshot>,
    /// 单次实时拖拽内吸回后暂隐藏挂起的临时拆出原生窗口 ID（再次拉出直接复显复用）。
    hidden_temp_window_id: Option<PlatformWindowId>,
    /// 当前实时拖拽会话中已拆出（或复显）的临时工作区窗口 ID（用于松手停留在拆出态时激活新窗）。
    detached_temp_workspace_window: Option<WorkspaceWindowId>,
    /// 当前实时拖拽会话持有鼠标捕获的源工作区窗口 ID（跨 commit/cancel 同步保留至终态清理）。
    capture_source_window: Option<WorkspaceWindowId>,
    /// 当前经由 `sync_live_tab_drag_step_to_multi_window` 进入保捕获视觉隐身的原生窗口 ID 集合。
    stealth_platform_windows: Vec<PlatformWindowId>,
    /// 当前因悬停分屏预览区而进入半透明跟随（`PREVIEW_DRAGGED_WINDOW_ALPHA`）的原生窗口 ID 集合。
    dimmed_platform_windows: Vec<PlatformWindowId>,
}

impl fmt::Debug for WorkspaceDragCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceDragCoordinator")
            .field("arbitrator", &self.arbitrator)
            .field("motion_policy", &self.motion_policy)
            .field("monitor_bounds", &self.monitor_bounds)
            .field("watchdog", &self.watchdog)
            .field("excluded_native_handles", &self.excluded_native_handles)
            .field(
                "bound_ephemeral_native_handles",
                &self.bound_ephemeral_native_handles,
            )
            .field(
                "has_explicit_dpi_converter",
                &self.has_explicit_dpi_converter,
            )
            .field("live_tab_drag", &self.live_tab_drag.is_some())
            .field("split_resize", &self.split_resize.is_some())
            .field("hidden_temp_window_id", &self.hidden_temp_window_id)
            .field(
                "detached_temp_workspace_window",
                &self.detached_temp_workspace_window,
            )
            .field("capture_source_window", &self.capture_source_window)
            .field("stealth_platform_windows", &self.stealth_platform_windows)
            .field("dimmed_platform_windows", &self.dimmed_platform_windows)
            .finish()
    }
}

impl Default for WorkspaceDragCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceDragCoordinator {
    /// 创建处于空闲态的框架唯一拖拽协调器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            arbitrator: DragSessionArbitrator::new(),
            drag_guard: unbound_workspace::DragGuardSession::new(),
            motion_policy: MotionPolicy::normal(),
            monitor_bounds: Vec::new(),
            watchdog: DragWatchdog::default(),
            drag_probe: Arc::new(NativePlatformDragProbe),
            excluded_native_handles: Vec::new(),
            bound_ephemeral_native_handles: FxHashMap::default(),
            dpi_converter: DragDpiConverter::default(),
            has_explicit_dpi_converter: false,
            live_tab_drag: None,
            last_live_rollback: None,
            last_live_windows: Vec::new(),
            last_slow_drag_outcome: None,
            last_created_color_group_id: None,
            split_resize: None,
            last_ghost_directive: None,
            last_cancel_reason: None,
            tear_out_snapshot: None,
            hidden_temp_window_id: None,
            detached_temp_workspace_window: None,
            capture_source_window: None,
            stealth_platform_windows: Vec::new(),
            dimmed_platform_windows: Vec::new(),
        }
    }

    /// 注入自定义 OS Z 序与拖拽探测后端（默认走 `NativePlatformDragProbe`，测试可注入 `VirtualPlatformDnD`）。
    pub fn set_drag_probe(&mut self, probe: Arc<dyn PlatformDragProbe>) {
        self.drag_probe = probe;
    }

    /// 读取当前绑定的 OS Z 序探测后端。
    #[must_use]
    pub fn drag_probe(&self) -> &Arc<dyn PlatformDragProbe> {
        &self.drag_probe
    }

    /// 设置需在 OS Z 序探测中跳过的原生窗口句柄列表（如幽灵窗、原生弹窗、拆出临时窗、隐藏复用窗）。
    pub fn set_excluded_native_handles(&mut self, handles: Vec<isize>) {
        self.excluded_native_handles = handles;
    }

    /// 读取当前 OS Z 序探测排除的原生窗口句柄列表。
    #[must_use]
    pub fn excluded_native_handles(&self) -> &[isize] {
        &self.excluded_native_handles
    }

    /// 配置用于将逻辑 `dp` 指针换算为物理屏幕像素（`screen_px`）的 [`DragDpiConverter`]。
    ///
    /// 在多屏混合 DPI（如 `100% + 150%` / `100% + 200%`）下，协调器通过该换算器将逻辑坐标
    /// 转换为精确物理屏幕像素专供 [`PlatformDragProbe::probe_topmost_window_at_point`] 使用，
    /// 逻辑 `dp` 则专供工作区热区与拓扑命中。
    pub fn set_dpi_converter(&mut self, converter: DragDpiConverter) {
        self.dpi_converter = converter;
        self.has_explicit_dpi_converter = true;
    }

    /// 读取当前生效的逻辑/物理 DPI 坐标换算器。
    #[must_use]
    pub const fn dpi_converter(&self) -> &DragDpiConverter {
        &self.dpi_converter
    }

    /// 在活跃实时拖拽会话期间动态绑定或更新指定窗口（特别是阶段 1 临时活窗）的平台原生句柄。
    ///
    /// - 同步写入底层 [`LiveTabDragSession`] 的窗口条目；
    /// - 若该窗口为阶段 1 临时活窗，则自动将其原生句柄纳入 `excluded_native_handles` 防止 OS Z 序
    ///   探测命中浮于光标正下方的临时活窗自身；更新或解绑时同步清理旧句柄，拖拽结束或取消时自动清空。
    /// - 当存在活跃会话且目标窗口在会话中存在时返回 `true`。
    pub fn bind_live_window_native_handle(
        &mut self,
        window_id: WorkspaceWindowId,
        native_handle: Option<isize>,
    ) -> bool {
        let Some(session) = self.live_tab_drag.as_mut() else {
            return false;
        };
        let found = session.set_window_native_handle(window_id, native_handle);
        let is_ephemeral = session.is_ephemeral_window(window_id)
            || self.bound_ephemeral_native_handles.contains_key(&window_id);
        if found && is_ephemeral {
            if let Some(old_hwnd) = self.bound_ephemeral_native_handles.remove(&window_id)
                && !self
                    .bound_ephemeral_native_handles
                    .values()
                    .any(|&h| h == old_hwnd)
            {
                self.excluded_native_handles.retain(|&h| h != old_hwnd);
            }
            if let Some(hwnd) = native_handle {
                self.bound_ephemeral_native_handles.insert(window_id, hwnd);
                if !self.excluded_native_handles.contains(&hwnd) {
                    self.excluded_native_handles.push(hwnd);
                }
            }
        }
        found
    }

    /// 解除活跃实时拖拽会话中指定窗口的平台原生句柄绑定，并同步从临时活窗排除集中移除。
    pub fn unbind_live_window_native_handle(&mut self, window_id: WorkspaceWindowId) -> bool {
        self.bind_live_window_native_handle(window_id, None)
    }

    fn clear_bound_ephemeral_native_handles(&mut self) {
        for (_, hwnd) in self.bound_ephemeral_native_handles.drain() {
            self.excluded_native_handles.retain(|&h| h != hwnd);
        }
    }

    fn is_bound_ephemeral_native_handle(&self, hwnd: isize) -> bool {
        self.bound_ephemeral_native_handles
            .values()
            .any(|&h| h == hwnd)
    }

    fn sync_default_dpi_converter(&mut self, dpi_scale: f32) {
        if !self.has_explicit_dpi_converter {
            self.dpi_converter = DragDpiConverter::from_uniform_scale(f64::from(dpi_scale));
        }
    }

    fn logical_dp_to_probe_screen_px(&self, cursor_logical_dp: Point2D) -> (i32, i32) {
        let px = self
            .dpi_converter
            .logical_dp_to_screen_px(cursor_logical_dp);
        (px.x.round() as i32, px.y.round() as i32)
    }

    /// 设置全局动效策略。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
    }

    /// 获取当前动效策略。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 设置多显示器工作区矩形列表。
    pub fn set_monitor_bounds(&mut self, bounds: Vec<Rect>) {
        self.monitor_bounds = bounds;
    }

    /// 返回当前进程级唯一激活拖拽类别。
    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.arbitrator.active()
    }

    /// 返回进程级拖拽互斥仲裁器只读引用。
    #[must_use]
    pub const fn arbitrator(&self) -> &DragSessionArbitrator {
        &self.arbitrator
    }

    /// 返回进程级防误触拖拽守卫只读引用。
    #[must_use]
    pub const fn drag_guard(&self) -> &unbound_workspace::DragGuardSession {
        &self.drag_guard
    }

    /// 返回进程级防误触拖拽守卫可变引用。
    pub fn drag_guard_mut(&mut self) -> &mut unbound_workspace::DragGuardSession {
        &mut self.drag_guard
    }

    /// 更新进程级防误触拖拽守卫配置（自动强制执行安全下限钳制）。
    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        self.drag_guard.set_config(config);
    }

    /// 返回看门狗状态只读引用。
    #[must_use]
    pub const fn watchdog(&self) -> &DragWatchdog {
        &self.watchdog
    }

    /// 拖拽期间是否应自动暂停悬停预览与试听（降噪状态）。
    #[must_use]
    pub const fn is_hover_preview_suppressed(&self) -> bool {
        self.arbitrator.is_active()
    }

    /// 返回最近一次驱动非工作区 `DragProxy` 的幽灵窗指令。
    #[must_use]
    pub fn ghost_directive(&self) -> Option<&GhostWindowDirective> {
        self.last_ghost_directive.as_ref()
    }

    /// 注入或清除拖出瞬间捕获的源视图真实帧快照。
    pub fn set_tear_out_frame_snapshot(&mut self, snapshot: Option<TearOutFrameSnapshot>) {
        self.tear_out_snapshot = snapshot;
    }

    /// 查询当前缓存的源视图真实帧快照。
    #[must_use]
    pub fn tear_out_frame_snapshot(&self) -> Option<&TearOutFrameSnapshot> {
        self.tear_out_snapshot.as_ref()
    }

    /// 返回最近一次异常看门狗触发的取消原因（正常完成或未取消时为 `None`）。
    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragCancelReason> {
        self.last_cancel_reason
    }

    /// 返回当前实时停靠会话中冻结的目标基准快照（用于断言基准树永不随试停变形）。
    #[must_use]
    pub fn frozen_baseline_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::frozen_target_snapshot)
    }

    /// 启动数据拖拽会话（与工作区拖拽严格进程级互斥）。
    pub fn begin_data_drag(
        &mut self,
        source_window: Option<WorkspaceWindowId>,
        is_external: bool,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::DataDrag {
            source_window,
            is_external,
        };
        self.arbitrator.try_begin(kind)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        Ok(())
    }

    /// 结束当前数据拖拽会话。
    pub fn end_data_drag(&mut self) -> bool {
        let kind = self.arbitrator.active();
        if kind.is_data_drag() {
            let ended = self.arbitrator.end(kind);
            if ended {
                self.watchdog.disarm();
            }
            ended
        } else {
            false
        }
    }

    /// 启动容器内二维橡皮筋框选会话（与数据拖拽及工作区停靠严格互斥，受看门狗保护）。
    pub fn begin_marquee_select(
        &mut self,
        window_id: WorkspaceWindowId,
        region_id: u64,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        self.arbitrator.begin_marquee_select(window_id, region_id)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        Ok(())
    }

    /// 正常提交结束当前橡皮筋框选会话并解除看门狗武装。
    pub fn finish_marquee_select(&mut self, window_id: WorkspaceWindowId, region_id: u64) -> bool {
        let ended = self.arbitrator.finish_marquee_select(window_id, region_id);
        if ended {
            self.watchdog.disarm();
        }
        ended
    }

    /// 取消当前活跃的橡皮筋框选会话并记录取消原因。
    pub fn cancel_marquee_select(&mut self, reason: DragCancelReason) -> bool {
        if self.arbitrator.active().is_marquee_select() {
            let _ = self.cancel_with_reason(reason);
            true
        } else {
            false
        }
    }

    /// 启动分屏分隔条拖动会话并记录冻结基准权重，供看门狗失焦立即回滚。
    pub fn begin_split_resize(
        &mut self,
        window_id: WorkspaceWindowId,
        split_id: WorkspaceNodeId,
        divider_index: usize,
        baseline_weights: Vec<f64>,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::SplitResizeDrag {
            window_id,
            split_id,
            divider_index,
        };
        self.arbitrator.try_begin(kind)?;
        self.last_cancel_reason = None;
        self.watchdog.arm(now_ms, dpi_scale);
        self.split_resize = Some(ActiveSplitResizeSession {
            window_id,
            split_id,
            divider_index,
            preview_weights: baseline_weights.clone(),
            baseline_weights,
        });
        Ok(())
    }

    /// 更新分屏分隔条拖动中的预览权重。
    pub fn update_split_resize(&mut self, preview_weights: Vec<f64>) {
        if let Some(session) = self.split_resize.as_mut() {
            session.preview_weights = preview_weights;
        }
    }

    /// 返回当前分屏拖拽会话的基线权重（供失焦或取消时回滚恢复）。
    #[must_use]
    pub fn split_resize_baseline_weights(&self) -> Option<&[f64]> {
        self.split_resize
            .as_ref()
            .map(|s| s.baseline_weights.as_slice())
    }

    /// 查询当前分屏拖动中的生效权重（取消回滚后返回 `None`）。
    #[must_use]
    pub fn split_resize_preview_weights(&self) -> Option<&[f64]> {
        self.split_resize
            .as_ref()
            .map(|s| s.preview_weights.as_slice())
    }

    /// 正常松手提交分屏分隔条拖动，返回最终提交的权重向量。
    pub fn commit_split_resize(&mut self) -> Option<Vec<f64>> {
        let session = self.split_resize.take()?;
        let _ = self.arbitrator.end(ActiveDragKind::SplitResizeDrag {
            window_id: session.window_id,
            split_id: session.split_id,
            divider_index: session.divider_index,
        });
        self.watchdog.disarm();
        Some(session.preview_weights)
    }

    /// 执行 `16ms` 看门狗巡检；一旦裁决取消则立即回滚全部会话状态并清理幽灵窗指令。
    pub fn tick_watchdog(&mut self, input: WatchdogTickInput) -> WatchdogVerdict {
        let active = self.arbitrator.active();
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }
        let (source_window, mut target_window) = self.active_source_and_target_windows();
        // 实时拖拽会话可能同时关联源窗、拆出活窗、试停目标窗及会话内任意已注册候选副窗，任一意外关闭均触发原子回滚。
        if let Some(closed_id) = input.closed_window
            && (self
                .live_tab_drag_watched_windows()
                .into_iter()
                .flatten()
                .any(|w| w == closed_id)
                || self
                    .live_tab_drag
                    .as_ref()
                    .is_some_and(|live| live.window(closed_id).is_some()))
            && source_window != Some(closed_id)
        {
            target_window = Some(closed_id);
        }
        let verdict = self
            .watchdog
            .poll(active, source_window, target_window, input);
        if let WatchdogVerdict::CancelAndRollback(reason) = verdict {
            let _ = self.cancel_with_reason(reason);
        }
        verdict
    }

    /// 主动取消当前任意活跃拖拽并回滚全部实时停靠与幽灵窗状态，返回被取消前的会话类别。
    pub fn cancel_active_drag(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        self.cancel_with_reason(reason)
    }

    /// 将非工作区通用元素拖拽产出的幽灵窗指令同步到 [`MultiWindowCoordinator`]（ADR-0105 `DragProxy`）。
    pub fn sync_ghost_to_multi_window<A: Application>(
        &self,
        source_window: PlatformWindowId,
        coordinator: &mut MultiWindowCoordinator<A>,
    ) {
        let Some(directive) = &self.last_ghost_directive else {
            coordinator.clear_drag_feedback_hud();
            coordinator.close_drag_proxy_ghost_window();
            return;
        };
        if !directive.visible {
            coordinator.clear_drag_feedback_hud();
            return;
        }
        let converter = if !coordinator.headless_work_areas().is_empty() {
            DragDpiConverter::from_monitors(coordinator.headless_work_areas())
        } else {
            let scale = coordinator
                .window_os_scale(source_window)
                .map_or(1.0, f64::from);
            DragDpiConverter::from_uniform_scale(scale)
        };
        let screen_rect = converter.logical_rect_to_screen_rect(directive.rect);
        coordinator.set_active_drag_hud(directive.hud_spec.clone());
        coordinator.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            &directive.title,
            screen_rect,
            true,
            directive.purpose,
        );
    }

    // ========================================================================
    // 单一权威实时停靠状态机入口（ADR-0050 / ADR-0054 / ADR-0067）
    // ========================================================================

    /// 启动浏览器式实时 Tab 拆窗/吸回与无预览实时停靠会话。
    pub fn begin_live_tab_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        params: LiveTabDragStartParams,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let source_window = params.source_window;
        let kind = ActiveDragKind::TabDrag {
            source_window,
            slot_id: params.slot_id,
            duplicate: params.duplicate_requested && !params.is_singleton,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin(windows_top_to_bottom, params, policy) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
            Err(LiveTabDragError::UnsupportedDockCandidate(_)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(source_window));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live tab drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows.clear();
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;
        self.clear_bound_ephemeral_native_handles();
        self.capture_source_window = Some(source_window);
        self.stealth_platform_windows.clear();
        self.sync_default_dpi_converter(dpi_scale);
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 启动整组标签色彩组实时重排、拆窗与跨窗/同窗停靠会话。
    #[expect(
        clippy::too_many_arguments,
        reason = "keep public drag entry signature aligned with session begin"
    )]
    pub fn begin_live_color_group_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WorkspaceWindowId,
        color_group_id: ColorGroupId,
        cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::TabDrag {
            source_window,
            slot_id: SlotId::new(color_group_id.raw()),
            duplicate: false,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin_color_group(
            windows_top_to_bottom,
            source_window,
            color_group_id,
            cursor,
            next_window_id,
            policy,
        ) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
            Err(LiveTabDragError::UnsupportedDockCandidate(_)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(source_window));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live color group drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows.clear();
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;
        self.clear_bound_ephemeral_native_handles();
        self.capture_source_window = Some(source_window);
        self.stealth_platform_windows.clear();
        self.sync_default_dpi_converter(dpi_scale);
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 启动整窗标题栏实时停靠会话（ADR-0067）。
    ///
    /// 直接进入 [`LiveTabDragPhase::DetachedLiveWindow`] 阶段，复用冻结基准树、
    /// `12dp` 退出滞回带、试停期隐藏复用与整窗多形态打包规则，无 `500ms` 延迟与半透明遮罩。
    #[expect(
        clippy::too_many_arguments,
        reason = "keep public drag entry signature aligned with session begin"
    )]
    pub fn begin_live_whole_window_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WorkspaceWindowId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::WindowDrag {
            source_window,
            dockable: true,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let session = match LiveTabDragSession::begin_whole_window(
            windows_top_to_bottom,
            source_window,
            press_cursor,
            next_window_id,
            policy,
        ) {
            Ok(session) => session,
            Err(LiveTabDragError::WindowNotFound(w)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(w));
            }
            Err(LiveTabDragError::SlotNotFound(slot)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(slot),
                ));
            }
            Err(LiveTabDragError::Workspace(err)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(err));
            }
            Err(LiveTabDragError::UnsupportedDockCandidate(_)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::WindowNotFound(source_window));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live whole window drag session must start with a phase");
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows.clear();
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;
        self.clear_bound_ephemeral_native_handles();
        self.capture_source_window = Some(source_window);
        self.stealth_platform_windows.clear();
        self.sync_default_dpi_converter(dpi_scale);
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 构造实时拖拽期间的 OS 顶层窗口约束提示，使用物理屏幕像素（`screen_px`）执行探测，
    /// 并自动排除当前拆出活窗、全部阶段 1 临时活窗与试停期隐藏窗口句柄。
    fn compute_live_tab_drag_os_hint(
        drag_probe: &dyn PlatformDragProbe,
        excluded_native_handles: &[isize],
        bound_ephemeral_native_handles: &FxHashMap<WorkspaceWindowId, isize>,
        session: &LiveTabDragSession,
        cursor_screen_px: (i32, i32),
    ) -> OsTopmostWindowHint {
        let detached_win_id = match session.phase() {
            Some(LiveTabDragPhase::DetachedLiveWindow { live_window_id, .. }) => {
                Some(*live_window_id)
            }
            _ => None,
        };
        let hidden_ids = session.hidden_window_ids();
        let mut extra_excluded: Vec<isize> =
            bound_ephemeral_native_handles.values().copied().collect();
        for &hidden_id in &hidden_ids {
            if let Some(hidden_entry) = session.hidden_window(hidden_id)
                && let Some(h) = hidden_entry.native_handle
            {
                extra_excluded.push(h);
            }
        }
        let mut candidate_handles = Vec::new();
        let mut opaque_reject_handles = Vec::new();
        for entry in session.windows() {
            if detached_win_id == Some(entry.window_id)
                || hidden_ids.contains(&entry.window_id)
                || session.is_ephemeral_window(entry.window_id)
            {
                if let Some(h) = entry.native_handle {
                    extra_excluded.push(h);
                }
            } else if entry.accepts_dock_drop {
                candidate_handles.push((entry.window_id, entry.native_handle));
            } else {
                opaque_reject_handles.push(entry.native_handle);
            }
        }
        resolve_os_topmost_hint_with_probe(
            drag_probe,
            excluded_native_handles,
            cursor_screen_px,
            &candidate_handles,
            &opaque_reject_handles,
            &extra_excluded,
        )
    }

    /// 推进实时停靠拖拽（无外部时钟时启用即时驻留）；自动通过 [`DragDpiConverter`] 将逻辑 `dp`
    /// 换算为物理屏幕像素（`screen_px`）用于 OS Z 序探测。
    pub fn update_live_tab_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
    ) -> Option<LiveTabDragStep> {
        let cursor_screen_px = self.logical_dp_to_probe_screen_px(cursor);
        self.update_live_tab_drag_with_screen_px(cursor, cursor_screen_px, modifiers)
    }

    /// 显式分离逻辑 `dp` 与物理 `screen_px` 推进实时停靠拖拽（无外部时钟时启用即时驻留）：
    /// `cursor_screen_px` 专供 OS 顶层 Z 序探测，`cursor_logical_dp` 专供工作区热区与拓扑命中。
    pub fn update_live_tab_drag_with_screen_px(
        &mut self,
        cursor_logical_dp: Point2D,
        cursor_screen_px: (i32, i32),
        modifiers: WorkspaceDragModifiers,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            &self.bound_ephemeral_native_handles,
            session,
            cursor_screen_px,
        );
        session.set_os_topmost_hint(os_hint);
        session
            .update(cursor_logical_dp, modifiers.ctrl, modifiers.alt)
            .ok()
    }

    /// 带单调时间戳推进实时停靠拖拽（支持可配置 `live_dock_dwell_ms` 防掠过迟滞与 OS Z 序短路）；
    /// 自动通过 [`DragDpiConverter`] 将逻辑 `dp` 换算为物理屏幕像素（`screen_px`）用于 OS Z 序探测。
    pub fn update_live_tab_drag_at(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let cursor_screen_px = self.logical_dp_to_probe_screen_px(cursor);
        self.update_live_tab_drag_at_with_screen_px(cursor, cursor_screen_px, modifiers, now_ms)
    }

    /// 显式分离逻辑 `dp` 与物理 `screen_px` 并带单调时间戳推进实时停靠拖拽：
    /// `cursor_screen_px` 专供 OS 顶层 Z 序探测，`cursor_logical_dp` 专供工作区热区与拓扑命中。
    pub fn update_live_tab_drag_at_with_screen_px(
        &mut self,
        cursor_logical_dp: Point2D,
        cursor_screen_px: (i32, i32),
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            &self.bound_ephemeral_native_handles,
            session,
            cursor_screen_px,
        );
        session
            .update_with_context(
                cursor_logical_dp,
                modifiers.ctrl,
                modifiers.alt,
                now_ms,
                os_hint,
            )
            .ok()
    }

    /// 正常松手提交实时停靠拖拽，并保留最终多窗工作区快照（含 1 条原子撤销记录）供宿主同步。
    /// 若拖拽期间曾切至外部进程（Alt+Tab 污染），强制取消并原子回滚，返回 `None`。
    pub fn commit_live_tab_drag(&mut self) -> Option<LiveTabDragStep> {
        if self.watchdog.is_external_focus_tainted() {
            let _ = self.cancel_with_reason(DragCancelReason::AltTabExternalCancel);
            return None;
        }
        let mut session = self.live_tab_drag.take()?;
        let _ = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.clear_bound_ephemeral_native_handles();
        self.last_ghost_directive = None;
        let step = session.commit().ok()?;
        self.last_slow_drag_outcome = session.last_slow_drag_outcome();
        self.last_created_color_group_id = session.last_created_color_group_id();
        self.last_live_windows = session.windows().to_vec();
        Some(step)
    }

    /// 正常松手提交浏览器式实时 Tab 拖拽并返回提交后的全部存活窗口快照（供多窗宿主回写 `Workspace`）。
    pub fn commit_live_tab_drag_with_windows(
        &mut self,
    ) -> Option<(LiveTabDragStep, Vec<LiveWindowEntry>)> {
        let step = self.commit_live_tab_drag()?;
        let windows = std::mem::take(&mut self.last_live_windows);
        Some((step, windows))
    }

    /// 取出最近一次实时 Tab 拖拽提交或回滚后的窗口快照列表（供单窗壳层与多窗宿主回写 `Workspace`）。
    pub fn take_last_live_windows(&mut self) -> Vec<LiveWindowEntry> {
        std::mem::take(&mut self.last_live_windows)
    }

    /// 主动取消实时停靠拖拽并原子回滚到起拖前完整多窗拓扑快照。
    pub fn cancel_live_tab_drag(&mut self, reason: DragCancelReason) -> Option<LiveTabDragStep> {
        let _ = self.cancel_with_reason(reason);
        self.last_live_rollback.take()
    }

    /// 取出最近一次由取消/看门狗触发的实时拖拽原子回滚结果。
    pub fn take_last_live_rollback(&mut self) -> Option<LiveTabDragStep> {
        self.last_live_rollback.take()
    }

    /// 只读查询最近一次实时停靠提交或取消回滚后的多窗工作区快照。
    #[must_use]
    pub fn last_live_windows(&self) -> Option<&[LiveWindowEntry]> {
        (!self.last_live_windows.is_empty()).then_some(self.last_live_windows.as_slice())
    }

    /// 返回最近一次实时拖拽提交由慢拖状态机结算出的结果。
    #[must_use]
    pub const fn last_slow_drag_outcome(&self) -> Option<SlowDragDropOutcome> {
        self.last_slow_drag_outcome
    }

    /// 返回最近一次实时拖拽提交通过慢拖新建色彩组产生的组标识。
    #[must_use]
    pub const fn last_created_color_group_id(&self) -> Option<ColorGroupId> {
        self.last_created_color_group_id
    }

    /// 返回当前活跃实时拖拽会话的慢拖双标签合并预览快照。
    #[must_use]
    pub fn slow_drag_group_preview(&self) -> Option<GroupMergePreview> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::slow_drag_group_preview)
    }

    /// 返回当前活跃实时拖拽会话距离慢拖 `400ms` 阈值武装还剩余的毫秒数。
    #[must_use]
    pub fn slow_drag_remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        self.live_tab_drag
            .as_ref()
            .and_then(|s| s.slow_drag_remaining_dwell_ms(now_ms))
    }

    /// 只读访问当前活跃的实时停靠拖拽会话。
    #[must_use]
    pub fn live_tab_drag_session(&self) -> Option<&LiveTabDragSession> {
        self.live_tab_drag.as_ref()
    }

    /// 在活跃实时停靠拖拽会话期间动态更新指定窗口的停靠准入状态；
    /// 若该窗口正作为实时试停目标且翻转为禁入态，立即回退试停并返回变更步骤。
    pub fn set_live_window_accepts_dock_drop(
        &mut self,
        window_id: WorkspaceWindowId,
        accepts_dock_drop: bool,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        session.set_window_accepts_dock_drop(window_id, accepts_dock_drop)
    }

    /// 返回当前实时停靠拖拽阶段。
    #[must_use]
    pub fn live_tab_drag_phase(&self) -> Option<&LiveTabDragPhase> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::phase)
    }

    /// 返回当前目标窗口内部的内容区四向分屏 / `Alt` 嵌套预览落点描述。
    #[must_use]
    pub fn live_dock_indicator(&self) -> Option<&LiveDockIndicator> {
        match self.live_tab_drag_phase()? {
            LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator, ..
            } => hover_indicator.as_ref(),
            LiveTabDragPhase::AttachedInTabStrip { .. } => None,
        }
    }

    /// 当前被拖浮窗是否应进入半透明跟随态（`PREVIEW_DRAGGED_WINDOW_ALPHA` = `0.65`）。
    #[must_use]
    pub fn should_dim_dragged_window(&self) -> bool {
        self.live_tab_drag
            .as_ref()
            .is_some_and(LiveTabDragSession::should_dim_dragged_window)
    }

    /// 当前是否正处于实时停靠拖拽中。
    #[must_use]
    pub fn is_browser_live_tab_drag_active(&self) -> bool {
        self.live_tab_drag.is_some()
    }

    /// 按当前存活工作区窗口总数返回标题栏空白区拖动分流结论（ADR-0054 / ADR-0067）。
    #[must_use]
    pub const fn begin_titlebar_blank_drag(
        &self,
        _source_window: WorkspaceWindowId,
        live_window_count: usize,
    ) -> TitleBarDragAction {
        if live_window_count <= 1 {
            TitleBarDragAction::OsNativeMove
        } else {
            TitleBarDragAction::LiveWholeWindowDock
        }
    }

    /// 查询当前实时停靠会话中暂隐藏挂起待复用的临时原生窗口 ID。
    #[must_use]
    pub const fn hidden_temp_window_id(&self) -> Option<PlatformWindowId> {
        self.hidden_temp_window_id
    }

    /// 判断指定工作区窗口是否为当前实时拖拽会话持有鼠标捕获的源窗。
    #[must_use]
    fn is_capture_source_window(&self, ws_win_id: WorkspaceWindowId) -> bool {
        if self.capture_source_window == Some(ws_win_id) {
            return true;
        }
        matches!(
            self.arbitrator.active(),
            ActiveDragKind::TabDrag { source_window, .. }
                | ActiveDragKind::WindowDrag { source_window, .. }
                if source_window == ws_win_id
        )
    }

    /// 将包含隐藏/复显窗口指令的完整 [`LiveTabDragStep`] 同步到 [`MultiWindowCoordinator`]：
    /// - 执行 `step.hidden_windows`：对持有鼠标捕获的源窗走保捕获视觉隐身（`set_target_window_visual_stealth`，绝不 `SW_HIDE`），非源临时窗常规隐藏，并将对应 `hwnd` 加入 OS Z 序排除集；
    /// - 执行 `step.shown_windows`：对已隐身源窗幂等退出视觉隐身并唤醒重绘，其余窗口常规复显，并将对应 `hwnd` 移出 OS Z 序排除集；
    /// - 继续分发 `step.action`（新建/复用拆出窗附带鼠标穿透、位移跟随、最终 commit/rollback 清除穿透与隐身并统一清理）。
    pub fn sync_live_tab_drag_step_to_multi_window<A: Application>(
        &mut self,
        step: &LiveTabDragStep,
        coordinator: &mut MultiWindowCoordinator<A>,
        window_map: &mut FxHashMap<WorkspaceWindowId, PlatformWindowId>,
        make_window_config: impl FnMut(WorkspaceWindowId, LayoutRect) -> WindowConfig,
    ) -> Option<WindowLaunchToken> {
        if let LiveTabDragAction::DetachedToNewLiveWindow { source_window, .. } = &step.action {
            self.capture_source_window.get_or_insert(*source_window);
        }
        for ws_win_id in &step.hidden_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                if self.is_capture_source_window(*ws_win_id) {
                    let _ = coordinator.set_target_window_visual_stealth(plat_id, true);
                    if !self.stealth_platform_windows.contains(&plat_id) {
                        self.stealth_platform_windows.push(plat_id);
                    }
                } else {
                    let _ = coordinator.set_target_window_visible(plat_id, false);
                }
                if let Some(hwnd) = coordinator.window_hwnd(plat_id)
                    && !self.excluded_native_handles.contains(&hwnd)
                {
                    self.excluded_native_handles.push(hwnd);
                }
            }
        }
        for ws_win_id in &step.shown_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                if self.stealth_platform_windows.contains(&plat_id)
                    || self.is_capture_source_window(*ws_win_id)
                {
                    let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
                    self.stealth_platform_windows.retain(|&id| id != plat_id);
                } else {
                    let _ = coordinator.set_target_window_visible(plat_id, true);
                }
                if let Some(hwnd) = coordinator.window_hwnd(plat_id)
                    && !self.is_bound_ephemeral_native_handle(hwnd)
                {
                    self.excluded_native_handles.retain(|&h| h != hwnd);
                }
            }
        }
        let token = self.sync_live_tab_drag_to_multi_window(
            &step.action,
            coordinator,
            window_map,
            make_window_config,
        );
        // 同步被拖窗口半透明跟随：仅在悬停分屏预览区时降为 `PREVIEW_DRAGGED_WINDOW_ALPHA`（0.65），
        // 离开预览区、转入标签栏合入或进入终态时 100% 幂等还原 `1.0`。
        let is_terminal = matches!(
            step.action,
            LiveTabDragAction::CommittedInPlace { .. }
                | LiveTabDragAction::CommittedEdgeOrNestDock { .. }
                | LiveTabDragAction::RolledBack { .. }
        );
        let target_dim_plat = if !is_terminal && step.should_dim_dragged_window() {
            match &step.phase {
                Some(LiveTabDragPhase::DetachedLiveWindow { live_window_id, .. }) => {
                    window_map.get(live_window_id).copied()
                }
                Some(LiveTabDragPhase::AttachedInTabStrip { .. }) | None => None,
            }
        } else {
            None
        };
        let mut still_dimmed = Vec::new();
        for plat_id in self.dimmed_platform_windows.drain(..) {
            if Some(plat_id) == target_dim_plat {
                still_dimmed.push(plat_id);
            } else {
                let _ = coordinator.set_target_window_visual_opacity(plat_id, 1.0);
            }
        }
        self.dimmed_platform_windows = still_dimmed;
        if let Some(plat_id) = target_dim_plat
            && !self.dimmed_platform_windows.contains(&plat_id)
        {
            let _ = coordinator.set_target_window_visual_opacity(
                plat_id,
                unbound_workspace::PREVIEW_DRAGGED_WINDOW_ALPHA,
            );
            self.dimmed_platform_windows.push(plat_id);
        }
        // 权威消费状态机提交后导出的待销毁隐藏窗口集合，彻底回收隐形窗口与 Swapchain。
        for ws_win_id in &step.destroyed_windows {
            if let Some(plat_id) = window_map.remove(ws_win_id) {
                if let Some(hwnd) = coordinator.window_hwnd(plat_id) {
                    self.excluded_native_handles.retain(|&h| h != hwnd);
                }
                self.stealth_platform_windows.retain(|&id| id != plat_id);
                self.dimmed_platform_windows.retain(|&id| id != plat_id);
                if self.hidden_temp_window_id == Some(plat_id) {
                    self.hidden_temp_window_id = None;
                }
                let _ = coordinator.schedule_deferred_window_close(plat_id);
            }
        }
        if is_terminal {
            for plat_id in self.stealth_platform_windows.drain(..) {
                let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
            }
            for plat_id in self.dimmed_platform_windows.drain(..) {
                let _ = coordinator.set_target_window_visual_opacity(plat_id, 1.0);
            }
            self.capture_source_window = None;
            self.excluded_native_handles.clear();
        }
        token
    }

    /// 将单步 [`LiveTabDragAction`] 同步到 [`MultiWindowCoordinator`]。
    pub fn sync_live_tab_drag_to_multi_window<A: Application>(
        &mut self,
        action: &LiveTabDragAction,
        coordinator: &mut MultiWindowCoordinator<A>,
        window_map: &mut FxHashMap<WorkspaceWindowId, PlatformWindowId>,
        mut make_window_config: impl FnMut(WorkspaceWindowId, LayoutRect) -> WindowConfig,
    ) -> Option<WindowLaunchToken> {
        coordinator.clear_drag_feedback_hud();
        match action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                source_window,
                new_window_id,
                new_window_bounds,
                ..
            } => {
                self.capture_source_window.get_or_insert(*source_window);
                let converter = build_dpi_converter_from_coordinator(
                    coordinator,
                    window_map,
                    Some(*source_window),
                    Some(*new_window_id),
                );
                let screen_rect = converter.logical_rect_to_screen_rect_for_window(
                    Some(*new_window_id),
                    *new_window_bounds,
                );
                let x = screen_rect.x;
                let y = screen_rect.y;
                self.detached_temp_workspace_window = Some(*new_window_id);
                if let Some(reused_plat_id) = self.hidden_temp_window_id.take() {
                    window_map.insert(*new_window_id, reused_plat_id);
                    let _ = self.bind_live_window_native_handle(
                        *new_window_id,
                        coordinator.window_hwnd(reused_plat_id),
                    );
                    let _ = coordinator.set_target_window_click_through(reused_plat_id, true);
                    let _ = coordinator.set_target_window_outer_position(reused_plat_id, x, y);
                    let _ = coordinator.set_target_window_visible(reused_plat_id, true);
                    return None;
                }
                let token = coordinator.allocate_launch_token();
                let mut cfg = make_window_config(*new_window_id, *new_window_bounds);
                cfg.launch_token = Some(token);
                cfg.ghost_purpose = None;
                cfg.role = WindowRole::Standard;
                // 阶段 1 拆出活窗严格采用无激活 + 鼠标穿透语义，未落定前不抢焦且防自遮挡。
                cfg.floating_policy.no_activate = true;
                cfg.floating_policy.click_through = true;
                cfg.initial_position = Some((x, y));
                coordinator.queue_window(cfg);
                Some(token)
            }
            LiveTabDragAction::StartedSingleTabWindowMove {
                window_id,
                window_bounds,
                ..
            }
            | LiveTabDragAction::MovedLiveWindow {
                window_id,
                new_bounds: window_bounds,
                ..
            } => {
                if let Some(&plat_id) = window_map.get(window_id) {
                    let converter = build_dpi_converter_from_coordinator(
                        coordinator,
                        window_map,
                        Some(*window_id),
                        None,
                    );
                    let screen_rect = converter
                        .logical_rect_to_screen_rect_for_window(Some(*window_id), *window_bounds);
                    let _ = coordinator.set_target_window_outer_position(
                        plat_id,
                        screen_rect.x,
                        screen_rect.y,
                    );
                }
                None
            }
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                ..
            } => {
                if self.detached_temp_workspace_window == Some(*destroyed_window_id) {
                    self.detached_temp_workspace_window = None;
                    if let Some(plat_id) = window_map.remove(destroyed_window_id) {
                        if let Some(prev_hidden) = self.hidden_temp_window_id.replace(plat_id)
                            && prev_hidden != plat_id
                        {
                            let _ = coordinator.schedule_deferred_window_close(prev_hidden);
                        }
                        let _ = coordinator.set_target_window_visible(plat_id, false);
                    }
                } else if let Some(&plat_id) = window_map.get(destroyed_window_id) {
                    // 基线捕获源窗试停期走保捕获视觉隐身，绝不调用 `SW_HIDE` 或加入延迟关窗队列。
                    if self.is_capture_source_window(*destroyed_window_id)
                        || self.stealth_platform_windows.contains(&plat_id)
                    {
                        let _ = coordinator.set_target_window_visual_stealth(plat_id, true);
                        if !self.stealth_platform_windows.contains(&plat_id) {
                            self.stealth_platform_windows.push(plat_id);
                        }
                    } else {
                        let _ = coordinator.set_target_window_visible(plat_id, false);
                    }
                }
                None
            }
            LiveTabDragAction::CommittedInPlace {
                active_window_id, ..
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                let was_detached = self.detached_temp_workspace_window.take();
                if was_detached == Some(*active_window_id)
                    && let Some(&plat_id) = window_map.get(active_window_id)
                {
                    let _ = coordinator.set_target_window_click_through(plat_id, false);
                    let _ = coordinator.activate_target_window(plat_id);
                }
                for plat_id in self.stealth_platform_windows.drain(..) {
                    let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
                }
                self.capture_source_window = None;
                None
            }
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                ..
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                self.detached_temp_workspace_window = None;
                if let Some(plat_id) = window_map.remove(destroyed_window_id) {
                    self.stealth_platform_windows.retain(|&id| id != plat_id);
                    let _ = coordinator.schedule_deferred_window_close(plat_id);
                }
                for plat_id in self.stealth_platform_windows.drain(..) {
                    let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
                }
                self.capture_source_window = None;
                None
            }
            LiveTabDragAction::RolledBack {
                restored_window_ids,
                destroyed_temp_windows,
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                self.detached_temp_workspace_window = None;
                for ws_win_id in destroyed_temp_windows {
                    if let Some(plat_id) = window_map.remove(ws_win_id) {
                        self.stealth_platform_windows.retain(|&id| id != plat_id);
                        let _ = coordinator.schedule_deferred_window_close(plat_id);
                    }
                }
                for ws_win_id in restored_window_ids {
                    if let Some(&plat_id) = window_map.get(ws_win_id) {
                        if self.stealth_platform_windows.contains(&plat_id)
                            || self.is_capture_source_window(*ws_win_id)
                        {
                            let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
                            self.stealth_platform_windows.retain(|&id| id != plat_id);
                        } else {
                            let _ = coordinator.set_target_window_visible(plat_id, true);
                        }
                    }
                }
                for plat_id in self.stealth_platform_windows.drain(..) {
                    let _ = coordinator.set_target_window_visual_stealth(plat_id, false);
                }
                self.capture_source_window = None;
                None
            }
            LiveTabDragAction::None | LiveTabDragAction::ReorderedInTabStrip { .. } => None,
        }
    }

    fn cancel_with_reason(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        let prev = self.drag_guard.cancel_with_arbitrator(&mut self.arbitrator);
        self.watchdog.disarm();
        if let Some(mut live) = self.live_tab_drag.take() {
            self.last_live_rollback = Some(live.cancel());
            self.last_live_windows = live.windows().to_vec();
        }
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.tear_out_snapshot = None;
        self.detached_temp_workspace_window = None;
        self.clear_bound_ephemeral_native_handles();
        self.last_cancel_reason = Some(reason);
        prev
    }

    /// 收集当前实时 Tab 拖拽会话关联的全部存活窗口（源窗、拆出/贴附活窗、试停目标窗）。
    fn live_tab_drag_watched_windows(&self) -> [Option<WorkspaceWindowId>; 3] {
        let Some(live) = &self.live_tab_drag else {
            return [None, None, None];
        };
        let source = match self.arbitrator.active() {
            ActiveDragKind::TabDrag { source_window, .. } => Some(source_window),
            _ => None,
        };
        let (active_live_win, trial_target) = match live.phase() {
            Some(LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                hover_indicator,
                ..
            }) => {
                let target = hover_indicator
                    .as_ref()
                    .map(|h| h.target_window_id)
                    .or_else(|| live.active_live_dock_target().map(|h| h.target_window_id))
                    .or_else(|| live.pending_dwell_target().map(|h| h.target_window_id));
                (Some(*live_window_id), target)
            }
            Some(LiveTabDragPhase::AttachedInTabStrip { window_id, .. }) => {
                (Some(*window_id), None)
            }
            None => (None, None),
        };
        [source, active_live_win, trial_target]
    }

    fn active_source_and_target_windows(
        &self,
    ) -> (Option<WorkspaceWindowId>, Option<WorkspaceWindowId>) {
        if self.live_tab_drag.is_some() {
            let [source, active_live_win, trial_target] = self.live_tab_drag_watched_windows();
            let target = trial_target.or(active_live_win);
            return (source, target);
        }
        if let Some(split) = &self.split_resize {
            return (Some(split.window_id), Some(split.window_id));
        }
        match self.arbitrator.active() {
            ActiveDragKind::DataDrag { source_window, .. } => (source_window, None),
            ActiveDragKind::MarqueeSelect { window_id, .. }
            | ActiveDragKind::ItemReorder { window_id, .. } => (Some(window_id), Some(window_id)),
            _ => (None, None),
        }
    }
}

/// 启动工作区拖拽会话时可能返回的错误。
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceDragStartError {
    /// 指定的来源窗口未在窗口描述列表中注册。
    WindowNotFound(WorkspaceWindowId),
    /// 进程级拖拽互斥仲裁冲突（已有其他拖拽会话正在运行）。
    Conflict(DragConflict),
    /// 底层工作区拓扑查询失败（如源槽位不存在）。
    Workspace(WorkspaceError),
}

/// 使用给定 `PlatformDragProbe` 与排除句柄集解析当前指针下的 OS 顶层窗口约束提示。
///
/// 实体拒收窗句柄（`opaque_reject_handles`）既不加入 `excluded_hwnds`，也不加入 `app_target_hwnds`：
/// 即使可停靠目标窗句柄集为空，只要存在未被排除的实体拒收窗句柄，仍必须执行 OS 顶层探测，
/// 命中实体拒收窗时短路返回 [`OsTopmostWindowHint::OccludedOrExternal`]，绝不穿透后方窗口。
fn resolve_os_topmost_hint_with_probe(
    drag_probe: &dyn PlatformDragProbe,
    base_excluded: &[isize],
    screen_px: (i32, i32),
    candidate_handles: &[(WorkspaceWindowId, Option<isize>)],
    opaque_reject_handles: &[Option<isize>],
    extra_excluded: &[isize],
) -> OsTopmostWindowHint {
    let mut filter = ZOrderProbeFilter::for_current_process();
    filter.exclude_hwnds(base_excluded.iter().copied());
    filter.exclude_hwnds(extra_excluded.iter().copied());
    for &(_, hwnd) in candidate_handles {
        if let Some(h) = hwnd
            && !filter.is_excluded(h)
        {
            filter.app_target_hwnds.push(h);
        }
    }
    let has_probeable_opaque_reject = opaque_reject_handles
        .iter()
        .flatten()
        .any(|&h| !filter.is_excluded(h));
    if filter.app_target_hwnds.is_empty() && !has_probeable_opaque_reject {
        return OsTopmostWindowHint::Unconstrained;
    }
    match drag_probe.probe_topmost_window_at_point(screen_px.0, screen_px.1, &filter) {
        ZOrderHitTarget::AppWindow { hwnd, .. } => candidate_handles
            .iter()
            .find_map(|&(wid, h)| (h == Some(hwnd)).then_some(OsTopmostWindowHint::AppWindow(wid)))
            .unwrap_or(OsTopmostWindowHint::OccludedOrExternal),
        ZOrderHitTarget::ExternalWindow { .. } | ZOrderHitTarget::DesktopBlank => {
            OsTopmostWindowHint::OccludedOrExternal
        }
        ZOrderHitTarget::Unsupported => OsTopmostWindowHint::Unconstrained,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_workspace::{ContentId, SplitDirection, WorkspacePolicy};

    fn make_live_window(
        win_id: u64,
        is_main: bool,
        bounds: LayoutRect,
        tab_contents: &[u64],
    ) -> (LiveWindowEntry, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(win_id),
            is_main,
            ContentId::new(tab_contents[0]),
            WorkspacePolicy::default(),
        );
        let root_gid = ws.focused_group_id();
        let first_slot = ws.root().find_group(root_gid).expect("root group").slots[0].id;
        let mut slots = vec![first_slot];
        for &cid in &tab_contents[1..] {
            let sid = ws
                .add_tab(root_gid, ContentId::new(cid), false)
                .expect("add tab");
            slots.push(sid);
        }
        let entry = LiveWindowEntry::new(
            WorkspaceWindowId::new(win_id),
            is_main,
            bounds,
            ws,
            SnapshotLayoutMetrics::default(),
        );
        (entry, slots)
    }

    #[test]
    fn live_whole_window_drag_docks_immediately_without_500ms_delay() {
        let (main_win, _) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[1, 2]);
        let (sec_single, _) =
            make_live_window(2, false, LayoutRect::new(1100.0, 0.0, 600.0, 500.0), &[99]);

        let mut coord = WorkspaceDragCoordinator::new();
        assert_eq!(
            coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(1), 1),
            TitleBarDragAction::OsNativeMove
        );
        assert_eq!(
            coord.begin_titlebar_blank_drag(WorkspaceWindowId::new(2), 2),
            TitleBarDragAction::LiveWholeWindowDock
        );

        let phase = coord
            .begin_live_whole_window_drag(
                vec![sec_single, main_win],
                WorkspaceWindowId::new(2),
                Point2D::new(1200.0, 16.0),
                100,
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live whole window drag");
        assert!(matches!(
            phase,
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                is_ephemeral_window: false,
                ..
            } if live_window_id == WorkspaceWindowId::new(2)
        ));

        // 进入目标窗标签栏：0ms 即时合入且副窗进入试停隐藏复用态。
        let step = coord
            .update_live_tab_drag_at(
                Point2D::new(300.0, 18.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("dock into target tab bar");
        assert!(step.live_dock_applied);
        assert!(matches!(
            step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(ref ind),
                ..
            } if matches!(ind.candidate, unbound_workspace::DockCandidate::TabBarInsert { .. })
        ));

        let commit = coord.commit_live_tab_drag().expect("commit whole window");
        assert!(matches!(
            commit.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WorkspaceWindowId::new(2)
                && target_window_id == WorkspaceWindowId::new(1)
        ));
        let final_windows = coord.take_last_live_windows();
        let main_after = final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");
        assert!(
            main_after
                .workspace
                .root()
                .collect_content_ids()
                .contains(&ContentId::new(99))
        );
        assert!(main_after.workspace.undo_stack().can_undo());
    }

    #[test]
    fn live_whole_window_drag_packs_split_window_as_nested_on_tab_bar() {
        let (main_win, _) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[1, 2]);
        let (mut sec_split, _) = make_live_window(
            3,
            false,
            LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
            &[50, 51],
        );
        let g = sec_split.workspace.focused_group_id();
        let _ = sec_split
            .workspace
            .split_group(g, SplitDirection::Right, ContentId::new(52))
            .expect("split secondary");

        let mut coord = WorkspaceDragCoordinator::new();
        let _ = coord
            .begin_live_whole_window_drag(
                vec![sec_split, main_win],
                WorkspaceWindowId::new(3),
                Point2D::new(1200.0, 16.0),
                100,
                DragPolicy::default(),
                1000,
                1.0,
            )
            .expect("begin split whole window");
        let _ = coord.update_live_tab_drag_at(
            Point2D::new(300.0, 18.0),
            WorkspaceDragModifiers::default(),
            1016,
        );
        let _ = coord.commit_live_tab_drag().expect("commit");
        let final_windows = coord.take_last_live_windows();
        let main_after = final_windows
            .iter()
            .find(|w| w.window_id == WorkspaceWindowId::new(1))
            .expect("main window");
        let content_ids = main_after.workspace.root().collect_content_ids();
        assert!(content_ids.contains(&ContentId::new(50)));
        assert!(content_ids.contains(&ContentId::new(51)));
        assert!(content_ids.contains(&ContentId::new(52)));
    }

    #[test]
    fn watchdog_covers_all_abort_classes_and_alt_tab_routing() {
        let (win1, slots1) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let mut coord = WorkspaceDragCoordinator::new();

        // 1. Alt+Tab 切本应用另一窗口：保持存活。
        let _ = coord
            .begin_live_tab_drag(
                vec![win1],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    press_cursor: Point2D::new(100.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin live tab drag");
        let mut tick = WatchdogTickInput::healthy(16);
        tick.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
        assert_eq!(coord.tick_watchdog(tick), WatchdogVerdict::KeepAlive);
        assert!(coord.active_drag_kind().is_active());

        // 2. Alt+Tab 切第三方程序后松手：安全取消回滚。
        let mut ext_tick = WatchdogTickInput::healthy(32);
        ext_tick.focus_switch = FocusSwitchTarget::ExternalProcess;
        assert_eq!(coord.tick_watchdog(ext_tick), WatchdogVerdict::KeepAlive);
        let mut ext_release = WatchdogTickInput::healthy(48);
        ext_release.focus_switch = FocusSwitchTarget::ExternalProcess;
        ext_release.left_button_physically_down = false;
        assert_eq!(
            coord.tick_watchdog(ext_release),
            WatchdogVerdict::CancelAndRollback(DragCancelReason::AltTabExternalCancel)
        );
        assert!(!coord.active_drag_kind().is_active());
        assert!(coord.take_last_live_rollback().is_some());

        // 3. SplitResizeDrag 失焦立即回滚。
        coord
            .begin_split_resize(
                WorkspaceWindowId::new(1),
                WorkspaceNodeId::new(9),
                0,
                vec![0.5, 0.5],
                100,
                1.0,
            )
            .expect("begin split resize");
        let mut split_blur = WatchdogTickInput::healthy(108);
        split_blur.focus_switch = FocusSwitchTarget::AppWindow(WorkspaceWindowId::new(2));
        assert_eq!(
            coord.tick_watchdog(split_blur),
            WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost)
        );
        assert!(coord.split_resize_preview_weights().is_none());
    }

    #[test]
    fn live_tab_drag_sync_uses_no_activate_spawn_hides_on_reattach_reuses_and_activates_on_commit()
    {
        use unbound_platform::PlatformApp;

        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: crate::AppEvent,
                _ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                crate::EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _ui: &mut crate::ViewBuilder<'_>) {}
        }

        let mut drag = WorkspaceDragCoordinator::new();
        let mut mw = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: PlatformWindowId, _: &WindowConfig| DummyApp,
        );
        mw.set_headless_capabilities(unbound_platform::FloatingWindowCapabilities::win32_full());
        let src_plat = PlatformWindowId(1);
        let temp_plat = PlatformWindowId(2);
        mw.register_headless_window(src_plat, WindowConfig::default());

        let mut window_map = FxHashMap::default();
        window_map.insert(WorkspaceWindowId::new(1), src_plat);

        // 1. 首次拆出：以 no_activate = true 排队创建 100% 不透明 Standard 真窗。
        let detach_1 = LiveTabDragAction::DetachedToNewLiveWindow {
            source_window: WorkspaceWindowId::new(1),
            new_window_id: WorkspaceWindowId::new(2),
            new_window_bounds: LayoutRect::new(240.0, 120.0, 640.0, 480.0),
            slot_id: SlotId::new(10),
            content_ids: vec![ContentId::new(100)],
            source_window_became_empty: false,
            duplicated: false,
            singleton_degraded: false,
        };
        let token = drag.sync_live_tab_drag_to_multi_window(
            &detach_1,
            &mut mw,
            &mut window_map,
            |_, bounds| WindowConfig {
                title: "Detached Tab".to_owned(),
                width: bounds.width.round() as u32,
                height: bounds.height.round() as u32,
                ..WindowConfig::default()
            },
        );
        assert!(token.is_some());
        let queued = mw.take_window_request().expect("detached window queued");
        assert_eq!(queued.role, WindowRole::Standard);
        assert!(queued.floating_policy.no_activate);
        assert!(queued.floating_policy.click_through);
        assert_eq!(queued.initial_position, Some((240, 120)));

        // 模拟原生窗口创建完成并绑定映射。
        mw.register_headless_window(temp_plat, queued);
        window_map.insert(WorkspaceWindowId::new(2), temp_plat);

        // 2. 拖动活窗：下发定向外框位移命令同步原生窗口。
        let move_action = LiveTabDragAction::MovedLiveWindow {
            window_id: WorkspaceWindowId::new(2),
            new_bounds: LayoutRect::new(360.0, 190.0, 640.0, 480.0),
            indicator: None,
        };
        assert!(
            drag.sync_live_tab_drag_to_multi_window(
                &move_action,
                &mut mw,
                &mut window_map,
                |_, _| { WindowConfig::default() },
            )
            .is_none()
        );
        let syncs = mw.take_pending_floating_syncs();
        assert!(syncs.iter().any(
            |(id, s)| *id == temp_plat && s.outer_rect.map(|r| (r.x, r.y)) == Some((360, 190))
        ));

        // 3. 吸回标签栏：先隐藏挂起复用，不立刻销毁。
        let reattach = LiveTabDragAction::ReattachedToTabStrip {
            destroyed_window_id: WorkspaceWindowId::new(2),
            target_window_id: WorkspaceWindowId::new(1),
            target_group_id: WorkspaceNodeId::new(1),
            slot_id: SlotId::new(10),
            insert_index: 0,
            target_tab_bar_rect: LayoutRect::new(0.0, 0.0, 600.0, 36.0),
        };
        let _ =
            drag.sync_live_tab_drag_to_multi_window(&reattach, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert_eq!(drag.hidden_temp_window_id(), Some(temp_plat));
        assert_eq!(mw.window_visible(temp_plat), Some(false));
        assert!(mw.take_window_close_requests().is_empty());

        // 4. 单次拖拽内再次拆出：直接复显并定向位移复用，不再新建窗口。
        let detach_2 = LiveTabDragAction::DetachedToNewLiveWindow {
            source_window: WorkspaceWindowId::new(1),
            new_window_id: WorkspaceWindowId::new(3),
            new_window_bounds: LayoutRect::new(420.0, 210.0, 640.0, 480.0),
            slot_id: SlotId::new(10),
            content_ids: vec![ContentId::new(100)],
            source_window_became_empty: false,
            duplicated: false,
            singleton_degraded: false,
        };
        let token_2 =
            drag.sync_live_tab_drag_to_multi_window(&detach_2, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert!(token_2.is_none());
        assert!(mw.take_window_request().is_none());
        assert_eq!(window_map.get(&WorkspaceWindowId::new(3)), Some(&temp_plat));
        assert_eq!(mw.window_visible(temp_plat), Some(true));
        let reuse_syncs = mw.take_pending_floating_syncs();
        assert!(reuse_syncs.iter().any(|(id, s)| {
            *id == temp_plat
                && s.visible == Some(true)
                && s.outer_rect.map(|r| (r.x, r.y)) == Some((420, 210))
        }));

        // 5. 松手停留在拆出态：激活新窗置顶到前台。
        let commit = LiveTabDragAction::CommittedInPlace {
            active_window_id: WorkspaceWindowId::new(3),
            slot_id: SlotId::new(10),
        };
        let _ =
            drag.sync_live_tab_drag_to_multi_window(&commit, &mut mw, &mut window_map, |_, _| {
                WindowConfig::default()
            });
        assert_eq!(mw.window_click_through(temp_plat), Some(false));
        assert_eq!(mw.take_pending_window_activations(), vec![temp_plat]);
    }

    #[test]
    fn sync_live_tab_drag_step_uses_visual_stealth_for_capture_source_and_clears_temp_click_through()
     {
        use unbound_platform::PlatformApp;

        struct DummyApp;
        impl Application for DummyApp {
            type State = ();
            fn init(&mut self, _ctx: &mut crate::AppContext) {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: crate::AppEvent,
                _ctx: &mut crate::AppContext,
            ) -> crate::EventOutcome {
                crate::EventOutcome::default()
            }
            fn view(&mut self, _state: &Self::State, _ui: &mut crate::ViewBuilder<'_>) {}
        }

        let mut drag = WorkspaceDragCoordinator::new();
        let mut mw = MultiWindowCoordinator::new(
            WindowConfig::default(),
            |_: PlatformWindowId, _: &WindowConfig| DummyApp,
        );
        mw.set_headless_capabilities(unbound_platform::FloatingWindowCapabilities::win32_full());
        let src_plat = PlatformWindowId(1);
        let temp_plat = PlatformWindowId(2);
        mw.register_headless_window(src_plat, WindowConfig::default());

        let mut window_map = FxHashMap::default();
        let src_ws = WorkspaceWindowId::new(1);
        let temp_ws = WorkspaceWindowId::new(2);
        window_map.insert(src_ws, src_plat);

        // 通过拆出记录捕获源窗，验证临时活窗建窗即带 click_through=true 且可被 MultiWindowCoordinator 透传识别。
        let detach_step = LiveTabDragStep {
            action: LiveTabDragAction::DetachedToNewLiveWindow {
                source_window: src_ws,
                new_window_id: temp_ws,
                new_window_bounds: LayoutRect::new(240.0, 120.0, 640.0, 480.0),
                slot_id: SlotId::new(10),
                content_ids: vec![ContentId::new(100)],
                source_window_became_empty: true,
                duplicated: false,
                singleton_degraded: false,
            },
            phase: None,
            lifecycle_events: Vec::new(),
            cloned_content_origins: Vec::new(),
            hidden_windows: vec![src_ws],
            shown_windows: Vec::new(),
            destroyed_windows: Vec::new(),
            live_dock_applied: false,
            dim_dragged_window: false,
        };
        let _ = drag.sync_live_tab_drag_step_to_multi_window(
            &detach_step,
            &mut mw,
            &mut window_map,
            |_, _| WindowConfig::default(),
        );
        // 捕获源窗严禁 SW_HIDE（visible 必须维持 true），必须走保捕获视觉隐身。
        assert_eq!(mw.window_visible(src_plat), Some(true));
        assert_eq!(mw.window_visual_stealth(src_plat), Some(true));

        let queued = mw.take_window_request().expect("queued temp live window");
        assert_eq!(queued.role, WindowRole::Standard);
        assert!(queued.floating_policy.click_through);
        mw.register_headless_window(temp_plat, queued);
        window_map.insert(temp_ws, temp_plat);
        // P1-1 联动验证：Standard 临时活窗刚注册即在 all_window_geometries 中体现 click_through=true。
        let temp_geom = mw
            .all_window_geometries()
            .into_iter()
            .find(|g| g.id == temp_plat)
            .expect("temp geometry");
        assert!(temp_geom.click_through);

        // 源窗复显走退出视觉隐身而非 SW_SHOW。
        let show_step = LiveTabDragStep {
            action: LiveTabDragAction::None,
            phase: None,
            lifecycle_events: Vec::new(),
            cloned_content_origins: Vec::new(),
            hidden_windows: Vec::new(),
            shown_windows: vec![src_ws],
            destroyed_windows: Vec::new(),
            live_dock_applied: false,
            dim_dragged_window: false,
        };
        let _ = drag.sync_live_tab_drag_step_to_multi_window(
            &show_step,
            &mut mw,
            &mut window_map,
            |_, _| WindowConfig::default(),
        );
        assert_eq!(mw.window_visible(src_plat), Some(true));
        assert_eq!(mw.window_visual_stealth(src_plat), Some(false));

        // 落定提交清除临时活窗穿透并激活。
        let commit_step = LiveTabDragStep {
            action: LiveTabDragAction::CommittedInPlace {
                active_window_id: temp_ws,
                slot_id: SlotId::new(10),
            },
            phase: None,
            lifecycle_events: Vec::new(),
            cloned_content_origins: Vec::new(),
            hidden_windows: Vec::new(),
            shown_windows: Vec::new(),
            destroyed_windows: Vec::new(),
            live_dock_applied: false,
            dim_dragged_window: false,
        };
        let _ = drag.sync_live_tab_drag_step_to_multi_window(
            &commit_step,
            &mut mw,
            &mut window_map,
            |_, _| WindowConfig::default(),
        );
        assert_eq!(mw.window_click_through(temp_plat), Some(false));
        assert_eq!(mw.take_pending_window_activations(), vec![temp_plat]);
    }

    #[derive(Clone, Debug)]
    struct MockZOrderWindow {
        hwnd: isize,
        pid: u32,
        is_external: bool,
        physical_bounds: ScreenRect,
    }

    #[derive(Clone, Debug)]
    struct RecordedZOrderProbe {
        screen_x: i32,
        screen_y: i32,
        excluded_hwnds: Vec<isize>,
    }

    /// 模拟真实 OS 物理像素 Z 序探测器的测试桩，记录每次探测坐标与排除句柄集。
    struct RecordingZOrderProbe {
        windows_top_to_bottom: std::sync::Mutex<Vec<MockZOrderWindow>>,
        recorded: std::sync::Mutex<Vec<RecordedZOrderProbe>>,
    }

    impl RecordingZOrderProbe {
        fn new(windows_top_to_bottom: Vec<MockZOrderWindow>) -> Self {
            Self {
                windows_top_to_bottom: std::sync::Mutex::new(windows_top_to_bottom),
                recorded: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn set_windows(&self, windows_top_to_bottom: Vec<MockZOrderWindow>) {
            *self
                .windows_top_to_bottom
                .lock()
                .expect("lock mock windows") = windows_top_to_bottom;
        }

        fn last_probe(&self) -> Option<RecordedZOrderProbe> {
            self.recorded.lock().expect("lock recorded").last().cloned()
        }
    }

    impl PlatformDragProbe for RecordingZOrderProbe {
        fn current_process_elevation(&self) -> unbound_platform::ProcessElevationLevel {
            unbound_platform::ProcessElevationLevel::Standard
        }

        fn current_process_integrity(&self) -> unbound_platform::ProcessIntegrityLevel {
            unbound_platform::ProcessIntegrityLevel::Medium
        }

        fn probe_topmost_window_at_point(
            &self,
            screen_x: i32,
            screen_y: i32,
            filter: &ZOrderProbeFilter,
        ) -> ZOrderHitTarget {
            self.recorded
                .lock()
                .expect("lock recorded")
                .push(RecordedZOrderProbe {
                    screen_x,
                    screen_y,
                    excluded_hwnds: filter.excluded_hwnds.clone(),
                });
            let windows = self
                .windows_top_to_bottom
                .lock()
                .expect("lock mock windows");
            for win in windows.iter() {
                if filter.is_excluded(win.hwnd) {
                    continue;
                }
                let r = win.physical_bounds;
                let in_x = screen_x >= r.x && screen_x < r.x + r.width as i32;
                let in_y = screen_y >= r.y && screen_y < r.y + r.height as i32;
                if !in_x || !in_y {
                    continue;
                }
                if win.is_external {
                    return ZOrderHitTarget::ExternalWindow {
                        hwnd: win.hwnd,
                        process_id: win.pid,
                        rect: r,
                    };
                }
                return ZOrderHitTarget::AppWindow {
                    hwnd: win.hwnd,
                    rect: r,
                };
            }
            ZOrderHitTarget::DesktopBlank
        }

        fn probe_external_drag_feedback(
            &self,
            _cursor_screen: (i32, i32),
            _source_integrity: unbound_platform::ProcessIntegrityLevel,
            _negotiated_effect: unbound_platform::FileDragEffect,
            _filter: &ZOrderProbeFilter,
        ) -> unbound_platform::ExternalDragFeedback {
            unbound_platform::ExternalDragFeedback {
                target_hwnd: None,
                target_process_id: None,
                target_process_name: None,
                target_integrity: unbound_platform::ProcessIntegrityLevel::Medium,
                cursor_is_no_drop: false,
                negotiated_effect: unbound_platform::FileDragEffect::None,
                reject_reason: None,
            }
        }

        fn sample_elevated_drag_hover(
            &self,
            _filter: &ZOrderProbeFilter,
        ) -> (bool, Option<isize>, (i32, i32)) {
            (false, None, (0, 0))
        }
    }

    #[test]
    fn zorder_probe_uses_physical_screen_px_across_100_125_150_200_dpi_scales() {
        for scale in [1.0_f64, 1.25_f64, 1.5_f64, 2.0_f64] {
            let (win1, slots1) = make_live_window(
                1,
                true,
                LayoutRect::new(200.0, 100.0, 800.0, 600.0),
                &[1, 2],
            );
            let win1 = win1.with_native_handle(Some(0x1001));

            let phys_x = (200.0 * scale).round() as i32;
            let phys_y = (100.0 * scale).round() as i32;
            let phys_w = (800.0 * scale).round() as u32;
            let phys_h = (600.0 * scale).round() as u32;
            let probe = Arc::new(RecordingZOrderProbe::new(vec![MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(phys_x, phys_y, phys_w, phys_h),
            }]));

            let mut coord = WorkspaceDragCoordinator::new();
            coord.set_drag_probe(probe.clone());
            let _ = coord
                .begin_live_tab_drag(
                    vec![win1],
                    LiveTabDragStartParams {
                        source_window: WorkspaceWindowId::new(1),
                        slot_id: slots1[0],
                        press_cursor: Point2D::new(280.0, 118.0),
                        duplicate_requested: false,
                        is_singleton: false,
                        next_window_id: 100,
                    },
                    DragPolicy::default(),
                    0,
                    scale as f32,
                )
                .expect("begin live tab drag");

            // 拖出阈值拆出临时活窗。
            let detach_dp = Point2D::new(280.0, 320.0);
            let detach_step = coord
                .update_live_tab_drag_at(detach_dp, WorkspaceDragModifiers::default(), 16)
                .expect("detach tab");
            assert!(matches!(
                detach_step.action,
                LiveTabDragAction::DetachedToNewLiveWindow { .. }
            ));

            // 移回原窗右侧标签栏：在 125%/150%/200% 下，若误把逻辑 dp 当物理 px 传入，
            // 探测点会落在物理矩形左上角外（x < phys_x 或 y < phys_y）导致 DesktopBlank。
            let reattach_dp = Point2D::new(360.0, 118.0);
            let expected_px = (
                (reattach_dp.x * scale).round() as i32,
                (reattach_dp.y * scale).round() as i32,
            );
            let reattach_step = coord
                .update_live_tab_drag_at(reattach_dp, WorkspaceDragModifiers::default(), 32)
                .expect("reattach at high dpi");
            let recorded = probe.last_probe().expect("probe recorded");
            assert_eq!(
                (recorded.screen_x, recorded.screen_y),
                expected_px,
                "scale={scale}: probe must receive physical screen_px, not logical dp"
            );
            assert!(
                matches!(
                    reattach_step.action,
                    LiveTabDragAction::ReattachedToTabStrip {
                        target_window_id,
                        ..
                    } if target_window_id == WorkspaceWindowId::new(1)
                ),
                "scale={scale}: high-DPI reattach should hit target window accurately"
            );
        }
    }

    #[test]
    fn zorder_probe_uses_physical_screen_px_on_mixed_dpi_dual_monitors() {
        let monitors = vec![
            MonitorWorkArea {
                work_area: ScreenRect::new(0, 0, 1920, 1040),
                monitor_bounds: ScreenRect::new(0, 0, 1920, 1080),
                scale_factor: 1.0,
                is_primary: true,
            },
            MonitorWorkArea {
                work_area: ScreenRect::new(1920, 0, 3840, 2080),
                monitor_bounds: ScreenRect::new(1920, 0, 3840, 2160),
                scale_factor: 2.0,
                is_primary: false,
            },
        ];
        let converter = DragDpiConverter::from_monitors(&monitors);

        // 副屏（200% DPI）逻辑区域为 x in [1920, 3840), y in [0, 1080)。
        // 窗口 2 位于副屏逻辑 (2120, 100, 800, 600) => 物理 (2320, 200, 1600, 1200)。
        let win1_logical = LayoutRect::new(100.0, 100.0, 800.0, 600.0);
        let win2_logical = LayoutRect::new(2120.0, 100.0, 800.0, 600.0);
        let win2_phys = converter.logical_rect_to_screen_rect(win2_logical);
        assert_eq!(win2_phys, ScreenRect::new(2320, 200, 1600, 1200));

        let (win1, slots1) = make_live_window(1, true, win1_logical, &[1, 2]);
        let win1 = win1.with_native_handle(Some(0x1001));
        let (win2, _) = make_live_window(2, false, win2_logical, &[3]);
        let win2 = win2.with_native_handle(Some(0x1002));

        let probe = Arc::new(RecordingZOrderProbe::new(vec![
            MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(100, 100, 800, 600),
            },
            MockZOrderWindow {
                hwnd: 0x1002,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: win2_phys,
            },
        ]));

        let mut coord = WorkspaceDragCoordinator::new();
        coord.set_drag_probe(probe.clone());
        coord.set_dpi_converter(converter);

        let _ = coord
            .begin_live_tab_drag(
                vec![win1, win2],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    press_cursor: Point2D::new(180.0, 118.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin mixed-dpi drag");

        // 在主屏撕出标签。
        let _ = coord
            .update_live_tab_drag_at(
                Point2D::new(180.0, 320.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("detach on primary monitor");

        // 跨屏移至 200% 副屏窗口 2 标签栏：逻辑 (2420, 118) => 物理 (2920, 236)。
        let cursor_dp = Point2D::new(2420.0, 118.0);
        let step = coord
            .update_live_tab_drag_at(cursor_dp, WorkspaceDragModifiers::default(), 32)
            .expect("reattach on 200% secondary monitor");
        let recorded = probe.last_probe().expect("probe recorded");
        assert_eq!((recorded.screen_x, recorded.screen_y), (2920, 236));
        assert!(matches!(
            step.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WorkspaceWindowId::new(2)
        ));

        // 显式传入物理 screen_px 时直接透传给探测器，同时保持逻辑热区命中。
        let _ = coord
            .update_live_tab_drag_at_with_screen_px(
                Point2D::new(2460.0, 118.0),
                (3001, 237),
                WorkspaceDragModifiers::default(),
                48,
            )
            .expect("explicit screen_px update");
        let recorded_explicit = probe.last_probe().expect("explicit probe recorded");
        assert_eq!(
            (recorded_explicit.screen_x, recorded_explicit.screen_y),
            (3001, 237)
        );
    }

    #[test]
    fn dynamic_ephemeral_window_handle_binding_prevents_self_occlusion_and_cleans_up() {
        let (win1, slots1) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let win1 = win1.with_native_handle(Some(0x1001));

        let probe = Arc::new(RecordingZOrderProbe::new(vec![MockZOrderWindow {
            hwnd: 0x1001,
            pid: std::process::id(),
            is_external: false,
            physical_bounds: ScreenRect::new(0, 0, 1000, 600),
        }]));

        let mut coord = WorkspaceDragCoordinator::new();
        coord.set_drag_probe(probe.clone());
        let _ = coord
            .begin_live_tab_drag(
                vec![win1],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    press_cursor: Point2D::new(80.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin drag");

        let detach_step = coord
            .update_live_tab_drag_at(
                Point2D::new(80.0, 220.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("detach to ephemeral window");
        let temp_id = match detach_step.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        // 模拟 OS 创建阶段 1 临时活窗（HWND = 0x9001）并浮于光标正下方最顶层。
        probe.set_windows(vec![
            MockZOrderWindow {
                hwnd: 0x9001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
            MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
        ]);

        // 尚未绑定临时活窗句柄前：OS Z 序命中临时活窗自身并短路 OccludedOrExternal，无法吸回。
        let blocked_step = coord
            .update_live_tab_drag_at(
                Point2D::new(260.0, 18.0),
                WorkspaceDragModifiers::default(),
                32,
            )
            .expect("blocked move before binding");
        assert!(
            matches!(
                blocked_step.action,
                LiveTabDragAction::MovedLiveWindow { .. }
            ),
            "unbound ephemeral window should self-occlude and block reattach"
        );
        assert_eq!(
            coord
                .live_tab_drag_session()
                .map(LiveTabDragSession::os_topmost_hint),
            Some(OsTopmostWindowHint::OccludedOrExternal)
        );

        // 动态绑定阶段 1 临时活窗句柄：自动纳入排除集并同步至 LiveTabDragSession。
        assert!(coord.bind_live_window_native_handle(temp_id, Some(0x9001)));
        assert!(coord.excluded_native_handles().contains(&0x9001));
        assert_eq!(
            coord
                .live_tab_drag_session()
                .and_then(|s| s.window_native_handle(temp_id)),
            Some(0x9001)
        );

        // 更新句柄时自动移除旧句柄、纳入新句柄。
        assert!(coord.bind_live_window_native_handle(temp_id, Some(0x9002)));
        assert!(!coord.excluded_native_handles().contains(&0x9001));
        assert!(coord.excluded_native_handles().contains(&0x9002));
        probe.set_windows(vec![
            MockZOrderWindow {
                hwnd: 0x9002,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
            MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
        ]);

        // 再次移回源窗标签栏：临时活窗被排除，准确命中源窗 0x1001 并 0ms 即时吸回。
        let reattach_step = coord
            .update_live_tab_drag_at(
                Point2D::new(260.0, 18.0),
                WorkspaceDragModifiers::default(),
                48,
            )
            .expect("reattach after binding ephemeral handle");
        let last = probe.last_probe().expect("probe recorded");
        assert!(last.excluded_hwnds.contains(&0x9002));
        assert!(matches!(
            reattach_step.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WorkspaceWindowId::new(1)
        ));

        // 拖拽提交后自动清理动态绑定的临时活窗排除句柄。
        let _ = coord.commit_live_tab_drag().expect("commit drag");
        assert!(!coord.excluded_native_handles().contains(&0x9002));

        // 取消路径同样自动清理动态绑定的临时活窗排除句柄。
        let (win1_b, slots1_b) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let _ = coord
            .begin_live_tab_drag(
                vec![win1_b.with_native_handle(Some(0x1001))],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1_b[0],
                    press_cursor: Point2D::new(80.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 200,
                },
                DragPolicy::default(),
                100,
                1.0,
            )
            .expect("begin second drag");
        let detach_b = coord
            .update_live_tab_drag_at(
                Point2D::new(80.0, 220.0),
                WorkspaceDragModifiers::default(),
                116,
            )
            .expect("detach second drag");
        let temp_id_b = match detach_b.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(coord.bind_live_window_native_handle(temp_id_b, Some(0x9003)));
        assert!(coord.excluded_native_handles().contains(&0x9003));
        let _ = coord
            .cancel_live_tab_drag(DragCancelReason::EscapeKey)
            .expect("cancel drag");
        assert!(!coord.excluded_native_handles().contains(&0x9003));
    }

    #[test]
    fn third_party_and_opaque_reject_windows_still_occlude_without_penetration() {
        let (win1, slots1) =
            make_live_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let win1 = win1.with_native_handle(Some(0x1001));
        let (reject_win, _) =
            make_live_window(2, false, LayoutRect::new(100.0, 0.0, 600.0, 400.0), &[30]);
        let reject_win = reject_win
            .with_native_handle(Some(0x2001))
            .with_accepts_dock_drop(false);

        let probe = Arc::new(RecordingZOrderProbe::new(vec![MockZOrderWindow {
            hwnd: 0x1001,
            pid: std::process::id(),
            is_external: false,
            physical_bounds: ScreenRect::new(0, 0, 1000, 600),
        }]));

        let mut coord = WorkspaceDragCoordinator::new();
        coord.set_drag_probe(probe.clone());
        let _ = coord
            .begin_live_tab_drag(
                vec![reject_win, win1],
                LiveTabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    press_cursor: Point2D::new(80.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
                0,
                1.0,
            )
            .expect("begin drag");

        let detach_step = coord
            .update_live_tab_drag_at(
                Point2D::new(80.0, 220.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("detach tab");
        let temp_id = match detach_step.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(coord.bind_live_window_native_handle(temp_id, Some(0x9001)));

        // 1. 第三方外部窗口覆盖在源窗之上：即使临时活窗已排除，也绝不穿透。
        probe.set_windows(vec![
            MockZOrderWindow {
                hwnd: 0x9001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
            MockZOrderWindow {
                hwnd: 0xDEAD,
                pid: std::process::id().wrapping_add(1),
                is_external: true,
                physical_bounds: ScreenRect::new(150, 0, 500, 300),
            },
            MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
        ]);
        let ext_step = coord
            .update_live_tab_drag_at(
                Point2D::new(260.0, 18.0),
                WorkspaceDragModifiers::default(),
                32,
            )
            .expect("third-party occluded move");
        assert!(matches!(
            ext_step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: None,
                ..
            }
        ));
        assert_eq!(
            coord
                .live_tab_drag_session()
                .map(LiveTabDragSession::os_topmost_hint),
            Some(OsTopmostWindowHint::OccludedOrExternal)
        );

        // 2. 应用内实体拒收窗（accepts_dock_drop = false）覆盖在源窗之上：同样短路不穿透。
        probe.set_windows(vec![
            MockZOrderWindow {
                hwnd: 0x9001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
            MockZOrderWindow {
                hwnd: 0x2001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(100, 0, 600, 400),
            },
            MockZOrderWindow {
                hwnd: 0x1001,
                pid: std::process::id(),
                is_external: false,
                physical_bounds: ScreenRect::new(0, 0, 1000, 600),
            },
        ]);
        let reject_step = coord
            .update_live_tab_drag_at(
                Point2D::new(260.0, 18.0),
                WorkspaceDragModifiers::default(),
                48,
            )
            .expect("opaque reject occluded move");
        assert!(matches!(
            reject_step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: None,
                ..
            }
        ));
        assert_eq!(
            coord
                .live_tab_drag_session()
                .map(LiveTabDragSession::os_topmost_hint),
            Some(OsTopmostWindowHint::OccludedOrExternal)
        );
    }
}
