use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::drag_bridge::{
    ExternalDragFeedback, PlatformDragPayload, PlatformDragProbe, ProcessElevationLevel,
    ProcessIntegrityLevel, classify_external_drag_feedback,
};
use crate::overlay_host::FileDragEffect;
use crate::window::{Modifiers, ScreenRect};
use crate::z_order::{
    TopLevelWindowEntry, ZOrderHitTarget, ZOrderProbeFilter, resolve_topmost_window_at_point,
};

pub const VIRTUAL_EXTERNAL_OCCLUDER_HWND: isize = 0x7FFF_0001;
pub const VIRTUAL_EXTERNAL_OCCLUDER_PID: u32 = 90_001;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualExternalTarget {
    pub hwnd: Option<isize>,
    pub process_id: Option<u32>,
    pub process_name: Option<String>,
    pub integrity: ProcessIntegrityLevel,
    pub rect: ScreenRect,
    pub cursor_is_no_drop: bool,
}

impl Default for VirtualExternalTarget {
    fn default() -> Self {
        Self {
            hwnd: None,
            process_id: None,
            process_name: None,
            integrity: ProcessIntegrityLevel::Unknown,
            rect: ScreenRect::new(0, 0, 800, 600),
            cursor_is_no_drop: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VirtualExternalDropEvent {
    Enter {
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    },
    Move {
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
    },
    Drop {
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    },
    Leave {
        target_hwnd: isize,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragInterrupt {
    AltTab {
        to_external_process: bool,
    },
    TargetProcessSwitched {
        to_external_process: bool,
        target_process_id: Option<u32>,
    },
    CaptureChanged,
    RightClickCancel,
    SessionLocked,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragCategory {
    FileData,
    Tab,
    Window,
    SplitResize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDragInterruptAction {
    KeepAlive,
    CancelAndRollback(PlatformDragInterrupt),
}

impl PlatformDragInterruptAction {
    #[must_use]
    pub const fn should_cancel(self) -> bool {
        matches!(self, Self::CancelAndRollback(_))
    }
}

#[must_use]
pub const fn evaluate_drag_interrupt(
    category: PlatformDragCategory,
    interrupt: PlatformDragInterrupt,
) -> PlatformDragInterruptAction {
    match interrupt {
        PlatformDragInterrupt::CaptureChanged
        | PlatformDragInterrupt::RightClickCancel
        | PlatformDragInterrupt::SessionLocked => {
            PlatformDragInterruptAction::CancelAndRollback(interrupt)
        }
        PlatformDragInterrupt::AltTab {
            to_external_process,
        }
        | PlatformDragInterrupt::TargetProcessSwitched {
            to_external_process,
            ..
        } => match category {
            PlatformDragCategory::FileData => PlatformDragInterruptAction::KeepAlive,
            PlatformDragCategory::Tab | PlatformDragCategory::Window => {
                if to_external_process {
                    PlatformDragInterruptAction::CancelAndRollback(interrupt)
                } else {
                    PlatformDragInterruptAction::KeepAlive
                }
            }
            PlatformDragCategory::SplitResize => {
                PlatformDragInterruptAction::CancelAndRollback(interrupt)
            }
        },
    }
}

#[derive(Clone, Debug)]
struct VirtualPlatformDnDState {
    process_elevation: ProcessElevationLevel,
    process_integrity: ProcessIntegrityLevel,
    cursor_screen: (i32, i32),
    left_button_down: bool,
    modifiers: Modifiers,
    hovered_app_hwnd: Option<isize>,
    hovered_app_rect: ScreenRect,
    occluded_by_external: bool,
    external_target: VirtualExternalTarget,
    z_order_windows: Option<Vec<TopLevelWindowEntry>>,
    z_order_unsupported: bool,
    external_drop_events: VecDeque<VirtualExternalDropEvent>,
    interrupts: VecDeque<PlatformDragInterrupt>,
}

impl Default for VirtualPlatformDnDState {
    fn default() -> Self {
        Self {
            process_elevation: ProcessElevationLevel::Standard,
            process_integrity: ProcessIntegrityLevel::Medium,
            cursor_screen: (0, 0),
            left_button_down: false,
            modifiers: Modifiers::default(),
            hovered_app_hwnd: None,
            hovered_app_rect: ScreenRect::new(0, 0, 1280, 720),
            occluded_by_external: false,
            external_target: VirtualExternalTarget::default(),
            z_order_windows: None,
            z_order_unsupported: false,
            external_drop_events: VecDeque::new(),
            interrupts: VecDeque::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct VirtualPlatformDnD {
    state: Arc<Mutex<VirtualPlatformDnDState>>,
}

impl Default for VirtualPlatformDnD {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualPlatformDnD {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(VirtualPlatformDnDState::default())),
        }
    }

    #[must_use]
    pub fn medium_il() -> Self {
        Self::new()
    }

    #[must_use]
    pub fn high_il() -> Self {
        let dnd = Self::new();
        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        dnd
    }

    fn lock_state(&self) -> MutexGuard<'_, VirtualPlatformDnDState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn reset(&self) {
        *self.lock_state() = VirtualPlatformDnDState::default();
    }

    pub fn set_process_elevation(&self, elevation: ProcessElevationLevel) {
        self.lock_state().process_elevation = elevation;
    }

    pub fn set_process_integrity(&self, integrity: ProcessIntegrityLevel) {
        self.lock_state().process_integrity = integrity;
    }

    pub fn set_process_privilege(
        &self,
        elevation: ProcessElevationLevel,
        integrity: ProcessIntegrityLevel,
    ) {
        let mut guard = self.lock_state();
        guard.process_elevation = elevation;
        guard.process_integrity = integrity;
    }

    pub fn set_cursor_screen(&self, cursor_screen: (i32, i32)) {
        self.lock_state().cursor_screen = cursor_screen;
    }

    #[must_use]
    pub fn cursor_screen(&self) -> (i32, i32) {
        self.lock_state().cursor_screen
    }

    pub fn set_left_button_down(&self, down: bool) {
        self.lock_state().left_button_down = down;
    }

    #[must_use]
    pub fn left_button_down(&self) -> bool {
        self.lock_state().left_button_down
    }

    pub fn set_modifiers(&self, modifiers: Modifiers) {
        self.lock_state().modifiers = modifiers;
    }

    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.lock_state().modifiers
    }

    pub fn set_hovered_app_window(&self, hwnd: Option<isize>) {
        self.lock_state().hovered_app_hwnd = hwnd;
    }

    pub fn set_hovered_app_window_with_rect(&self, hwnd: Option<isize>, rect: ScreenRect) {
        let mut guard = self.lock_state();
        guard.hovered_app_hwnd = hwnd;
        guard.hovered_app_rect = rect;
    }

    pub fn set_occluded_by_external(&self, occluded: bool) {
        self.lock_state().occluded_by_external = occluded;
    }

    #[must_use]
    pub fn is_occluded_by_external(&self) -> bool {
        self.lock_state().occluded_by_external
    }

    pub fn set_external_target(&self, target: VirtualExternalTarget) {
        self.lock_state().external_target = target;
    }

    #[must_use]
    pub fn external_target(&self) -> VirtualExternalTarget {
        self.lock_state().external_target.clone()
    }

    pub fn set_external_target_integrity(&self, integrity: ProcessIntegrityLevel) {
        self.lock_state().external_target.integrity = integrity;
    }

    pub fn set_external_cursor_no_drop(&self, no_drop: bool) {
        self.lock_state().external_target.cursor_is_no_drop = no_drop;
    }

    pub fn set_z_order_windows(&self, windows: Option<Vec<TopLevelWindowEntry>>) {
        self.lock_state().z_order_windows = windows;
    }

    pub fn clear_z_order_windows(&self) {
        self.lock_state().z_order_windows = None;
    }

    #[must_use]
    pub fn z_order_windows(&self) -> Option<Vec<TopLevelWindowEntry>> {
        self.lock_state().z_order_windows.clone()
    }

    pub fn set_z_order_unsupported(&self, unsupported: bool) {
        self.lock_state().z_order_unsupported = unsupported;
    }

    #[must_use]
    pub fn is_z_order_unsupported(&self) -> bool {
        self.lock_state().z_order_unsupported
    }

    pub fn set_z_order_sandwich_fixture(
        &self,
        app_process_id: u32,
        bottom_app: (isize, ScreenRect),
        middle_external: (isize, u32, ScreenRect),
        top_app: (isize, ScreenRect),
    ) {
        let mut guard = self.lock_state();
        guard.z_order_unsupported = false;
        guard.occluded_by_external = false;
        guard.z_order_windows = Some(vec![
            TopLevelWindowEntry::visible_window(top_app.0, app_process_id, top_app.1),
            TopLevelWindowEntry::visible_window(
                middle_external.0,
                middle_external.1,
                middle_external.2,
            ),
            TopLevelWindowEntry::visible_window(bottom_app.0, app_process_id, bottom_app.1),
        ]);
    }

    pub fn push_external_drop_event(&self, event: VirtualExternalDropEvent) {
        self.lock_state().external_drop_events.push_back(event);
    }

    pub fn inject_external_enter(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Enter {
            target_hwnd,
            cursor_screen,
            modifiers,
            payload,
        });
    }

    pub fn inject_external_move(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Move {
            target_hwnd,
            cursor_screen,
            modifiers,
        });
    }

    pub fn inject_external_drop(
        &self,
        target_hwnd: isize,
        cursor_screen: (i32, i32),
        modifiers: Modifiers,
        payload: PlatformDragPayload,
    ) {
        self.push_external_drop_event(VirtualExternalDropEvent::Drop {
            target_hwnd,
            cursor_screen,
            modifiers,
            payload,
        });
    }

    pub fn inject_external_leave(&self, target_hwnd: isize) {
        self.push_external_drop_event(VirtualExternalDropEvent::Leave { target_hwnd });
    }

    #[must_use]
    pub fn drain_external_drop_events(&self) -> Vec<VirtualExternalDropEvent> {
        self.lock_state().external_drop_events.drain(..).collect()
    }

    #[must_use]
    pub fn pending_external_drop_event_count(&self) -> usize {
        self.lock_state().external_drop_events.len()
    }

    pub fn inject_interrupt(&self, interrupt: PlatformDragInterrupt) {
        self.lock_state().interrupts.push_back(interrupt);
    }

    #[must_use]
    pub fn drain_interrupts(&self) -> Vec<PlatformDragInterrupt> {
        self.lock_state().interrupts.drain(..).collect()
    }

    #[must_use]
    pub fn pending_interrupt_count(&self) -> usize {
        self.lock_state().interrupts.len()
    }

    #[must_use]
    pub fn drain_and_evaluate_interrupts(
        &self,
        category: PlatformDragCategory,
    ) -> PlatformDragInterruptAction {
        let events = self.drain_interrupts();
        for event in events {
            let action = evaluate_drag_interrupt(category, event);
            if action.should_cancel() {
                return action;
            }
        }
        PlatformDragInterruptAction::KeepAlive
    }

    fn resolve_z_order_locked(
        state: &VirtualPlatformDnDState,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        if state.z_order_unsupported {
            return ZOrderHitTarget::Unsupported;
        }
        if state.occluded_by_external {
            let hwnd = state
                .external_target
                .hwnd
                .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_HWND);
            let process_id = state
                .external_target
                .process_id
                .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_PID);
            return ZOrderHitTarget::ExternalWindow {
                hwnd,
                process_id,
                rect: state.external_target.rect,
            };
        }

        if let Some(ref windows) = state.z_order_windows {
            return resolve_topmost_window_at_point((screen_x, screen_y), windows, filter);
        }

        if let Some(hwnd) = state.hovered_app_hwnd {
            let allowed = !filter.is_excluded(hwnd)
                && (filter.app_target_hwnds.is_empty() || filter.app_target_hwnds.contains(&hwnd));
            if allowed {
                return ZOrderHitTarget::AppWindow {
                    hwnd,
                    rect: state.hovered_app_rect,
                };
            }
        }

        if let Some(hwnd) = state.external_target.hwnd {
            if !filter.is_excluded(hwnd) {
                return ZOrderHitTarget::ExternalWindow {
                    hwnd,
                    process_id: state
                        .external_target
                        .process_id
                        .unwrap_or(VIRTUAL_EXTERNAL_OCCLUDER_PID),
                    rect: state.external_target.rect,
                };
            }
        }

        ZOrderHitTarget::DesktopBlank
    }
}

impl PlatformDragProbe for VirtualPlatformDnD {
    fn current_process_elevation(&self) -> ProcessElevationLevel {
        self.lock_state().process_elevation
    }

    fn current_process_integrity(&self) -> ProcessIntegrityLevel {
        self.lock_state().process_integrity
    }

    fn probe_topmost_window_at_point(
        &self,
        screen_x: i32,
        screen_y: i32,
        filter: &ZOrderProbeFilter,
    ) -> ZOrderHitTarget {
        let guard = self.lock_state();
        Self::resolve_z_order_locked(&guard, screen_x, screen_y, filter)
    }

    fn probe_external_drag_feedback(
        &self,
        cursor_screen: (i32, i32),
        source_integrity: ProcessIntegrityLevel,
        negotiated_effect: FileDragEffect,
        filter: &ZOrderProbeFilter,
    ) -> ExternalDragFeedback {
        let guard = self.lock_state();
        let hit = Self::resolve_z_order_locked(&guard, cursor_screen.0, cursor_screen.1, filter);
        let cursor_is_no_drop = guard.external_target.cursor_is_no_drop;
        match hit {
            ZOrderHitTarget::ExternalWindow {
                hwnd, process_id, ..
            } => classify_external_drag_feedback(
                source_integrity,
                Some(hwnd),
                Some(process_id),
                guard.external_target.process_name.clone(),
                guard.external_target.integrity,
                cursor_is_no_drop,
                negotiated_effect,
            ),
            ZOrderHitTarget::AppWindow { .. }
            | ZOrderHitTarget::DesktopBlank
            | ZOrderHitTarget::Unsupported => classify_external_drag_feedback(
                source_integrity,
                None,
                None,
                None,
                ProcessIntegrityLevel::Unknown,
                cursor_is_no_drop,
                negotiated_effect,
            ),
        }
    }

    fn sample_elevated_drag_hover(
        &self,
        filter: &ZOrderProbeFilter,
    ) -> (bool, Option<isize>, (i32, i32)) {
        let guard = self.lock_state();
        let left_down = guard.left_button_down;
        let cursor = guard.cursor_screen;
        let hovered_app = if left_down {
            Self::resolve_z_order_locked(&guard, cursor.0, cursor.1, filter).app_hwnd()
        } else {
            None
        };
        (left_down, hovered_app, cursor)
    }

    fn enumerate_top_level_windows_z_order(&self) -> Option<Vec<TopLevelWindowEntry>> {
        let guard = self.lock_state();
        if guard.z_order_unsupported {
            return None;
        }
        guard.z_order_windows.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::drag_bridge::{
        ElevatedDropHoverPoller, ElevatedHoverPollGate, ElevatedHoverTransition,
        ExternalDropRejectReason, InProcessDragRoute, InProcessFileDragSession,
        InboundDropStrategy, NativePlatformDragProbe, select_inbound_drop_strategy,
    };

    #[test]
    fn native_probe_preserves_direct_function_behavior() {
        let probe = NativePlatformDragProbe;
        assert_eq!(
            probe.current_process_elevation(),
            crate::drag_bridge::current_process_elevation()
        );
        assert_eq!(
            probe.current_process_integrity(),
            crate::drag_bridge::current_process_integrity()
        );
        assert_eq!(
            probe.inbound_drop_strategy(),
            select_inbound_drop_strategy(crate::drag_bridge::current_process_elevation())
        );
    }

    #[test]
    fn virtual_dnd_in_process_fast_path_works_across_same_cross_and_occluded_windows() {
        let dnd = VirtualPlatformDnD::high_il();
        let filter = ZOrderProbeFilter::for_current_process().with_app_target_hwnds([100, 200]);

        let mut session = InProcessFileDragSession::new();
        let payload = PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/sample.png")]);
        assert!(session.begin(100, payload.clone(), 1, (50, 50)));

        dnd.set_hovered_app_window(Some(100));
        let route_same =
            session.update_pointer_with_probe(&dnd, (80, 90), Modifiers::default(), &filter);
        assert_eq!(
            route_same,
            Some(InProcessDragRoute::SameWindow { window_hwnd: 100 })
        );
        assert!(!session.should_handoff_to_external_ole());

        dnd.set_hovered_app_window(Some(200));
        let route_cross =
            session.update_pointer_with_probe(&dnd, (520, 180), Modifiers::default(), &filter);
        assert_eq!(
            route_cross,
            Some(InProcessDragRoute::CrossWindow {
                source_hwnd: 100,
                target_hwnd: 200,
            })
        );
        assert!(!session.should_handoff_to_external_ole());

        dnd.set_external_target(VirtualExternalTarget {
            hwnd: Some(9001),
            process_id: Some(4242),
            process_name: Some("third_party.exe".to_string()),
            integrity: ProcessIntegrityLevel::Medium,
            rect: ScreenRect::new(400, 0, 600, 600),
            cursor_is_no_drop: false,
        });
        dnd.set_occluded_by_external(true);
        let route_occluded =
            session.update_pointer_with_probe(&dnd, (520, 180), Modifiers::default(), &filter);
        assert_eq!(
            route_occluded,
            Some(InProcessDragRoute::External {
                target_hwnd: Some(9001),
                target_process_id: Some(4242),
            })
        );
        assert!(session.should_handoff_to_external_ole());

        dnd.set_occluded_by_external(false);
        let _ = session.update_pointer_with_probe(
            &dnd,
            (540, 200),
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            &filter,
        );
        let dropped = session.finish_drop().expect("in-process drop succeeds");
        assert_eq!(dropped.source_hwnd, 100);
        assert_eq!(dropped.target_hwnd, 200);
        assert!(dropped.modifiers.control);
        assert_eq!(dropped.payload, payload);
    }

    #[test]
    fn virtual_dnd_switches_medium_il_native_ole_and_high_il_wm_dropfiles() {
        let dnd = VirtualPlatformDnD::medium_il();
        assert_eq!(
            dnd.current_process_elevation(),
            ProcessElevationLevel::Standard
        );
        assert_eq!(
            dnd.current_process_integrity(),
            ProcessIntegrityLevel::Medium
        );
        assert_eq!(
            select_inbound_drop_strategy(dnd.current_process_elevation()),
            InboundDropStrategy::NativeOleDropTarget
        );
        assert_eq!(
            dnd.inbound_drop_strategy(),
            InboundDropStrategy::NativeOleDropTarget
        );

        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        assert_eq!(
            select_inbound_drop_strategy(dnd.current_process_elevation()),
            InboundDropStrategy::ElevatedWmDropFilesFallback
        );
        assert_eq!(
            dnd.inbound_drop_strategy(),
            InboundDropStrategy::ElevatedWmDropFilesFallback
        );
    }

    #[test]
    fn virtual_dnd_detects_uipi_elevation_blocked_and_normal_external_feedback() {
        let dnd = VirtualPlatformDnD::medium_il();
        let filter = ZOrderProbeFilter::for_current_process();

        dnd.set_external_target(VirtualExternalTarget {
            hwnd: Some(7701),
            process_id: Some(8801),
            process_name: Some("elevated_editor.exe".to_string()),
            integrity: ProcessIntegrityLevel::High,
            rect: ScreenRect::new(100, 100, 800, 600),
            cursor_is_no_drop: true,
        });
        let uipi_feedback = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::None,
            &filter,
        );
        assert_eq!(uipi_feedback.target_hwnd, Some(7701));
        assert_eq!(uipi_feedback.target_process_id, Some(8801));
        assert_eq!(
            uipi_feedback.target_process_name.as_deref(),
            Some("elevated_editor.exe")
        );
        assert_eq!(uipi_feedback.target_integrity, ProcessIntegrityLevel::High);
        assert!(uipi_feedback.cursor_is_no_drop);
        assert_eq!(
            uipi_feedback.reject_reason,
            Some(ExternalDropRejectReason::UipiElevationBlocked)
        );

        dnd.set_external_target_integrity(ProcessIntegrityLevel::Medium);
        let normal_reject = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::None,
            &filter,
        );
        assert_eq!(
            normal_reject.reject_reason,
            Some(ExternalDropRejectReason::TargetRejected)
        );

        dnd.set_process_privilege(ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High);
        dnd.set_external_cursor_no_drop(false);
        let allowed = dnd.probe_external_drag_feedback(
            (250, 250),
            dnd.current_process_integrity(),
            FileDragEffect::Copy,
            &filter,
        );
        assert_eq!(allowed.reject_reason, None);
        assert_eq!(allowed.negotiated_effect, FileDragEffect::Copy);
    }

    #[test]
    fn virtual_dnd_drives_elevated_hover_poller_30ms_gate_and_occlusion_guard() {
        let dnd = VirtualPlatformDnD::high_il();
        let filter = ZOrderProbeFilter::for_current_process().with_app_target_hwnds([300]);
        let mut poller = ElevatedDropHoverPoller::new();
        let t0 = Instant::now();

        dnd.set_left_button_down(true);
        dnd.set_hovered_app_window(Some(300));
        dnd.set_cursor_screen((120, 140));

        assert_eq!(
            poller.step_with_probe(
                &dnd,
                t0,
                ElevatedHoverPollGate {
                    mouse_down_inside: true,
                    internal_drag_active: false,
                },
                &filter,
            ),
            ElevatedHoverTransition::None
        );

        let open_gate = ElevatedHoverPollGate {
            mouse_down_inside: false,
            internal_drag_active: false,
        };

        dnd.set_left_button_down(false);
        dnd.set_hovered_app_window(None);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(10), open_gate, &filter),
            ElevatedHoverTransition::None
        );
        dnd.set_left_button_down(true);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(40), open_gate, &filter),
            ElevatedHoverTransition::None
        );

        dnd.set_hovered_app_window(Some(300));
        dnd.set_cursor_screen((120, 140));
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(75), open_gate, &filter),
            ElevatedHoverTransition::HoverEntered {
                target_hwnd: 300,
                cursor_screen: (120, 140),
            }
        );

        dnd.set_cursor_screen((180, 200));
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(95), open_gate, &filter),
            ElevatedHoverTransition::None
        );

        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(110), open_gate, &filter),
            ElevatedHoverTransition::HoverMoved {
                target_hwnd: 300,
                cursor_screen: (180, 200),
            }
        );

        dnd.set_occluded_by_external(true);
        assert_eq!(
            poller.step_with_probe(&dnd, t0 + Duration::from_millis(145), open_gate, &filter),
            ElevatedHoverTransition::HoverLeft { previous_hwnd: 300 }
        );
        assert_eq!(poller.active_hover_hwnd(), None);
    }

    #[test]
    fn virtual_dnd_explicit_z_order_prevents_penetration_through_third_party_window() {
        let dnd = VirtualPlatformDnD::medium_il();
        let app_pid = 1000;
        let filter = ZOrderProbeFilter {
            current_process_id: app_pid,
            excluded_hwnds: vec![50],
            app_target_hwnds: vec![100],
        };

        dnd.set_z_order_windows(Some(vec![
            TopLevelWindowEntry {
                hwnd: 50,
                process_id: app_pid,
                rect: ScreenRect::new(0, 0, 500, 500),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
            TopLevelWindowEntry {
                hwnd: 888,
                process_id: 2222,
                rect: ScreenRect::new(100, 100, 300, 300),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
            TopLevelWindowEntry {
                hwnd: 100,
                process_id: app_pid,
                rect: ScreenRect::new(0, 0, 800, 600),
                visible: true,
                minimized: false,
                cloaked: false,
                click_through: false,
                zero_alpha_layered: false,
            },
        ]));

        let hit_occluded = dnd.probe_topmost_window_at_point(200, 200, &filter);
        assert_eq!(hit_occluded.app_hwnd(), None);
        assert_eq!(hit_occluded.external_window(), Some((888, 2222)));

        let hit_app = dnd.probe_topmost_window_at_point(50, 50, &filter);
        assert_eq!(hit_app.app_hwnd(), Some(100));
    }

    #[test]
    fn virtual_dnd_injects_and_drains_external_drop_lifecycle_for_files_text_and_url() {
        let dnd = VirtualPlatformDnD::medium_il();
        let cloned_handle = dnd.clone();

        let files_payload = PlatformDragPayload::from_files(vec![
            PathBuf::from("/tmp/doc_a.pdf"),
            PathBuf::from("/tmp/img_b.png"),
        ]);
        let text_payload = PlatformDragPayload::from_text("hello virtual dnd");
        let url_payload = PlatformDragPayload::from_url("https://example.com/item/404");

        cloned_handle.inject_external_enter(
            101,
            (20, 30),
            Modifiers::default(),
            files_payload.clone(),
        );
        cloned_handle.inject_external_move(101, (40, 50), Modifiers::default());
        cloned_handle.inject_external_drop(
            101,
            (40, 50),
            Modifiers::default(),
            files_payload.clone(),
        );
        cloned_handle.inject_external_enter(
            102,
            (60, 70),
            Modifiers::default(),
            text_payload.clone(),
        );
        cloned_handle.inject_external_leave(102);
        cloned_handle.inject_external_drop(
            103,
            (80, 90),
            Modifiers::default(),
            url_payload.clone(),
        );

        assert_eq!(dnd.pending_external_drop_event_count(), 6);
        let drained = dnd.drain_external_drop_events();
        assert_eq!(drained.len(), 6);
        assert_eq!(dnd.pending_external_drop_event_count(), 0);

        assert_eq!(
            drained[0],
            VirtualExternalDropEvent::Enter {
                target_hwnd: 101,
                cursor_screen: (20, 30),
                modifiers: Modifiers::default(),
                payload: files_payload.clone(),
            }
        );
        assert_eq!(
            drained[1],
            VirtualExternalDropEvent::Move {
                target_hwnd: 101,
                cursor_screen: (40, 50),
                modifiers: Modifiers::default(),
            }
        );
        assert_eq!(
            drained[2],
            VirtualExternalDropEvent::Drop {
                target_hwnd: 101,
                cursor_screen: (40, 50),
                modifiers: Modifiers::default(),
                payload: files_payload,
            }
        );
        assert_eq!(
            drained[3],
            VirtualExternalDropEvent::Enter {
                target_hwnd: 102,
                cursor_screen: (60, 70),
                modifiers: Modifiers::default(),
                payload: text_payload,
            }
        );
        assert_eq!(
            drained[4],
            VirtualExternalDropEvent::Leave { target_hwnd: 102 }
        );
        assert_eq!(
            drained[5],
            VirtualExternalDropEvent::Drop {
                target_hwnd: 103,
                cursor_screen: (80, 90),
                modifiers: Modifiers::default(),
                payload: url_payload,
            }
        );
    }

    #[test]
    fn virtual_dnd_enforces_adr0051_interrupt_rollback_semantics_for_all_five_variants() {
        let dnd = VirtualPlatformDnD::medium_il();

        let alt_tab_ext = PlatformDragInterrupt::AltTab {
            to_external_process: true,
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, alt_tab_ext),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::SplitResize, alt_tab_ext),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_ext)
        );

        let alt_tab_app = PlatformDragInterrupt::AltTab {
            to_external_process: false,
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, alt_tab_app),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::SplitResize, alt_tab_app),
            PlatformDragInterruptAction::CancelAndRollback(alt_tab_app)
        );

        let proc_switch_ext = PlatformDragInterrupt::TargetProcessSwitched {
            to_external_process: true,
            target_process_id: Some(5555),
        };
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::FileData, proc_switch_ext),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Tab, proc_switch_ext),
            PlatformDragInterruptAction::CancelAndRollback(proc_switch_ext)
        );
        assert_eq!(
            evaluate_drag_interrupt(PlatformDragCategory::Window, proc_switch_ext),
            PlatformDragInterruptAction::CancelAndRollback(proc_switch_ext)
        );

        for interrupt in [
            PlatformDragInterrupt::CaptureChanged,
            PlatformDragInterrupt::RightClickCancel,
            PlatformDragInterrupt::SessionLocked,
        ] {
            for category in [
                PlatformDragCategory::FileData,
                PlatformDragCategory::Tab,
                PlatformDragCategory::Window,
                PlatformDragCategory::SplitResize,
            ] {
                assert_eq!(
                    evaluate_drag_interrupt(category, interrupt),
                    PlatformDragInterruptAction::CancelAndRollback(interrupt)
                );
            }
        }

        dnd.inject_interrupt(alt_tab_ext);
        dnd.inject_interrupt(proc_switch_ext);
        assert_eq!(dnd.pending_interrupt_count(), 2);
        assert_eq!(
            dnd.drain_and_evaluate_interrupts(PlatformDragCategory::FileData),
            PlatformDragInterruptAction::KeepAlive
        );
        assert_eq!(dnd.pending_interrupt_count(), 0);

        dnd.inject_interrupt(alt_tab_ext);
        dnd.inject_interrupt(PlatformDragInterrupt::SessionLocked);
        assert_eq!(
            dnd.drain_and_evaluate_interrupts(PlatformDragCategory::FileData),
            PlatformDragInterruptAction::CancelAndRollback(PlatformDragInterrupt::SessionLocked)
        );
    }

    #[test]
    fn virtual_dnd_sandwich_fixture_resolves_top_middle_bottom_blank_and_exclusions() {
        let dnd = VirtualPlatformDnD::medium_il();
        let app_pid = 3000;
        let ext_pid = 9000;
        let bottom_rect = ScreenRect::new(0, 0, 900, 700);
        let middle_rect = ScreenRect::new(150, 150, 500, 400);
        let top_rect = ScreenRect::new(300, 200, 250, 250);

        dnd.set_z_order_sandwich_fixture(
            app_pid,
            (100, bottom_rect),
            (555, ext_pid, middle_rect),
            (200, top_rect),
        );

        let filter = ZOrderProbeFilter {
            current_process_id: app_pid,
            excluded_hwnds: Vec::new(),
            app_target_hwnds: vec![100, 200],
        };

        let enumerated = dnd.enumerate_top_level_windows_z_order();
        let enumerated_hwnds: Vec<isize> = enumerated
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.hwnd)
            .collect();
        assert_eq!(enumerated_hwnds, vec![200, 555, 100]);

        assert_eq!(
            dnd.probe_topmost_window_at_point(350, 250, &filter),
            ZOrderHitTarget::AppWindow {
                hwnd: 200,
                rect: top_rect,
            }
        );

        assert_eq!(
            dnd.probe_topmost_window_at_point(200, 200, &filter),
            ZOrderHitTarget::ExternalWindow {
                hwnd: 555,
                process_id: ext_pid,
                rect: middle_rect,
            }
        );

        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::AppWindow {
                hwnd: 100,
                rect: bottom_rect,
            }
        );

        assert_eq!(
            dnd.probe_topmost_window_at_point(1200, 900, &filter),
            ZOrderHitTarget::DesktopBlank
        );

        let filter_excluding_top = filter.with_excluded_hwnd(200);
        assert_eq!(
            dnd.probe_topmost_window_at_point(350, 250, &filter_excluding_top),
            ZOrderHitTarget::ExternalWindow {
                hwnd: 555,
                process_id: ext_pid,
                rect: middle_rect,
            }
        );
    }

    #[test]
    fn virtual_dnd_unsupported_mode_distinguishes_from_desktop_blank() {
        let dnd = VirtualPlatformDnD::medium_il();
        let filter = ZOrderProbeFilter::for_current_process();

        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::DesktopBlank
        );
        assert!(!dnd.is_z_order_unsupported());

        dnd.set_z_order_unsupported(true);
        assert!(dnd.is_z_order_unsupported());
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::Unsupported
        );
        assert_eq!(dnd.enumerate_top_level_windows_z_order(), None);

        dnd.reset();
        assert!(!dnd.is_z_order_unsupported());
        assert_eq!(
            dnd.probe_topmost_window_at_point(50, 50, &filter),
            ZOrderHitTarget::DesktopBlank
        );
    }
}
