pub use crate::window::GhostPurpose;
use crate::window::ScreenRect;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FloatingLiveSync {
    pub visible: Option<bool>,
    pub topmost: Option<bool>,
    pub click_through: Option<bool>,
    pub visual_stealth: Option<bool>,
    pub visual_alpha: Option<u8>,
    pub outer_rect: Option<ScreenRect>,
    pub fullscreen: Option<bool>,
    pub request_redraw: bool,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowRole {
    #[default]
    Standard,
    Ghost,
    FloatingIsland,
}

pub const WIN32_WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WIN32_WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub const WIN32_WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WIN32_WS_EX_LAYERED: u32 = 0x0008_0000;
pub const WIN32_WS_EX_NOACTIVATE: u32 = 0x0800_0000;

#[must_use]
pub const fn win32_click_through_ex_style(base_ex_style: u32, click_through: bool) -> u32 {
    let mask = WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
    if click_through {
        base_ex_style | mask
    } else {
        base_ex_style & !mask
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FloatingWindowPolicy {
    pub no_activate: bool,
    pub always_on_top: bool,
    pub skip_taskbar: bool,
    pub click_through: bool,
    pub draggable: bool,
    pub ghost_purpose: Option<GhostPurpose>,
}

impl FloatingWindowPolicy {
    #[must_use]
    pub const fn ghost_default() -> Self {
        Self {
            no_activate: true,
            always_on_top: true,
            skip_taskbar: true,
            click_through: true,
            draggable: false,
            ghost_purpose: None,
        }
    }

    #[must_use]
    pub const fn ghost_with_purpose(purpose: GhostPurpose) -> Self {
        Self {
            ghost_purpose: Some(purpose),
            ..Self::ghost_default()
        }
    }

    #[must_use]
    pub const fn drag_proxy_default() -> Self {
        Self::ghost_with_purpose(GhostPurpose::DragProxy)
    }

    #[must_use]
    pub const fn with_ghost_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.ghost_purpose = Some(purpose);
        self
    }

    #[must_use]
    pub const fn floating_island_default() -> Self {
        Self {
            no_activate: true,
            always_on_top: true,
            skip_taskbar: true,
            click_through: false,
            draggable: true,
            ghost_purpose: None,
        }
    }

    #[must_use]
    pub const fn for_role(role: WindowRole) -> Self {
        match role {
            WindowRole::Standard => Self {
                no_activate: false,
                always_on_top: false,
                skip_taskbar: false,
                click_through: false,
                draggable: false,
                ghost_purpose: None,
            },
            WindowRole::Ghost => Self::ghost_default(),
            WindowRole::FloatingIsland => Self::floating_island_default(),
        }
    }

    #[must_use]
    pub const fn win32_ex_style_bits(&self) -> u32 {
        let mut bits = 0u32;
        if self.no_activate {
            bits |= WIN32_WS_EX_NOACTIVATE;
        }
        if self.always_on_top {
            bits |= WIN32_WS_EX_TOPMOST;
        }
        if self.skip_taskbar {
            bits |= WIN32_WS_EX_TOOLWINDOW;
        }
        if self.click_through {
            bits |= WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT;
        }
        bits
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FloatingWindowCapabilities {
    pub supports_no_activate: bool,
    pub supports_topmost: bool,
    pub supports_skip_taskbar: bool,
    pub supports_click_through: bool,
    pub supports_global_positioning: bool,
}

impl FloatingWindowCapabilities {
    #[must_use]
    pub const fn win32_full() -> Self {
        Self {
            supports_no_activate: true,
            supports_topmost: true,
            supports_skip_taskbar: true,
            supports_click_through: true,
            supports_global_positioning: true,
        }
    }

    #[must_use]
    pub const fn x11_default() -> Self {
        Self {
            supports_no_activate: true,
            supports_topmost: true,
            supports_skip_taskbar: true,
            supports_click_through: true,
            supports_global_positioning: true,
        }
    }

    #[must_use]
    pub const fn wayland_xdg_fallback() -> Self {
        Self {
            supports_no_activate: false,
            supports_topmost: false,
            supports_skip_taskbar: false,
            supports_click_through: true,
            supports_global_positioning: false,
        }
    }

    #[must_use]
    pub fn current_platform() -> Self {
        #[cfg(windows)]
        {
            Self::win32_full()
        }
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        {
            match crate::linux_backend::active_linux_backend() {
                Some(crate::linux_backend::LinuxBackendKind::X11) => Self::x11_default(),
                Some(crate::linux_backend::LinuxBackendKind::Wayland) | None => {
                    Self::wayland_xdg_fallback()
                }
            }
        }
        #[cfg(not(any(
            windows,
            all(unix, not(target_os = "macos"), not(target_os = "android"))
        )))]
        {
            Self::default()
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MonitorWorkArea {
    pub monitor_bounds: ScreenRect,
    pub work_area: ScreenRect,
    pub scale_factor: f64,
    pub is_primary: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MonitorBounds {
    pub monitor_rect: ScreenRect,
    pub work_area: ScreenRect,
    pub scale_factor: f64,
    pub is_primary: bool,
}

impl From<MonitorWorkArea> for MonitorBounds {
    fn from(area: MonitorWorkArea) -> Self {
        Self {
            monitor_rect: area.monitor_bounds,
            work_area: area.work_area,
            scale_factor: area.scale_factor,
            is_primary: area.is_primary,
        }
    }
}

impl From<MonitorBounds> for MonitorWorkArea {
    fn from(bounds: MonitorBounds) -> Self {
        Self {
            monitor_bounds: bounds.monitor_rect,
            work_area: bounds.work_area,
            scale_factor: bounds.scale_factor,
            is_primary: bounds.is_primary,
        }
    }
}

impl MonitorBounds {
    #[must_use]
    pub const fn contains_physical_point(&self, x: i32, y: i32) -> bool {
        if self.monitor_rect.is_empty() {
            return false;
        }
        let left = self.monitor_rect.x as i64;
        let top = self.monitor_rect.y as i64;
        let right = left + self.monitor_rect.width as i64;
        let bottom = top + self.monitor_rect.height as i64;
        let px = x as i64;
        let py = y as i64;
        px >= left && px < right && py >= top && py < bottom
    }

    #[must_use]
    pub const fn work_area_contains_physical_point(&self, x: i32, y: i32) -> bool {
        if self.work_area.is_empty() {
            return false;
        }
        let left = self.work_area.x as i64;
        let top = self.work_area.y as i64;
        let right = left + self.work_area.width as i64;
        let bottom = top + self.work_area.height as i64;
        let px = x as i64;
        let py = y as i64;
        px >= left && px < right && py >= top && py < bottom
    }

    #[must_use]
    pub fn logical_monitor_edges(&self) -> (f64, f64, f64, f64) {
        let scale = if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
            self.scale_factor
        } else {
            1.0
        };
        let left = f64::from(self.monitor_rect.x) / scale;
        let top = f64::from(self.monitor_rect.y) / scale;
        let right = (f64::from(self.monitor_rect.x) + f64::from(self.monitor_rect.width)) / scale;
        let bottom = (f64::from(self.monitor_rect.y) + f64::from(self.monitor_rect.height)) / scale;
        (left, top, right, bottom)
    }

    #[must_use]
    pub fn contains_logical_point(&self, x: f64, y: f64) -> bool {
        if self.monitor_rect.is_empty() || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let (left, top, right, bottom) = self.logical_monitor_edges();
        x >= left && x < right && y >= top && y < bottom
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32FullscreenSnapshot {
    pub style: u32,
    pub ex_style: u32,
    pub was_maximized: bool,
    pub outer_rect: ScreenRect,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32FullscreenTransition {
    pub style: u32,
    pub ex_style: u32,
    pub target_rect: ScreenRect,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Win32FullscreenRestore {
    pub style: u32,
    pub ex_style: u32,
    pub outer_rect: ScreenRect,
    pub was_maximized: bool,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FullscreenStateMachine {
    active: bool,
    saved: Option<Win32FullscreenSnapshot>,
}

impl FullscreenStateMachine {
    pub const STRIP_STYLE_MASK: u32 =
        0x00C0_0000 | 0x0004_0000 | 0x0002_0000 | 0x0001_0000 | 0x0008_0000;
    pub const STRIP_EX_STYLE_MASK: u32 = 0x0000_0001 | 0x0000_0100 | 0x0000_0200 | 0x0002_0000;

    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.active
    }

    #[must_use]
    pub const fn saved_snapshot(&self) -> Option<Win32FullscreenSnapshot> {
        self.saved
    }

    pub fn enter(
        &mut self,
        snapshot: Win32FullscreenSnapshot,
        monitor_rect: ScreenRect,
    ) -> Option<Win32FullscreenTransition> {
        if self.active {
            return None;
        }
        self.active = true;
        self.saved = Some(snapshot);
        Some(Win32FullscreenTransition {
            style: snapshot.style & !Self::STRIP_STYLE_MASK,
            ex_style: snapshot.ex_style & !Self::STRIP_EX_STYLE_MASK,
            target_rect: monitor_rect,
        })
    }

    pub fn exit(&mut self) -> Option<Win32FullscreenRestore> {
        if !self.active {
            return None;
        }
        self.active = false;
        let saved = self.saved.take()?;
        Some(Win32FullscreenRestore {
            style: saved.style,
            ex_style: saved.ex_style,
            outer_rect: saved.outer_rect,
            was_maximized: saved.was_maximized,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SnapEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RelativeMonitorAnchor {
    pub edge: SnapEdge,
    pub normalized_offset: f64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EdgeSnapResult {
    pub rect: ScreenRect,
    pub snapped_edge: Option<SnapEdge>,
    pub anchor: RelativeMonitorAnchor,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FloatingPlacementStrategy {
    CursorMonitorAvoid {
        cursor: (i32, i32),
        size: (u32, u32),
        offset: (i32, i32),
    },
    AnchorRectAvoid {
        anchor: ScreenRect,
        size: (u32, u32),
        gap: i32,
        prefer_below: bool,
    },
    EdgeSnap {
        desired: ScreenRect,
        snap_threshold: i32,
    },
}

#[must_use]
pub fn clamp_rect_to_work_area(desired: ScreenRect, work_area: ScreenRect) -> ScreenRect {
    let req_w = desired.width.max(1);
    let req_h = desired.height.max(1);
    if work_area.is_empty() {
        return ScreenRect::new(desired.x, desired.y, req_w, req_h);
    }

    let wa_left = i64::from(work_area.x);
    let wa_top = i64::from(work_area.y);
    let wa_w = i64::from(work_area.width);
    let wa_h = i64::from(work_area.height);
    let wa_right = wa_left + wa_w;
    let wa_bottom = wa_top + wa_h;

    let (x, width) = if i64::from(req_w) >= wa_w {
        (wa_left, work_area.width)
    } else {
        let max_x = wa_right - i64::from(req_w);
        (i64::from(desired.x).clamp(wa_left, max_x), req_w)
    };

    let (y, height) = if i64::from(req_h) >= wa_h {
        (wa_top, work_area.height)
    } else {
        let max_y = wa_bottom - i64::from(req_h);
        (i64::from(desired.y).clamp(wa_top, max_y), req_h)
    };

    ScreenRect::new(
        x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width,
        height,
    )
}

#[must_use]
pub fn place_cursor_monitor_avoid(
    cursor: (i32, i32),
    size: (u32, u32),
    offset: (i32, i32),
    work_area: ScreenRect,
) -> ScreenRect {
    let w = size.0.max(1);
    let h = size.1.max(1);
    let mut x = i64::from(cursor.0) + i64::from(offset.0);
    let mut y = i64::from(cursor.1) + i64::from(offset.1);

    if !work_area.is_empty() {
        let wa_left = i64::from(work_area.x);
        let wa_top = i64::from(work_area.y);
        let wa_right = wa_left + i64::from(work_area.width);
        let wa_bottom = wa_top + i64::from(work_area.height);

        if x + i64::from(w) > wa_right {
            let flipped_x = i64::from(cursor.0) - i64::from(offset.0.abs()) - i64::from(w);
            if flipped_x >= wa_left {
                x = flipped_x;
            }
        }
        if y + i64::from(h) > wa_bottom {
            let flipped_y = i64::from(cursor.1) - i64::from(offset.1.abs()) - i64::from(h);
            if flipped_y >= wa_top {
                y = flipped_y;
            }
        }
    }

    let candidate = ScreenRect::new(
        x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        w,
        h,
    );
    clamp_rect_to_work_area(candidate, work_area)
}

#[must_use]
pub fn place_anchor_rect_avoid(
    anchor: ScreenRect,
    size: (u32, u32),
    gap: i32,
    prefer_below: bool,
    work_area: ScreenRect,
) -> ScreenRect {
    let w = size.0.max(1);
    let h = size.1.max(1);
    let gap64 = i64::from(gap);

    let y_below = i64::from(anchor.y) + i64::from(anchor.height) + gap64;
    let y_above = i64::from(anchor.y) - gap64 - i64::from(h);

    let y = if work_area.is_empty() {
        if prefer_below { y_below } else { y_above }
    } else {
        let wa_top = i64::from(work_area.y);
        let wa_bottom = wa_top + i64::from(work_area.height);
        let below_fits = y_below >= wa_top && y_below + i64::from(h) <= wa_bottom;
        let above_fits = y_above >= wa_top && y_above + i64::from(h) <= wa_bottom;

        if prefer_below {
            if below_fits {
                y_below
            } else if above_fits {
                y_above
            } else {
                let space_below = wa_bottom - (i64::from(anchor.y) + i64::from(anchor.height));
                let space_above = i64::from(anchor.y) - wa_top;
                if space_above > space_below {
                    y_above
                } else {
                    y_below
                }
            }
        } else if above_fits {
            y_above
        } else if below_fits {
            y_below
        } else {
            let space_below = wa_bottom - (i64::from(anchor.y) + i64::from(anchor.height));
            let space_above = i64::from(anchor.y) - wa_top;
            if space_below > space_above {
                y_below
            } else {
                y_above
            }
        }
    };

    let candidate = ScreenRect::new(
        anchor.x,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        w,
        h,
    );
    clamp_rect_to_work_area(candidate, work_area)
}

#[must_use]
pub fn solve_edge_snap(
    desired: ScreenRect,
    work_area: ScreenRect,
    snap_threshold: i32,
) -> EdgeSnapResult {
    let mut rect = clamp_rect_to_work_area(desired, work_area);
    if work_area.is_empty() {
        return EdgeSnapResult {
            rect,
            snapped_edge: None,
            anchor: RelativeMonitorAnchor {
                edge: SnapEdge::Left,
                normalized_offset: 0.0,
            },
        };
    }

    let wa_left = i64::from(work_area.x);
    let wa_top = i64::from(work_area.y);
    let wa_w = i64::from(work_area.width);
    let wa_h = i64::from(work_area.height);
    let wa_right = wa_left + wa_w;
    let wa_bottom = wa_top + wa_h;

    let rx = i64::from(rect.x);
    let ry = i64::from(rect.y);
    let rw = i64::from(rect.width);
    let rh = i64::from(rect.height);

    let d_left = (rx - wa_left).abs();
    let d_right = (wa_right - (rx + rw)).abs();
    let d_top = (ry - wa_top).abs();
    let d_bottom = (wa_bottom - (ry + rh)).abs();

    let candidates = [
        (SnapEdge::Left, d_left),
        (SnapEdge::Right, d_right),
        (SnapEdge::Top, d_top),
        (SnapEdge::Bottom, d_bottom),
    ];

    let nearest = candidates
        .iter()
        .copied()
        .min_by_key(|(_, dist)| *dist)
        .unwrap_or((SnapEdge::Left, 0));

    let thresh = i64::from(snap_threshold.max(0));
    let snapped_edge = if nearest.1 <= thresh {
        let edge = nearest.0;
        match edge {
            SnapEdge::Left => rect.x = work_area.x,
            SnapEdge::Right => {
                let snapped_x = (wa_right - rw).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
                rect.x = snapped_x as i32;
            }
            SnapEdge::Top => rect.y = work_area.y,
            SnapEdge::Bottom => {
                let snapped_y = (wa_bottom - rh).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
                rect.y = snapped_y as i32;
            }
        }
        Some(edge)
    } else {
        None
    };

    let anchor_edge = snapped_edge.unwrap_or(nearest.0);
    let normalized_offset = match anchor_edge {
        SnapEdge::Left | SnapEdge::Right => {
            let avail = wa_h - rh;
            if avail <= 0 {
                0.0
            } else {
                ((i64::from(rect.y) - wa_top) as f64 / avail as f64).clamp(0.0, 1.0)
            }
        }
        SnapEdge::Top | SnapEdge::Bottom => {
            let avail = wa_w - rw;
            if avail <= 0 {
                0.0
            } else {
                ((i64::from(rect.x) - wa_left) as f64 / avail as f64).clamp(0.0, 1.0)
            }
        }
    };

    EdgeSnapResult {
        rect,
        snapped_edge,
        anchor: RelativeMonitorAnchor {
            edge: anchor_edge,
            normalized_offset,
        },
    }
}

#[must_use]
pub fn restore_from_relative_anchor(
    size: (u32, u32),
    anchor: RelativeMonitorAnchor,
    work_area: ScreenRect,
) -> ScreenRect {
    let w = size.0.max(1);
    let h = size.1.max(1);
    if work_area.is_empty() {
        return ScreenRect::new(0, 0, w, h);
    }

    let wa_left = i64::from(work_area.x);
    let wa_top = i64::from(work_area.y);
    let wa_w = i64::from(work_area.width);
    let wa_h = i64::from(work_area.height);
    let clamped_w = i64::from(w).min(wa_w);
    let clamped_h = i64::from(h).min(wa_h);
    let t = if anchor.normalized_offset.is_finite() {
        anchor.normalized_offset.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let (x, y) = match anchor.edge {
        SnapEdge::Left => {
            let avail_h = (wa_h - clamped_h).max(0);
            let off_y = (avail_h as f64 * t).round() as i64;
            (wa_left, wa_top + off_y)
        }
        SnapEdge::Right => {
            let avail_h = (wa_h - clamped_h).max(0);
            let off_y = (avail_h as f64 * t).round() as i64;
            (wa_left + wa_w - clamped_w, wa_top + off_y)
        }
        SnapEdge::Top => {
            let avail_w = (wa_w - clamped_w).max(0);
            let off_x = (avail_w as f64 * t).round() as i64;
            (wa_left + off_x, wa_top)
        }
        SnapEdge::Bottom => {
            let avail_w = (wa_w - clamped_w).max(0);
            let off_x = (avail_w as f64 * t).round() as i64;
            (wa_left + off_x, wa_top + wa_h - clamped_h)
        }
    };

    let candidate = ScreenRect::new(
        x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        clamped_w as u32,
        clamped_h as u32,
    );
    clamp_rect_to_work_area(candidate, work_area)
}

#[must_use]
pub fn resolve_floating_placement(
    strategy: &FloatingPlacementStrategy,
    work_area: ScreenRect,
) -> ScreenRect {
    match *strategy {
        FloatingPlacementStrategy::CursorMonitorAvoid {
            cursor,
            size,
            offset,
        } => place_cursor_monitor_avoid(cursor, size, offset, work_area),
        FloatingPlacementStrategy::AnchorRectAvoid {
            anchor,
            size,
            gap,
            prefer_below,
        } => place_anchor_rect_avoid(anchor, size, gap, prefer_below, work_area),
        FloatingPlacementStrategy::EdgeSnap {
            desired,
            snap_threshold,
        } => solve_edge_snap(desired, work_area, snap_threshold).rect,
    }
}

#[must_use]
pub fn all_monitors() -> Vec<MonitorWorkArea> {
    #[cfg(windows)]
    {
        win32_monitors::all_monitors()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        linux_monitors::all_monitors()
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        Vec::new()
    }
}

#[must_use]
pub fn enumerate_monitors() -> Vec<MonitorBounds> {
    all_monitors()
        .into_iter()
        .map(MonitorBounds::from)
        .collect()
}

#[must_use]
pub fn monitor_for_physical_point_in(
    monitors: &[MonitorBounds],
    x: i32,
    y: i32,
) -> Option<MonitorBounds> {
    if monitors.is_empty() {
        return None;
    }
    if let Some(hit) = monitors
        .iter()
        .copied()
        .find(|m| m.contains_physical_point(x, y))
    {
        return Some(hit);
    }
    let px = i64::from(x);
    let py = i64::from(y);
    monitors.iter().copied().min_by_key(|m| {
        let left = i64::from(m.monitor_rect.x);
        let top = i64::from(m.monitor_rect.y);
        let right = left + i64::from(m.monitor_rect.width.max(1)) - 1;
        let bottom = top + i64::from(m.monitor_rect.height.max(1)) - 1;
        let dx = if px < left {
            left - px
        } else if px > right {
            px - right
        } else {
            0
        };
        let dy = if py < top {
            top - py
        } else if py > bottom {
            py - bottom
        } else {
            0
        };
        let dist_sq = dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy));
        (dist_sq, u8::from(!m.is_primary))
    })
}

#[must_use]
pub fn monitor_for_logical_point_in(
    monitors: &[MonitorBounds],
    x: f64,
    y: f64,
) -> Option<MonitorBounds> {
    if monitors.is_empty() {
        return None;
    }
    if !x.is_finite() || !y.is_finite() {
        return monitors
            .iter()
            .copied()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first().copied());
    }
    if let Some(hit) = monitors
        .iter()
        .copied()
        .find(|m| m.contains_logical_point(x, y))
    {
        return Some(hit);
    }
    monitors.iter().copied().min_by(|a, b| {
        let dist_sq = |m: &MonitorBounds| {
            let (left, top, right, bottom) = m.logical_monitor_edges();
            let dx = if x < left {
                left - x
            } else if x > right {
                x - right
            } else {
                0.0
            };
            let dy = if y < top {
                top - y
            } else if y > bottom {
                y - bottom
            } else {
                0.0
            };
            dx * dx + dy * dy
        };
        dist_sq(a)
            .total_cmp(&dist_sq(b))
            .then_with(|| u8::from(!a.is_primary).cmp(&u8::from(!b.is_primary)))
    })
}

#[must_use]
pub fn monitor_for_physical_point(x: i32, y: i32) -> Option<MonitorBounds> {
    #[cfg(windows)]
    {
        win32_monitors::work_area_for_point(x, y).map(MonitorBounds::from)
    }
    #[cfg(not(windows))]
    {
        let monitors = enumerate_monitors();
        monitor_for_physical_point_in(&monitors, x, y)
    }
}

#[must_use]
pub fn monitor_for_logical_point(x: f64, y: f64) -> Option<MonitorBounds> {
    let monitors = enumerate_monitors();
    monitor_for_logical_point_in(&monitors, x, y)
}

#[must_use]
pub fn work_area_for_point(x: i32, y: i32) -> Option<MonitorWorkArea> {
    monitor_for_physical_point(x, y).map(MonitorWorkArea::from)
}

#[cfg(windows)]
pub(crate) mod win32_monitors {
    use super::*;
    use ::windows::Win32::Foundation::{LPARAM, POINT, RECT};
    use ::windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint,
    };
    use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use ::windows::core::BOOL;

    const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

    fn rect_to_screen_rect(rc: RECT) -> ScreenRect {
        ScreenRect::new(
            rc.left,
            rc.top,
            (rc.right - rc.left).max(0) as u32,
            (rc.bottom - rc.top).max(0) as u32,
        )
    }

    pub(crate) fn query_hmonitor(hmonitor: HMONITOR) -> Option<MonitorWorkArea> {
        let mut mi = MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(hmonitor, &mut mi) }.as_bool() {
            return None;
        }
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale_factor =
            if unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
                .is_ok()
                && dpi_x > 0
            {
                f64::from(dpi_x) / 96.0
            } else {
                1.0
            };
        Some(MonitorWorkArea {
            monitor_bounds: rect_to_screen_rect(mi.rcMonitor),
            work_area: rect_to_screen_rect(mi.rcWork),
            scale_factor,
            is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0,
        })
    }

    unsafe extern "system" fn enum_monitor_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _clip_rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        crate::crash_guard::guard_ffi_callback(
            "enum_monitor_proc",
            || format!("hmonitor=0x{:X}", hmonitor.0 as usize),
            || {
                if let Some(area) = query_hmonitor(hmonitor) {
                    // SAFETY: `lparam` 由 `all_monitors` 传入当前栈帧有效 `Vec<MonitorWorkArea>` 指针。
                    let list = unsafe { &mut *(lparam.0 as *mut Vec<MonitorWorkArea>) };
                    list.push(area);
                }
                BOOL(1)
            },
            || BOOL(0),
        )
    }

    pub(crate) fn all_monitors() -> Vec<MonitorWorkArea> {
        let mut list = Vec::new();
        let list_ptr = (&raw mut list) as isize;
        // SAFETY: `enum_monitor_proc` 仅在 `EnumDisplayMonitors` 同步枚举期间解引用 `list_ptr`。
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(enum_monitor_proc), LPARAM(list_ptr));
        }
        list
    }

    pub(crate) fn work_area_for_point(x: i32, y: i32) -> Option<MonitorWorkArea> {
        let hmonitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        if hmonitor.is_invalid() {
            return None;
        }
        query_hmonitor(hmonitor)
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod linux_monitors {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as RandrConnectionExt;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    use x11rb::xcb_ffi::XCBConnection;

    fn query_x11_struts(
        conn: &XCBConnection,
        root: u32,
        root_w: u32,
        root_h: u32,
    ) -> Vec<crate::monitor_topology::X11StrutPartial> {
        let Some(client_list_atom) = conn
            .intern_atom(false, b"_NET_CLIENT_LIST")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
        else {
            return Vec::new();
        };
        let strut_partial_atom = conn
            .intern_atom(false, b"_NET_WM_STRUT_PARTIAL")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);
        let strut_atom = conn
            .intern_atom(false, b"_NET_WM_STRUT")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        let clients: Vec<u32> = conn
            .get_property(false, root, client_list_atom, AtomEnum::WINDOW, 0, 1024)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default();

        let mut struts = Vec::new();
        for win in clients {
            let mut parsed = None;
            if let Some(atom) = strut_partial_atom {
                if let Some(vals) = conn
                    .get_property(false, win, atom, AtomEnum::CARDINAL, 0, 12)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|r| r.value32().map(Iterator::collect::<Vec<u32>>))
                {
                    parsed = crate::monitor_topology::X11StrutPartial::from_cardinals(
                        &vals, root_w, root_h,
                    );
                }
            }
            if parsed.is_none() {
                if let Some(atom) = strut_atom {
                    if let Some(vals) = conn
                        .get_property(false, win, atom, AtomEnum::CARDINAL, 0, 4)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .and_then(|r| r.value32().map(Iterator::collect::<Vec<u32>>))
                    {
                        parsed = crate::monitor_topology::X11StrutPartial::from_cardinals(
                            &vals, root_w, root_h,
                        );
                    }
                }
            }
            if let Some(strut) = parsed {
                struts.push(strut);
            }
        }
        struts
    }

    fn query_x11_monitors() -> Option<Vec<MonitorWorkArea>> {
        let (conn, screen_num) = XCBConnection::connect(None).ok()?;
        let screen = conn.setup().roots.get(screen_num)?;
        let root = screen.root;
        let root_w = u32::from(screen.width_in_pixels.max(1));
        let root_h = u32::from(screen.height_in_pixels.max(1));

        let net_workarea_atom = conn
            .intern_atom(false, b"_NET_WORKAREA")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let global_work_area = conn
            .get_property(false, root, net_workarea_atom, AtomEnum::CARDINAL, 0, 4)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|reply| {
                let mut vals = reply.value32()?;
                let x = vals.next()? as i32;
                let y = vals.next()? as i32;
                let w = vals.next()?;
                let h = vals.next()?;
                (w > 0 && h > 0).then_some(ScreenRect::new(x, y, w, h))
            });

        let xresources = conn
            .get_property(
                false,
                root,
                AtomEnum::RESOURCE_MANAGER,
                AtomEnum::STRING,
                0,
                16_384,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|reply| String::from_utf8(reply.value).ok());
        let env_scale = std::env::var("GDK_SCALE")
            .ok()
            .or_else(|| std::env::var("QT_SCALE_FACTOR").ok());
        let struts = query_x11_struts(&conn, root, root_w, root_h);

        if let Ok(cookie) = conn.randr_get_monitors(root, true) {
            if let Ok(reply) = cookie.reply() {
                if !reply.monitors.is_empty() {
                    let monitors = reply
                        .monitors
                        .iter()
                        .map(|mon| {
                            let bounds = ScreenRect::new(
                                i32::from(mon.x),
                                i32::from(mon.y),
                                u32::from(mon.width.max(1)),
                                u32::from(mon.height.max(1)),
                            );
                            let work_area = crate::monitor_topology::compute_x11_monitor_work_area(
                                bounds,
                                mon.primary,
                                global_work_area,
                                &struts,
                                root_w,
                                root_h,
                            );
                            let scale_factor = crate::monitor_topology::resolve_x11_scale_factor(
                                xresources.as_deref(),
                                env_scale.as_deref(),
                                bounds.width,
                                bounds.height,
                                mon.width_in_millimeters,
                                mon.height_in_millimeters,
                            );
                            MonitorWorkArea {
                                monitor_bounds: bounds,
                                work_area,
                                scale_factor,
                                is_primary: mon.primary,
                            }
                        })
                        .collect();
                    return Some(monitors);
                }
            }
        }

        let bounds = ScreenRect::new(0, 0, root_w, root_h);
        let work_area = crate::monitor_topology::compute_x11_monitor_work_area(
            bounds,
            true,
            global_work_area,
            &struts,
            root_w,
            root_h,
        );
        let scale_factor = crate::monitor_topology::resolve_x11_scale_factor(
            xresources.as_deref(),
            env_scale.as_deref(),
            root_w,
            root_h,
            u32::from(screen.width_in_millimeters),
            u32::from(screen.height_in_millimeters),
        );
        Some(vec![MonitorWorkArea {
            monitor_bounds: bounds,
            work_area,
            scale_factor,
            is_primary: true,
        }])
    }

    pub(crate) fn all_monitors() -> Vec<MonitorWorkArea> {
        let prefer_x11 = matches!(
            crate::linux_backend::active_linux_backend(),
            Some(crate::linux_backend::LinuxBackendKind::X11)
        ) || (std::env::var_os("WAYLAND_DISPLAY").is_none()
            && std::env::var_os("DISPLAY").is_some());

        if prefer_x11 {
            if let Some(monitors) = query_x11_monitors() {
                return monitors;
            }
        }

        if let Some(metrics) = crate::wayland_logic::primary_output_metrics() {
            let bounds = ScreenRect::new(
                0,
                0,
                metrics.physical_width.max(1),
                metrics.physical_height.max(1),
            );
            return vec![MonitorWorkArea {
                monitor_bounds: bounds,
                work_area: bounds,
                scale_factor: f64::from(metrics.scale_factor.max(1.0)),
                is_primary: true,
            }];
        }

        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_defaults_and_win32_ex_style_bits() {
        let std_policy = FloatingWindowPolicy::for_role(WindowRole::Standard);
        assert_eq!(std_policy.win32_ex_style_bits(), 0);
        assert!(!std_policy.draggable);

        let ghost = FloatingWindowPolicy::for_role(WindowRole::Ghost);
        assert_eq!(ghost, FloatingWindowPolicy::ghost_default());
        assert!(ghost.no_activate);
        assert!(ghost.always_on_top);
        assert!(ghost.skip_taskbar);
        assert!(ghost.click_through);
        assert!(!ghost.draggable);
        assert_eq!(
            ghost.win32_ex_style_bits(),
            WIN32_WS_EX_NOACTIVATE
                | WIN32_WS_EX_TOPMOST
                | WIN32_WS_EX_TOOLWINDOW
                | WIN32_WS_EX_LAYERED
                | WIN32_WS_EX_TRANSPARENT
        );

        let island = FloatingWindowPolicy::for_role(WindowRole::FloatingIsland);
        assert_eq!(island, FloatingWindowPolicy::floating_island_default());
        assert!(island.no_activate);
        assert!(island.always_on_top);
        assert!(island.skip_taskbar);
        assert!(!island.click_through);
        assert!(island.draggable);
        assert_eq!(
            island.win32_ex_style_bits(),
            0x0800_0000 | 0x0000_0008 | 0x0000_0080
        );
    }

    #[test]
    fn clamp_rect_protects_zero_size_and_oversized_windows() {
        let work = ScreenRect::new(0, 0, 1920, 1040);

        let zero = clamp_rect_to_work_area(ScreenRect::new(100, 100, 0, 0), work);
        assert_eq!(zero, ScreenRect::new(100, 100, 1, 1));

        let oversized = clamp_rect_to_work_area(ScreenRect::new(-50, -30, 3000, 2000), work);
        assert_eq!(oversized, work);
    }

    #[test]
    fn clamp_and_avoid_handle_negative_coordinate_monitors_and_four_side_taskbars() {
        let neg_work = ScreenRect::new(-1920 + 60, 32, 1920 - 100, 1080 - 80);

        let placed = place_cursor_monitor_avoid((-100, 1020), (200, 120), (16, 16), neg_work);
        assert_eq!(placed.width, 200);
        assert_eq!(placed.height, 120);
        assert!(placed.x >= neg_work.x);
        assert!(placed.x + placed.width as i32 <= neg_work.x + neg_work.width as i32);
        assert!(placed.y >= neg_work.y);
        assert!(placed.y + placed.height as i32 <= neg_work.y + neg_work.height as i32);
        assert!(placed.x < -100);
        assert!(placed.y < 1020);
    }

    #[test]
    fn anchor_rect_avoid_flips_when_below_overflows() {
        let work = ScreenRect::new(0, 40, 1920, 1000);
        let anchor_near_bottom = ScreenRect::new(500, 960, 120, 32);

        let placed = place_anchor_rect_avoid(anchor_near_bottom, (220, 160), 8, true, work);
        assert_eq!(placed.x, 500);
        assert_eq!(placed.y, 792);

        let anchor_near_top = ScreenRect::new(500, 60, 120, 32);
        let placed_below = place_anchor_rect_avoid(anchor_near_top, (220, 160), 8, false, work);
        assert_eq!(placed_below.y, 100);
    }

    #[test]
    fn edge_snap_and_mixed_dpi_anchor_restoration() {
        let work_1080p = ScreenRect::new(0, 0, 1920, 1040);
        let desired = ScreenRect::new(1690, 500, 220, 48);
        let snap = solve_edge_snap(desired, work_1080p, 24);
        assert_eq!(snap.snapped_edge, Some(SnapEdge::Right));
        assert_eq!(snap.rect.x, 1920 - 220);
        assert_eq!(snap.rect.y, 500);
        assert_eq!(snap.anchor.edge, SnapEdge::Right);

        let work_4k = ScreenRect::new(-3840, 0, 3840, 2080);
        let restored = restore_from_relative_anchor((440, 96), snap.anchor, work_4k);
        assert_eq!(restored.x, -440);
        assert_eq!(restored.width, 440);
        assert_eq!(restored.height, 96);
        assert!((restored.y - 1000).abs() <= 2);

        let via_dispatch = resolve_floating_placement(
            &FloatingPlacementStrategy::EdgeSnap {
                desired: ScreenRect::new(10, 400, 200, 40),
                snap_threshold: 20,
            },
            work_1080p,
        );
        assert_eq!(via_dispatch.x, 0);
    }

    #[test]
    fn win32_click_through_ex_style_sets_and_clears_layered_and_transparent() {
        let base = WIN32_WS_EX_NOACTIVATE | WIN32_WS_EX_TOPMOST | WIN32_WS_EX_TOOLWINDOW;
        let enabled = win32_click_through_ex_style(base, true);
        assert_ne!(enabled & WIN32_WS_EX_LAYERED, 0);
        assert_ne!(enabled & WIN32_WS_EX_TRANSPARENT, 0);
        assert_eq!(
            enabled,
            base | WIN32_WS_EX_LAYERED | WIN32_WS_EX_TRANSPARENT
        );

        let disabled = win32_click_through_ex_style(enabled, false);
        assert_eq!(disabled & WIN32_WS_EX_LAYERED, 0);
        assert_eq!(disabled & WIN32_WS_EX_TRANSPARENT, 0);
        assert_eq!(disabled, base);
    }

    #[test]
    fn ghost_purpose_policy_constructors_preserve_isolation_identity() {
        let drag = FloatingWindowPolicy::drag_proxy_default();
        let custom_a = FloatingWindowPolicy::ghost_with_purpose(GhostPurpose::Custom(101));
        let custom_b = FloatingWindowPolicy::ghost_with_purpose(GhostPurpose::Custom(202));

        assert_eq!(drag.ghost_purpose, Some(GhostPurpose::DragProxy));
        assert_eq!(custom_a.ghost_purpose, Some(GhostPurpose::Custom(101)));
        assert_eq!(custom_b.ghost_purpose, Some(GhostPurpose::Custom(202)));
        assert_ne!(drag.ghost_purpose, custom_a.ghost_purpose);
        assert_ne!(custom_a.ghost_purpose, custom_b.ghost_purpose);
        assert!(drag.click_through);
        assert_ne!(drag.win32_ex_style_bits() & WIN32_WS_EX_LAYERED, 0);
        assert_ne!(drag.win32_ex_style_bits() & WIN32_WS_EX_TRANSPARENT, 0);
    }

    #[test]
    fn monitor_bounds_point_lookup_hits_taskbar_region_and_mixed_dpi_monitors() {
        let primary = MonitorBounds {
            monitor_rect: ScreenRect::new(0, 0, 1920, 1080),
            work_area: ScreenRect::new(0, 0, 1920, 1032),
            scale_factor: 1.0,
            is_primary: true,
        };
        let secondary = MonitorBounds {
            monitor_rect: ScreenRect::new(-3840, 0, 3840, 2160),
            work_area: ScreenRect::new(-3840, 40, 3840, 2120),
            scale_factor: 2.0,
            is_primary: false,
        };
        let monitors = [primary, secondary];

        assert!(!primary.work_area_contains_physical_point(960, 1060));
        assert!(primary.contains_physical_point(960, 1060));
        let hit_taskbar = monitor_for_physical_point_in(&monitors, 960, 1060).unwrap();
        assert_eq!(hit_taskbar, primary);

        assert!(!secondary.work_area_contains_physical_point(-100, 16));
        assert!(secondary.contains_physical_point(-100, 16));
        let hit_secondary = monitor_for_physical_point_in(&monitors, -100, 16).unwrap();
        assert_eq!(hit_secondary, secondary);

        let logical_secondary = monitor_for_logical_point_in(&monitors, -500.0, 10.0).unwrap();
        assert_eq!(logical_secondary, secondary);
        let logical_primary_taskbar =
            monitor_for_logical_point_in(&monitors, 500.0, 1060.0).unwrap();
        assert_eq!(logical_primary_taskbar, primary);

        let nearest = monitor_for_physical_point_in(&monitors, 2500, 500).unwrap();
        assert_eq!(nearest, primary);
    }

    #[test]
    fn fullscreen_state_machine_enters_idempotently_and_restores_losslessly() {
        let mut sm = FullscreenStateMachine::default();
        assert!(!sm.is_fullscreen());
        assert!(sm.exit().is_none());

        let snapshot = Win32FullscreenSnapshot {
            style: 0x00CF_0000,
            ex_style: 0x0004_0100,
            was_maximized: true,
            outer_rect: ScreenRect::new(120, 80, 1280, 720),
        };
        let monitor_rect = ScreenRect::new(0, 0, 1920, 1080);

        let enter = sm.enter(snapshot, monitor_rect).unwrap();
        assert!(sm.is_fullscreen());
        assert_eq!(enter.target_rect, monitor_rect);
        assert_eq!(enter.style & FullscreenStateMachine::STRIP_STYLE_MASK, 0);
        assert_eq!(
            enter.ex_style & FullscreenStateMachine::STRIP_EX_STYLE_MASK,
            0
        );
        assert_eq!(sm.saved_snapshot(), Some(snapshot));

        let bogus_snapshot = Win32FullscreenSnapshot {
            style: 0,
            ex_style: 0,
            was_maximized: false,
            outer_rect: monitor_rect,
        };
        assert!(sm.enter(bogus_snapshot, monitor_rect).is_none());
        assert_eq!(sm.saved_snapshot(), Some(snapshot));

        let restore = sm.exit().unwrap();
        assert!(!sm.is_fullscreen());
        assert!(sm.saved_snapshot().is_none());
        assert_eq!(restore.style, snapshot.style);
        assert_eq!(restore.ex_style, snapshot.ex_style);
        assert_eq!(restore.outer_rect, snapshot.outer_rect);
        assert!(restore.was_maximized);

        assert!(sm.exit().is_none());
    }
}
