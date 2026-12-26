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

pub const DEFAULT_WATCHDOG_INTERVAL_MS: u64 = 16;

fn sanitize_dpi_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorDpiMapping {
    pub physical_bounds: ScreenRect,
    pub logical_bounds: LayoutRect,
    pub scale_factor: f64,
    pub is_primary: bool,
}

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
    #[must_use]
    pub fn from_uniform_scale(scale: f64) -> Self {
        Self {
            monitors: Vec::new(),
            window_scales: FxHashMap::default(),
            fallback_scale: sanitize_dpi_scale(scale),
        }
    }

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

    #[must_use]
    pub fn with_window_scale(mut self, window_id: WorkspaceWindowId, scale: f64) -> Self {
        self.set_window_scale(window_id, scale);
        self
    }

    pub fn set_window_scale(&mut self, window_id: WorkspaceWindowId, scale: f64) {
        self.window_scales
            .insert(window_id, sanitize_dpi_scale(scale));
    }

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

    #[must_use]
    pub fn scale_for_screen_px(&self, screen_px: Point2D) -> f64 {
        self.select_monitor_for_screen_px(screen_px)
            .map_or(self.fallback_scale, |m| m.scale_factor)
    }

    #[must_use]
    pub fn scale_for_logical_dp(&self, logical_dp: Point2D) -> f64 {
        self.select_monitor_for_logical_dp(logical_dp)
            .map_or(self.fallback_scale, |m| m.scale_factor)
    }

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

    #[must_use]
    pub fn logical_rect_to_screen_rect(&self, rect: LayoutRect) -> ScreenRect {
        self.logical_rect_to_screen_rect_for_window(None, rect)
    }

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TearOutFrameSnapshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TearOutFrameSnapshot {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WorkspaceDragModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl WorkspaceDragModifiers {
    #[must_use]
    pub const fn to_dock_modifiers(self) -> DockDragModifiers {
        DockDragModifiers { alt: self.alt }
    }
}

#[derive(Clone, Debug)]
pub struct WorkspaceWindowDescriptor {
    pub window_id: WorkspaceWindowId,
    pub is_main_window: bool,
    pub bounds: LayoutRect,
    pub workspace: Workspace,
    pub metrics: SnapshotLayoutMetrics,
    pub native_handle: Option<isize>,
    pub accepts_dock_drop: bool,
}

impl WorkspaceWindowDescriptor {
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

    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }

    #[must_use]
    pub const fn with_accepts_dock_drop(mut self, accepts_dock_drop: bool) -> Self {
        self.accepts_dock_drop = accepts_dock_drop;
        self
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct GhostWindowDirective {
    pub purpose: GhostPurpose,
    pub visible: bool,
    pub rect: LayoutRect,
    pub title: String,
    pub hud_spec: Option<DragFeedbackHudSpec>,
    pub hud_layout: Option<DragFeedbackHudLayout>,
    pub snapshot: Option<TearOutFrameSnapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarDragAction {
    OsNativeMove,
    LiveWholeWindowDock,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusSwitchTarget {
    #[default]
    SameWindow,
    AppWindow(WorkspaceWindowId),
    ExternalProcess,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragCancelReason {
    EscapeKey,
    RightButtonCancel,
    CaptureLost,
    PhysicalButtonReleased,
    TargetWindowClosed(WorkspaceWindowId),
    ScreenLocked,
    DpiChanged { previous: f32, current: f32 },
    SplitResizeFocusLost,
    AltTabExternalCancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatchdogTickInput {
    pub now_ms: u64,
    pub escape_pressed: bool,
    pub right_button_clicked: bool,
    pub capture_lost: bool,
    pub left_button_physically_down: bool,
    pub closed_window: Option<WorkspaceWindowId>,
    pub screen_locked: bool,
    pub dpi_scale: Option<f32>,
    pub focus_switch: FocusSwitchTarget,
}

impl WatchdogTickInput {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WatchdogVerdict {
    KeepAlive,
    CancelAndRollback(DragCancelReason),
}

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

    #[must_use]
    pub const fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    pub fn arm(&mut self, now_ms: u64, dpi_scale: f32) {
        self.last_poll_ms = now_ms;
        self.baseline_dpi_scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale
        } else {
            1.0
        };
        self.external_focus_tainted = false;
    }

    pub fn disarm(&mut self) {
        self.external_focus_tainted = false;
    }

    #[must_use]
    pub const fn is_external_focus_tainted(&self) -> bool {
        self.external_focus_tainted
    }

    #[must_use]
    pub const fn should_poll(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_poll_ms) >= self.interval_ms
    }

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

        if input.escape_pressed {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::EscapeKey);
        }

        if input.right_button_clicked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::RightButtonCancel);
        }

        if input.capture_lost {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::CaptureLost);
        }

        if input.screen_locked {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::ScreenLocked);
        }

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

        if let Some(closed_id) = input.closed_window
            && (source_window == Some(closed_id) || target_window == Some(closed_id))
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::TargetWindowClosed(
                closed_id,
            ));
        }

        if matches!(
            active,
            ActiveDragKind::SplitResizeDrag { .. }
                | ActiveDragKind::MarqueeSelect { .. }
                | ActiveDragKind::ItemReorder { .. }
        ) && input.focus_switch != FocusSwitchTarget::SameWindow
        {
            return WatchdogVerdict::CancelAndRollback(DragCancelReason::SplitResizeFocusLost);
        }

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

