//! 框架唯一工作区拖拽协调器（[`WorkspaceDragCoordinator`]）、三阶段 Tab 实时布局预览、
//! 副窗半透明防抖回靠与 `16ms` 异常中断看门狗（ADR 0050 / ADR 0051）。
//!
//! 本模块将分散的标签拖拽、副窗标题栏移动、分屏分隔条拖动与幽灵窗驱动收口至单一协调器：
//! 1. **三阶段 Tab 拖拽**：
//!    - 阶段 1：同组重排（垂向偏离 `< tab_tear_out_threshold`，默认 `36dp`）；
//!    - 阶段 2：窗内/跨窗实时布局预览（冻结基准树 `BaselineHitSnapshot` 命中 + 仅脏候选变化时
//!      重算 `simulate_drop`，同热区移动严格零布局重算仅更新胶囊坐标，`recompute_count` 可观测 +
//!      `unbound-anim` 平滑让位且 `reduced_motion` 瞬切 + 同窗真内容淡强调色边框 / 跨窗高保真结构预览）；
//!    - 阶段 3：自由空间等大轮廓 `GhostPurpose::TearOutPreview` 幽灵窗，松手发出创建真副窗与 `SlotTransfer` 请求。
//! 2. **拖拽中修饰键与层级导航**：
//!    - `Ctrl` 复制（单例自动退化为移动并在 `DragFeedbackHud` 诚实提示）；
//!    - `Alt` 嵌套（紫色/次级强调色胶囊与嵌套预览边框）；
//!    - 滚轮及 `↑`/`←`/`↓`/`→` 实时切换嵌套层级并更新胶囊面包屑（超 `72dp` 自动复位）。
//! 3. **主/副窗标题栏移动分流**：
//!    - 主窗空白标题区走 OS 原生移动；
//!    - 副窗保持 `1.0` 不透明整窗跟随，进入目标窗即刻武装整窗回靠；
//!      单 Tab 副窗自动拆包为单页，多 Tab/分屏副窗自动包成 `Nested` 工作台）。
//! 4. **`16ms` 异常中断看门狗（[`DragWatchdog`]）**：
//!    - 覆盖 `Esc`、左键拖动中点击右键取消、`WM_CAPTURECHANGED`、左键物理松手补漏、
//!      目标副窗中途关闭、锁屏/DPI 突变、`SplitResizeDrag` 失焦立即回滚及 `Alt+Tab` 双分流。

use std::fmt;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use unbound_anim::{MotionPolicy, MotionToken, Tween};
use unbound_math::{Rect, Vec2};
use unbound_platform::{
    GhostPurpose, MonitorWorkArea, NativePlatformDragProbe, PlatformDragProbe, ScreenRect,
    WindowConfig, WindowId as PlatformWindowId, WindowLaunchToken, WindowRole, ZOrderHitTarget,
    ZOrderProbeFilter,
};
use unbound_theme::Token;
use unbound_widgets::{
    DRAG_HUD_CURSOR_OFFSET, DragFeedbackHudLayout, DragFeedbackHudSpec, build_drag_hud_layout,
    position_drag_hud_rect,
};
use unbound_workspace::{
    ActiveDragKind, BaselineHitSnapshot, ColorGroupId, ContentId, DockCandidate, DockDragModifiers,
    DockEdge, DockForbidReason, DockSession, DragConflict, DragPolicy, DragSessionArbitrator,
    DragSource, EvaluatedDockCandidate, IdGenerator, LayoutNode, LayoutRect, LevelBreadcrumb,
    LevelStep, LiveDockIndicator, LiveTabDragAction, LiveTabDragError, LiveTabDragPhase,
    LiveTabDragSession, LiveTabDragStartParams, LiveTabDragStep, LiveWindowEntry,
    NodeId as WorkspaceNodeId, OsTopmostWindowHint, Point2D, SlotId, SnapshotLayoutMetrics,
    SplitOrientation, TabSlot, TabSlotKind, WindowId as WorkspaceWindowId, Workspace,
    WorkspaceError, remap_slot_ids, simulate_drop, wrap_tree_as_nested,
};

use crate::{Application, MultiWindowCoordinator};

/// 副窗标题栏拖动期间的默认不透明度（ADR-0067：默认保持 `1.0` 不透明跟随）。
pub const DEFAULT_SECONDARY_DRAG_OPACITY: f32 = 1.0;

/// 同窗真内容实时预览叠加的淡强调色边框不透明度。
pub const DEFAULT_PREVIEW_BORDER_ALPHA: f32 = 0.35;

/// 实时预览边框线宽（逻辑像素）。
pub const DEFAULT_PREVIEW_BORDER_WIDTH_DP: f32 = 1.5;

/// 异常中断看门狗默认轮询周期（`16ms`）。
pub const DEFAULT_WATCHDOG_INTERVAL_MS: u64 = 16;

/// 将任意 DPI 缩放系数规范化至安全区间 `[0.5, 4.0]`（非有限或非正值回落为 `1.0`）。
#[inline]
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

/// 自由空间 `TearOutPreview` 默认等大轮廓尺寸（宽 × 高，逻辑像素）。
pub const DEFAULT_TEAR_OUT_PREVIEW_SIZE: (f64, f64) = (960.0, 640.0);

/// 自由空间 `TearOutPreview` 与新副窗的最小尺寸下限（宽 × 高，逻辑像素）。
pub const MIN_TEAR_OUT_PREVIEW_SIZE: (f64, f64) = (480.0, 360.0);

/// 自由空间 `TearOutPreview` 与新副窗相对当前屏幕工作区的最大占比上限（`90%`）。
pub const MAX_TEAR_OUT_WORK_AREA_RATIO: f64 = 0.90;

/// 拖出瞬间捕获的源视图真实帧 RGBA8 像素快照（供 `TearOutPreview` 幽灵窗直接贴图展示）。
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

/// 单页/全壳拖出窗外自动升级为整窗移动的模式状态。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DragUpgradeMode {
    /// 普通 Tab 拖拽，未触发整窗移动升级。
    #[default]
    None,
    /// 已命中 `DockCandidate::UpgradeToWindowMove`：升级为整窗移动语义。
    WindowMove {
        /// 被升级移动的源窗口标识。
        window_id: WorkspaceWindowId,
        /// 窗口目标左上角逻辑坐标（dp）。
        target_origin: Point2D,
        /// 是否为副窗（副窗保持 `1.0` 不透明整窗跟随并支持进入目标窗即刻回靠）。
        is_secondary: bool,
        /// 当前窗口拖动不透明度（主窗与副窗均默认 `1.0`）。
        opacity: f32,
        /// 副窗整窗回靠是否已通过 `500ms / 12dp` 驻留武装。
        dock_armed: bool,
    },
}

/// 拖拽过程中的实时修饰键状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceDragModifiers {
    /// 是否按住 `Ctrl` 键（复制模式；单例目标自动退化为移动）。
    pub ctrl: bool,
    /// 是否按住 `Alt` 键（嵌套工作台停靠模式，触发次级强调色胶囊与预览提示）。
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

/// 参与多窗冻结基准快照的单个窗口描述。
#[derive(Clone, Debug)]
pub struct WorkspaceWindowDescriptor {
    /// 窗口唯一标识。
    pub window_id: WorkspaceWindowId,
    /// 是否为主窗口（主窗标题栏走 OS 原生移动，副窗走半透明防抖回靠）。
    pub is_main_window: bool,
    /// 窗口在统一逻辑坐标系下的外框矩形（dp）。
    pub bounds: LayoutRect,
    /// 窗口当前工作区快照（起拖瞬间冻结）。
    pub workspace: Workspace,
    /// 窗口布局度量（标签栏高度与嵌套内缩）。
    pub metrics: SnapshotLayoutMetrics,
    /// 可选的 OS 原生窗口句柄（Windows `HWND` / X11 `Window`，供 OS Z 序短路校验）。
    pub native_handle: Option<isize>,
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
        }
    }

    /// 绑定 OS 原生窗口句柄（用于 OS 顶层 Z 序探测与遮挡短路）。
    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }
}

/// 发起标签页拖拽时传入的初始化参数。
#[derive(Clone, Debug)]
pub struct TabDragStartParams {
    /// 来源窗口标识。
    pub source_window: WorkspaceWindowId,
    /// 被拖拽标签槽位标识。
    pub slot_id: SlotId,
    /// 被拖拽标签的展示标题（用于胶囊与跨窗结构预览）。
    pub tab_title: String,
    /// 被拖拽目标是否为不可复制的全局单例（按住 `Ctrl` 时自动退化为移动并诚实提示）。
    pub is_singleton: bool,
    /// 被拖拽槽位（含嵌套工作台子树）是否全部由全局单例组成（可由 `slot.is_all_singletons(...)` 传入）。
    pub all_singletons: bool,
    /// 被拖拽槽位起拖时是否处于固定区（越界拖拽时将在 HUD 中提示 `已取消固定`）。
    pub pinned: bool,
    /// 起拖按下点的统一逻辑坐标（dp）。
    pub press_cursor: Point2D,
    /// 当前指针统一逻辑坐标（dp）。
    pub current_cursor: Point2D,
    /// 初始修饰键状态。
    pub modifiers: WorkspaceDragModifiers,
    /// 自由空间 `TearOutPreview` 等大轮廓目标尺寸（宽, 高，dp）；为空时按源窗格/窗口等比推导。
    pub tear_out_size: Option<(f64, f64)>,
    /// 初始单调时间戳（毫秒）。
    pub now_ms: u64,
    /// 初始显示器 DPI 缩放比（供看门狗检测 DPI 突变）。
    pub dpi_scale: f32,
}

impl Default for TabDragStartParams {
    fn default() -> Self {
        Self {
            source_window: WorkspaceWindowId::new(0),
            slot_id: SlotId::new(0),
            tab_title: String::new(),
            is_singleton: false,
            all_singletons: false,
            pinned: false,
            press_cursor: Point2D::new(0.0, 0.0),
            current_cursor: Point2D::new(0.0, 0.0),
            modifiers: WorkspaceDragModifiers::default(),
            tear_out_size: None,
            now_ms: 0,
            dpi_scale: 1.0,
        }
    }
}

/// 发起副窗/主窗标题栏拖拽时传入的初始化参数。
#[derive(Clone, Debug)]
pub struct WindowDragStartParams {
    /// 被拖动窗口标识。
    pub source_window: WorkspaceWindowId,
    /// 指针按下点的统一逻辑坐标（dp）。
    pub cursor: Point2D,
    /// 拖动窗口的展示标题。
    pub window_title: String,
    /// 初始单调时间戳（毫秒）。
    pub now_ms: u64,
    /// 初始显示器 DPI 缩放比。
    pub dpi_scale: f32,
}

/// 三阶段 Tab 拖拽当前所处阶段。
#[derive(Clone, Debug, PartialEq)]
pub enum TabDragPhase {
    /// 阶段 1：同组重排（垂向偏离 `< tab_tear_out_threshold`，默认 `36dp`）。
    SameGroupReorder {
        /// 来源窗口标识。
        window_id: WorkspaceWindowId,
        /// 来源标签组标识。
        group_id: WorkspaceNodeId,
        /// 目标插入索引（遵守固定标签分区边界）。
        insert_index: usize,
    },
    /// 阶段 2：窗内或跨窗实时布局预览（冻结基准树命中 + 脏候选重算 `simulate_drop`）。
    LiveDockPreview {
        /// 目标窗口标识。
        target_window_id: WorkspaceWindowId,
        /// 是否与源窗口相同（`true` 走真内容零重建渲染，`false` 走跨窗高保真结构预览）。
        same_window: bool,
        /// 当前评估后的有效停靠候选。
        hit: EvaluatedDockCandidate,
    },
    /// 阶段 3：自由空间等大轮廓 `TearOutPreview` 幽灵窗。
    TearOutPreview {
        /// 自由空间幽灵窗外框矩形（dp）。
        outline_rect: LayoutRect,
    },
    /// 单页/全壳拖出窗外自动升级为整窗移动语义（禁止新建空副窗）。
    UpgradedToWindowMove {
        /// 被移动的来源窗口标识。
        window_id: WorkspaceWindowId,
        /// 窗口目标左上角逻辑坐标（dp）。
        target_origin: Point2D,
        /// 当前窗口拖动不透明度（主窗与副窗均默认 `1.0`）。
        opacity: f32,
        /// 副窗整窗回靠是否已通过 `500ms / 12dp` 驻留武装。
        dock_armed: bool,
    },
}

/// 经 `unbound-anim` 插值后的单个窗格让位矩形。
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedPanePreview {
    /// 标签组节点标识。
    pub group_id: WorkspaceNodeId,
    /// 当前帧平滑插值后的逻辑矩形（`reduced_motion` 下瞬切等于 `target_rect`）。
    pub current_rect: LayoutRect,
    /// 预测布局树计算出的终态目标逻辑矩形。
    pub target_rect: LayoutRect,
    /// 当前激活内容标识（同窗渲染直接沿用 `ContentId` 稳定挂载键实现零重建）。
    pub active_content_id: Option<ContentId>,
    /// 是否为本次停靠的目标/新插入窗格（用于叠加预览边框）。
    pub is_preview_target: bool,
}

/// 阶段 2 实时布局预览渲染模式。
#[derive(Clone, Debug, PartialEq)]
pub enum LivePreviewRenderMode {
    /// 同窗真内容实时预览：保持 `ContentId` 零重建渲染，并叠加淡强调色预览边框。
    SameWindowLiveContent {
        /// 目标窗口标识（等于源窗口）。
        window_id: WorkspaceWindowId,
        /// `simulate_drop` 产出的归一化预测布局树。
        predicted_layout: LayoutNode,
        /// 经 `unbound-anim` 平滑让位后的各窗格矩形。
        animated_panes: Vec<AnimatedPanePreview>,
        /// 预览边框主题令牌（常规为 `Token::PRIMARY`，`Alt` 嵌套为 `Token::ACCENT`）。
        preview_border_token: Token,
        /// 预览边框不透明度（默认 `0.35`）。
        preview_border_alpha: f32,
        /// 预览边框线宽（dp）。
        preview_border_width_dp: f32,
    },
    /// 跨窗高保真结构预览：展示目标窗预测分屏/标签骨架与来源占位卡片，松手前不迁出真内容。
    CrossWindowStructuralPreview {
        /// 目标窗口标识。
        target_window_id: WorkspaceWindowId,
        /// 目标窗预测布局树。
        predicted_layout: LayoutNode,
        /// 经 `unbound-anim` 平滑让位后的各窗格结构矩形。
        animated_panes: Vec<AnimatedPanePreview>,
        /// 来源标签或副窗展示标题。
        source_tab_title: String,
        /// 预览边框主题令牌（常规为 `Token::PRIMARY`，`Alt` 嵌套为 `Token::ACCENT`）。
        preview_border_token: Token,
        /// 是否处于 `Alt` 嵌套模式。
        is_nest: bool,
    },
}

