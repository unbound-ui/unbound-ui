use core::fmt;

use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};

use crate::clock::TestClock;
use crate::gesture::{
    DEFAULT_GESTURE_LEASE_TIMEOUT_MS, DragDiagnosticsSnapshot, DragModifiersSnapshot,
    DragWindowSummary, GestureCancelReason, GestureLeaseState, GestureLeaseVerdict,
    GesturePointerButton, SemanticAnchorTarget, StagedGestureAction, parse_gesture_key,
    resolve_anchor_point, resolve_outside_window_point,
};
use crate::{AppKey, AppRuntime, Application, DirtyFlags, Modifiers};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GesturePhase {
    Active,
    Committed,
    Cancelled(GestureCancelReason),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GestureSession {
    session_id: String,
    window_id: u64,
    button: PointerButton,
    pointer: Vec2,
    modifiers: Modifiers,
    lease: GestureLeaseState,
    phase: GesturePhase,
    step_count: usize,
}

impl GestureSession {
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    #[must_use]
    pub const fn window_id(&self) -> u64 {
        self.window_id
    }

    #[must_use]
    pub const fn button(&self) -> PointerButton {
        self.button
    }

    #[must_use]
    pub const fn pointer(&self) -> Vec2 {
        self.pointer
    }

    #[must_use]
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    #[must_use]
    pub const fn lease(&self) -> &GestureLeaseState {
        &self.lease
    }

    #[must_use]
    pub const fn phase(&self) -> GesturePhase {
        self.phase
    }

    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.step_count
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureTermination {
    pub session_id: String,
    pub reason: GestureCancelReason,
    pub terminated_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GestureStepOutcome {
    pub session_id: Option<String>,
    pub action: &'static str,
    pub pointer: Vec2,
    pub dirty: DirtyFlags,
    pub advanced_ms: u64,
    pub frames_stepped: usize,
    pub preempted_orphan: Option<GestureTermination>,
    pub snapshot: DragDiagnosticsSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GestureSessionError {
    NoActiveSession,
    NodeMissing { node: u64 },
    NodeEmptyBounds { node: u64 },
    InvalidKey { key: String },
    LeaseExpired { session_id: String, overdue_ms: u64 },
}

impl fmt::Display for GestureSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveSession => write!(f, "no active gesture session"),
            Self::NodeMissing { node } => {
                write!(f, "semantic node {node} not found in semantics tree")
            }
            Self::NodeEmptyBounds { node } => {
                write!(f, "semantic node {node} has empty layout bounds")
            }
            Self::InvalidKey { key } => write!(f, "unsupported gesture key `{key}`"),
            Self::LeaseExpired {
                session_id,
                overdue_ms,
            } => write!(
                f,
                "gesture session `{session_id}` lease expired by {overdue_ms}ms and was rolled back"
            ),
        }
    }
}

impl std::error::Error for GestureSessionError {}

#[derive(Clone, Debug)]
pub struct GestureSessionManager {
    next_session_seq: u64,
    lease_timeout_ms: u64,
    default_window_id: u64,
    active: Option<GestureSession>,
    last_termination: Option<GestureTermination>,
}

impl Default for GestureSessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureSessionManager {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_session_seq: 1,
            lease_timeout_ms: DEFAULT_GESTURE_LEASE_TIMEOUT_MS,
            default_window_id: 1,
            active: None,
            last_termination: None,
        }
    }

    #[must_use]
    pub const fn with_lease_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.lease_timeout_ms = timeout_ms;
        self
    }

    #[must_use]
    pub const fn with_window_id(mut self, window_id: u64) -> Self {
        self.default_window_id = window_id;
        self
    }

    #[must_use]
    pub const fn lease_timeout_ms(&self) -> u64 {
        self.lease_timeout_ms
    }

    pub fn set_lease_timeout_ms(&mut self, timeout_ms: u64) {
        self.lease_timeout_ms = timeout_ms;
    }

    #[must_use]
    pub const fn active_session(&self) -> Option<&GestureSession> {
        self.active.as_ref()
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub const fn last_termination(&self) -> Option<&GestureTermination> {
        self.last_termination.as_ref()
    }

    pub fn resolve_target<A: Application>(
        &self,
        target: &SemanticAnchorTarget,
        runtime: &AppRuntime<A>,
    ) -> Result<Vec2, GestureSessionError> {
        match target {
            SemanticAnchorTarget::Node {
                node,
                anchor,
                offset_dp,
                ..
            } => {
                let a11y_node = runtime
                    .semantics()
                    .get(*node)
                    .ok_or(GestureSessionError::NodeMissing { node: *node })?;
                if a11y_node.bounds.is_empty() {
                    return Err(GestureSessionError::NodeEmptyBounds { node: *node });
                }
                Ok(resolve_anchor_point(a11y_node.bounds, *anchor, *offset_dp))
            }
            SemanticAnchorTarget::OutsideWindow { dx, dy, .. } => {
                let vp = runtime.context().viewport;
                let window_rect = Rect::new(0.0, 0.0, vp.x, vp.y);
                Ok(resolve_outside_window_point(window_rect, *dx, *dy))
            }
            SemanticAnchorTarget::RawWindowPoint { x, y, .. } => Ok(Vec2::new(*x, *y)),
        }
    }

    pub fn poll_lease<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        let now_ms = clock.now_ms();
        let expired = self
            .active
            .as_ref()
            .is_some_and(|session| session.lease.is_expired(now_ms));
        if expired {
            Some(self.rollback_active_session(runtime, clock, GestureCancelReason::LeaseExpired))
        } else {
            None
        }
    }

    pub fn on_physical_pointer_down<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        if self.active.is_some() {
            Some(self.rollback_active_session(
                runtime,
                clock,
                GestureCancelReason::HumanPointerPreempt,
            ))
        } else {
            None
        }
    }

    pub fn on_physical_key_down<A: Application>(
        &mut self,
        key: AppKey,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        if key == AppKey::Escape && self.active.is_some() {
            Some(self.rollback_active_session(
                runtime,
                clock,
                GestureCancelReason::HumanEscapePreempt,
            ))
        } else {
            None
        }
    }

    pub fn execute<A: Application>(
        &mut self,
        action: StagedGestureAction,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        match action {
            StagedGestureAction::Begin { target, button } => {
                self.begin(&target, button, runtime, clock)
            }
            StagedGestureAction::Move { target, steps } => {
                self.move_to(&target, steps, runtime, clock)
            }
            StagedGestureAction::Hover { ms } => self.hover(ms, runtime, clock),
            StagedGestureAction::Modifier {
                alt,
                ctrl,
                shift,
                meta,
            } => self.set_modifiers(
                Modifiers {
                    shift,
                    ctrl,
                    alt,
                    meta,
                },
                runtime,
                clock,
            ),
            StagedGestureAction::Key { key, pressed } => self.key(&key, pressed, runtime, clock),
            StagedGestureAction::Wheel { dx, dy } => self.wheel(dx, dy, runtime, clock),
            StagedGestureAction::Status => Ok(self.status(runtime)),
            StagedGestureAction::Commit => self.commit(runtime, clock),
            StagedGestureAction::Cancel => self.cancel(runtime, clock),
        }
    }

    pub fn begin<A: Application>(
        &mut self,
        target: &SemanticAnchorTarget,
        button: GesturePointerButton,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let pos = self.resolve_target(target, runtime)?;
        let preempted_orphan = if self.active.is_some() {
            Some(self.rollback_active_session(runtime, clock, GestureCancelReason::OrphanReentry))
        } else {
            None
        };

        let window_id = match target {
            SemanticAnchorTarget::Node { window, .. } => window.unwrap_or(self.default_window_id),
            SemanticAnchorTarget::OutsideWindow { window, .. }
            | SemanticAnchorTarget::RawWindowPoint { window, .. } => *window,
        };
        let ptr_button = button.to_pointer_button();
        let mut dirty = runtime.pointer_move(pos);
        dirty = dirty.merge(runtime.pointer_down(pos, ptr_button));
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let session_id = self.allocate_session_id();
        let now_ms = clock.now_ms();
        let lease = GestureLeaseState::new(session_id.clone(), now_ms, self.lease_timeout_ms);
        self.active = Some(GestureSession {
            session_id: session_id.clone(),
            window_id,
            button: ptr_button,
            pointer: pos,
            modifiers: Modifiers::default(),
            lease,
            phase: GesturePhase::Active,
            step_count: 1,
        });

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(session_id),
            action: "begin",
            pointer: pos,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan,
            snapshot,
        })
    }

    pub fn move_to<A: Application>(
        &mut self,
        target: &SemanticAnchorTarget,
        steps: usize,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let dest = self.resolve_target(target, runtime)?;
        let from = self.active.as_ref().map_or(dest, |session| session.pointer);
        let steps = steps.max(1);

        let mut dirty = DirtyFlags::NONE;
        let mut total_secs = 0.0f64;
        for i in 1..=steps {
            let t = (i as f32) / (steps as f32);
            let pos = Vec2::new(
                from.x + (dest.x - from.x) * t,
                from.y + (dest.y - from.y) * t,
            );
            dirty = dirty.merge(runtime.pointer_move(pos));
            let dt = clock.sample_delta_secs();
            total_secs += f64::from(dt);
            dirty = dirty.merge(runtime.tick(dt));
            let _ = runtime.step_logic_frame(0.0);
        }

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.pointer = dest;
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "move",
            pointer: dest,
            dirty,
            advanced_ms: (total_secs * 1000.0).round() as u64,
            frames_stepped: steps,
            preempted_orphan: None,
            snapshot,
        })
    }

    pub fn hover<A: Application>(
        &mut self,
        ms: u64,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let mut dirty = DirtyFlags::NONE;
        let report = clock.advance_ms_with(ms, |dt| {
            dirty = dirty.merge(runtime.tick(dt));
            let _ = runtime.step_logic_frame(0.0);
        });

        let now_ms = clock.now_ms();
        let (session_id, pointer) = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            (Some(session.session_id.clone()), session.pointer)
        } else {
            (None, runtime.context().pointer)
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "hover",
            pointer,
            dirty,
            advanced_ms: report.requested_ms,
            frames_stepped: report.steps,
            preempted_orphan: None,
            snapshot,
        })
    }

    pub fn set_modifiers<A: Application>(
        &mut self,
        modifiers: Modifiers,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        runtime.set_modifiers(modifiers);
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        let mut dirty = runtime.pointer_move(pointer);
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.modifiers = modifiers;
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "modifier",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    pub fn key<A: Application>(
        &mut self,
        key_name: &str,
        pressed: bool,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let app_key = parse_gesture_key(key_name).map_err(|_| GestureSessionError::InvalidKey {
            key: key_name.to_owned(),
        })?;
        let (modifiers, pointer) = self
            .active
            .as_ref()
            .map_or((Modifiers::default(), runtime.context().pointer), |s| {
                (s.modifiers, s.pointer)
            });

        let mut dirty = runtime.key(app_key, pressed, modifiers);
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "key",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    pub fn wheel<A: Application>(
        &mut self,
        dx: f32,
        dy: f32,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        let mut dirty = runtime.wheel(pointer, Vec2::new(dx, dy));
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "wheel",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    #[must_use]
    pub fn status<A: Application>(&self, runtime: &AppRuntime<A>) -> GestureStepOutcome {
        let snapshot = self.drag_snapshot(runtime);
        let (session_id, pointer) = match self.active.as_ref() {
            Some(session) => (Some(session.session_id.clone()), session.pointer),
            None => (None, runtime.context().pointer),
        };
        GestureStepOutcome {
            session_id,
            action: "status",
            pointer,
            dirty: DirtyFlags::NONE,
            advanced_ms: 0,
            frames_stepped: 0,
            preempted_orphan: None,
            snapshot,
        }
    }

    pub fn commit<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let session = self
            .active
            .take()
            .ok_or(GestureSessionError::NoActiveSession)?;
        let mut dirty = runtime.pointer_up(session.pointer, session.button);
        runtime.set_modifiers(Modifiers::default());
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(session.session_id),
            action: "commit",
            pointer: session.pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    pub fn cancel<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        if self.active.is_none() {
            return Err(GestureSessionError::NoActiveSession);
        }
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        let term =
            self.rollback_active_session(runtime, clock, GestureCancelReason::ExplicitCancel);
        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(term.session_id),
            action: "cancel",
            pointer,
            dirty: DirtyFlags::PAINT,
            advanced_ms: (f64::from(clock.frame_dt_secs()) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    #[must_use]
    pub fn drag_snapshot<A: Application>(
        &self,
        runtime: &AppRuntime<A>,
    ) -> DragDiagnosticsSnapshot {
        let ctx = runtime.context();
        let viewport = ctx.viewport;
        let window_rect = Rect::new(0.0, 0.0, viewport.x, viewport.y);
        let pointer = self
            .active
            .as_ref()
            .map_or(ctx.pointer, |session| session.pointer);
        let window_id = self
            .active
            .as_ref()
            .map_or(self.default_window_id, |session| session.window_id);
        let inside_window = window_rect.contains_point(pointer);
        let hit_window = if inside_window { Some(window_id) } else { None };
        let hit_local = if inside_window {
            Some([pointer.x, pointer.y])
        } else {
            None
        };

        let is_dragging = runtime.router().pointer().is_dragging();
        let active_drag_kind = if is_dragging {
            Some("pointer".to_owned())
        } else if self.active.is_some() {
            Some("gesturePending".to_owned())
        } else {
            None
        };

        let modifiers = self
            .active
            .as_ref()
            .map(|session| DragModifiersSnapshot::from(session.modifiers))
            .unwrap_or_default();

        DragDiagnosticsSnapshot {
            session_id: self
                .active
                .as_ref()
                .map(|session| session.session_id.clone()),
            active_drag_kind,
            pointer_screen: [pointer.x, pointer.y],
            hit_window,
            hit_local,
            occluded_by_external: false,
            modifiers,
            nesting_breadcrumb: Vec::new(),
            dock_candidate: None,
            drop_negotiation: None,
            hud_text: None,
            hud_position: None,
            windows: vec![DragWindowSummary {
                id: self.default_window_id,
                title: "main".to_owned(),
                purpose: "main".to_owned(),
                bounds: [0.0, 0.0, viewport.x, viewport.y],
                z_order: 0,
                visible: true,
                focused: ctx.window_focused,
            }],
        }
    }

    fn allocate_session_id(&mut self) -> String {
        let id = self.next_session_seq;
        self.next_session_seq = self.next_session_seq.wrapping_add(1).max(1);
        format!("gesture-{id}")
    }

    fn ensure_active_and_valid_lease<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<(), GestureSessionError> {
        let now_ms = clock.now_ms();
        let verdict = match self.active.as_ref() {
            Some(session) => session.lease.evaluate(now_ms),
            None => return Err(GestureSessionError::NoActiveSession),
        };
        match verdict {
            GestureLeaseVerdict::Active { .. } => Ok(()),
            GestureLeaseVerdict::Expired { overdue_ms } => {
                let term =
                    self.rollback_active_session(runtime, clock, GestureCancelReason::LeaseExpired);
                Err(GestureSessionError::LeaseExpired {
                    session_id: term.session_id,
                    overdue_ms,
                })
            }
        }
    }

    fn rollback_active_session<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
        reason: GestureCancelReason,
    ) -> GestureTermination {
        let session = self
            .active
            .take()
            .expect("rollback_active_session called without active session");
        let _ = runtime.key(AppKey::Escape, true, Modifiers::default());
        let _ = runtime.key(AppKey::Escape, false, Modifiers::default());
        let _ = runtime.pointer_up(session.pointer, session.button);
        runtime.set_modifiers(Modifiers::default());
        let dt = clock.sample_delta_secs();
        let _ = runtime.tick(dt);
        let _ = runtime.step_logic_frame(0.0);

        let term = GestureTermination {
            session_id: session.session_id,
            reason,
            terminated_at_ms: clock.now_ms(),
        };
        self.last_termination = Some(term.clone());
        term
    }
}
