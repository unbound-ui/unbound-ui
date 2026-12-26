use std::any::Any;
use std::sync::Arc;

use accesskit::Role;
use unbound_agent::{
    ActionLog, AgentSession, GesturePointerButton, RecordedEvent, RecordedStep, SemanticAction,
    SemanticAnchor, SemanticAnchorTarget, StagedGestureAction, ctl_script_of_events,
    minimize_failing_events, rust_regression_skeleton_of_events,
};
use unbound_app::prelude::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_math::Vec2;
use unbound_widgets::ButtonDesc;

const LAYOUT_KEY: u64 = 9001;
const BUTTON_KEY: u64 = 104;

const BUTTON_TEXT: &str = "Reset counter";

const FAILURE_THRESHOLD: u32 = 5;
const RECORDED_STEPS: usize = 20;

struct ClickApp;

#[derive(Clone)]
struct ClickState {
    clicks: u32,
}

impl Application for ClickApp {
    type State = ClickState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ClickState { clicks: 0 }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == BUTTON_KEY => {
                state.clicks += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.column(LAYOUT_KEY, |col| {
            col.button(BUTTON_KEY, ButtonDesc::label(BUTTON_TEXT));
        });
    }

    fn snapshot_state(&self, state: &Self::State) -> Option<Arc<dyn Any>> {
        Some(Arc::new(state.clone()))
    }

    fn restore_state(&mut self, state: &mut Self::State, snapshot: &dyn Any) {
        if let Some(snapshot) = snapshot.downcast_ref::<ClickState>() {
            *state = snapshot.clone();
        }
    }
}

fn runtime() -> AppRuntime<ClickApp> {
    let mut runtime = AppRuntime::new(ClickApp, Vec2::new(640.0, 480.0));
    runtime.frame(1.0 / 60.0);
    runtime
}

fn record(
    session: &mut AgentSession<'_, ClickApp>,
) -> (unbound_agent::SessionSnapshot, Vec<RecordedStep>) {
    let baseline = session.snapshot();
    let button = session
        .find(Role::Button, BUTTON_TEXT)
        .expect("the button must exist");
    for _ in 0..RECORDED_STEPS {
        session.click(button).expect("the click must succeed");
    }
    let steps = session.log().steps().to_vec();
    (baseline, steps)
}

fn has_balanced_gesture_lifecycle(events: &[RecordedEvent]) -> bool {
    let mut active = false;
    for event in events {
        if let RecordedEvent::StagedGesture(action) = event {
            match action {
                StagedGestureAction::Begin { .. } => {
                    if active {
                        return false;
                    }
                    active = true;
                }
                StagedGestureAction::Move { .. }
                | StagedGestureAction::Hover { .. }
                | StagedGestureAction::Modifier { .. }
                | StagedGestureAction::Key { .. }
                | StagedGestureAction::Wheel { .. } => {
                    if !active {
                        return false;
                    }
                }
                StagedGestureAction::Commit | StagedGestureAction::Cancel => {
                    if !active {
                        return false;
                    }
                    active = false;
                }
                StagedGestureAction::Status => {}
            }
        }
    }
    !active
}

#[test]
fn a_recorded_sequence_can_be_replayed() {
    let mut runtime = runtime();
    let mut session = AgentSession::new(&mut runtime);
    let (baseline, steps) = record(&mut session);
    assert_eq!(steps.len(), RECORDED_STEPS);
    assert_eq!(session.runtime().state().clicks, RECORDED_STEPS as u32);

    session
        .restore(&baseline)
        .expect("the restore must succeed");
    assert_eq!(session.runtime().state().clicks, 0);

    let executed = session.replay(&steps).expect("the replay must succeed");
    assert_eq!(executed, RECORDED_STEPS);
    assert_eq!(session.runtime().state().clicks, RECORDED_STEPS as u32);
}

#[test]
fn replaying_does_not_record_again() {
    let mut runtime = runtime();
    let mut session = AgentSession::new(&mut runtime);
    let (baseline, steps) = record(&mut session);

    session
        .restore(&baseline)
        .expect("the restore must succeed");
    session.replay(&steps).expect("the replay must succeed");
    assert_eq!(
        session.log().len(),
        RECORDED_STEPS,
        "the log must not grow while replaying"
    );
}