/// 框架唯一拖拽协调器下发给幽灵窗宿主的结构化指令（统一驱动 `DragProxy` 与 `TearOutPreview`）。
#[derive(Clone, Debug, PartialEq)]
pub struct GhostWindowDirective {
    /// 强类型幽灵窗用途（`DragProxy` 或 `TearOutPreview`）。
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
    /// 可选真实帧像素快照（`TearOutPreview` 态下用于直接贴图呈现源视图帧）。
    pub snapshot: Option<TearOutFrameSnapshot>,
}

/// 标题栏空白区拖动的分流结论（与 [`crate::resolve_title_bar_drag_mode`] 唯一真源对齐）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarDragAction {
    /// 仅存单个存活工作区窗口（`live_window_count <= 1`）：交由 OS 原生移动，保留系统贴边分屏与 Snap Layout。
    OsNativeMove,
    /// 存在多个存活工作区窗口（`live_window_count >= 2`）：走 100% 不透明整窗停靠拖拽（ADR-0067）。
    WholeWindowDockDrag,
}

/// 跨窗迁移或自由空间撕出成窗时发出的 `SlotTransfer` 请求。
#[derive(Clone, Debug, PartialEq)]
pub struct SlotTransferRequest {
    /// 来源窗口标识。
    pub source_window: WorkspaceWindowId,
    /// 来源标签组标识。
    pub source_group: WorkspaceNodeId,
    /// 被迁移的标签槽位标识。
    pub slot_id: SlotId,
    /// 是否执行复制语义（单例自动退化为 `false`）。
    pub duplicate: bool,
    /// 目标窗口标识（自由空间撕出新建副窗时为 `None`）。
    pub target_window: Option<WorkspaceWindowId>,
    /// 最终停靠候选（自由空间新建副窗时为 `DockCandidate::TearOut`）。
    pub candidate: DockCandidate,
    /// 期望新建副窗外框矩形（自由空间撕出成窗时有效）。
    pub desired_window_bounds: Option<LayoutRect>,
    /// 窗口启动关联令牌，用于并发建窗时按令牌精确提取载荷。
    pub launch_token: Option<WindowLaunchToken>,
    /// 递归收集的槽位及内层嵌套子树的全部叶子内容标识列表（确保分屏/嵌套拆窗不丢失业务内容映射）。
    pub content_ids: Vec<ContentId>,
}

/// 副窗整窗回靠时的内容打包结果。
#[derive(Clone, Debug, PartialEq)]
pub enum SecondaryDockPackaging {
    /// 单 Tab 副窗回靠：自动拆包为裸单页 [`TabSlot`]。
    UnwrappedSingleTab(TabSlot),
    /// 多 Tab 或分屏副窗回靠：自动包装为 `TabSlotKind::Nested` 嵌套工作台。
    WrappedNestedWorkbench(TabSlot),
}

/// 拖拽正常松手后的结构化提交结果。
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceDragCommit {
    /// 无状态变更（例如 `NoOp`、被禁止候选或已被取消）。
    NoOp,
    /// 阶段 1：同组标签重排提交。
    SameGroupReorder {
        /// 目标窗口标识。
        window_id: WorkspaceWindowId,
        /// 目标标签组标识。
        group_id: WorkspaceNodeId,
        /// 被移动的标签槽位标识。
        slot_id: SlotId,
        /// 目标插入索引。
        insert_index: usize,
    },
    /// 阶段 2：同窗停靠或 `Ctrl` 复制提交。
    SameWindowDock {
        /// 目标窗口标识。
        window_id: WorkspaceWindowId,
        /// 来源标签组标识。
        source_group: WorkspaceNodeId,
        /// 来源标签槽位标识。
        slot_id: SlotId,
        /// 目标停靠候选。
        candidate: DockCandidate,
        /// 是否执行复制语义（单例退化时为 `false`）。
        duplicate: bool,
        /// 是否触发了单例禁止复制并自动退化为移动。
        singleton_degraded: bool,
    },
    /// 阶段 2：跨窗迁移提交。
    CrossWindowTransfer(SlotTransferRequest),
    /// 阶段 3：自由空间撕出，请求创建真副窗并执行 `SlotTransfer`。
    TearOutNewWindow(SlotTransferRequest),
    /// 副窗整窗回靠提交（已按单 Tab 拆包 / 多 Tab 或分屏包 `Nested` 完成打包）。
    SecondaryWindowDock {
        /// 被回靠的副窗标识（提交后应关闭空副窗）。
        source_window: WorkspaceWindowId,
        /// 接收回靠的目标窗口标识。
        target_window: WorkspaceWindowId,
        /// 目标停靠候选。
        candidate: DockCandidate,
        /// 打包后的单页或嵌套工作台槽位。
        packaging: SecondaryDockPackaging,
    },
    /// 副窗未武装回靠时松手：仅恢复不透明度 `1.0` 并定位到新坐标。
    SecondaryWindowReposition {
        /// 副窗标识。
        source_window: WorkspaceWindowId,
        /// 松手后的副窗左上角坐标（dp）。
        new_origin: Point2D,
    },
    /// 单页/全壳拖出窗外命中 `UpgradeToWindowMove` 后松手：执行整窗移动而非新建副窗。
    WindowMove {
        /// 被移动的窗口标识。
        window_id: WorkspaceWindowId,
        /// 松手后的窗口左上角坐标（dp）。
        target_origin: Point2D,
    },
}