#[derive(Clone, Debug)]
struct ActiveSplitResizeSession {
    window_id: WorkspaceWindowId,
    split_id: WorkspaceNodeId,
    divider_index: usize,
    baseline_weights: Vec<f64>,
    preview_weights: Vec<f64>,
}

pub struct WorkspaceDragCoordinator {
    arbitrator: DragSessionArbitrator,
    drag_guard: unbound_workspace::DragGuardSession,
    motion_policy: MotionPolicy,
    monitor_bounds: Vec<Rect>,
    watchdog: DragWatchdog,
    drag_probe: Arc<dyn PlatformDragProbe>,
    excluded_native_handles: Vec<isize>,
    bound_ephemeral_native_handles: FxHashMap<WorkspaceWindowId, isize>,
    dpi_converter: DragDpiConverter,
    has_explicit_dpi_converter: bool,
    live_tab_drag: Option<LiveTabDragSession>,
    last_live_rollback: Option<LiveTabDragStep>,
    last_live_windows: Vec<LiveWindowEntry>,
    last_slow_drag_outcome: Option<SlowDragDropOutcome>,
    last_created_color_group_id: Option<ColorGroupId>,
    split_resize: Option<ActiveSplitResizeSession>,
    last_ghost_directive: Option<GhostWindowDirective>,
    last_cancel_reason: Option<DragCancelReason>,
    tear_out_snapshot: Option<TearOutFrameSnapshot>,
    hidden_temp_window_id: Option<PlatformWindowId>,
    detached_temp_workspace_window: Option<WorkspaceWindowId>,
    capture_source_window: Option<WorkspaceWindowId>,
    stealth_platform_windows: Vec<PlatformWindowId>,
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

    pub fn set_drag_probe(&mut self, probe: Arc<dyn PlatformDragProbe>) {
        self.drag_probe = probe;
    }

    #[must_use]
    pub fn drag_probe(&self) -> &Arc<dyn PlatformDragProbe> {
        &self.drag_probe
    }

    pub fn set_excluded_native_handles(&mut self, handles: Vec<isize>) {
        self.excluded_native_handles = handles;
    }

    #[must_use]
    pub fn excluded_native_handles(&self) -> &[isize] {
        &self.excluded_native_handles
    }

    pub fn set_dpi_converter(&mut self, converter: DragDpiConverter) {
        self.dpi_converter = converter;
        self.has_explicit_dpi_converter = true;
    }