#[test]
fn a_failure_is_minimized_to_its_shortest_reproduction() {
    let mut runtime = runtime();
    let mut session = AgentSession::new(&mut runtime);
    let (baseline, steps) = record(&mut session);

    let minimal = session.minimize_failure(&baseline, &steps, |session| {
        session.runtime().state().clicks >= FAILURE_THRESHOLD
    });

    assert_eq!(
        minimal.len(),
        FAILURE_THRESHOLD as usize,
        "the minimal reproduction must be exactly as long as it takes to fail"
    );
    assert!(
        minimal.len() < steps.len(),
        "the minimal reproduction must be shorter than the original"
    );

    session
        .restore(&baseline)
        .expect("the restore must succeed");
    session
        .replay(&minimal.steps)
        .expect("the minimal reproduction must replay");
    assert!(
        session.runtime().state().clicks >= FAILURE_THRESHOLD,
        "the minimal reproduction must still trigger the failure"
    );

    assert!(
        minimal.script.contains("action"),
        "the reproduction script must describe the actions"
    );
    assert_eq!(
        minimal.script.lines().count(),
        minimal.len(),
        "the script must have one line per step"
    );
}

#[test]
fn extended_action_log_records_gestures_clock_and_dnd_without_breaking_steps() {
    let mut log = ActionLog::new();
    log.record(SemanticAction::Click { node: BUTTON_KEY });
    log.record_gesture(StagedGestureAction::Begin {
        target: SemanticAnchorTarget::node_anchor(201, SemanticAnchor::TabBar),
        button: GesturePointerButton::Left,
    });
    log.record_gesture(StagedGestureAction::Move {
        target: SemanticAnchorTarget::node_anchor(202, SemanticAnchor::RightEdge),
        steps: 4,
    });
    log.record_gesture(StagedGestureAction::Modifier {
        alt: true,
        ctrl: false,
        shift: false,
        meta: false,
    });
    log.record_gesture(StagedGestureAction::Hover { ms: 500 });
    log.record_gesture(StagedGestureAction::Commit);
    log.record_clock_advance(500);
    log.record_dnd_inject("enter", "--files demo.txt --il medium --x 120 --y 80");
    log.record_dnd_interrupt("alt-tab");

    assert_eq!(log.steps().len(), 1);
    assert_eq!(
        log.steps()[0],
        RecordedStep::Action(SemanticAction::Click { node: BUTTON_KEY })
    );

    assert_eq!(log.events().len(), 9);
    assert!(has_balanced_gesture_lifecycle(log.events()));
    assert!(matches!(
        log.events()[6],
        RecordedEvent::ClockAdvance { ms: 500 }
    ));
    assert!(matches!(
        log.events()[7],
        RecordedEvent::DndInject { ref kind, .. } if kind == "enter"
    ));
    assert!(matches!(
        log.events()[8],
        RecordedEvent::DndInterrupt { ref kind } if kind == "alt-tab"
    ));
}

#[test]
fn minimize_failing_events_preserves_paired_gesture_lifecycle() {
    let mut log = ActionLog::new();
    log.record(SemanticAction::Click { node: BUTTON_KEY });
    log.record_gesture(StagedGestureAction::Begin {
        target: SemanticAnchorTarget::node(301),
        button: GesturePointerButton::Left,
    });
    log.record_gesture(StagedGestureAction::Move {
        target: SemanticAnchorTarget::node(302),
        steps: 2,
    });
    log.record_gesture(StagedGestureAction::Commit);

    log.record_gesture(StagedGestureAction::Begin {
        target: SemanticAnchorTarget::node_anchor(201, SemanticAnchor::TabBar),
        button: GesturePointerButton::Left,
    });
    log.record_gesture(StagedGestureAction::Hover { ms: 120 });
    log.record_gesture(StagedGestureAction::Modifier {
        alt: true,
        ctrl: false,
        shift: false,
        meta: false,
    });
    log.record_gesture(StagedGestureAction::Move {
        target: SemanticAnchorTarget::outside_window(1, 40.0, 0.0),
        steps: 4,
    });
    log.record_gesture(StagedGestureAction::Commit);

    log.record_clock_advance(500);
    log.record_dnd_inject("enter", "--files sample.txt --il high");
    log.record_dnd_interrupt("right-click");

    let mut probed_broken_lifecycle = false;
    let minimal = minimize_failing_events(log.events(), |candidate| {
        if !has_balanced_gesture_lifecycle(candidate) {
            probed_broken_lifecycle = true;
            return false;
        }
        let has_alt_modifier = candidate.iter().any(|ev| {
            matches!(
                ev,
                RecordedEvent::StagedGesture(StagedGestureAction::Modifier { alt: true, .. })
            )
        });
        let has_outside_move = candidate.iter().any(|ev| {
            matches!(
                ev,
                RecordedEvent::StagedGesture(StagedGestureAction::Move {
                    target: SemanticAnchorTarget::OutsideWindow { window: 1, .. },
                    ..
                })
            )
        });
        let has_clock = candidate
            .iter()
            .any(|ev| matches!(ev, RecordedEvent::ClockAdvance { ms: 500 }));
        let has_dnd = candidate
            .iter()
            .any(|ev| matches!(ev, RecordedEvent::DndInject { kind, .. } if kind == "enter"));

        has_alt_modifier && has_outside_move && has_clock && has_dnd
    });

    assert!(
        !probed_broken_lifecycle,
        "minimizer must never probe an unclosed or orphan gesture sequence"
    );
    assert!(
        has_balanced_gesture_lifecycle(&minimal),
        "minimized event sequence must preserve paired Begin/Commit lifecycle"
    );
    assert_eq!(
        minimal.len(),
        6,
        "expected Begin + Modifier + Move + Commit + ClockAdvance + DndInject"
    );
    assert!(matches!(
        minimal[0],
        RecordedEvent::StagedGesture(StagedGestureAction::Begin { .. })
    ));
    assert!(matches!(
        minimal[3],
        RecordedEvent::StagedGesture(StagedGestureAction::Commit)
    ));
}

