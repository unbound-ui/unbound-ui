use std::path::PathBuf;
use std::time::{Duration, Instant};

use unbound_math::{Rect, Vec2};

use crate::window::{ScreenRect, WindowConfig, WindowPosition};
use crate::windows::{WindowId, WindowRegistry};

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayWindowSpec {
    pub base: WindowConfig,
    pub transparent: bool,
    pub always_on_top: bool,
    pub click_through: bool,
    pub skip_taskbar: bool,
    pub no_activate: bool,
    pub owner_window: Option<WindowId>,
    pub anchor_rect: Option<ScreenRect>,
}

impl Default for OverlayWindowSpec {
    fn default() -> Self {
        Self {
            base: WindowConfig {
                decorations: false,
                resizable: false,
                ..WindowConfig::default()
            },
            transparent: true,
            always_on_top: true,
            click_through: true,
            skip_taskbar: true,
            no_activate: true,
            owner_window: None,
            anchor_rect: None,
        }
    }
}

impl OverlayWindowSpec {
    #[must_use]
    pub fn debugger_overlay(title: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            base: WindowConfig::default()
                .with_title(title)
                .with_size(width, height),
            transparent: true,
            always_on_top: true,
            click_through: true,
            skip_taskbar: true,
            no_activate: true,
            owner_window: None,
            anchor_rect: None,
        }
    }

    #[must_use]
    pub fn utility_floating(title: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            base: WindowConfig {
                title: title.into(),
                width,
                height,
                resizable: true,
                decorations: false,
                min_width: 240,
                min_height: 160,
                visible: true,
                refresh: crate::pacing::REFRESH_120,
                position: WindowPosition::CenterActiveMonitor,
                initial_position: None,
                initial_maximized: false,
                surface_alpha: crate::window::SurfaceAlpha::Opaque,
                backdrop: None,
                ..WindowConfig::default()
            },
            transparent: false,
            always_on_top: false,
            click_through: false,
            skip_taskbar: false,
            no_activate: false,
            owner_window: None,
            anchor_rect: None,
        }
    }

    #[must_use]
    pub const fn win32_ex_style_bits(&self) -> u32 {
        const WS_EX_TOPMOST: u32 = 0x0000_0008;
        const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
        const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
        const WS_EX_LAYERED: u32 = 0x0008_0000;
        const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

        let mut bits = 0u32;
        if self.transparent {
            bits |= WS_EX_LAYERED;
        }
        if self.always_on_top {
            bits |= WS_EX_TOPMOST;
        }
        if self.click_through {
            bits |= WS_EX_TRANSPARENT;
        }
        if self.skip_taskbar {
            bits |= WS_EX_TOOLWINDOW;
        }
        if self.no_activate {
            bits |= WS_EX_NOACTIVATE;
        }
        bits
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OverlayHitDisposition {
    CaptureClient,
    PassThrough,
}

#[derive(Clone, Debug, Default)]
pub struct HitTestPassThroughPolicy {
    interactive_rects: Vec<Rect>,
    force_pass_through: bool,
}

impl HitTestPassThroughPolicy {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_interactive_rects(&mut self, rects: Vec<Rect>) {
        self.interactive_rects = rects;
    }

    pub fn set_force_pass_through(&mut self, force: bool) {
        self.force_pass_through = force;
    }

    #[must_use]
    pub fn evaluate(&self, point: Vec2) -> OverlayHitDisposition {
        if self.force_pass_through {
            return OverlayHitDisposition::PassThrough;
        }
        if self
            .interactive_rects
            .iter()
            .any(|rect| rect.contains_point(point))
        {
            OverlayHitDisposition::CaptureClient
        } else {
            OverlayHitDisposition::PassThrough
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TargetWindowFollower {
    pub target_hwnd: isize,
    pub target_bounds: Rect,
    pub target_minimized: bool,
    pub target_foreground: bool,
}

impl TargetWindowFollower {
    #[must_use]
    pub const fn new(target_hwnd: isize) -> Self {
        Self {
            target_hwnd,
            target_bounds: Rect::ZERO,
            target_minimized: false,
            target_foreground: false,
        }
    }

    pub fn update_target_state(
        &mut self,
        bounds: Rect,
        minimized: bool,
        foreground: bool,
    ) -> (bool, Rect) {
        self.target_bounds = bounds;
        self.target_minimized = minimized;
        self.target_foreground = foreground;
        let should_show = !minimized && !bounds.is_empty();
        (should_show, bounds)
    }
}

pub use crate::pacing::RenderThrottleState;

pub const DEFAULT_OCCLUSION_POLL_INTERVAL: Duration = Duration::from_millis(500);
pub const MAX_OCCLUSION_Z_ORDER_LAYERS: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OcclusionMonitor {
    minimized: bool,
    visible: bool,
    occluded: bool,
    focused: bool,
    cloaked: bool,
    poll_interval: Duration,
    last_probe: Option<Instant>,
}

impl Default for OcclusionMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl OcclusionMonitor {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            minimized: false,
            visible: true,
            occluded: false,
            focused: true,
            cloaked: false,
            poll_interval: DEFAULT_OCCLUSION_POLL_INTERVAL,
            last_probe: None,
        }
    }

    #[must_use]
    pub const fn with_poll_interval(poll_interval: Duration) -> Self {
        Self {
            minimized: false,
            visible: true,
            occluded: false,
            focused: true,
            cloaked: false,
            poll_interval,
            last_probe: None,
        }
    }

    #[must_use]
    pub const fn poll_interval(&self) -> Duration {
        self.poll_interval
    }

    pub fn evaluate_occlusion_with_cloak_bits(
        &mut self,
        window_rect: Rect,
        minimized: bool,
        visible: bool,
        focused: bool,
        cloak_bits: u32,
        z_above_opaque_rects: &[Rect],
    ) -> RenderThrottleState {
        let externally_cloaked = crate::content_shield::is_dwm_cloak_occluding_target(cloak_bits);
        self.evaluate_occlusion_with_cloaked(
            window_rect,
            minimized,
            visible,
            focused,
            externally_cloaked,
            z_above_opaque_rects,
        )
    }

    pub fn evaluate_occlusion_with_cloaked(
        &mut self,
        window_rect: Rect,
        minimized: bool,
        visible: bool,
        focused: bool,
        cloaked: bool,
        z_above_opaque_rects: &[Rect],
    ) -> RenderThrottleState {
        self.cloaked = cloaked;
        if cloaked {
            self.minimized = minimized;
            self.visible = visible;
            self.focused = focused;
            self.occluded = true;
            return RenderThrottleState::Suspended;
        }
        self.evaluate_occlusion(
            window_rect,
            minimized,
            visible,
            focused,
            z_above_opaque_rects,
        )
    }

    pub fn poll_hwnd(&mut self, hwnd: isize, now: Instant) -> Option<bool> {
        if let Some(last) = self.last_probe {
            if now.saturating_duration_since(last) < self.poll_interval {
                return None;
            }
        }
        self.last_probe = Some(now);
        let next = probe_hwnd_occluded(hwnd);
        if next != self.occluded {
            self.occluded = next;
            Some(next)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn is_cloaked(&self) -> bool {
        self.cloaked
    }

    pub fn evaluate_occlusion(
        &mut self,
        window_rect: Rect,
        minimized: bool,
        visible: bool,
        focused: bool,
        z_above_opaque_rects: &[Rect],
    ) -> RenderThrottleState {
        self.minimized = minimized;
        self.visible = visible;
        self.focused = focused;
        if minimized || !visible || window_rect.is_empty() {
            self.occluded = true;
            return RenderThrottleState::Suspended;
        }
        self.occluded = is_rect_fully_covered(window_rect, z_above_opaque_rects);
        if self.occluded {
            RenderThrottleState::Suspended
        } else {
            RenderThrottleState::Active
        }
    }

    pub fn set_occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
    }

    pub fn set_minimized(&mut self, minimized: bool) {
        self.minimized = minimized;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    #[must_use]
    pub const fn is_occluded(&self) -> bool {
        self.occluded
    }

    #[must_use]
    pub const fn is_minimized(&self) -> bool {
        self.minimized
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }
}

#[must_use]
pub fn rects_cover(target: Rect, covers: &[Rect]) -> bool {
    is_rect_fully_covered(target, covers)
}

#[must_use]
pub fn probe_hwnd_occluded(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        use ::windows::Win32::Foundation::{HWND, RECT};
        use ::windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
        use ::windows::Win32::UI::WindowsAndMessaging::{
            GW_HWNDPREV, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowRect, IsIconic,
            IsWindowVisible, WS_EX_LAYERED, WS_EX_TRANSPARENT,
        };
        use core::ffi::c_void;

        if hwnd == 0 {
            return false;
        }
        let hwnd = HWND(hwnd as *mut c_void);
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true;
            }
            let mut target_cloaked: u32 = 0;
            let target_cloaked_ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut target_cloaked).cast::<c_void>(),
                core::mem::size_of::<u32>() as u32,
            );
            if target_cloaked_ok.is_ok()
                && crate::content_shield::is_dwm_cloak_occluding_target(target_cloaked)
            {
                return true;
            }
            let mut target_rc = RECT::default();
            if GetWindowRect(hwnd, &mut target_rc).is_err() {
                return false;
            }
            let target = Rect::new(
                target_rc.left as f32,
                target_rc.top as f32,
                (target_rc.right - target_rc.left).max(0) as f32,
                (target_rc.bottom - target_rc.top).max(0) as f32,
            );
            if target.is_empty() {
                return true;
            }
            let mut opaque_covers = Vec::new();
            let mut cursor = hwnd;
            for _ in 0..MAX_OCCLUSION_Z_ORDER_LAYERS {
                let Ok(prev) = GetWindow(cursor, GW_HWNDPREV) else {
                    break;
                };
                if prev.0.is_null() {
                    break;
                }
                cursor = prev;
                if !IsWindowVisible(prev).as_bool() || IsIconic(prev).as_bool() {
                    continue;
                }
                let ex_style = GetWindowLongW(prev, GWL_EXSTYLE) as u32;
                if (ex_style & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)) != 0 {
                    continue;
                }
                let mut cloaked: u32 = 0;
                let cloaked_ok = DwmGetWindowAttribute(
                    prev,
                    DWMWA_CLOAKED,
                    (&raw mut cloaked).cast::<c_void>(),
                    core::mem::size_of::<u32>() as u32,
                );
                if cloaked_ok.is_ok() && cloaked != 0 {
                    continue;
                }
                let mut rc = RECT::default();
                if GetWindowRect(prev, &mut rc).is_ok() {
                    let cover = Rect::new(
                        rc.left as f32,
                        rc.top as f32,
                        (rc.right - rc.left).max(0) as f32,
                        (rc.bottom - rc.top).max(0) as f32,
                    );
                    if !cover.is_empty() {
                        opaque_covers.push(cover);
                    }
                }
            }
            rects_cover(target, &opaque_covers)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

#[must_use]
pub fn is_rect_fully_covered(target: Rect, covers: &[Rect]) -> bool {
    if target.is_empty() {
        return true;
    }
    for (idx, cover) in covers.iter().enumerate() {
        let clip = target.intersect(cover);
        if clip.is_empty() {
            continue;
        }
        if clip == target {
            return true;
        }
        let rest = &covers[idx + 1..];
        let top = Rect::new(
            target.origin.x,
            target.origin.y,
            target.size.x,
            clip.origin.y - target.origin.y,
        );
        let bottom = Rect::new(
            target.origin.x,
            clip.max().y,
            target.size.x,
            target.max().y - clip.max().y,
        );
        let left = Rect::new(
            target.origin.x,
            clip.origin.y,
            clip.origin.x - target.origin.x,
            clip.size.y,
        );
        let right = Rect::new(
            clip.max().x,
            clip.origin.y,
            target.max().x - clip.max().x,
            clip.size.y,
        );
        return is_rect_fully_covered(top, rest)
            && is_rect_fully_covered(bottom, rest)
            && is_rect_fully_covered(left, rest)
            && is_rect_fully_covered(right, rest);
    }
    false
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenSleepInhibitor {
    active_leases: u32,
}

impl ScreenSleepInhibitor {
    #[must_use]
    pub const fn new() -> Self {
        Self { active_leases: 0 }
    }

    pub fn acquire(&mut self) -> bool {
        let was_zero = self.active_leases == 0;
        self.active_leases = self.active_leases.saturating_add(1);
        was_zero
    }

    pub fn release(&mut self) -> bool {
        if self.active_leases == 0 {
            return false;
        }
        self.active_leases -= 1;
        self.active_leases == 0
    }

    #[must_use]
    pub const fn active_count(&self) -> u32 {
        self.active_leases
    }

    #[must_use]
    pub const fn requires_display_on(&self) -> bool {
        self.active_leases > 0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FileDragEffect {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileDragDropBridge {
    hovering_files: Vec<PathBuf>,
    hover_pos: Vec2,
    outgoing_drag_files: Vec<PathBuf>,
    effect: FileDragEffect,
}

impl FileDragDropBridge {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_drag_enter(&mut self, files: Vec<PathBuf>, pos: Vec2) -> FileDragEffect {
        self.hovering_files = files;
        self.hover_pos = pos;
        self.effect = if self.hovering_files.is_empty() {
            FileDragEffect::None
        } else {
            FileDragEffect::Copy
        };
        self.effect
    }

    pub fn on_drag_over(&mut self, pos: Vec2) -> FileDragEffect {
        self.hover_pos = pos;
        self.effect
    }

    pub fn on_drag_leave(&mut self) {
        self.hovering_files.clear();
        self.effect = FileDragEffect::None;
    }

    pub fn on_drop(&mut self, pos: Vec2) -> Vec<PathBuf> {
        self.hover_pos = pos;
        self.effect = FileDragEffect::None;
        core::mem::take(&mut self.hovering_files)
    }

    pub fn begin_external_file_drag(&mut self, files: Vec<PathBuf>) -> bool {
        if files.is_empty() {
            return false;
        }
        self.outgoing_drag_files = files;
        true
    }

    pub fn finish_external_file_drag(&mut self) -> Vec<PathBuf> {
        core::mem::take(&mut self.outgoing_drag_files)
    }

    #[must_use]
    pub fn hovering_files(&self) -> &[PathBuf] {
        &self.hovering_files
    }

    #[must_use]
    pub const fn hover_pos(&self) -> Vec2 {
        self.hover_pos
    }
}

#[derive(Clone, Debug)]
pub struct MultiWindowHostPool<C> {
    registry: WindowRegistry<(OverlayWindowSpec, OcclusionMonitor, C)>,
    next_id: u64,
}

impl<C> Default for MultiWindowHostPool<C> {
    fn default() -> Self {
        Self {
            registry: WindowRegistry::new(),
            next_id: 1,
        }
    }
}

impl<C> MultiWindowHostPool<C> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn_window(&mut self, spec: OverlayWindowSpec, context: C) -> WindowId {
        let id = WindowId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.registry
            .insert(id, (spec, OcclusionMonitor::new(), context));
        id
    }

    pub fn close_window(&mut self, id: WindowId) -> Option<C> {
        self.registry.remove(id).map(|(_, _, ctx)| ctx)
    }

    #[must_use]
    pub fn window_count(&self) -> usize {
        self.registry.len()
    }

    #[must_use]
    pub fn primary_window(&self) -> Option<WindowId> {
        self.registry.primary()
    }

    #[must_use]
    pub fn get(&self, id: WindowId) -> Option<&(OverlayWindowSpec, OcclusionMonitor, C)> {
        self.registry.get(id)
    }

    pub fn get_mut(
        &mut self,
        id: WindowId,
    ) -> Option<&mut (OverlayWindowSpec, OcclusionMonitor, C)> {
        self.registry.get_mut(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_policy_switches_between_capture_and_passthrough() {
        let mut policy = HitTestPassThroughPolicy::new();
        policy.set_interactive_rects(vec![
            Rect::new(20.0, 20.0, 200.0, 48.0),
            Rect::new(400.0, 100.0, 300.0, 240.0),
        ]);
        assert_eq!(
            policy.evaluate(Vec2::new(50.0, 35.0)),
            OverlayHitDisposition::CaptureClient
        );
        assert_eq!(
            policy.evaluate(Vec2::new(260.0, 35.0)),
            OverlayHitDisposition::PassThrough
        );

        policy.set_force_pass_through(true);
        assert_eq!(
            policy.evaluate(Vec2::new(50.0, 35.0)),
            OverlayHitDisposition::PassThrough
        );
    }

    #[test]
    fn occlusion_monitor_detects_single_and_split_rect_coverage() {
        let win = Rect::new(100.0, 100.0, 400.0, 300.0);
        let mut monitor = OcclusionMonitor::new();

        let left_cover = Rect::new(80.0, 80.0, 220.0, 350.0);
        let right_cover = Rect::new(300.0, 80.0, 220.0, 350.0);
        let state = monitor.evaluate_occlusion(win, false, true, false, &[left_cover, right_cover]);
        assert_eq!(state, RenderThrottleState::PausedZeroCost);
        assert!(monitor.is_occluded());

        let partial_right = Rect::new(310.0, 80.0, 220.0, 350.0);
        let state2 =
            monitor.evaluate_occlusion(win, false, true, false, &[left_cover, partial_right]);
        assert_eq!(state2, RenderThrottleState::Active);
        assert!(!monitor.is_occluded());

        assert_eq!(
            monitor.evaluate_occlusion(win, true, true, true, &[]),
            RenderThrottleState::Suspended
        );
        assert_eq!(
            monitor.evaluate_occlusion(win, false, false, true, &[]),
            RenderThrottleState::Suspended
        );
    }

    #[test]
    fn sleep_inhibitor_ref_counts_leases() {
        let mut guard = ScreenSleepInhibitor::new();
        assert!(!guard.requires_display_on());
        assert!(guard.acquire());
        assert!(!guard.acquire());
        assert_eq!(guard.active_count(), 2);
        assert!(guard.requires_display_on());
        assert!(!guard.release());
        assert!(guard.release());
        assert!(!guard.requires_display_on());
    }

    #[test]
    fn file_drag_drop_bridge_handles_incoming_and_outgoing_drags() {
        let mut bridge = FileDragDropBridge::new();
        let files = vec![PathBuf::from("hero.fbx"), PathBuf::from("albedo.ktx2")];
        assert_eq!(
            bridge.on_drag_enter(files.clone(), Vec2::new(120.0, 80.0)),
            FileDragEffect::Copy
        );
        assert_eq!(bridge.hovering_files().len(), 2);
        let dropped = bridge.on_drop(Vec2::new(140.0, 90.0));
        assert_eq!(dropped, files);
        assert!(bridge.hovering_files().is_empty());

        assert!(bridge.begin_external_file_drag(vec![PathBuf::from("export.glb")]));
        assert_eq!(
            bridge.finish_external_file_drag(),
            vec![PathBuf::from("export.glb")]
        );
    }

    #[test]
    fn multi_window_host_pool_manages_primary_and_utility_windows() {
        let mut pool = MultiWindowHostPool::new();
        let main_id = pool.spawn_window(
            OverlayWindowSpec::utility_floating("Launcher", 1280, 800),
            "main_swapchain",
        );
        let tasks_id = pool.spawn_window(
            OverlayWindowSpec::utility_floating("Tasks", 480, 360),
            "tasks_swapchain",
        );
        assert_eq!(pool.window_count(), 2);
        assert_eq!(pool.primary_window(), Some(main_id));
        assert_eq!(pool.close_window(main_id), Some("main_swapchain"));
        assert_eq!(pool.primary_window(), Some(tasks_id));
    }

    #[test]
    fn occlusion_monitor_handles_rects_cover_cloaked_and_poll_interval() {
        let target = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!(rects_cover(
            target,
            &[
                Rect::new(0.0, 0.0, 50.0, 100.0),
                Rect::new(50.0, 0.0, 50.0, 100.0),
            ]
        ));
        assert!(!rects_cover(
            target,
            &[
                Rect::new(0.0, 0.0, 49.0, 100.0),
                Rect::new(50.0, 0.0, 50.0, 100.0),
            ]
        ));

        let mut monitor = OcclusionMonitor::with_poll_interval(Duration::from_millis(500));
        assert_eq!(monitor.poll_interval(), DEFAULT_OCCLUSION_POLL_INTERVAL);

        assert_eq!(
            monitor.evaluate_occlusion_with_cloaked(target, false, true, true, true, &[]),
            RenderThrottleState::Suspended
        );
        assert!(monitor.is_occluded());
        assert!(monitor.is_cloaked());

        assert_eq!(
            monitor.evaluate_occlusion_with_cloaked(target, false, true, true, false, &[]),
            RenderThrottleState::Active
        );
        assert!(!monitor.is_occluded());
        assert!(!monitor.is_cloaked());

        let t0 = Instant::now();
        assert_eq!(monitor.poll_hwnd(0, t0), None);
        assert_eq!(monitor.poll_hwnd(0, t0 + Duration::from_millis(100)), None);
        assert_eq!(monitor.poll_hwnd(0, t0 + Duration::from_millis(600)), None);
        assert!(!probe_hwnd_occluded(0));
    }

    #[test]
    fn occlusion_monitor_distinguishes_app_cloak_from_shell_and_inherited_cloak() {
        use crate::content_shield::{
            WIN32_DWM_CLOAKED_APP, WIN32_DWM_CLOAKED_INHERITED, WIN32_DWM_CLOAKED_SHELL,
        };

        let target = Rect::new(0.0, 0.0, 400.0, 300.0);
        let mut monitor = OcclusionMonitor::new();

        assert_eq!(
            monitor.evaluate_occlusion_with_cloak_bits(
                target,
                false,
                true,
                true,
                WIN32_DWM_CLOAKED_APP,
                &[],
            ),
            RenderThrottleState::Active
        );
        assert!(!monitor.is_occluded());
        assert!(!monitor.is_cloaked());

        assert_eq!(
            monitor.evaluate_occlusion_with_cloak_bits(
                target,
                false,
                true,
                true,
                WIN32_DWM_CLOAKED_SHELL,
                &[],
            ),
            RenderThrottleState::Suspended
        );
        assert!(monitor.is_occluded());
        assert!(monitor.is_cloaked());

        assert_eq!(
            monitor.evaluate_occlusion_with_cloak_bits(
                target,
                false,
                true,
                true,
                WIN32_DWM_CLOAKED_INHERITED,
                &[],
            ),
            RenderThrottleState::Suspended
        );
        assert_eq!(
            monitor.evaluate_occlusion_with_cloak_bits(
                target,
                false,
                true,
                true,
                WIN32_DWM_CLOAKED_APP | WIN32_DWM_CLOAKED_SHELL,
                &[],
            ),
            RenderThrottleState::Suspended
        );
    }
}

#[must_use]
pub fn place_popup_in_work_area(anchor_screen: Vec2, popup_size: Vec2, work_area: Rect) -> Rect {
    let w = popup_size.x.max(1.0).min(work_area.width().max(1.0));
    let h = popup_size.y.max(1.0).min(work_area.height().max(1.0));

    let mut x = anchor_screen.x;
    if x + w > work_area.max().x {
        x = anchor_screen.x - w;
    }
    x = x.clamp(
        work_area.origin.x,
        (work_area.max().x - w).max(work_area.origin.x),
    );

    let mut y = anchor_screen.y;
    if y + h > work_area.max().y {
        y = anchor_screen.y - h;
    }
    y = y.clamp(
        work_area.origin.y,
        (work_area.max().y - h).max(work_area.origin.y),
    );

    Rect::new(x, y, w, h)
}

#[must_use]
pub fn should_use_popup_host(popup_in_client: Rect, host_client_size: Vec2) -> bool {
    popup_in_client.origin.x < 0.0
        || popup_in_client.origin.y < 0.0
        || popup_in_client.max().x > host_client_size.x
        || popup_in_client.max().y > host_client_size.y
}

#[cfg(test)]
mod popup_placement_tests {
    use super::*;

    #[test]
    fn popup_flips_when_exceeding_bottom_right_and_handles_negative_monitors() {
        let work = Rect::new(-1920.0, 0.0, 1920.0, 1040.0);
        let placed =
            place_popup_in_work_area(Vec2::new(-50.0, 1000.0), Vec2::new(220.0, 180.0), work);
        assert!(placed.origin.x >= work.origin.x);
        assert!(placed.max().x <= work.max().x);
        assert!(placed.origin.y >= work.origin.y);
        assert!(placed.max().y <= work.max().y);
        assert!((placed.max().x - (-50.0)).abs() < 1e-4);
        assert!((placed.max().y - 1000.0).abs() < 1e-4);
    }

    #[test]
    fn overflow_detection_routes_only_clipping_menus_to_popup_host() {
        assert!(!should_use_popup_host(
            Rect::new(10.0, 10.0, 200.0, 150.0),
            Vec2::new(800.0, 600.0)
        ));
        assert!(should_use_popup_host(
            Rect::new(700.0, 10.0, 200.0, 150.0),
            Vec2::new(800.0, 600.0)
        ));
    }
}