    #[must_use]
    pub const fn dpi_converter(&self) -> &DragDpiConverter {
        &self.dpi_converter
    }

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

    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
    }

    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    pub fn set_monitor_bounds(&mut self, bounds: Vec<Rect>) {
        self.monitor_bounds = bounds;
    }

    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.arbitrator.active()
    }

    #[must_use]
    pub const fn arbitrator(&self) -> &DragSessionArbitrator {
        &self.arbitrator
    }

    #[must_use]
    pub const fn drag_guard(&self) -> &unbound_workspace::DragGuardSession {
        &self.drag_guard
    }

    pub fn drag_guard_mut(&mut self) -> &mut unbound_workspace::DragGuardSession {
        &mut self.drag_guard
    }

    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        self.drag_guard.set_config(config);
    }

    #[must_use]
    pub const fn watchdog(&self) -> &DragWatchdog {
        &self.watchdog
    }

    #[must_use]
    pub const fn is_hover_preview_suppressed(&self) -> bool {
        self.arbitrator.is_active()
    }

    #[must_use]
    pub fn ghost_directive(&self) -> Option<&GhostWindowDirective> {
        self.last_ghost_directive.as_ref()
    }

    pub fn set_tear_out_frame_snapshot(&mut self, snapshot: Option<TearOutFrameSnapshot>) {
        self.tear_out_snapshot = snapshot;
    }

    #[must_use]
    pub fn tear_out_frame_snapshot(&self) -> Option<&TearOutFrameSnapshot> {
        self.tear_out_snapshot.as_ref()
    }

    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragCancelReason> {
        self.last_cancel_reason
    }

    #[must_use]
    pub fn frozen_baseline_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::frozen_target_snapshot)
    }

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

    pub fn finish_marquee_select(&mut self, window_id: WorkspaceWindowId, region_id: u64) -> bool {
        let ended = self.arbitrator.finish_marquee_select(window_id, region_id);
        if ended {
            self.watchdog.disarm();
        }
        ended
    }

    pub fn cancel_marquee_select(&mut self, reason: DragCancelReason) -> bool {
        if self.arbitrator.active().is_marquee_select() {
            let _ = self.cancel_with_reason(reason);
            true
        } else {
            false
        }
    }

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

    pub fn update_split_resize(&mut self, preview_weights: Vec<f64>) {
        if let Some(session) = self.split_resize.as_mut() {
            session.preview_weights = preview_weights;
        }
    }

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

    pub fn tick_watchdog(&mut self, input: WatchdogTickInput) -> WatchdogVerdict {
        let active = self.arbitrator.active();
        if !active.is_active() {
            return WatchdogVerdict::KeepAlive;
        }
        let (source_window, mut target_window) = self.active_source_and_target_windows();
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

    pub fn cancel_active_drag(&mut self, reason: DragCancelReason) -> ActiveDragKind {
        self.cancel_with_reason(reason)
    }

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

    pub fn update_live_tab_drag(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
    ) -> Option<LiveTabDragStep> {
        let cursor_screen_px = self.logical_dp_to_probe_screen_px(cursor);
        self.update_live_tab_drag_with_screen_px(cursor, cursor_screen_px, modifiers)
    }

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

    pub fn update_live_tab_drag_at(
        &mut self,
        cursor: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
    ) -> Option<LiveTabDragStep> {
        let cursor_screen_px = self.logical_dp_to_probe_screen_px(cursor);
        self.update_live_tab_drag_at_with_screen_px(cursor, cursor_screen_px, modifiers, now_ms)
    }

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

    pub fn commit_live_tab_drag_with_windows(
        &mut self,
    ) -> Option<(LiveTabDragStep, Vec<LiveWindowEntry>)> {
        let step = self.commit_live_tab_drag()?;
        let windows = std::mem::take(&mut self.last_live_windows);
        Some((step, windows))
    }

    pub fn take_last_live_windows(&mut self) -> Vec<LiveWindowEntry> {
        std::mem::take(&mut self.last_live_windows)
    }

    pub fn cancel_live_tab_drag(&mut self, reason: DragCancelReason) -> Option<LiveTabDragStep> {
        let _ = self.cancel_with_reason(reason);
        self.last_live_rollback.take()
    }

    pub fn take_last_live_rollback(&mut self) -> Option<LiveTabDragStep> {
        self.last_live_rollback.take()
    }

    #[must_use]
    pub fn last_live_windows(&self) -> Option<&[LiveWindowEntry]> {
        (!self.last_live_windows.is_empty()).then_some(self.last_live_windows.as_slice())
    }

    #[must_use]
    pub const fn last_slow_drag_outcome(&self) -> Option<SlowDragDropOutcome> {
        self.last_slow_drag_outcome
    }

    #[must_use]
    pub const fn last_created_color_group_id(&self) -> Option<ColorGroupId> {
        self.last_created_color_group_id
    }

    #[must_use]
    pub fn slow_drag_group_preview(&self) -> Option<GroupMergePreview> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::slow_drag_group_preview)
    }

    #[must_use]
    pub fn slow_drag_remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        self.live_tab_drag
            .as_ref()
            .and_then(|s| s.slow_drag_remaining_dwell_ms(now_ms))
    }

    #[must_use]
    pub fn live_tab_drag_session(&self) -> Option<&LiveTabDragSession> {
        self.live_tab_drag.as_ref()
    }

    pub fn set_live_window_accepts_dock_drop(
        &mut self,
        window_id: WorkspaceWindowId,
        accepts_dock_drop: bool,
    ) -> Option<LiveTabDragStep> {
        let session = self.live_tab_drag.as_mut()?;
        session.set_window_accepts_dock_drop(window_id, accepts_dock_drop)
    }

    #[must_use]
    pub fn live_tab_drag_phase(&self) -> Option<&LiveTabDragPhase> {
        self.live_tab_drag
            .as_ref()
            .and_then(LiveTabDragSession::phase)
    }

    #[must_use]
    pub fn live_dock_indicator(&self) -> Option<&LiveDockIndicator> {
        match self.live_tab_drag_phase()? {
            LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator, ..
            } => hover_indicator.as_ref(),
            LiveTabDragPhase::AttachedInTabStrip { .. } => None,
        }
    }

    #[must_use]
    pub fn should_dim_dragged_window(&self) -> bool {
        self.live_tab_drag
            .as_ref()
            .is_some_and(LiveTabDragSession::should_dim_dragged_window)
    }

    #[must_use]
    pub fn is_browser_live_tab_drag_active(&self) -> bool {
        self.live_tab_drag.is_some()
    }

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

    #[must_use]
    pub const fn hidden_temp_window_id(&self) -> Option<PlatformWindowId> {
        self.hidden_temp_window_id
    }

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