/// `Alt+Tab` 或焦点切换的目标分类。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusSwitchTarget {
    /// 焦点未切换，仍停留在当前窗口。
    #[default]
    SameWindow,
    /// 焦点切换至本应用的其他存活窗口（Tab/副窗/数据拖拽均保持存活）。
    AppWindow(WorkspaceWindowId),
    /// 焦点切换至第三方外部程序（数据拖拽保持存活；Tab/副窗松手安全取消回滚）。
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
        if let Some(current_dpi) = input.dpi_scale {
            if current_dpi.is_finite()
                && current_dpi > 0.0
                && (current_dpi - self.baseline_dpi_scale).abs() > 1e-3
            {
                return WatchdogVerdict::CancelAndRollback(DragCancelReason::DpiChanged {
                    previous: self.baseline_dpi_scale,
                    current: current_dpi,
                });
            }
        }

        // 6. 来源窗口或目标副窗中途关闭立即取消。
        if let Some(closed_id) = input.closed_window {
            if source_window == Some(closed_id) || target_window == Some(closed_id) {
                return WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(
                    closed_id,
                ));
            }
        }

        // 7. SplitResizeDrag 与 MarqueeSelect 任何失焦均立即回滚，绝不保留半拖分隔条或卡框。
        if matches!(
            active,
            ActiveDragKind::SplitResizeDrag { .. } | ActiveDragKind::MarqueeSelect { .. }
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

/// 单次指针移动、修饰键切换或层级切换后协调器产出的帧状态快照。
#[derive(Clone, Debug, PartialEq)]
pub struct DragCoordinatorUpdate {
    /// 当前进程级激活拖拽类别。
    pub active_drag: ActiveDragKind,
    /// 当前 Tab 拖拽阶段（仅 `TabDrag` 时为 `Some`）。
    pub tab_phase: Option<TabDragPhase>,
    /// 当前阶段 2 实时布局预览渲染模式（若有）。
    pub live_preview: Option<LivePreviewRenderMode>,
    /// 统一驱动 `DragProxy` / `TearOutPreview` 的幽灵窗指令。
    pub ghost_directive: Option<GhostWindowDirective>,
    /// 当前层级面包屑（若有）。
    pub breadcrumb: Option<LevelBreadcrumb>,
    /// 本次更新是否触发了 `simulate_drop` 重算（同热区移动严格为 `false`）。
    pub layout_recomputed: bool,
    /// 自本次拖拽开始以来的累计 `simulate_drop` 重算次数。
    pub recompute_count: u64,
    /// 副窗拖动期间的不透明度（ADR-0067：默认全程 `1.0` 不透明跟随）。
    pub secondary_window_opacity: f32,
    /// 副窗整窗回靠防抖是否已武装。
    pub secondary_dock_armed: bool,
    /// 拖拽期间是否应自动暂停悬停预览与试听。
    pub hover_preview_suppressed: bool,
    /// 单页/全壳拖出窗外自动升级为整窗移动的模式状态。
    pub upgrade_mode: DragUpgradeMode,
}

/// 单个窗格矩形的 4 通道 `Tween` 动画状态（`x, y, width, height`）。
#[derive(Clone, Copy, Debug)]
struct AnimatedRectState {
    x: Tween,
    y: Tween,
    w: Tween,
    h: Tween,
    active_content_id: Option<ContentId>,
    is_preview_target: bool,
}

impl AnimatedRectState {
    fn settled(
        rect: LayoutRect,
        active_content_id: Option<ContentId>,
        is_preview_target: bool,
    ) -> Self {
        Self {
            x: Tween::settled(rect.x as f32, MotionToken::OverlayPreview),
            y: Tween::settled(rect.y as f32, MotionToken::OverlayPreview),
            w: Tween::settled(rect.width as f32, MotionToken::OverlayPreview),
            h: Tween::settled(rect.height as f32, MotionToken::OverlayPreview),
            active_content_id,
            is_preview_target,
        }
    }

    fn set_target(
        &mut self,
        target: LayoutRect,
        active_content_id: Option<ContentId>,
        is_preview_target: bool,
        policy: MotionPolicy,
    ) {
        self.active_content_id = active_content_id;
        self.is_preview_target = is_preview_target;
        if policy.reduced_motion {
            self.x.snap_to(target.x as f32);
            self.y.snap_to(target.y as f32);
            self.w.snap_to(target.width as f32);
            self.h.snap_to(target.height as f32);
        } else {
            self.x.set_target(target.x as f32);
            self.y.set_target(target.y as f32);
            self.w.set_target(target.width as f32);
            self.h.set_target(target.height as f32);
        }
    }

    fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> bool {
        let a = self.x.step(dt_secs, policy);
        let b = self.y.step(dt_secs, policy);
        let c = self.w.step(dt_secs, policy);
        let d = self.h.step(dt_secs, policy);
        a || b || c || d
    }

    fn to_preview(self, group_id: WorkspaceNodeId) -> AnimatedPanePreview {
        AnimatedPanePreview {
            group_id,
            current_rect: LayoutRect::new(
                f64::from(self.x.value()),
                f64::from(self.y.value()),
                f64::from(self.w.value()),
                f64::from(self.h.value()),
            ),
            target_rect: LayoutRect::new(
                f64::from(self.x.to),
                f64::from(self.y.to),
                f64::from(self.w.to),
                f64::from(self.h.to),
            ),
            active_content_id: self.active_content_id,
            is_preview_target: self.is_preview_target,
        }
    }
}

/// 窗格平滑让位动画器（由 `unbound-anim` 驱动，支持 `reduced_motion` 瞬切）。
#[derive(Clone, Debug, Default)]
struct LayoutPreviewAnimator {
    window_id: Option<WorkspaceWindowId>,
    panes: FxHashMap<WorkspaceNodeId, AnimatedRectState>,
    order: Vec<WorkspaceNodeId>,
}

impl LayoutPreviewAnimator {
    fn clear(&mut self) {
        self.window_id = None;
        self.panes.clear();
        self.order.clear();
    }

    fn seed_from_baseline(
        &mut self,
        window_id: WorkspaceWindowId,
        workspace: &Workspace,
        bounds: LayoutRect,
        metrics: SnapshotLayoutMetrics,
    ) {
        self.clear();
        self.window_id = Some(window_id);
        let rects = compute_layout_group_rects(workspace.root(), bounds, metrics);
        for (gid, rect, active_cid) in rects {
            self.order.push(gid);
            self.panes
                .insert(gid, AnimatedRectState::settled(rect, active_cid, false));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_predicted_layout(
        &mut self,
        window_id: WorkspaceWindowId,
        baseline_workspace: &Workspace,
        predicted_root: &LayoutNode,
        bounds: LayoutRect,
        metrics: SnapshotLayoutMetrics,
        target_group_hint: Option<WorkspaceNodeId>,
        policy: MotionPolicy,
    ) {
        if self.window_id != Some(window_id) {
            self.seed_from_baseline(window_id, baseline_workspace, bounds, metrics);
        }
        let next_rects = compute_layout_group_rects(predicted_root, bounds, metrics);
        let mut next_order = Vec::with_capacity(next_rects.len());
        let mut alive = rustc_hash::FxHashSet::default();
        for (gid, target_rect, active_cid) in next_rects {
            alive.insert(gid);
            next_order.push(gid);
            let is_target = target_group_hint == Some(gid) || !self.panes.contains_key(&gid);
            if let Some(existing) = self.panes.get_mut(&gid) {
                existing.set_target(target_rect, active_cid, is_target, policy);
            } else {
                // 新裂变窗格从中心小幅展开（减弱动画下直接瞬切到位）。
                let initial = if policy.reduced_motion {
                    target_rect
                } else {
                    LayoutRect::new(
                        target_rect.x + target_rect.width * 0.15,
                        target_rect.y + target_rect.height * 0.15,
                        target_rect.width * 0.7,
                        target_rect.height * 0.7,
                    )
                };
                let mut state = AnimatedRectState::settled(initial, active_cid, is_target);
                state.set_target(target_rect, active_cid, is_target, policy);
                self.panes.insert(gid, state);
            }
        }
        self.panes.retain(|gid, _| alive.contains(gid));
        self.order = next_order;
    }

    fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> bool {
        let mut moving = false;
        for state in self.panes.values_mut() {
            if state.step(dt_secs, policy) {
                moving = true;
            }
        }
        moving
    }

    fn snapshot(&self) -> Vec<AnimatedPanePreview> {
        self.order
            .iter()
            .filter_map(|gid| self.panes.get(gid).map(|s| s.to_preview(*gid)))
            .collect()
    }
}

/// 活跃 Tab 拖拽内部会话状态。
#[derive(Clone, Debug)]
struct ActiveTabDragSession {
    source_window: WorkspaceWindowId,
    source_group: WorkspaceNodeId,
    slot_id: SlotId,
    tab_title: String,
    is_singleton: bool,
    all_singletons: bool,
    pinned: bool,
    press_cursor: Point2D,
    current_cursor: Point2D,
    modifiers: WorkspaceDragModifiers,
    tear_out_size: (f64, f64),
    dock_session: DockSession,
    windows: FxHashMap<WorkspaceWindowId, WorkspaceWindowDescriptor>,
    last_phase: Option<TabDragPhase>,
    last_hit: Option<EvaluatedDockCandidate>,
    predicted_layout: Option<(WorkspaceWindowId, LayoutNode)>,
    recompute_count: u64,
    left_strip_band: bool,
    upgrade_dock_armed: bool,
}

/// 活跃副窗标题栏拖拽内部会话状态。
#[derive(Clone, Debug)]
struct ActiveSecondaryWindowDragSession {
    source_window: WorkspaceWindowId,
    source_native_handle: Option<isize>,
    window_title: String,
    grab_offset: Point2D,
    current_cursor: Point2D,
    current_origin: Point2D,
    opacity: f32,
    source_workspace: Workspace,
    other_windows: FxHashMap<WorkspaceWindowId, WorkspaceWindowDescriptor>,
    dock_session: DockSession,
    dwell_target_window: Option<WorkspaceWindowId>,
    armed: bool,
    last_hit: Option<EvaluatedDockCandidate>,
    predicted_layout: Option<(WorkspaceWindowId, LayoutNode)>,
    recompute_count: u64,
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
/// 统一驱动进程级 [`DragSessionArbitrator`]、三阶段 Tab 实时预览、副窗半透明防抖回靠、
/// 分屏分隔条回滚、`GhostPurpose::DragProxy` / `GhostPurpose::TearOutPreview` 幽灵窗与
/// `16ms` 异常中断看门狗（[`DragWatchdog`]）。
pub struct WorkspaceDragCoordinator {
    arbitrator: DragSessionArbitrator,
    motion_policy: MotionPolicy,
    monitor_bounds: Vec<Rect>,
    watchdog: DragWatchdog,
    /// OS 顶层窗口 Z 序探测后端（默认真实平台，支持测试注入 `VirtualPlatformDnD`）。
    drag_probe: Arc<dyn PlatformDragProbe>,
    /// 拖拽期间需排除在 OS Z 序探测之外的原生句柄（源窗、拆出临时窗、幽灵窗与隐藏复用窗）。
    excluded_native_handles: Vec<isize>,
    tab_drag: Option<ActiveTabDragSession>,
    live_tab_drag: Option<LiveTabDragSession>,
    last_live_rollback: Option<LiveTabDragStep>,
    last_live_windows: Vec<LiveWindowEntry>,
    window_drag: Option<ActiveSecondaryWindowDragSession>,
    split_resize: Option<ActiveSplitResizeSession>,
    animator: LayoutPreviewAnimator,
    last_ghost_directive: Option<GhostWindowDirective>,
    last_live_preview: Option<LivePreviewRenderMode>,
    last_cancel_reason: Option<DragCancelReason>,
    tear_out_snapshot: Option<TearOutFrameSnapshot>,
    upgrade_mode: DragUpgradeMode,
    /// 单次实时 Tab 拖拽内吸回后暂隐藏挂起的临时拆出原生窗口 ID（再次拉出直接复显复用）。
    hidden_temp_window_id: Option<PlatformWindowId>,
    /// 当前实时 Tab 拖拽会话中已拆出（或复显）的临时工作区窗口 ID（用于松手停留在拆出态时激活新窗）。
    detached_temp_workspace_window: Option<WorkspaceWindowId>,
}

impl fmt::Debug for WorkspaceDragCoordinator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceDragCoordinator")
            .field("arbitrator", &self.arbitrator)
            .field("motion_policy", &self.motion_policy)
            .field("monitor_bounds", &self.monitor_bounds)
            .field("watchdog", &self.watchdog)
            .field("excluded_native_handles", &self.excluded_native_handles)
            .field("tab_drag", &self.tab_drag.is_some())
            .field("live_tab_drag", &self.live_tab_drag.is_some())
            .field("window_drag", &self.window_drag.is_some())
            .field("split_resize", &self.split_resize.is_some())
            .field("upgrade_mode", &self.upgrade_mode)
            .field("hidden_temp_window_id", &self.hidden_temp_window_id)
            .field(
                "detached_temp_workspace_window",
                &self.detached_temp_workspace_window,
            )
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
            motion_policy: MotionPolicy::normal(),
            monitor_bounds: Vec::new(),
            watchdog: DragWatchdog::default(),
            drag_probe: Arc::new(NativePlatformDragProbe),
            excluded_native_handles: Vec::new(),
            tab_drag: None,
            live_tab_drag: None,
            last_live_rollback: None,
            last_live_windows: Vec::new(),
            window_drag: None,
            split_resize: None,
            animator: LayoutPreviewAnimator::default(),
            last_ghost_directive: None,
            last_live_preview: None,
            last_cancel_reason: None,
            tear_out_snapshot: None,
            upgrade_mode: DragUpgradeMode::None,
            hidden_temp_window_id: None,
            detached_temp_workspace_window: None,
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

    /// 设置需在 OS Z 序探测中跳过的原生窗口句柄列表（如幽灵窗、原生弹窗、拆出临时窗）。
    pub fn set_excluded_native_handles(&mut self, handles: Vec<isize>) {
        self.excluded_native_handles = handles;
    }

    /// 读取当前 OS Z 序探测排除的原生窗口句柄列表。
    #[must_use]
    pub fn excluded_native_handles(&self) -> &[isize] {
        &self.excluded_native_handles
    }

    /// 设置全局动效策略（用于 `reduced_motion` 瞬切与速率倍率控制）。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
        if policy.reduced_motion {
            let _ = self.animator.step(0.0, policy);
        }
    }

    /// 获取当前动效策略。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 设置多显示器工作区矩形列表（用于 `DragFeedbackHud` 避让翻转定位）。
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

    /// 返回当前拖拽会话累计触发 `simulate_drop` 的重算次数（同热区移动严格为 0 增量）。
    #[must_use]
    pub fn recompute_count(&self) -> u64 {
        if let Some(tab) = &self.tab_drag {
            tab.recompute_count
        } else if let Some(win) = &self.window_drag {
            win.recompute_count
        } else {
            0
        }
    }

    /// 返回最近一次驱动 `DragProxy` / `TearOutPreview` 的幽灵窗指令。
    #[must_use]
    pub fn ghost_directive(&self) -> Option<&GhostWindowDirective> {
        self.last_ghost_directive.as_ref()
    }

    /// 注入或清除拖出瞬间捕获的源视图真实帧快照（供 GPU/离屏宿主直接贴给 `TearOutPreview` 幽灵窗）。
    pub fn set_tear_out_frame_snapshot(&mut self, snapshot: Option<TearOutFrameSnapshot>) {
        self.tear_out_snapshot = snapshot.clone();
        if let Some(directive) = self.last_ghost_directive.as_mut() {
            if directive.purpose == GhostPurpose::TearOutPreview {
                directive.snapshot = snapshot;
            }
        }
    }

    /// 查询当前缓存的 `TearOutPreview` 真实帧快照。
    #[must_use]
    pub fn tear_out_frame_snapshot(&self) -> Option<&TearOutFrameSnapshot> {
        self.tear_out_snapshot.as_ref()
    }

    /// 返回当前是否已由 `UpgradeToWindowMove` 升级为整窗移动语义。
    #[must_use]
    pub const fn drag_upgrade_mode(&self) -> DragUpgradeMode {
        self.upgrade_mode
    }

    /// 返回当前阶段 2 实时布局预览渲染模式。
    #[must_use]
    pub fn live_preview(&self) -> Option<&LivePreviewRenderMode> {
        self.last_live_preview.as_ref()
    }

    /// 返回最近一次异常看门狗触发的取消原因（正常完成或未取消时为 `None`）。
    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragCancelReason> {
        self.last_cancel_reason
    }

    /// 返回当前副窗拖动期的不透明度（未拖动副窗时为 `1.0`）。
    #[must_use]
    pub fn secondary_window_opacity(&self) -> f32 {
        self.window_drag
            .as_ref()
            .map_or(1.0, |session| session.opacity)
    }

    /// 返回当前副窗整窗回靠是否已通过 `500ms / 12dp` 驻留武装。
    #[must_use]
    pub fn is_secondary_dock_armed(&self) -> bool {
        self.window_drag
            .as_ref()
            .is_some_and(|session| session.armed)
    }

    /// 返回当前活跃 Tab 拖拽的阶段。
    #[must_use]
    pub fn current_tab_phase(&self) -> Option<&TabDragPhase> {
        self.tab_drag
            .as_ref()
            .and_then(|session| session.last_phase.as_ref())
    }

    /// 返回当前 Tab 拖拽中冻结的基准快照（用于断言基准树永不随预览变形）。
    #[must_use]
    pub fn frozen_baseline_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        if let Some(tab) = &self.tab_drag {
            Some(tab.dock_session.snapshot())
        } else if let Some(win) = &self.window_drag {
            Some(win.dock_session.snapshot())
        } else {
            None
        }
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

    /// 查询当前分屏拖动中的生效权重（取消回滚后返回 `None`）。
    /// 返回当前分屏拖拽会话的基线权重（供失焦或取消时回滚恢复）。
    #[must_use]
    pub fn split_resize_baseline_weights(&self) -> Option<&[f64]> {
        self.split_resize
            .as_ref()
            .map(|s| s.baseline_weights.as_slice())
    }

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

    /// 发起三阶段 Tab 拖拽会话，起拖瞬间冻结全部参与窗口的 [`BaselineHitSnapshot`]。
    pub fn begin_tab_drag(
        &mut self,
        params: TabDragStartParams,
        windows: Vec<WorkspaceWindowDescriptor>,
    ) -> Result<DragCoordinatorUpdate, WorkspaceDragStartError> {
        let source_desc = windows
            .iter()
            .find(|w| w.window_id == params.source_window)
            .ok_or(WorkspaceDragStartError::WindowNotFound(
                params.source_window,
            ))?;
        let drag_source = DragSource::from_workspace(&source_desc.workspace, params.slot_id)
            .map_err(WorkspaceDragStartError::Workspace)?;

        let effective_singleton = params.is_singleton || params.all_singletons;
        let effective_duplicate = params.modifiers.ctrl && !effective_singleton;
        let kind = ActiveDragKind::TabDrag {
            source_window: params.source_window,
            slot_id: params.slot_id,
            duplicate: effective_duplicate,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let mut window_snapshots = Vec::with_capacity(windows.len());
        let mut window_map = FxHashMap::default();
        for desc in windows {
            let single =
                BaselineHitSnapshot::from_workspace(&desc.workspace, desc.bounds, desc.metrics);
            if let Some(win_snap) = single.windows.into_iter().next() {
                window_snapshots.push(win_snap.with_native_handle(desc.native_handle));
            }
            window_map.insert(desc.window_id, desc);
        }
        let multi_snapshot = BaselineHitSnapshot::from_windows(window_snapshots);
        let source_entry = window_map
            .get(&params.source_window)
            .expect("source window exists");
        let base_tear_out_size = params.tear_out_size.unwrap_or_else(|| {
            if let Some(group_snap) =
                multi_snapshot.find_group(params.source_window, drag_source.source_group_id)
            {
                (group_snap.bounds.width, group_snap.bounds.height)
            } else {
                (source_entry.bounds.width, source_entry.bounds.height)
            }
        });
        let tear_out_size = compute_proportional_tear_out_size(
            base_tear_out_size,
            &self.monitor_bounds,
            params.current_cursor,
        );
        let is_pinned = params.pinned || drag_source.is_pinned;
        let dock_session =
            DockSession::new(&source_entry.workspace, multi_snapshot, drag_source.clone());

        self.animator.seed_from_baseline(
            params.source_window,
            &source_entry.workspace,
            source_entry.bounds,
            source_entry.metrics,
        );
        self.last_cancel_reason = None;
        self.upgrade_mode = DragUpgradeMode::None;
        self.watchdog.arm(params.now_ms, params.dpi_scale);

        self.tab_drag = Some(ActiveTabDragSession {
            source_window: params.source_window,
            source_group: drag_source.source_group_id,
            slot_id: params.slot_id,
            tab_title: params.tab_title,
            is_singleton: params.is_singleton,
            all_singletons: params.all_singletons,
            pinned: is_pinned,
            press_cursor: params.press_cursor,
            current_cursor: params.current_cursor,
            modifiers: params.modifiers,
            tear_out_size,
            dock_session,
            windows: window_map,
            last_phase: None,
            last_hit: None,
            predicted_layout: None,
            recompute_count: 0,
            left_strip_band: false,
            upgrade_dock_armed: false,
        });

        Ok(self
            .update_tab_drag(params.current_cursor, params.modifiers, 0.0)
            .expect("active tab drag must produce initial update"))
    }

    /// 在 Tab 拖拽中更新指针坐标与修饰键（`Ctrl` 复制 / `Alt` 嵌套）并步进平滑让位动画。
    pub fn update_tab_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        dt_secs: f32,
    ) -> Option<DragCoordinatorUpdate> {
        let session = self.tab_drag.as_mut()?;
        session.current_cursor = cursor;
        session.modifiers = modifiers;

        let effective_singleton = session.is_singleton || session.all_singletons;
        let effective_duplicate = modifiers.ctrl && !effective_singleton;
        let singleton_degraded = modifiers.ctrl && effective_singleton;

        // 同步进程级仲裁器中的 `duplicate` 标记。
        let next_kind = ActiveDragKind::TabDrag {
            source_window: session.source_window,
            slot_id: session.slot_id,
            duplicate: effective_duplicate,
        };
        if self.arbitrator.active() != next_kind {
            let _ = self.arbitrator.force_cancel();
            let _ = self.arbitrator.try_begin(next_kind);
        }

        let tear_out_threshold = session
            .dock_session
            .baseline_workspace()
            .policy()
            .drag
            .tab_tear_out_threshold;
        let vertical_deviation = (cursor.y - session.press_cursor.y).abs();
        let source_group_snap = session
            .dock_session
            .snapshot()
            .find_group(session.source_window, session.source_group)
            .cloned();

        let in_same_group_reorder_band = !modifiers.alt
            && vertical_deviation < tear_out_threshold
            && source_group_snap.as_ref().is_some_and(|group| {
                cursor.x >= group.tab_bar_rect.x - 16.0
                    && cursor.x <= group.tab_bar_rect.right() + 16.0
            });

        if !in_same_group_reorder_band {
            session.left_strip_band = true;
        }

        // 阶段 1：同组重排（垂向偏离 < 36dp 且位于源标签栏水平带内）。
        if in_same_group_reorder_band && !session.left_strip_band {
            let group = source_group_snap.expect("source group snapshot exists");
            let insert_index = compute_reorder_index_from_snapshot(
                &group,
                session.dock_session.source().is_pinned,
                cursor,
            );
            let phase = TabDragPhase::SameGroupReorder {
                window_id: session.source_window,
                group_id: session.source_group,
                insert_index,
            };
            session.last_phase = Some(phase.clone());
            session.last_hit = None;
            session.predicted_layout = None;
            self.last_live_preview = None;

            self.upgrade_mode = DragUpgradeMode::None;
            let can_nest = session
                .dock_session
                .baseline_workspace()
                .policy()
                .allow_nested_workbench;
            let key_hints = DragFeedbackHudSpec::build_tab_drag_key_hints(
                can_nest,
                !effective_singleton,
                false,
                singleton_degraded,
                false,
            );
            let intent = if singleton_degraded {
                "Reorder Tab (Singleton: Move)".to_owned()
            } else if effective_duplicate {
                "Duplicate Tab".to_owned()
            } else {
                "Reorder Tab".to_owned()
            };
            let hud_spec = DragFeedbackHudSpec::TabDrag {
                intent_label: intent,
                hierarchy_breadcrumb: Vec::new(),
                duplicate_copy: effective_duplicate,
                nest_mode: false,
                blocked: false,
                reject_reason: None,
                key_hints,
            };
            let ghost = build_drag_proxy_directive(
                cursor,
                hud_spec,
                &self.monitor_bounds,
                &session.tab_title,
            );
            self.last_ghost_directive = Some(ghost.clone());

            return Some(DragCoordinatorUpdate {
                active_drag: self.arbitrator.active(),
                tab_phase: Some(phase),
                live_preview: None,
                ghost_directive: Some(ghost),
                breadcrumb: None,
                layout_recomputed: false,
                recompute_count: session.recompute_count,
                secondary_window_opacity: 1.0,
                secondary_dock_armed: false,
                hover_preview_suppressed: true,
                upgrade_mode: DragUpgradeMode::None,
            });
        }

        // 阶段 2 & 阶段 3：先执行 OS 顶层 Z 序探测，再交由 `DockSession` 执行 5 区热区命中。
        let candidate_handles: Vec<(WorkspaceWindowId, Option<isize>)> = session
            .dock_session
            .snapshot()
            .windows
            .iter()
            .map(|w| (w.window_id, w.native_handle))
            .collect();
        let os_hint = resolve_os_topmost_hint_with_probe(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            cursor,
            &candidate_handles,
            &[],
        );
        let dock_update = session.dock_session.update_pointer_with_os_topmost(
            cursor,
            modifiers.to_dock_modifiers(),
            os_hint,
        );
        Some(self.finalize_tab_dock_update(dock_update.hit, dock_update.breadcrumb, dt_secs))
    }

    /// 通过滚轮或四方向键实时切换嵌套层级，同步变形预览并更新胶囊面包屑。
    pub fn step_level(&mut self, step: LevelStep, dt_secs: f32) -> Option<DragCoordinatorUpdate> {
        let dock_update = self.tab_drag.as_mut()?.dock_session.step_level(step)?;
        Some(self.finalize_tab_dock_update(dock_update.hit, dock_update.breadcrumb, dt_secs))
    }

    /// 仅推进 `unbound-anim` 平滑让位动画（不触发布局重算），返回是否仍有在途动画。
    pub fn step_preview_animation(&mut self, dt_secs: f32) -> bool {
        let moving = self.animator.step(dt_secs, self.motion_policy);
        if let Some(preview) = self.last_live_preview.as_mut() {
            let animated = self.animator.snapshot();
            match preview {
                LivePreviewRenderMode::SameWindowLiveContent { animated_panes, .. }
                | LivePreviewRenderMode::CrossWindowStructuralPreview { animated_panes, .. } => {
                    *animated_panes = animated;
                }
            }
        }
        moving
    }

    /// 正常松手提交当前 Tab 拖拽会话。
    pub fn commit_tab_drag(&mut self) -> WorkspaceDragCommit {
        if self.watchdog.is_external_focus_tainted() {
            let _ = self.cancel_with_reason(DragCancelReason::AltTabExternalCancel);
            return WorkspaceDragCommit::NoOp;
        }
        let Some(session) = self.tab_drag.take() else {
            return WorkspaceDragCommit::NoOp;
        };
        let _ = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.animator.clear();
        self.last_ghost_directive = None;
        self.last_live_preview = None;
        self.tear_out_snapshot = None;
        self.upgrade_mode = DragUpgradeMode::None;

        let effective_singleton = session.is_singleton || session.all_singletons;
        let effective_duplicate = session.modifiers.ctrl && !effective_singleton;
        let singleton_degraded = session.modifiers.ctrl && effective_singleton;
        let content_ids = session
            .windows
            .get(&session.source_window)
            .and_then(|desc| desc.workspace.collect_slot_content_ids(session.slot_id))
            .unwrap_or_default();

        match session.last_phase {
            Some(TabDragPhase::SameGroupReorder {
                window_id,
                group_id,
                insert_index,
            }) => WorkspaceDragCommit::SameGroupReorder {
                window_id,
                group_id,
                slot_id: session.slot_id,
                insert_index,
            },
            Some(TabDragPhase::TearOutPreview { outline_rect }) => {
                WorkspaceDragCommit::TearOutNewWindow(SlotTransferRequest {
                    source_window: session.source_window,
                    source_group: session.source_group,
                    slot_id: session.slot_id,
                    duplicate: effective_duplicate,
                    target_window: None,
                    candidate: DockCandidate::TearOut,
                    desired_window_bounds: Some(outline_rect),
                    launch_token: Some(WindowLaunchToken::next()),
                    content_ids,
                })
            }
            Some(TabDragPhase::UpgradedToWindowMove {
                window_id,
                target_origin,
                ..
            }) => WorkspaceDragCommit::WindowMove {
                window_id,
                target_origin,
            },
            Some(TabDragPhase::LiveDockPreview {
                target_window_id,
                same_window,
                hit,
            }) => {
                if !hit.validity.is_allowed()
                    || matches!(
                        hit.candidate,
                        DockCandidate::NoOp | DockCandidate::UpgradeToWindowMove { .. }
                    )
                {
                    return WorkspaceDragCommit::NoOp;
                }
                if same_window {
                    WorkspaceDragCommit::SameWindowDock {
                        window_id: target_window_id,
                        source_group: session.source_group,
                        slot_id: session.slot_id,
                        candidate: hit.candidate,
                        duplicate: effective_duplicate,
                        singleton_degraded,
                    }
                } else {
                    WorkspaceDragCommit::CrossWindowTransfer(SlotTransferRequest {
                        source_window: session.source_window,
                        source_group: session.source_group,
                        slot_id: session.slot_id,
                        duplicate: effective_duplicate,
                        target_window: Some(target_window_id),
                        candidate: hit.candidate,
                        desired_window_bounds: None,
                        launch_token: None,
                        content_ids,
                    })
                }
            }
            None => WorkspaceDragCommit::NoOp,
        }
    }

    /// 发起标题栏空白区拖拽并按 [`crate::resolve_title_bar_drag_mode`] 唯一真源自动分流：
    /// - 仅存单窗（`windows.len() <= 1`）直接返回 [`TitleBarDragAction::OsNativeMove`]；
    /// - 多窗场景（`windows.len() >= 2`）进入 100% 不透明整窗停靠拖拽会话（ADR-0067）。
    pub fn begin_window_drag(
        &mut self,
        params: WindowDragStartParams,
        windows: Vec<WorkspaceWindowDescriptor>,
    ) -> Result<TitleBarDragAction, WorkspaceDragStartError> {
        let source_desc = windows
            .iter()
            .find(|w| w.window_id == params.source_window)
            .ok_or(WorkspaceDragStartError::WindowNotFound(
                params.source_window,
            ))?;

        // 单窗空白标题区交由 OS 原生移动，保留 Aero Snap / Snap Layout；多窗统一走软件整窗停靠拖拽。
        if !crate::resolve_title_bar_drag_mode(windows.len()).uses_software_drag() {
            return Ok(TitleBarDragAction::OsNativeMove);
        }

        let kind = ActiveDragKind::WindowDrag {
            source_window: params.source_window,
            dockable: true,
        };
        self.arbitrator
            .try_begin(kind)
            .map_err(WorkspaceDragStartError::Conflict)?;

        let source_bounds = source_desc.bounds;
        let source_workspace = source_desc.workspace.clone();
        let source_native_handle = source_desc.native_handle;
        let grab_offset = Point2D::new(
            params.cursor.x - source_bounds.x,
            params.cursor.y - source_bounds.y,
        );

        // 仅将除被拖动副窗外的其他存活窗口冻结进命中快照。
        let mut other_snaps = Vec::new();
        let mut other_map = FxHashMap::default();
        let mut reference_workspace = source_workspace.clone();
        for desc in windows {
            if desc.window_id == params.source_window {
                continue;
            }
            let single =
                BaselineHitSnapshot::from_workspace(&desc.workspace, desc.bounds, desc.metrics);
            if let Some(ws) = single.windows.into_iter().next() {
                other_snaps.push(ws.with_native_handle(desc.native_handle));
            }
            reference_workspace = desc.workspace.clone();
            other_map.insert(desc.window_id, desc);
        }
        let multi_snapshot = BaselineHitSnapshot::from_windows(other_snaps);
        let proxy_source = build_secondary_drag_source(params.source_window, &source_workspace);
        let dock_session = DockSession::new(&reference_workspace, multi_snapshot, proxy_source);

        self.animator.clear();
        self.last_cancel_reason = None;
        self.last_live_preview = None;
        self.last_ghost_directive = None;
        self.watchdog.arm(params.now_ms, params.dpi_scale);

        self.window_drag = Some(ActiveSecondaryWindowDragSession {
            source_window: params.source_window,
            source_native_handle,
            window_title: params.window_title,
            grab_offset,
            current_cursor: params.cursor,
            current_origin: Point2D::new(source_bounds.x, source_bounds.y),
            opacity: DEFAULT_SECONDARY_DRAG_OPACITY,
            source_workspace,
            other_windows: other_map,
            dock_session,
            dwell_target_window: None,
            armed: false,
            last_hit: None,
            predicted_layout: None,
            recompute_count: 0,
        });

        Ok(TitleBarDragAction::WholeWindowDockDrag)
    }

    /// 推进整窗拖拽与实时回靠状态机（已移除旧 `500ms / 12dp` 驻留门控，进入目标窗即刻响应）。
    pub fn update_window_drag(
        &mut self,
        cursor: Point2D,
        dt_ms: u64,
    ) -> Option<DragCoordinatorUpdate> {
        let session = self.window_drag.as_mut()?;
        session.current_cursor = cursor;
        session.current_origin = Point2D::new(
            cursor.x - session.grab_offset.x,
            cursor.y - session.grab_offset.y,
        );

        let candidate_handles: Vec<(WorkspaceWindowId, Option<isize>)> = session
            .dock_session
            .snapshot()
            .windows
            .iter()
            .map(|w| (w.window_id, w.native_handle))
            .collect();
        let extra_excluded: Vec<isize> = session.source_native_handle.into_iter().collect();
        let os_hint = resolve_os_topmost_hint_with_probe(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            cursor,
            &candidate_handles,
            &extra_excluded,
        );
        let hovered_window = match os_hint {
            OsTopmostWindowHint::OccludedOrExternal => None,
            OsTopmostWindowHint::AppWindow(top_id) => session
                .dock_session
                .snapshot()
                .windows
                .iter()
                .find(|w| w.window_id == top_id && w.bounds.contains(cursor))
                .map(|w| w.window_id),
            OsTopmostWindowHint::Unconstrained => session
                .dock_session
                .snapshot()
                .windows
                .iter()
                .find(|w| w.bounds.contains(cursor))
                .map(|w| w.window_id),
        };

        match hovered_window {
            None => {
                // 移出所有目标窗口：解除回靠武装并清空预览。
                session.dwell_target_window = None;
                session.armed = false;
                session.last_hit = None;
                session.predicted_layout = None;
                self.animator.clear();
                self.last_live_preview = None;
                self.last_ghost_directive = None;

                return Some(DragCoordinatorUpdate {
                    active_drag: self.arbitrator.active(),
                    tab_phase: None,
                    live_preview: None,
                    ghost_directive: None,
                    breadcrumb: None,
                    layout_recomputed: false,
                    recompute_count: session.recompute_count,
                    secondary_window_opacity: session.opacity,
                    secondary_dock_armed: false,
                    hover_preview_suppressed: true,
                    upgrade_mode: DragUpgradeMode::None,
                });
            }
            Some(target_win) => {
                // 已移除旧 500ms / 12dp 驻留门控：指针落入目标窗口立即武装回靠。
                session.dwell_target_window = Some(target_win);
                session.armed = true;
            }
        }

        // 已武装整窗回靠：基于冻结快照与 OS Z 序提示计算停靠候选并按需运行预测。
        let dock_update = session.dock_session.update_pointer_with_os_topmost(
            cursor,
            DockDragModifiers::default(),
            os_hint,
        );
        let hit = dock_update.hit;
        let candidate_changed = session
            .last_hit
            .as_ref()
            .is_none_or(|prev| prev.candidate != hit.candidate || prev.validity != hit.validity);

        let mut layout_recomputed = false;
        if candidate_changed {
            if hit.validity.is_allowed() {
                if let Some(target_win_id) = candidate_window_id(&hit.candidate) {
                    if let Some(target_desc) = session.other_windows.get(&target_win_id) {
                        if let Ok(slot) = package_secondary_tree_slot(
                            &session.source_workspace,
                            target_desc.workspace.policy(),
                        ) {
                            session.recompute_count = session.recompute_count.saturating_add(1);
                            layout_recomputed = true;
                            let predicted = simulate_cross_window_slot_drop(
                                &target_desc.workspace,
                                slot,
                                &hit.candidate,
                            );
                            if let Some(root) = predicted {
                                self.animator.apply_predicted_layout(
                                    target_win_id,
                                    &target_desc.workspace,
                                    &root,
                                    target_desc.bounds,
                                    target_desc.metrics,
                                    candidate_target_group(&hit.candidate),
                                    self.motion_policy,
                                );
                                session.predicted_layout = Some((target_win_id, root));
                            } else {
                                session.predicted_layout = None;
                            }
                        }
                    }
                }
            } else {
                session.predicted_layout = None;
            }
        }
        session.last_hit = Some(hit.clone());

        let dt_secs = (dt_ms as f32) / 1000.0;
        let _ = self.animator.step(dt_secs, self.motion_policy);

        let live_preview = session.predicted_layout.as_ref().map(|(win_id, layout)| {
            LivePreviewRenderMode::CrossWindowStructuralPreview {
                target_window_id: *win_id,
                predicted_layout: layout.clone(),
                animated_panes: self.animator.snapshot(),
                source_tab_title: session.window_title.clone(),
                preview_border_token: Token::PRIMARY,
                is_nest: is_multi_or_split_workspace(&session.source_workspace),
            }
        });
        self.last_live_preview = live_preview.clone();

        let is_nested_pkg = is_multi_or_split_workspace(&session.source_workspace);
        let intent_label = if is_nested_pkg {
            format!(
                "Dock as Nested ({})",
                format_candidate_intent(&hit.candidate)
            )
        } else {
            format!("Dock Tab ({})", format_candidate_intent(&hit.candidate))
        };
        let key_hints = DragFeedbackHudSpec::build_tab_drag_key_hints(
            false,
            false,
            dock_update.breadcrumb.segments.len() > 1,
            false,
            false,
        );
        let hud_spec = DragFeedbackHudSpec::TabDrag {
            intent_label,
            hierarchy_breadcrumb: dock_update.breadcrumb.segments.clone(),
            duplicate_copy: false,
            nest_mode: is_nested_pkg,
            blocked: !hit.validity.is_allowed(),
            reject_reason: hit
                .validity
                .forbid_reason()
                .map(format_forbid_reason_english),
            key_hints,
        };
        let ghost = build_drag_proxy_directive(
            cursor,
            hud_spec,
            &self.monitor_bounds,
            &session.window_title,
        );
        self.last_ghost_directive = Some(ghost.clone());

        Some(DragCoordinatorUpdate {
            active_drag: self.arbitrator.active(),
            tab_phase: None,
            live_preview,
            ghost_directive: Some(ghost),
            breadcrumb: Some(dock_update.breadcrumb),
            layout_recomputed,
            recompute_count: session.recompute_count,
            secondary_window_opacity: session.opacity,
            secondary_dock_armed: true,
            hover_preview_suppressed: true,
            upgrade_mode: DragUpgradeMode::None,
        })
    }

    /// 松手提交副窗标题栏拖动：
    /// - 已武装且落点合法：按单 Tab 拆包 / 多 Tab 或分屏自动包 `Nested` 打包并输出回靠提交；
    /// - 未武装或落点在自由空间：恢复不透明度 `1.0` 并定位至新坐标。
    pub fn commit_window_drag(&mut self) -> WorkspaceDragCommit {
        if self.watchdog.is_external_focus_tainted() {
            let _ = self.cancel_with_reason(DragCancelReason::AltTabExternalCancel);
            return WorkspaceDragCommit::NoOp;
        }
        let Some(session) = self.window_drag.take() else {
            return WorkspaceDragCommit::NoOp;
        };
        let _ = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.animator.clear();
        self.last_ghost_directive = None;
        self.last_live_preview = None;

        if session.armed {
            if let Some(hit) = session.last_hit {
                if hit.validity.is_allowed() {
                    if let Some(target_window) = candidate_window_id(&hit.candidate) {
                        if let Some(target_desc) = session.other_windows.get(&target_window) {
                            if let Ok(slot) = package_secondary_tree_slot(
                                &session.source_workspace,
                                target_desc.workspace.policy(),
                            ) {
                                let packaging = match slot.kind {
                                    TabSlotKind::Page(_) => {
                                        SecondaryDockPackaging::UnwrappedSingleTab(slot)
                                    }
                                    TabSlotKind::Nested(_) => {
                                        SecondaryDockPackaging::WrappedNestedWorkbench(slot)
                                    }
                                };
                                return WorkspaceDragCommit::SecondaryWindowDock {
                                    source_window: session.source_window,
                                    target_window,
                                    candidate: hit.candidate,
                                    packaging,
                                };
                            }
                        }
                    }
                }
            }
        }

        WorkspaceDragCommit::SecondaryWindowReposition {
            source_window: session.source_window,
            new_origin: session.current_origin,
        }
    }

    /// 执行 `16ms` 看门狗巡检；一旦裁决取消则立即回滚全部会话状态并清理幽灵窗指令。
    pub fn tick_watchdog(&mut self, input: WatchdogTickInput) -> WatchdogVerdict {
        let active = self.arbitrator.active();
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }
        let (source_window, mut target_window) = self.active_source_and_target_windows();
        // 实时拖拽会话可能同时关联源窗、拆出活窗与试停目标窗三个窗口，任一意外关闭均触发原子回滚。
        if let Some(closed_id) = input.closed_window
            && self
                .live_tab_drag_watched_windows()
                .into_iter()
                .flatten()
                .any(|w| w == closed_id)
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

    /// 主动取消当前任意活跃拖拽并回滚全部预览与幽灵窗状态，返回被取消前的会话类别。
    pub fn cancel_active_drag(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        self.cancel_with_reason(reason)
    }

    /// 将当前协调器产出的幽灵窗指令同步到 [`MultiWindowCoordinator`]（统一驱动 `DragProxy` 与 `TearOutPreview`）。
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
        coordinator.set_active_tear_out_snapshot(directive.snapshot.clone());
        coordinator.sync_drag_proxy_ghost_state_with_purpose(
            source_window,
            &directive.title,
            screen_rect,
            true,
            directive.purpose,
        );
    }

    // ========================================================================
    // 浏览器式实时拆窗拖出与标签栏即时吸回（ADR-0054）
    // ========================================================================

    /// 启动浏览器式实时 Tab 拆窗/吸回会话（彻底废除 `TearOutPreview` 与「拖拽停靠」浮动卡片）。
    pub fn begin_live_tab_drag(
        &mut self,
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        params: LiveTabDragStartParams,
        policy: DragPolicy,
        now_ms: u64,
        dpi_scale: f32,
    ) -> Result<LiveTabDragPhase, WorkspaceDragStartError> {
        let kind = ActiveDragKind::TabDrag {
            source_window: params.source_window,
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
            Err(LiveTabDragError::Workspace(_)) => {
                let _ = self.arbitrator.force_cancel();
                return Err(WorkspaceDragStartError::Workspace(
                    WorkspaceError::SlotNotFound(SlotId::new(0)),
                ));
            }
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live tab drag session must start with a phase");
        self.tab_drag = None;
        self.window_drag = None;
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_live_preview = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows.clear();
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
        };

        let initial_phase = session
            .phase()
            .cloned()
            .expect("live color group drag session must start with a phase");
        self.tab_drag = None;
        self.window_drag = None;
        self.split_resize = None;
        self.last_ghost_directive = None;
        self.last_live_preview = None;
        self.last_cancel_reason = None;
        self.last_live_rollback = None;
        self.last_live_windows.clear();
        self.watchdog.arm(now_ms, dpi_scale);
        self.live_tab_drag = Some(session);
        Ok(initial_phase)
    }

    /// 构造实时 Tab 拖拽期间的 OS 顶层窗口约束提示，自动排除拆出活窗与试停期隐藏窗口句柄。
    fn compute_live_tab_drag_os_hint(
        drag_probe: &dyn PlatformDragProbe,
        excluded_native_handles: &[isize],
        session: &LiveTabDragSession,
        cursor: Point2D,
    ) -> OsTopmostWindowHint {
        // 排除当前跟随光标移动的拆出临时窗以及试停期已隐藏的窗口，防止其干扰 OS Z 序命中。
        let detached_win_id = match session.phase() {
            Some(LiveTabDragPhase::DetachedLiveWindow { live_window_id, .. }) => {
                Some(*live_window_id)
            }
            _ => None,
        };
        let hidden_ids = session.hidden_window_ids();
        let mut extra_excluded = Vec::new();
        for &hidden_id in &hidden_ids {
            if let Some(hidden_entry) = session.hidden_window(hidden_id)
                && let Some(h) = hidden_entry.native_handle
            {
                extra_excluded.push(h);
            }
        }
        let mut candidate_handles = Vec::new();
        for entry in session.windows() {
            if detached_win_id == Some(entry.window_id) || hidden_ids.contains(&entry.window_id) {
                if let Some(h) = entry.native_handle {
                    extra_excluded.push(h);
                }
            } else {
                candidate_handles.push((entry.window_id, entry.native_handle));
            }
        }
        resolve_os_topmost_hint_with_probe(
            drag_probe,
            excluded_native_handles,
            cursor,
            &candidate_handles,
            &extra_excluded,
        )
    }

    /// 推进浏览器式实时 Tab 拖拽：标签栏内重排、超阈值立即拆真窗、进入他窗/原窗标签栏立即吸回，
    /// 并先执行 OS 顶层 Z 序探测短路第三方窗口遮挡与桌面空白区域（无外部时钟时启用即时驻留）。
    pub fn update_live_tab_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        // 浏览器式实时拆窗绝不产出空壳幽灵窗或「拖拽停靠」浮动卡片。
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            session,
            cursor,
        );
        session.set_os_topmost_hint(os_hint);
        session.update(cursor, modifiers.ctrl, modifiers.alt).ok()
    }

    /// 带单调时间戳推进浏览器式实时 Tab 拖拽（支持无预览实时停靠防抖与 OS Z 序短路）。
    pub fn update_live_tab_drag_at(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        // 浏览器式实时拆窗绝不产出空壳幽灵窗或「拖拽停靠」浮动卡片。
        self.last_ghost_directive = None;

        let os_hint = Self::compute_live_tab_drag_os_hint(
            self.drag_probe.as_ref(),
            &self.excluded_native_handles,
            session,
            cursor,
        );
        session
            .update_with_context(cursor, modifiers.ctrl, modifiers.alt, now_ms, os_hint)
            .ok()
    }

    /// 正常松手提交浏览器式实时 Tab 拖拽。
    pub fn commit_live_tab_drag(&mut self) -> Option<LiveTabDragStep> {
        let mut session = self.live_tab_drag.take()?;
        let _ = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.last_ghost_directive = None;
        let step = session.commit().ok()?;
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

    /// 主动取消浏览器式实时 Tab 拖拽并原子回滚到起拖前完整多窗拓扑快照。
    pub fn cancel_live_tab_drag(&mut self, reason: DragCancelReason) -> Option<LiveTabDragStep> {
        let _ = self.cancel_with_reason(reason);
        self.last_live_rollback.take()
    }

    /// 取出最近一次由看门狗触发的浏览器式实时拖拽原子回滚结果。
    pub fn take_last_live_rollback(&mut self) -> Option<LiveTabDragStep> {
        self.last_live_rollback.take()
    }

    /// 只读访问当前活跃的浏览器式实时 Tab 拖拽会话。
    #[must_use]
    pub fn live_tab_drag_session(&self) -> Option<&LiveTabDragSession> {
        self.live_tab_drag.as_ref()
    }

    /// 返回当前浏览器式实时 Tab 拖拽阶段。
    #[must_use]
    pub fn live_tab_drag_phase(&self) -> Option<&LiveTabDragPhase> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::phase)
    }

    /// 返回当前目标窗口内部的极简边缘分屏 / `Alt` 嵌套落点指示（无任何悬浮卡片）。
    #[must_use]
    pub fn live_dock_indicator(&self) -> Option<&LiveDockIndicator> {
        match self.live_tab_drag_phase()? {
            LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator, ..
            } => hover_indicator.as_ref(),
            LiveTabDragPhase::AttachedInTabStrip { .. } => None,
        }
    }

    /// 返回当前贴附态标签栏内的 `2px` 插入线逻辑矩形（垂直栏返回水平 `2px` 插入线）。
    #[must_use]
    pub fn live_insert_indicator(&self) -> Option<LayoutRect> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::insert_indicator_rect)
    }

    /// 当前是否正处于浏览器式实时 Tab 拖拽中。
    #[must_use]
    pub fn is_browser_live_tab_drag_active(&self) -> bool {
        self.live_tab_drag.is_some()
    }

    /// 标题栏空白区拖动分流：统一委托 [`crate::resolve_title_bar_drag_mode`] 唯一真源
    ///（单窗交由 OS 原生移动，多窗走不透明整窗停靠拖拽）。
    #[must_use]
    pub const fn begin_titlebar_blank_drag(
        &self,
        _source_window: WorkspaceWindowId,
        live_window_count: usize,
    ) -> crate::MultiWindowTitleBarDragMode {
        crate::resolve_title_bar_drag_mode(live_window_count)
    }

    /// 查询当前实时 Tab 拖拽会话中暂隐藏挂起待复用的临时原生窗口 ID。
    #[must_use]
    pub const fn hidden_temp_window_id(&self) -> Option<PlatformWindowId> {
        self.hidden_temp_window_id
    }

    /// 将浏览器式实时 Tab 拖拽动作同步到 [`MultiWindowCoordinator`]：
    /// - `DetachedToNewLiveWindow`：若已有暂隐藏的临时窗（`hidden_temp_window_id`），直接复显并定向位移复用；
    ///   否则以 `no_activate = true` 排队创建 100% 不透明真实副窗（Win32 `SW_SHOWNOACTIVATE`，避免抢占源窗捕获）；
    /// - `StartedSingleTabWindowMove` / `MovedLiveWindow`：更新内存坐标并下发定向外框位移命令驱动原生窗口紧跟光标；
    /// - `ReattachedToTabStrip`：将刚拆出的临时窗口先隐藏挂起缓存到 `hidden_temp_window_id` 复用而非立刻销毁；
    /// - `CommittedInPlace` / `CommittedEdgeOrNestDock` / `RolledBack`：统一异步排入延迟关窗回收，若最终停留在拆出态松手则激活新窗。
    ///
    /// 将包含隐藏/复显窗口指令的完整 [`LiveTabDragStep`] 同步到 [`MultiWindowCoordinator`]：
    /// - 执行 `step.hidden_windows`：仅隐藏（不销毁 Swapchain），并将对应 `hwnd` 加入 OS Z 序排除集；
    /// - 执行 `step.shown_windows`：复显对应窗口，并将对应 `hwnd` 移出 OS Z 序排除集；
    /// - 继续分发 `step.action`（新建/复用拆出窗、位移跟随、最终 commit/rollback 统一清理）。
    pub fn sync_live_tab_drag_step_to_multi_window<A: Application>(
        &mut self,
        step: &LiveTabDragStep,
        coordinator: &mut MultiWindowCoordinator<A>,
        window_map: &mut FxHashMap<WorkspaceWindowId, PlatformWindowId>,
        make_window_config: impl FnMut(WorkspaceWindowId, LayoutRect) -> WindowConfig,
    ) -> Option<WindowLaunchToken> {
        for ws_win_id in &step.hidden_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                let _ = coordinator.set_target_window_visible(plat_id, false);
                if let Some(hwnd) = coordinator.window_hwnd(plat_id)
                    && !self.excluded_native_handles.contains(&hwnd)
                {
                    self.excluded_native_handles.push(hwnd);
                }
            }
        }
        for ws_win_id in &step.shown_windows {
            if let Some(&plat_id) = window_map.get(ws_win_id) {
                let _ = coordinator.set_target_window_visible(plat_id, true);
                if let Some(hwnd) = coordinator.window_hwnd(plat_id) {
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
        // 权威消费状态机提交后导出的待销毁隐藏窗口集合，彻底回收隐形窗口与 Swapchain。
        for ws_win_id in &step.destroyed_windows {
            if let Some(plat_id) = window_map.remove(ws_win_id) {
                if let Some(hwnd) = coordinator.window_hwnd(plat_id) {
                    self.excluded_native_handles.retain(|&h| h != hwnd);
                }
                if self.hidden_temp_window_id == Some(plat_id) {
                    self.hidden_temp_window_id = None;
                }
                let _ = coordinator.schedule_deferred_window_close(plat_id);
            }
        }
        if matches!(
            step.action,
            LiveTabDragAction::CommittedInPlace { .. }
                | LiveTabDragAction::CommittedEdgeOrNestDock { .. }
                | LiveTabDragAction::RolledBack { .. }
        ) {
            self.excluded_native_handles.clear();
        }
        token
    }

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
                    let _ = coordinator.set_target_window_outer_position(reused_plat_id, x, y);
                    let _ = coordinator.set_target_window_visible(reused_plat_id, true);
                    coordinator.set_cross_window_drag_excluded_window(Some(reused_plat_id));
                    return None;
                }
                let token = coordinator.allocate_launch_token();
                let mut cfg = make_window_config(*new_window_id, *new_window_bounds);
                cfg.launch_token = Some(token);
                cfg.ghost_purpose = None;
                cfg.role = WindowRole::Standard;
                cfg.floating_policy.no_activate = true;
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
                    coordinator.set_cross_window_drag_excluded_window(Some(plat_id));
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
                    // 基线单标签源窗试停期仅隐藏挂起复用，绝不移出 window_map 或加入延迟关窗队列。
                    let _ = coordinator.set_target_window_visible(plat_id, false);
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::CommittedInPlace {
                active_window_id, ..
            } => {
                if let Some(hidden_plat_id) = self.hidden_temp_window_id.take() {
                    let _ = coordinator.schedule_deferred_window_close(hidden_plat_id);
                }
                let was_detached = self.detached_temp_workspace_window.take();
                if was_detached == Some(*active_window_id) {
                    if let Some(&plat_id) = window_map.get(active_window_id) {
                        let _ = coordinator.activate_target_window(plat_id);
                    }
                }
                coordinator.set_cross_window_drag_excluded_window(None);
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
                    let _ = coordinator.schedule_deferred_window_close(plat_id);
                }
                coordinator.set_cross_window_drag_excluded_window(None);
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
                        let _ = coordinator.schedule_deferred_window_close(plat_id);
                    }
                }
                for ws_win_id in restored_window_ids {
                    if let Some(&plat_id) = window_map.get(ws_win_id) {
                        let _ = coordinator.set_target_window_visible(plat_id, true);
                    }
                }
                coordinator.set_cross_window_drag_excluded_window(None);
                None
            }
            LiveTabDragAction::None | LiveTabDragAction::ReorderedInTabStrip { .. } => None,
        }
    }

    fn cancel_with_reason(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        let prev = self.arbitrator.force_cancel();
        self.watchdog.disarm();
        self.tab_drag = None;
        if let Some(mut live) = self.live_tab_drag.take() {
            self.last_live_rollback = Some(live.cancel());
            self.last_live_windows = live.windows().to_vec();
        }
        self.window_drag = None;
        self.split_resize = None;
        self.animator.clear();
        self.last_ghost_directive = None;
        self.last_live_preview = None;
        self.tear_out_snapshot = None;
        self.upgrade_mode = DragUpgradeMode::None;
        self.detached_temp_workspace_window = None;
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
        if let Some(tab) = &self.tab_drag {
            let target = tab
                .last_hit
                .as_ref()
                .and_then(|h| candidate_window_id(&h.candidate));
            return (Some(tab.source_window), target);
        }
        if let Some(win) = &self.window_drag {
            let target = win
                .last_hit
                .as_ref()
                .and_then(|h| candidate_window_id(&h.candidate))
                .or(win.dwell_target_window);
            return (Some(win.source_window), target);
        }
        if let Some(split) = &self.split_resize {
            return (Some(split.window_id), Some(split.window_id));
        }
        match self.arbitrator.active() {
            ActiveDragKind::DataDrag { source_window, .. } => (source_window, None),
            ActiveDragKind::MarqueeSelect { window_id, .. } => (Some(window_id), Some(window_id)),
            _ => (None, None),
        }
    }

    /// 汇总阶段 2（窗内/跨窗实时布局预览）与阶段 3（自由空间 `TearOutPreview`）状态。
    fn finalize_tab_dock_update(
        &mut self,
        hit: EvaluatedDockCandidate,
        breadcrumb: LevelBreadcrumb,
        dt_secs: f32,
    ) -> DragCoordinatorUpdate {
        let session = self.tab_drag.as_mut().expect("active tab drag session");
        let cursor = session.current_cursor;
        let effective_singleton = session.is_singleton || session.all_singletons;
        let effective_duplicate = session.modifiers.ctrl && !effective_singleton;
        let singleton_degraded = session.modifiers.ctrl && effective_singleton;
        let is_nest = matches!(hit.candidate, DockCandidate::Nest { .. });
        let can_nest = session
            .dock_session
            .baseline_workspace()
            .policy()
            .allow_nested_workbench;

        let candidate_changed = session
            .last_hit
            .as_ref()
            .is_none_or(|prev| prev.candidate != hit.candidate || prev.validity != hit.validity);

        // 单页/全壳拖出窗外：自动升级为整窗移动语义（绝不发射 TearOutPreview 建新窗指令）。
        if let DockCandidate::UpgradeToWindowMove { window_id } = hit.candidate {
            let (is_secondary, target_origin) =
                if let Some(src_desc) = session.windows.get(&window_id) {
                    let grab_offset_x = session.press_cursor.x - src_desc.bounds.x;
                    let grab_offset_y = session.press_cursor.y - src_desc.bounds.y;
                    (
                        !src_desc.is_main_window,
                        Point2D::new(cursor.x - grab_offset_x, cursor.y - grab_offset_y),
                    )
                } else {
                    (false, cursor)
                };
            let opacity = if is_secondary {
                DEFAULT_SECONDARY_DRAG_OPACITY
            } else {
                1.0
            };

            if is_secondary {
                let hovered_other = session
                    .windows
                    .values()
                    .find(|w| w.window_id != window_id && w.bounds.contains(cursor))
                    .map(|w| w.window_id);
                // 已移除旧 500ms / 12dp 驻留门控：拖入其他窗口即刻武装回靠。
                session.upgrade_dock_armed = hovered_other.is_some();
            } else {
                session.upgrade_dock_armed = false;
            }

            let dock_armed = session.upgrade_dock_armed;
            let upgrade_mode = DragUpgradeMode::WindowMove {
                window_id,
                target_origin,
                is_secondary,
                opacity,
                dock_armed,
            };
            let phase = TabDragPhase::UpgradedToWindowMove {
                window_id,
                target_origin,
                opacity,
                dock_armed,
            };
            session.last_phase = Some(phase.clone());
            session.last_hit = Some(hit);
            session.predicted_layout = None;
            self.animator.clear();
            self.last_live_preview = None;
            self.upgrade_mode = upgrade_mode;

            let intent_label = if dock_armed {
                "Move Window (Dock Armed)".to_owned()
            } else {
                "Move Window".to_owned()
            };
            let key_hints =
                DragFeedbackHudSpec::build_tab_drag_key_hints(false, false, false, false, false);
            let hud_spec = DragFeedbackHudSpec::TabDrag {
                intent_label,
                hierarchy_breadcrumb: Vec::new(),
                duplicate_copy: false,
                nest_mode: false,
                blocked: false,
                reject_reason: None,
                key_hints,
            };
            let ghost = build_drag_proxy_directive(
                cursor,
                hud_spec,
                &self.monitor_bounds,
                &session.tab_title,
            );
            self.last_ghost_directive = Some(ghost.clone());

            return DragCoordinatorUpdate {
                active_drag: self.arbitrator.active(),
                tab_phase: Some(phase),
                live_preview: None,
                ghost_directive: Some(ghost),
                breadcrumb: Some(breadcrumb),
                layout_recomputed: false,
                recompute_count: session.recompute_count,
                secondary_window_opacity: opacity,
                secondary_dock_armed: dock_armed,
                hover_preview_suppressed: true,
                upgrade_mode,
            };
        }

        self.upgrade_mode = DragUpgradeMode::None;

        // 阶段 3：自由空间等大轮廓 `TearOutPreview`（尺寸基于源视口等比生成，并钳制在 480×360..=90% 屏工作区）。
        if matches!(hit.candidate, DockCandidate::TearOut) {
            let (tw, th) = compute_proportional_tear_out_size(
                session.tear_out_size,
                &self.monitor_bounds,
                cursor,
            );
            let outline_rect = LayoutRect::new(cursor.x - tw * 0.5, cursor.y - 24.0, tw, th);
            let phase = TabDragPhase::TearOutPreview { outline_rect };
            session.last_phase = Some(phase.clone());
            session.last_hit = Some(hit);
            session.predicted_layout = None;
            self.animator.clear();
            self.last_live_preview = None;

            let title = if effective_duplicate {
                format!("{} (+ Copy)", session.tab_title)
            } else if singleton_degraded {
                format!("{} (Move: Singleton)", session.tab_title)
            } else {
                session.tab_title.clone()
            };
            let key_hints = DragFeedbackHudSpec::build_tab_drag_key_hints(
                can_nest,
                !effective_singleton,
                breadcrumb.segments.len() > 1,
                singleton_degraded,
                session.pinned,
            );
            let hud_spec = DragFeedbackHudSpec::TabDrag {
                intent_label: if singleton_degraded {
                    "Tear Out Window (Singleton: Move)".to_owned()
                } else {
                    "Tear Out Window".to_owned()
                },
                hierarchy_breadcrumb: format_active_breadcrumb_segments(&breadcrumb),
                duplicate_copy: effective_duplicate,
                nest_mode: false,
                blocked: false,
                reject_reason: None,
                key_hints,
            };
            let hud_layout = build_drag_hud_layout(&hud_spec);
            let ghost = GhostWindowDirective {
                purpose: GhostPurpose::TearOutPreview,
                visible: true,
                rect: outline_rect,
                title,
                hud_spec: Some(hud_spec),
                hud_layout: Some(hud_layout),
                snapshot: self.tear_out_snapshot.clone(),
            };
            self.last_ghost_directive = Some(ghost.clone());

            return DragCoordinatorUpdate {
                active_drag: self.arbitrator.active(),
                tab_phase: Some(phase),
                live_preview: None,
                ghost_directive: Some(ghost),
                breadcrumb: Some(breadcrumb),
                layout_recomputed: false,
                recompute_count: session.recompute_count,
                secondary_window_opacity: 1.0,
                secondary_dock_armed: false,
                hover_preview_suppressed: true,
                upgrade_mode: DragUpgradeMode::None,
            };
        }

        // 阶段 2：窗内或跨窗实时布局预览（严格仅在脏候选变化时重算 `simulate_drop`）。
        let target_window_id = candidate_window_id(&hit.candidate).unwrap_or(session.source_window);
        let same_window = target_window_id == session.source_window;
        let mut layout_recomputed = false;

        if candidate_changed {
            let preview_enabled = session
                .dock_session
                .baseline_workspace()
                .policy()
                .drag
                .enable_live_layout_preview;
            if preview_enabled
                && hit.validity.is_allowed()
                && !matches!(hit.candidate, DockCandidate::NoOp)
            {
                if same_window {
                    session.recompute_count = session.recompute_count.saturating_add(1);
                    layout_recomputed = true;
                    let predicted = simulate_drop(
                        session.dock_session.baseline_workspace(),
                        session.dock_session.source(),
                        &hit.candidate,
                    )
                    .ok()
                    .flatten();
                    if let Some(root) = predicted {
                        if let Some(win_desc) = session.windows.get(&target_window_id) {
                            self.animator.apply_predicted_layout(
                                target_window_id,
                                &win_desc.workspace,
                                &root,
                                win_desc.bounds,
                                win_desc.metrics,
                                candidate_target_group(&hit.candidate),
                                self.motion_policy,
                            );
                        }
                        session.predicted_layout = Some((target_window_id, root));
                    } else {
                        session.predicted_layout = None;
                    }
                } else if let (Some(src_desc), Some(dst_desc)) = (
                    session.windows.get(&session.source_window),
                    session.windows.get(&target_window_id),
                ) {
                    if let Some(dragged_slot) = src_desc
                        .workspace
                        .root()
                        .find_group(session.source_group)
                        .and_then(|g| g.find_slot(session.slot_id))
                        .cloned()
                    {
                        session.recompute_count = session.recompute_count.saturating_add(1);
                        layout_recomputed = true;
                        let predicted = simulate_cross_window_slot_drop(
                            &dst_desc.workspace,
                            dragged_slot,
                            &hit.candidate,
                        );
                        if let Some(root) = predicted {
                            self.animator.apply_predicted_layout(
                                target_window_id,
                                &dst_desc.workspace,
                                &root,
                                dst_desc.bounds,
                                dst_desc.metrics,
                                candidate_target_group(&hit.candidate),
                                self.motion_policy,
                            );
                            session.predicted_layout = Some((target_window_id, root));
                        } else {
                            session.predicted_layout = None;
                        }
                    }
                }
            } else {
                session.predicted_layout = None;
            }
        }

        // 无论是否触发重算，均步进平滑让位动画（`reduced_motion` 下单步瞬切至终态）。
        let _ = self.animator.step(dt_secs, self.motion_policy);

        let border_token = if is_nest {
            Token::ACCENT
        } else {
            Token::PRIMARY
        };
        let live_preview = session.predicted_layout.as_ref().map(|(win_id, root)| {
            let animated_panes = self.animator.snapshot();
            if *win_id == session.source_window {
                LivePreviewRenderMode::SameWindowLiveContent {
                    window_id: *win_id,
                    predicted_layout: root.clone(),
                    animated_panes,
                    preview_border_token: border_token,
                    preview_border_alpha: DEFAULT_PREVIEW_BORDER_ALPHA,
                    preview_border_width_dp: DEFAULT_PREVIEW_BORDER_WIDTH_DP,
                }
            } else {
                LivePreviewRenderMode::CrossWindowStructuralPreview {
                    target_window_id: *win_id,
                    predicted_layout: root.clone(),
                    animated_panes,
                    source_tab_title: session.tab_title.clone(),
                    preview_border_token: border_token,
                    is_nest,
                }
            }
        });

        let base_intent = format_candidate_intent(&hit.candidate);
        let intent_label = if singleton_degraded {
            format!("{base_intent} (Singleton: Move)")
        } else {
            base_intent.to_owned()
        };
        let unpinned_notice = session.pinned
            && !matches!(hit.candidate, DockCandidate::NoOp)
            && !matches!(
                hit.candidate,
                DockCandidate::TabBarInsert {
                    window_id,
                    target_group_id,
                    ..
                } if window_id == session.source_window && target_group_id == session.source_group
            );
        let key_hints = DragFeedbackHudSpec::build_tab_drag_key_hints(
            can_nest,
            !effective_singleton,
            breadcrumb.segments.len() > 1,
            singleton_degraded,
            unpinned_notice,
        );
        let hud_spec = DragFeedbackHudSpec::TabDrag {
            intent_label,
            hierarchy_breadcrumb: format_active_breadcrumb_segments(&breadcrumb),
            duplicate_copy: effective_duplicate,
            nest_mode: is_nest,
            blocked: !hit.validity.is_allowed(),
            reject_reason: hit
                .validity
                .forbid_reason()
                .map(format_forbid_reason_english),
            key_hints,
        };
        let ghost =
            build_drag_proxy_directive(cursor, hud_spec, &self.monitor_bounds, &session.tab_title);

        let phase = TabDragPhase::LiveDockPreview {
            target_window_id,
            same_window,
            hit: hit.clone(),
        };
        session.last_phase = Some(phase.clone());
        session.last_hit = Some(hit);
        self.last_live_preview = live_preview.clone();
        self.last_ghost_directive = Some(ghost.clone());

        DragCoordinatorUpdate {
            active_drag: self.arbitrator.active(),
            tab_phase: Some(phase),
            live_preview,
            ghost_directive: Some(ghost),
            breadcrumb: Some(breadcrumb),
            layout_recomputed,
            recompute_count: session.recompute_count,
            secondary_window_opacity: 1.0,
            secondary_dock_armed: false,
            hover_preview_suppressed: true,
            upgrade_mode: DragUpgradeMode::None,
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

// ============================================================================
// 内部纯逻辑辅助函数
// ============================================================================

/// 提取停靠候选指向的目标窗口标识。
/// 基于源视口/窗口尺寸等比计算 `TearOutPreview` 与新副窗尺寸（下限 `480×360`，上限为当前屏幕工作区 `90%`）。
fn compute_proportional_tear_out_size(
    base_size: (f64, f64),
    monitor_bounds: &[Rect],
    cursor: Point2D,
) -> (f64, f64) {
    let (min_w, min_h) = MIN_TEAR_OUT_PREVIEW_SIZE;
    let raw_w = if base_size.0.is_finite() && base_size.0 > 1.0 {
        base_size.0
    } else {
        DEFAULT_TEAR_OUT_PREVIEW_SIZE.0
    };
    let raw_h = if base_size.1.is_finite() && base_size.1 > 1.0 {
        base_size.1
    } else {
        DEFAULT_TEAR_OUT_PREVIEW_SIZE.1
    };

    let work_area = monitor_bounds
        .iter()
        .find(|r| r.contains_point(Vec2::new(cursor.x as f32, cursor.y as f32)))
        .or_else(|| monitor_bounds.first());

    let (max_w, max_h) = if let Some(area) = work_area {
        (
            (f64::from(area.width()) * MAX_TEAR_OUT_WORK_AREA_RATIO).max(min_w),
            (f64::from(area.height()) * MAX_TEAR_OUT_WORK_AREA_RATIO).max(min_h),
        )
    } else {
        (raw_w.max(min_w), raw_h.max(min_h))
    };

    let mut w = raw_w;
    let mut h = raw_h;

    let scale_up = (min_w / w).max(min_h / h);
    if scale_up > 1.0 {
        w *= scale_up;
        h *= scale_up;
    }

    let scale_down = (max_w / w).min(max_h / h);
    if scale_down < 1.0 {
        w *= scale_down;
        h *= scale_down;
    }

    (w.clamp(min_w, max_w), h.clamp(min_h, max_h))
}

fn candidate_window_id(candidate: &DockCandidate) -> Option<WorkspaceWindowId> {
    match candidate {
        DockCandidate::TabBarInsert { window_id, .. }
        | DockCandidate::Nest { window_id, .. }
        | DockCandidate::EdgeSplit { window_id, .. }
        | DockCandidate::RootEdge { window_id, .. }
        | DockCandidate::CenterMerge { window_id, .. }
        | DockCandidate::UpgradeToWindowMove { window_id } => Some(*window_id),
        DockCandidate::NoOp | DockCandidate::TearOut => None,
    }
}

/// 提取停靠候选指向的目标标签组标识（若有）。
fn candidate_target_group(candidate: &DockCandidate) -> Option<WorkspaceNodeId> {
    match candidate {
        DockCandidate::TabBarInsert {
            target_group_id, ..
        }
        | DockCandidate::Nest {
            target_group_id, ..
        }
        | DockCandidate::EdgeSplit {
            target_group_id, ..
        }
        | DockCandidate::CenterMerge {
            target_group_id, ..
        } => Some(*target_group_id),
        DockCandidate::RootEdge { .. }
        | DockCandidate::NoOp
        | DockCandidate::TearOut
        | DockCandidate::UpgradeToWindowMove { .. } => None,
    }
}

/// 将 [`DockCandidate`] 映射为面向 [`DragFeedbackHudSpec`] 的英文短意图标签。
fn format_candidate_intent(candidate: &DockCandidate) -> &'static str {
    match candidate {
        DockCandidate::TabBarInsert { .. } => "Insert Tab",
        DockCandidate::Nest { .. } => "Nest Workbench",
        DockCandidate::EdgeSplit { edge, .. } => match edge {
            DockEdge::Left => "Split Left",
            DockEdge::Right => "Split Right",
            DockEdge::Top => "Split Top",
            DockEdge::Bottom => "Split Bottom",
        },
        DockCandidate::RootEdge { edge, .. } => match edge {
            DockEdge::Left => "Root Split Left",
            DockEdge::Right => "Root Split Right",
            DockEdge::Top => "Root Split Top",
            DockEdge::Bottom => "Root Split Bottom",
        },
        DockCandidate::CenterMerge { .. } => "Merge Tab",
        DockCandidate::NoOp => "Keep Position",
        DockCandidate::TearOut => "Tear Out Window",
        DockCandidate::UpgradeToWindowMove { .. } => "Move Window",
    }
}

/// 将禁止原因格式化为英文短说明。
fn format_forbid_reason_english(reason: &DockForbidReason) -> String {
    match reason {
        DockForbidReason::NestedWorkbenchDisabled => "Nested workbench disabled".to_owned(),
        DockForbidReason::MaxNestingDepthExceeded { max_depth, .. } => {
            format!("Max nesting depth ({max_depth}) reached")
        }
        DockForbidReason::CyclicSelfNesting { .. } => "Cannot nest into itself".to_owned(),
        DockForbidReason::RootEdgeProtected => "Inner tab cannot dock to root edge".to_owned(),
        DockForbidReason::PinnedPartitionViolation { .. } => {
            "Pinned tab partition boundary".to_owned()
        }
    }
}

/// 将层级面包屑格式化为带当前激活层指示的段列表。
fn format_active_breadcrumb_segments(breadcrumb: &LevelBreadcrumb) -> Vec<String> {
    if breadcrumb.segments.len() <= 1 {
        return breadcrumb.segments.clone();
    }
    breadcrumb
        .segments
        .iter()
        .enumerate()
        .map(|(idx, seg)| {
            if idx == breadcrumb.active_index {
                format!("[{seg}]")
            } else {
                seg.clone()
            }
        })
        .collect()
}

/// 基于冻结的源标签组快照计算阶段 1 同组重排插入索引（遵守固定标签分区）。
fn compute_reorder_index_from_snapshot(
    group: &unbound_workspace::GroupHitSnapshot,
    is_pinned: bool,
    cursor: Point2D,
) -> usize {
    let mut raw_index = group.tab_cards.len();
    for card in &group.tab_cards {
        if cursor.x < card.rect.center().x {
            raw_index = card.index;
            break;
        }
    }
    if is_pinned {
        raw_index.min(group.pinned_count)
    } else {
        raw_index.clamp(group.pinned_count, group.slot_count)
    }
}

/// 构造 `GhostPurpose::DragProxy` 指令，并依据多屏工作区安全避让光标定位。
fn build_drag_proxy_directive(
    cursor: Point2D,
    hud_spec: DragFeedbackHudSpec,
    monitor_bounds: &[Rect],
    fallback_title: &str,
) -> GhostWindowDirective {
    let hud_layout = build_drag_hud_layout(&hud_spec);
    let placed = position_drag_hud_rect(
        Vec2::new(cursor.x as f32, cursor.y as f32),
        hud_layout.preferred_size,
        monitor_bounds,
        DRAG_HUD_CURSOR_OFFSET,
    );
    let title = if hud_layout.primary_label.is_empty() {
        fallback_title.to_owned()
    } else {
        hud_layout.primary_label.clone()
    };
    GhostWindowDirective {
        purpose: GhostPurpose::DragProxy,
        visible: true,
        rect: LayoutRect::new(
            f64::from(placed.origin.x),
            f64::from(placed.origin.y),
            f64::from(placed.size.x),
            f64::from(placed.size.y),
        ),
        title,
        hud_spec: Some(hud_spec),
        hud_layout: Some(hud_layout),
        snapshot: None,
    }
}

/// 判断副窗工作区是否包含多标签或分屏（需要包装成 `Nested` 工作台）。
fn is_multi_or_split_workspace(workspace: &Workspace) -> bool {
    match workspace.root() {
        LayoutNode::Split(_) => true,
        LayoutNode::TabGroup(group) => group.slots.len() > 1,
    }
}

/// 将副窗工作区树通过 `wrap_tree_as_nested` 打包为裸单页或 `Nested` 槽位。
fn package_secondary_tree_slot(
    source_workspace: &Workspace,
    target_policy: &unbound_workspace::WorkspacePolicy,
) -> Result<TabSlot, WorkspaceError> {
    let synthetic_nested_id =
        SlotId::new(0x7000_0000_0000_0000 | source_workspace.window_id().raw());
    wrap_tree_as_nested(
        source_workspace.root().clone(),
        synthetic_nested_id,
        None,
        target_policy,
    )
}

/// 为副窗整窗回靠构造用于 `DockSession` 命中评估的虚拟拖拽源。
fn build_secondary_drag_source(
    source_window: WorkspaceWindowId,
    source_workspace: &Workspace,
) -> DragSource {
    let is_nested = is_multi_or_split_workspace(source_workspace);
    let source_subtree_depth = if is_nested {
        1 + source_workspace.root().max_nesting_depth()
    } else {
        0
    };
    let source_group_id = source_workspace
        .root()
        .first_group_id()
        .unwrap_or(WorkspaceNodeId::new(0));
    DragSource {
        source_window_id: source_window,
        source_group_id,
        slot_id: SlotId::new(0x7000_0000_0000_0000 | source_window.raw()),
        is_pinned: false,
        is_nested,
        source_subtree_depth,
        source_group_slot_count: 2,
        root_edge_protected: false,
    }
}

/// 在目标窗口工作区克隆上模拟跨窗槽位落点，产出归一化预测布局树。
fn simulate_cross_window_slot_drop(
    target_baseline: &Workspace,
    mut incoming_slot: TabSlot,
    candidate: &DockCandidate,
) -> Option<LayoutNode> {
    let mut cloned = target_baseline.clone();
    // 递归重映射迁入槽位及内层嵌套子树的全部 NodeId / SlotId，避免与目标窗口已有节点冲突。
    let mut ids = IdGenerator::new();
    ids.sync_from_tree(cloned.root());
    remap_slot_ids(&mut incoming_slot, &mut ids);
    let fresh_slot_id = incoming_slot.id;

    match candidate {
        DockCandidate::TabBarInsert {
            target_group_id,
            insert_index,
            ..
        } => {
            cloned
                .attach_tab_from_transfer(incoming_slot, *target_group_id, Some(*insert_index))
                .ok()?;
            Some(cloned.root().clone())
        }
        DockCandidate::CenterMerge {
            target_group_id, ..
        } => {
            cloned
                .attach_tab_from_transfer(incoming_slot, *target_group_id, None)
                .ok()?;
            Some(cloned.root().clone())
        }
        DockCandidate::EdgeSplit {
            target_group_id,
            edge,
            ..
        } => {
            cloned
                .attach_tab_from_transfer(incoming_slot, *target_group_id, None)
                .ok()?;
            let _ = cloned
                .dock_tab_as_split(fresh_slot_id, *target_group_id, edge.to_split_direction())
                .ok()?;
            Some(cloned.root().clone())
        }
        DockCandidate::RootEdge { edge, .. } => {
            let first_gid = cloned.root().first_group_id()?;
            cloned
                .attach_tab_from_transfer(incoming_slot, first_gid, None)
                .ok()?;
            let _ = cloned.dock_root_edge(fresh_slot_id, *edge).ok()?;
            Some(cloned.root().clone())
        }
        DockCandidate::Nest {
            target_group_id,
            target_slot_id,
            ..
        } => {
            cloned
                .attach_tab_from_transfer(incoming_slot, *target_group_id, None)
                .ok()?;
            let _ = cloned
                .dock_nest(fresh_slot_id, *target_group_id, *target_slot_id, None)
                .ok()?;
            Some(cloned.root().clone())
        }
        DockCandidate::NoOp
        | DockCandidate::TearOut
        | DockCandidate::UpgradeToWindowMove { .. } => None,
    }
}

/// 使用给定 `PlatformDragProbe` 与排除句柄集解析当前指针下的 OS 顶层窗口约束提示。
fn resolve_os_topmost_hint_with_probe(
    drag_probe: &dyn PlatformDragProbe,
    base_excluded: &[isize],
    cursor: Point2D,
    candidate_handles: &[(WorkspaceWindowId, Option<isize>)],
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
    if filter.app_target_hwnds.is_empty() {
        return OsTopmostWindowHint::Unconstrained;
    }
    let screen_pt = (cursor.x.round() as i32, cursor.y.round() as i32);
    match drag_probe.probe_topmost_window_at_point(screen_pt.0, screen_pt.1, &filter) {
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

/// 递归计算布局树中所有沿激活链可见的标签组矩形及激活内容标识（供平滑让位动画使用）。
fn compute_layout_group_rects(
    node: &LayoutNode,
    bounds: LayoutRect,
    metrics: SnapshotLayoutMetrics,
) -> Vec<(WorkspaceNodeId, LayoutRect, Option<ContentId>)> {
    let mut out = Vec::new();
    collect_layout_group_rects_inner(node, bounds, metrics, &mut out);
    out
}

fn collect_layout_group_rects_inner(
    node: &LayoutNode,
    bounds: LayoutRect,
    metrics: SnapshotLayoutMetrics,
    out: &mut Vec<(WorkspaceNodeId, LayoutRect, Option<ContentId>)>,
) {
    match node {
        LayoutNode::TabGroup(group) => {
            let active_slot = group
                .active_slot
                .and_then(|sid| group.find_slot(sid))
                .or_else(|| group.slots.first());
            let active_cid = active_slot.and_then(|slot| match &slot.kind {
                TabSlotKind::Page(cid) => Some(*cid),
                TabSlotKind::Nested(_) => None,
            });
            out.push((group.id, bounds, active_cid));

            if let Some(slot) = active_slot {
                if let TabSlotKind::Nested(sub) = &slot.kind {
                    let tab_bar_h = metrics.tab_bar_height_dp.clamp(0.0, bounds.height);
                    let content_rect = LayoutRect::new(
                        bounds.x,
                        bounds.y + tab_bar_h,
                        bounds.width,
                        (bounds.height - tab_bar_h).max(0.0),
                    );
                    let nested_bounds = content_rect.inset(metrics.nested_inset_dp);
                    collect_layout_group_rects_inner(sub, nested_bounds, metrics, out);
                }
            }
        }
        LayoutNode::Split(split) => {
            let mut offset = 0.0;
            for (child, &weight) in split.children.iter().zip(split.weights.iter()) {
                let child_rect = match split.orientation {
                    SplitOrientation::Horizontal => LayoutRect::new(
                        bounds.x + bounds.width * offset,
                        bounds.y,
                        bounds.width * weight,
                        bounds.height,
                    ),
                    SplitOrientation::Vertical => LayoutRect::new(
                        bounds.x,
                        bounds.y + bounds.height * offset,
                        bounds.width,
                        bounds.height * weight,
                    ),
                };
                collect_layout_group_rects_inner(child, child_rect, metrics, out);
                offset += weight;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::DragHudTone;
    use unbound_workspace::{SplitDirection, WorkspacePolicy};

    fn make_single_window(
        win_id: u64,
        is_main: bool,
        bounds: LayoutRect,
        tab_contents: &[u64],
    ) -> (WorkspaceWindowDescriptor, Vec<SlotId>) {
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
        let desc = WorkspaceWindowDescriptor::new(
            WorkspaceWindowId::new(win_id),
            is_main,
            bounds,
            ws,
            SnapshotLayoutMetrics::default(),
        );
        (desc, slots)
    }

    #[test]
    fn three_stage_tab_drag_and_zero_recompute_in_same_hotzone() {
        let (win1, slots1) = make_single_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
            &[10, 20, 30],
        );
        let mut coord = WorkspaceDragCoordinator::new();
        assert!(!coord.is_hover_preview_suppressed());

        // 阶段 1：垂向偏离 < 36dp -> 同组重排，零 simulate_drop 重算。
        let init = coord
            .begin_tab_drag(
                TabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    tab_title: "Tab 10".to_owned(),
                    is_singleton: false,
                    all_singletons: false,
                    pinned: false,
                    press_cursor: Point2D::new(100.0, 18.0),
                    current_cursor: Point2D::new(500.0, 28.0),
                    modifiers: WorkspaceDragModifiers::default(),
                    tear_out_size: None,
                    now_ms: 100,
                    dpi_scale: 1.0,
                },
                vec![win1],
            )
            .expect("begin tab drag");
        assert!(coord.is_hover_preview_suppressed());
        assert!(matches!(
            init.tab_phase,
            Some(TabDragPhase::SameGroupReorder { .. })
        ));
        assert_eq!(coord.recompute_count(), 0);
        assert_eq!(
            coord.ghost_directive().map(|g| g.purpose),
            Some(GhostPurpose::DragProxy)
        );

        // 阶段 2：拖入右侧边缘热区 -> 首次触发 simulate_drop 重算（count = 1）。
        let u1 = coord
            .update_tab_drag(
                Point2D::new(920.0, 300.0),
                WorkspaceDragModifiers::default(),
                1.0 / 60.0,
            )
            .expect("stage 2 edge split");
        assert!(u1.layout_recomputed);
        assert_eq!(coord.recompute_count(), 1);
        assert!(matches!(
            u1.live_preview,
            Some(LivePreviewRenderMode::SameWindowLiveContent { .. })
        ));

        // 同一热区内连续微移：严格零布局重算，仅更新胶囊坐标。
        let prev_rect = u1.ghost_directive.expect("hud").rect;
        let u2 = coord
            .update_tab_drag(
                Point2D::new(924.0, 310.0),
                WorkspaceDragModifiers::default(),
                1.0 / 60.0,
            )
            .expect("same hotzone move");
        assert!(!u2.layout_recomputed);
        assert_eq!(coord.recompute_count(), 1);
        let next_rect = u2.ghost_directive.expect("hud").rect;
        assert_ne!(prev_rect.y, next_rect.y);

        // 阶段 3：移出窗口到自由空间 -> TearOutPreview 幽灵窗，松手发出 SlotTransfer 请求。
        let u3 = coord
            .update_tab_drag(
                Point2D::new(1400.0, 300.0),
                WorkspaceDragModifiers::default(),
                1.0 / 60.0,
            )
            .expect("stage 3 tear out");
        assert!(matches!(
            u3.tab_phase,
            Some(TabDragPhase::TearOutPreview { .. })
        ));
        assert_eq!(
            u3.ghost_directive.as_ref().map(|g| g.purpose),
            Some(GhostPurpose::TearOutPreview)
        );

        let commit = coord.commit_tab_drag();
        assert!(!coord.is_hover_preview_suppressed());
        assert!(matches!(commit, WorkspaceDragCommit::TearOutNewWindow(_)));
    }

    #[test]
    fn ctrl_copy_singleton_degradation_and_alt_nest_purple_hud() {
        let (win1, slots1) =
            make_single_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let mut coord = WorkspaceDragCoordinator::new();

        // 单例标签按住 Ctrl：自动退化为移动且 DragFeedbackHud 诚实提示、不显示 + Copy。
        let _ = coord
            .begin_tab_drag(
                TabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    tab_title: "Settings".to_owned(),
                    is_singleton: true,
                    all_singletons: true,
                    pinned: false,
                    press_cursor: Point2D::new(100.0, 18.0),
                    current_cursor: Point2D::new(500.0, 300.0),
                    modifiers: WorkspaceDragModifiers {
                        ctrl: true,
                        alt: false,
                        shift: false,
                    },
                    tear_out_size: None,
                    now_ms: 100,
                    dpi_scale: 1.0,
                },
                vec![win1.clone()],
            )
            .expect("begin singleton drag");
        let hud = coord
            .ghost_directive()
            .and_then(|g| g.hud_layout.as_ref())
            .expect("hud layout");
        assert!(hud.badge_label.is_none());
        assert!(hud.primary_label.contains("Singleton"));
        assert_ne!(hud.tone, DragHudTone::Copy);
        assert_ne!(hud.tone, DragHudTone::Blocked);

        // 切换为 Alt 嵌套：触发紫色/次级强调色胶囊（DragHudTone::Nest）。
        let u_alt = coord
            .update_tab_drag(
                Point2D::new(500.0, 300.0),
                WorkspaceDragModifiers {
                    ctrl: false,
                    alt: true,
                    shift: false,
                },
                1.0 / 60.0,
            )
            .expect("alt nest");
        let alt_hud = u_alt
            .ghost_directive
            .as_ref()
            .and_then(|g| g.hud_layout.as_ref())
            .expect("alt hud");
        assert_eq!(alt_hud.tone, DragHudTone::Nest);
        assert_eq!(alt_hud.primary_label, "Nest Workbench");
        if let Some(LivePreviewRenderMode::SameWindowLiveContent {
            preview_border_token,
            ..
        }) = u_alt.live_preview
        {
            assert_eq!(preview_border_token, Token::ACCENT);
        } else {
            panic!("expected same-window live preview for Alt nest");
        }
    }

    #[test]
    fn secondary_window_debounce_500ms_12dp_and_packaging_split() {
        let (main_win, _) =
            make_single_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[1, 2]);
        let (sec_single, _) =
            make_single_window(2, false, LayoutRect::new(1100.0, 0.0, 600.0, 500.0), &[99]);

        let mut coord = WorkspaceDragCoordinator::new();
        // 单窗场景标题栏返回 OS 原生移动（遵循 resolve_title_bar_drag_mode 唯一真源）。
        let single_action = coord
            .begin_window_drag(
                WindowDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    cursor: Point2D::new(500.0, 16.0),
                    window_title: "Main".to_owned(),
                    now_ms: 0,
                    dpi_scale: 1.0,
                },
                vec![main_win.clone()],
            )
            .expect("single window drag");
        assert_eq!(single_action, TitleBarDragAction::OsNativeMove);

        // 多窗场景下主/副窗口标题栏统一返回 100% 不透明整窗停靠拖拽。
        let sec_action = coord
            .begin_window_drag(
                WindowDragStartParams {
                    source_window: WorkspaceWindowId::new(2),
                    cursor: Point2D::new(1200.0, 16.0),
                    window_title: "Secondary".to_owned(),
                    now_ms: 0,
                    dpi_scale: 1.0,
                },
                vec![main_win.clone(), sec_single],
            )
            .expect("secondary drag");
        assert_eq!(sec_action, TitleBarDragAction::WholeWindowDockDrag);

        // 已移除旧 500ms / 12dp 驻留门控：进入目标窗口即刻武装回靠。
        let u1 = coord
            .update_window_drag(Point2D::new(500.0, 300.0), 0)
            .expect("immediate arm on hover");
        assert!(u1.secondary_dock_armed);
        // 武装后大幅微调选区保持武装态。
        let u4 = coord
            .update_window_drag(Point2D::new(920.0, 300.0), 16)
            .expect("fine tune after armed");
        assert!(u4.secondary_dock_armed);

        // 单 Tab 副窗回靠自动拆包为裸单页。
        let commit = coord.commit_window_drag();
        assert!(matches!(
            commit,
            WorkspaceDragCommit::SecondaryWindowDock {
                packaging: SecondaryDockPackaging::UnwrappedSingleTab(_),
                ..
            }
        ));

        // 多 Tab/分屏副窗回靠自动包成 Nested 工作台。
        let (mut sec_multi, _) = make_single_window(
            3,
            false,
            LayoutRect::new(1100.0, 0.0, 600.0, 500.0),
            &[50, 51],
        );
        let g = sec_multi.workspace.focused_group_id();
        let _ = sec_multi
            .workspace
            .split_group(g, SplitDirection::Right, ContentId::new(52))
            .expect("split secondary");
        let _ = coord
            .begin_window_drag(
                WindowDragStartParams {
                    source_window: WorkspaceWindowId::new(3),
                    cursor: Point2D::new(1200.0, 16.0),
                    window_title: "Multi Secondary".to_owned(),
                    now_ms: 1000,
                    dpi_scale: 1.0,
                },
                vec![main_win, sec_multi],
            )
            .expect("begin multi secondary");
        let _ = coord.update_window_drag(Point2D::new(500.0, 300.0), 0);
        let armed = coord
            .update_window_drag(Point2D::new(505.0, 302.0), 500)
            .expect("armed multi");
        assert!(armed.secondary_dock_armed);
        let commit_multi = coord.commit_window_drag();
        assert!(matches!(
            commit_multi,
            WorkspaceDragCommit::SecondaryWindowDock {
                packaging: SecondaryDockPackaging::WrappedNestedWorkbench(_),
                ..
            }
        ));
    }

    #[test]
    fn watchdog_covers_all_abort_classes_and_alt_tab_routing() {
        let (win1, slots1) =
            make_single_window(1, true, LayoutRect::new(0.0, 0.0, 1000.0, 600.0), &[10, 20]);
        let mut coord = WorkspaceDragCoordinator::new();

        // 1. Alt+Tab 切本应用另一窗口：保持存活。
        let _ = coord
            .begin_tab_drag(
                TabDragStartParams {
                    source_window: WorkspaceWindowId::new(1),
                    slot_id: slots1[0],
                    tab_title: "Tab 10".to_owned(),
                    is_singleton: false,
                    all_singletons: false,
                    pinned: false,
                    press_cursor: Point2D::new(100.0, 18.0),
                    current_cursor: Point2D::new(500.0, 300.0),
                    modifiers: WorkspaceDragModifiers::default(),
                    tear_out_size: None,
                    now_ms: 0,
                    dpi_scale: 1.0,
                },
                vec![win1.clone()],
            )
            .expect("begin");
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
        assert_eq!(mw.take_pending_window_activations(), vec![temp_plat]);
    }
}