#[test]
fn minimize_failing_events_drops_entire_irrelevant_gesture_session() {
    let mut log = ActionLog::new();
    log.record_gesture(StagedGestureAction::Begin {
        target: SemanticAnchorTarget::node(401),
        button: GesturePointerButton::Left,
    });
    log.record_gesture(StagedGestureAction::Move {
        target: SemanticAnchorTarget::node(402),
        steps: 3,
    });
    log.record_gesture(StagedGestureAction::Hover { ms: 250 });
    log.record_gesture(StagedGestureAction::Cancel);
    log.record_clock_advance(100);
    log.record_dnd_interrupt("lock");

    let minimal = minimize_failing_events(log.events(), |candidate| {
        candidate
            .iter()
            .any(|ev| matches!(ev, RecordedEvent::DndInterrupt { kind } if kind == "lock"))
    });

    assert_eq!(
        minimal,
        vec![RecordedEvent::DndInterrupt {
            kind: "lock".to_owned()
        }]
    );
    assert!(has_balanced_gesture_lifecycle(&minimal));
}

#[test]
fn event_exporters_emit_ctl_script_and_rust_regression_skeleton() {
    let mut log = ActionLog::new();
    log.record(SemanticAction::Click { node: BUTTON_KEY });
    log.record_gesture(StagedGestureAction::Begin {
        target: SemanticAnchorTarget::node_anchor(201, SemanticAnchor::TabBar),
        button: GesturePointerButton::Left,
    });
    log.record_gesture(StagedGestureAction::Move {
        target: SemanticAnchorTarget::outside_window(1, 40.0, 0.0),
        steps: 4,
    });
    log.record_gesture(StagedGestureAction::Modifier {
        alt: true,
        ctrl: false,
        shift: false,
        meta: false,
    });
    log.record_gesture(StagedGestureAction::Hover { ms: 500 });
    log.record_gesture(StagedGestureAction::Commit);
    log.record_clock_advance(500);
    log.record_dnd_inject("enter", "--files sample.txt --il medium");
    log.record_dnd_interrupt("alt-tab");

    let ctl_script = ctl_script_of_events(log.events());
    assert!(ctl_script.contains("<app> ctl click 104"));
    assert!(ctl_script.contains("<app> ctl gesture begin --node 201 --anchor tab-bar"));
    assert!(
        ctl_script.contains("<app> ctl gesture move --outside-window 1 --dx 40 --dy 0 --steps 4")
    );
    assert!(
        ctl_script.contains(
            "<app> ctl gesture modifier --alt true --ctrl false --shift false --meta false"
        )
    );
    assert!(ctl_script.contains("<app> ctl gesture hover --ms 500"));
    assert!(ctl_script.contains("<app> ctl gesture commit"));
    assert!(ctl_script.contains("<app> ctl clock advance --ms 500"));
    assert!(ctl_script.contains("<app> ctl dnd inject-enter --files sample.txt --il medium"));
    assert!(ctl_script.contains("<app> ctl dnd interrupt --alt-tab"));
    assert_eq!(ctl_script.lines().count(), log.events().len());

    let skeleton = rust_regression_skeleton_of_events("dock-alt-hover-repro", log.events());
    assert!(skeleton.contains("#[test]"));
    assert!(skeleton.contains("fn dock_alt_hover_repro() {"));
    assert!(skeleton.contains("let mut log = unbound_agent::ActionLog::new();"));
    assert!(skeleton.contains("log.record(unbound_agent::SemanticAction::Click { node: 104 });"));
    assert!(skeleton.contains("log.record_gesture(unbound_agent::StagedGestureAction::Begin"));
    assert!(skeleton.contains("log.record_gesture(unbound_agent::StagedGestureAction::Commit);"));
    assert!(skeleton.contains("log.record_clock_advance(500);"));
    assert!(
        skeleton.contains("log.record_dnd_inject(\"enter\", \"--files sample.txt --il medium\");")
    );
    assert!(skeleton.contains("log.record_dnd_interrupt(\"alt-tab\");"));
    assert!(skeleton.contains("assert_eq!(log.events().len(), 9);"));
}
