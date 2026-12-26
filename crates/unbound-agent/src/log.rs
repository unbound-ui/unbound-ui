use crate::action::SemanticAction;
use crate::assert::Assertion;
use crate::gesture::StagedGestureAction;
use crate::wait::WaitCondition;

#[derive(Clone, Debug, PartialEq)]
pub enum RecordedStep {
    Action(SemanticAction),
    Wait(WaitCondition),
    Assert(Assertion),
    Marker(String),
}

impl RecordedStep {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Action(action) => action.name(),
            Self::Wait(_) => "wait",
            Self::Assert(assertion) => assertion.name(),
            Self::Marker(_) => "marker",
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordedEvent {
    Semantic(SemanticAction),
    StagedGesture(StagedGestureAction),
    ClockAdvance { ms: u64 },
    DndInject { kind: String, detail: String },
    DndInterrupt { kind: String },
}

impl RecordedEvent {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Semantic(action) => action.name(),
            Self::StagedGesture(action) => action.name(),
            Self::ClockAdvance { .. } => "clock-advance",
            Self::DndInject { .. } => "dnd-inject",
            Self::DndInterrupt { .. } => "dnd-interrupt",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionLog {
    steps: Vec<RecordedStep>,
    events: Vec<RecordedEvent>,
}

impl ActionLog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, step: RecordedStep) {
        if let RecordedStep::Action(ref action) = step {
            self.events.push(RecordedEvent::Semantic(action.clone()));
        }
        self.steps.push(step);
    }

    pub fn record(&mut self, action: SemanticAction) {
        self.events.push(RecordedEvent::Semantic(action.clone()));
        self.steps.push(RecordedStep::Action(action));
    }

    pub fn record_gesture(&mut self, action: StagedGestureAction) {
        self.events.push(RecordedEvent::StagedGesture(action));
    }

    pub fn record_clock_advance(&mut self, ms: u64) {
        self.events.push(RecordedEvent::ClockAdvance { ms });
    }

    pub fn record_dnd_inject(&mut self, kind: impl Into<String>, detail: impl Into<String>) {
        self.events.push(RecordedEvent::DndInject {
            kind: kind.into(),
            detail: detail.into(),
        });
    }

    pub fn record_dnd_interrupt(&mut self, kind: impl Into<String>) {
        self.events
            .push(RecordedEvent::DndInterrupt { kind: kind.into() });
    }

    pub fn push_event(&mut self, event: RecordedEvent) {
        if let RecordedEvent::Semantic(ref action) = event {
            self.steps.push(RecordedStep::Action(action.clone()));
        }
        self.events.push(event);
    }

    #[must_use]
    pub fn steps(&self) -> &[RecordedStep] {
        &self.steps
    }

    #[must_use]
    pub fn events(&self) -> &[RecordedEvent] {
        &self.events
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    #[must_use]
    pub fn events_len(&self) -> usize {
        self.events.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn clear(&mut self) {
        self.steps.clear();
        self.events.clear();
    }

    pub fn mark(&mut self, marker: impl Into<String>) {
        self.steps.push(RecordedStep::Marker(marker.into()));
    }

    #[must_use]
    pub fn to_script(&self) -> String {
        Self::script_of(&self.steps)
    }

    #[must_use]
    pub fn script_of(steps: &[RecordedStep]) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(steps.len() * 32);
        for (index, step) in steps.iter().enumerate() {
            let _ = write!(out, "{index:>3}. ");
            write_step(&mut out, step);
            out.push('\n');
        }
        out
    }
}

fn write_step(out: &mut String, step: &RecordedStep) {
    use std::fmt::Write as _;
    match step {
        RecordedStep::Action(action) => {
            let _ = write!(out, "action {} -> node {}", action.name(), action.target());
        }
        RecordedStep::Wait(condition) => {
            out.push_str("wait ");
            write_condition(out, condition);
        }
        RecordedStep::Assert(assertion) => {
            let _ = write!(out, "assert {}", assertion.name());
        }
        RecordedStep::Marker(marker) => {
            let _ = write!(out, "marker \"{marker}\"");
        }
    }
}

fn write_condition(out: &mut String, condition: &WaitCondition) {
    use std::fmt::Write as _;
    match condition {
        WaitCondition::NodeExists { .. } => out.push_str("node appears"),
        WaitCondition::NodeGone { .. } => out.push_str("node disappears"),
        WaitCondition::NodeState { node, predicates } => {
            let _ = write!(out, "node {node} satisfies [");
            for (i, predicate) in predicates.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(predicate.name());
            }
            out.push(']');
        }
        WaitCondition::Settled => out.push_str("interface settled"),
        WaitCondition::TextVisible { text } => {
            let _ = write!(out, "text \"{text}\" appears");
        }
    }
}