#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceDragStartError {
    WindowNotFound(WorkspaceWindowId),
    Conflict(DragConflict),
    Workspace(WorkspaceError),
}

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

        mw.register_headless_window(temp_plat, queued);
        window_map.insert(WorkspaceWindowId::new(2), temp_plat);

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
        assert_eq!(mw.window_visible(src_plat), Some(true));
        assert_eq!(mw.window_visual_stealth(src_plat), Some(true));

        let queued = mw.take_window_request().expect("queued temp live window");
        assert_eq!(queued.role, WindowRole::Standard);
        assert!(queued.floating_policy.click_through);
        mw.register_headless_window(temp_plat, queued);
        window_map.insert(temp_ws, temp_plat);
        let temp_geom = mw
            .all_window_geometries()
            .into_iter()
            .find(|g| g.id == temp_plat)
            .expect("temp geometry");
        assert!(temp_geom.click_through);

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

            let detach_dp = Point2D::new(280.0, 320.0);
            let detach_step = coord
                .update_live_tab_drag_at(detach_dp, WorkspaceDragModifiers::default(), 16)
                .expect("detach tab");
            assert!(matches!(
                detach_step.action,
                LiveTabDragAction::DetachedToNewLiveWindow { .. }
            ));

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

        let _ = coord
            .update_live_tab_drag_at(
                Point2D::new(180.0, 320.0),
                WorkspaceDragModifiers::default(),
                16,
            )
            .expect("detach on primary monitor");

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

        assert!(coord.bind_live_window_native_handle(temp_id, Some(0x9001)));
        assert!(coord.excluded_native_handles().contains(&0x9001));
        assert_eq!(
            coord
                .live_tab_drag_session()
                .and_then(|s| s.window_native_handle(temp_id)),
            Some(0x9001)
        );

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

        let _ = coord.commit_live_tab_drag().expect("commit drag");
        assert!(!coord.excluded_native_handles().contains(&0x9002));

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
