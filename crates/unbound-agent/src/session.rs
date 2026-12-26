use std::time::{Duration, Instant};

use accesskit::Role;
use unbound_a11y::A11yAction;
use unbound_app::{AppRuntime, Application, FrameReport};
use unbound_input::PointerButton;
use unbound_math::{Color, Vec2};
use unbound_widgets::diff::SceneDiff;

use crate::action::SemanticAction;
use crate::assert::{Assertion, AssertionFailure, BoundsExpect};
use crate::log::{ActionLog, RecordedStep};
use crate::pixel::{CapturedFrame, OffscreenPixelSource, PixelSource};
use crate::query::{NodePredicate, NodeQuery};
use crate::replay::MinimalReproduction;
use crate::snapshot::{SemanticsEntry, SessionSnapshot, SnapshotError};
use crate::view::AgentView;
use crate::wait::{WaitCondition, WaitTimeout};

#[derive(Clone, Debug, PartialEq)]
pub enum ActionError {
    NodeMissing {
        node: u64,
    },
    NoBounds {
        node: u64,
    },
    NoMatch {
        role: Option<Role>,
        name: String,
        candidates: Vec<String>,
    },
    Ambiguous {
        name: String,
        candidates: Vec<String>,
    },
    OptionMissing {
        node: u64,
        option: String,
        available: Vec<String>,
    },
    Rejected {
        action: String,
        reason: String,
    },
}

impl ActionError {
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::NodeMissing { node } => format!("node {node} is not in the semantics tree"),
            Self::NoBounds { node } => format!("node {node} has no valid rectangle"),
            Self::NoMatch {
                role,
                name,
                candidates,
            } => {
                let role_text = role.map_or_else(String::new, |role| format!("{:?}", role));
                format!(
                    "no element with role {role_text} and name \"{name}\"; current candidates: {}",
                    describe_candidates(candidates)
                )
            }
            Self::Ambiguous { name, candidates } => format!(
                "multiple elements named \"{name}\" cannot be disambiguated automatically: {}",
                describe_candidates(candidates)
            ),
            Self::OptionMissing {
                node,
                option,
                available,
            } => format!(
                "node {node} has no option \"{option}\"; available options: {}",
                describe_candidates(available)
            ),
            Self::Rejected { action, reason } => format!("action {action} was rejected: {reason}"),
        }
    }
}

fn describe_candidates(candidates: &[String]) -> String {
    if candidates.is_empty() {
        "(none)".to_owned()
    } else {
        candidates.join(", ")
    }
}

const DEFAULT_FRAME_DT: f32 = 1.0 / 60.0;

const REPLAY_WAIT_TIMEOUT: Duration = Duration::from_secs(2);

pub const MAX_ADVANCE_FRAMES: usize = 60_000;

pub struct AgentSession<'a, A: Application> {
    runtime: &'a mut AppRuntime<A>,
    log: ActionLog,
    probe: Option<&'a mut dyn PixelSource>,
    frame: Option<CapturedFrame>,
    dt: f32,
    record: bool,
}

impl<'a, A: Application> AgentSession<'a, A> {
    #[must_use]
    pub fn new(runtime: &'a mut AppRuntime<A>) -> Self {
        Self {
            runtime,
            log: ActionLog::new(),
            probe: None,
            frame: None,
            dt: DEFAULT_FRAME_DT,
            record: true,
        }
    }

    #[must_use]
    pub fn with_probe(runtime: &'a mut AppRuntime<A>, probe: &'a mut dyn PixelSource) -> Self {
        Self {
            runtime,
            log: ActionLog::new(),
            probe: Some(probe),
            frame: None,
            dt: DEFAULT_FRAME_DT,
            record: true,
        }
    }

    pub fn set_record(&mut self, record: bool) {
        self.record = record;
    }

    #[must_use]
    pub fn log(&self) -> &ActionLog {
        &self.log
    }

    #[must_use]
    pub fn runtime(&self) -> &AppRuntime<A> {
        self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        self.runtime
    }

    #[must_use]
    pub fn view(&self) -> AgentView<'_> {
        AgentView::new(
            self.runtime.semantics(),
            self.runtime.router().regions(),
            self.runtime
                .focus()
                .focused()
                .map(|id| id.raw())
                .unwrap_or(0),
            self.runtime.context().viewport,
        )
    }

    pub fn advance(&mut self) -> FrameReport {
        self.runtime.frame(self.dt)
    }

    pub fn set_frame_dt(&mut self, dt: f32) {
        if dt > 0.0 && dt.is_finite() {
            self.dt = dt;
        }
    }

    #[must_use]
    pub fn frame_dt(&self) -> f32 {
        self.dt
    }

    pub fn advance_seconds(&mut self, seconds: f32) {
        if !seconds.is_finite() || seconds <= 0.0 || !self.dt.is_finite() || self.dt <= 0.0 {
            return;
        }
        let raw_steps = seconds / self.dt;
        if !raw_steps.is_finite() {
            return;
        }
        let steps = (raw_steps.round().max(0.0) as usize).min(MAX_ADVANCE_FRAMES);
        self.advance_frames(steps);
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        let app_state = self
            .runtime
            .application()
            .snapshot_state(self.runtime.state());
        let view = self.view();
        let mut semantics = Vec::with_capacity(view.semantics().len());
        view.visit_semantics_entries(|id, node, children| {
            semantics.push(SemanticsEntry {
                id,
                node: node.clone(),
                children: children.to_vec(),
            });
        });
        SessionSnapshot {
            app_state,
            focus: self.runtime.focus().focused().map(|id| id.raw()),
            semantics,
            pointer: self.runtime.context().pointer,
        }
    }

    pub fn restore(&mut self, snapshot: &SessionSnapshot) -> Result<(), SnapshotError> {
        let Some(app_state) = snapshot.app_state.as_ref() else {
            return Err(SnapshotError::StateUnavailable);
        };
        {
            let (app, state) = self.runtime.application_and_state_mut();
            app.restore_state(state, app_state.as_ref());
        }
        self.runtime.focus_node(snapshot.focus);
        self.runtime.pointer_move(snapshot.pointer);
        self.advance();
        Ok(())
    }

    pub fn replay(&mut self, steps: &[RecordedStep]) -> Result<usize, ActionError> {
        let was_recording = self.record;
        self.record = false;
        let mut executed = 0usize;
        let outcome = (|| -> Result<(), ActionError> {
            for step in steps {
                match step {
                    RecordedStep::Action(action) => self.perform(action)?,
                    RecordedStep::Wait(condition) => {
                        self.wait_for(condition, REPLAY_WAIT_TIMEOUT)
                            .map_err(|timeout| ActionError::Rejected {
                                action: condition.name().to_owned(),
                                reason: timeout.describe(),
                            })?;
                    }
                    RecordedStep::Assert(assertion) => {
                        self.assert(assertion)
                            .map_err(|failure| ActionError::Rejected {
                                action: assertion.name().to_owned(),
                                reason: failure.describe(),
                            })?;
                    }
                    RecordedStep::Marker(_) => {}
                }
                executed += 1;
            }
            Ok(())
        })();
        self.record = was_recording;
        outcome.map(|()| executed)
    }

    pub fn minimize_failure<F>(
        &mut self,
        baseline: &SessionSnapshot,
        steps: &[RecordedStep],
        mut fails: F,
    ) -> MinimalReproduction
    where
        F: FnMut(&AgentSession<'_, A>) -> bool,
    {
        let mut probe = |candidate: &[RecordedStep]| -> bool {
            if self.restore(baseline).is_err() {
                return false;
            }
            if self.replay(candidate).is_err() {
                return true;
            }
            fails(&*self)
        };
        let minimal = crate::replay::minimize_failing_steps(steps, &mut probe);
        MinimalReproduction {
            script: crate::replay::script_of(&minimal),
            steps: minimal,
        }
    }

    pub fn advance_frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.advance();
        }
    }

    pub fn capture(&mut self) -> Option<&CapturedFrame> {
        let probe = self.probe.as_mut()?;
        let frame = probe.capture()?;
        self.frame = Some(frame.clone());
        self.frame.as_ref()
    }

    pub fn capture_offscreen<'s>(
        &mut self,
        source: &'s mut OffscreenPixelSource,
    ) -> Option<&'s CapturedFrame> {
        let report = self.advance();
        let ctx = self.runtime.context().clone();
        source.sync(&ctx, &report.atlas_uploads).ok()?;
        source
            .render_with_compare_diff(self.runtime.scene(), self.runtime.compare_diff_params())
            .ok()?;
        let frame = source.capture()?;
        self.frame = Some(frame.clone());
        Some(frame)
    }

    #[must_use]
    pub fn probe_color(&self, pos: Vec2) -> Option<Color> {
        self.sample_pixel(pos)
    }

    fn sample_pixel(&self, pos: Vec2) -> Option<Color> {
        if let Some(probe) = self.probe.as_ref() {
            if let Some(color) = probe.color_at(pos) {
                return Some(color);
            }
        }
        self.frame.as_ref()?.color_at(pos)
    }

    pub fn settle(&mut self, max_frames: usize) -> bool {
        let mut stable = 0usize;
        for _ in 0..max_frames {
            let report = self.advance();
            if report.diff == SceneDiff::Identical {
                stable += 1;
                if stable >= 2 {
                    return true;
                }
            } else {
                stable = 0;
            }
        }
        false
    }

    #[must_use]
    pub fn query(&self, query: &NodeQuery) -> Vec<u64> {
        self.view().query(query)
    }

    pub fn find_unique(&self, query: &NodeQuery) -> Result<u64, ActionError> {
        let view = self.view();
        let hits = view.query(query);
        match hits.len() {
            0 => Err(ActionError::NoMatch {
                role: query.role,
                name: query.name.clone().unwrap_or_default(),
                candidates: Vec::new(),
            }),
            1 => Ok(hits[0]),
            _ => Err(ActionError::Ambiguous {
                name: query.name.clone().unwrap_or_default(),
                candidates: hits
                    .iter()
                    .map(|id| view.path(*id))
                    .collect::<Vec<String>>(),
            }),
        }
    }

    pub fn find(&self, role: Role, name: &str) -> Result<u64, ActionError> {
        let query = NodeQuery::any().role(role).name(name);
        self.find_unique(&query)
    }

    pub fn perform(&mut self, action: &SemanticAction) -> Result<(), ActionError> {
        match action {
            SemanticAction::Click { node } => self.click(*node),
            SemanticAction::Focus { node } => self.focus(*node),
            SemanticAction::Toggle { node } => self.toggle(*node),
            SemanticAction::SetText { node, text } => self.set_text(*node, text),
            SemanticAction::SelectOption { node, option } => self.select_option(*node, option),
            SemanticAction::SetValue { node, value } => self.set_value(*node, *value),
            SemanticAction::Expand { node, expanded } => self.set_expanded(*node, *expanded),
            SemanticAction::ScrollIntoView { node } => self.scroll_into_view(*node),
            SemanticAction::Scroll { node, delta } => self.scroll(*node, *delta),
        }
    }

    fn record_action(&mut self, action: SemanticAction) {
        if self.record {
            self.log.push(RecordedStep::Action(action));
        }
    }

    pub fn click(&mut self, node: u64) -> Result<(), ActionError> {
        self.click_internal(node)?;
        self.record_action(SemanticAction::Click { node });
        Ok(())
    }

    fn click_internal(&mut self, node: u64) -> Result<(), ActionError> {
        let pos = self.center_of(node)?;
        self.click_at(pos);
        self.advance();
        Ok(())
    }

    pub fn click_named(&mut self, role: Role, name: &str) -> Result<u64, ActionError> {
        let node = self.find(role, name)?;
        self.click(node)?;
        Ok(node)
    }

    fn click_at(&mut self, pos: Vec2) {
        self.runtime.pointer_move(pos);
        self.runtime.pointer_down(pos, PointerButton::Left);
        self.runtime.pointer_up(pos, PointerButton::Left);
    }

    pub fn focus(&mut self, node: u64) -> Result<(), ActionError> {
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        self.runtime.focus_node(Some(node));
        self.advance();
        self.record_action(SemanticAction::Focus { node });
        Ok(())
    }

    pub fn toggle(&mut self, node: u64) -> Result<(), ActionError> {
        self.click_internal(node)?;
        self.record_action(SemanticAction::Toggle { node });
        Ok(())
    }

    pub fn set_text(&mut self, node: u64, text: &str) -> Result<(), ActionError> {
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        self.runtime.focus_node(Some(node));
        self.runtime.text(text);
        self.advance();
        self.record_action(SemanticAction::SetText {
            node,
            text: text.to_owned(),
        });
        Ok(())
    }

    pub fn select_option(&mut self, node: u64, option: &str) -> Result<(), ActionError> {
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        if let Some(option_node) = self.find_option(node, option) {
            self.click_internal(option_node)?;
        } else {
            self.click_internal(node)?;
            self.settle(12);
            if let Some(option_node) = self.find_option(node, option) {
                self.click_internal(option_node)?;
            } else {
                return Err(ActionError::OptionMissing {
                    node,
                    option: option.to_owned(),
                    available: self.available_options(node),
                });
            }
        }
        self.record_action(SemanticAction::SelectOption {
            node,
            option: option.to_owned(),
        });
        Ok(())
    }

    fn find_option(&self, combobox: u64, option: &str) -> Option<u64> {
        let view = self.view();
        let mut query = NodeQuery::any().name(option).limit(1);
        for role in crate::query::OPTION_ROLES {
            query.role = Some(role);
            query.within = Some(combobox);
            if let Some(id) = view.find_first(&query) {
                return Some(id);
            }
            query.within = None;
            if let Some(id) = view.find_first(&query) {
                return Some(id);
            }
        }
        None
    }

    fn available_options(&self, combobox: u64) -> Vec<String> {
        let view = self.view();
        let mut names: Vec<String> = Vec::new();
        for role in crate::query::OPTION_ROLES {
            for id in view.query(&NodeQuery::any().role(role).within(combobox)) {
                if let Some(node) = view.node(id) {
                    names.push(node.label.clone());
                }
            }
        }
        if names.is_empty() {
            for role in crate::query::OPTION_ROLES {
                for id in view.query(&NodeQuery::any().role(role)) {
                    if let Some(node) = view.node(id) {
                        names.push(node.label.clone());
                    }
                }
            }
        }
        names
    }

    pub fn set_value(&mut self, node: u64, value: f32) -> Result<(), ActionError> {
        if !value.is_finite() {
            return Err(ActionError::Rejected {
                action: "set_value".to_owned(),
                reason: "non-finite value".to_owned(),
            });
        }
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        self.runtime
            .a11y(node, A11yAction::SetValue, Some(value.to_string()));
        self.advance();
        self.record_action(SemanticAction::SetValue { node, value });
        Ok(())
    }

    pub fn set_expanded(&mut self, node: u64, expanded: bool) -> Result<(), ActionError> {
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        let action = if expanded {
            A11yAction::Expand
        } else {
            A11yAction::Collapse
        };
        self.runtime.a11y(node, action, None);
        self.advance();
        self.record_action(SemanticAction::Expand { node, expanded });
        Ok(())
    }

    pub fn scroll_into_view(&mut self, node: u64) -> Result<(), ActionError> {
        if self.runtime.semantics().get(node).is_none() {
            return Err(ActionError::NodeMissing { node });
        }
        self.runtime.a11y(node, A11yAction::ScrollIntoView, None);
        self.advance();
        self.record_action(SemanticAction::ScrollIntoView { node });
        Ok(())
    }

    pub fn scroll(&mut self, node: u64, delta: Vec2) -> Result<(), ActionError> {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return Err(ActionError::Rejected {
                action: "scroll".to_owned(),
                reason: "non-finite scroll delta".to_owned(),
            });
        }
        let pos = self.center_of(node)?;
        self.runtime.wheel(pos, delta);
        self.advance();
        self.record_action(SemanticAction::Scroll { node, delta });
        Ok(())
    }

    fn center_of(&self, node: u64) -> Result<Vec2, ActionError> {
        let view = self.view();
        match view.center(node) {
            Some(pos) if pos.x.is_finite() && pos.y.is_finite() => Ok(pos),
            Some(_) => Err(ActionError::NoBounds { node }),
            None => {
                if self.runtime.semantics().get(node).is_none() {
                    Err(ActionError::NodeMissing { node })
                } else {
                    Err(ActionError::NoBounds { node })
                }
            }
        }
    }

    pub fn wait_for(
        &mut self,
        condition: &WaitCondition,
        timeout: Duration,
    ) -> Result<(), Box<WaitTimeout>> {
        let start = Instant::now();
        let mut observed = 0usize;
        loop {
            if self.check_condition(condition, &mut observed) {
                if self.record {
                    self.log.push(RecordedStep::Wait(condition.clone()));
                }
                return Ok(());
            }
            if start.elapsed() >= timeout {
                return Err(Box::new(WaitTimeout {
                    condition: condition.clone(),
                    waited_ms: start.elapsed().as_millis() as u64,
                    observed,
                }));
            }
            self.advance();
        }
    }

    fn check_condition(&self, condition: &WaitCondition, observed: &mut usize) -> bool {
        let view = self.view();
        match condition {
            WaitCondition::NodeExists { query } => {
                let count = view.count_matches(query);
                *observed = count;
                count > 0
            }
            WaitCondition::NodeGone { query } => {
                let count = view.count_matches(query);
                *observed = count;
                count == 0
            }
            WaitCondition::NodeState { node, predicates } => {
                let Some(target) = view.node(*node) else {
                    *observed = 0;
                    return false;
                };
                *observed = 1;
                predicates
                    .iter()
                    .all(|predicate| predicate.matches(target, *node == view.focus()))
            }
            WaitCondition::Settled => false,
            WaitCondition::TextVisible { text } => {
                let count = view.count_label_contains(text);
                *observed = count;
                count > 0
            }
        }
    }

    pub fn assert(&self, assertion: &Assertion) -> Result<(), Box<AssertionFailure>> {
        let view = self.view();
        match assertion {
            Assertion::Exists { query } => {
                if view.exists(query) {
                    Ok(())
                } else {
                    Err(self.failure(assertion, None, "at least one matching node", "none", None))
                }
            }
            Assertion::Absent { query } => {
                let (count, first) = view.count_and_first_match(query);
                if count == 0 {
                    Ok(())
                } else {
                    Err(self.failure(
                        assertion,
                        first,
                        "no matching node",
                        &format!("{count} matching node(s)"),
                        None,
                    ))
                }
            }
            Assertion::State { node, predicates } => {
                let Some(target) = view.node(*node) else {
                    return Err(self.failure(
                        assertion,
                        Some(*node),
                        "node exists",
                        "node missing",
                        None,
                    ));
                };
                let failed = predicates
                    .iter()
                    .find(|predicate| !predicate.matches(target, *node == view.focus()));
                match failed {
                    Some(predicate) => Err(self.failure(
                        assertion,
                        Some(*node),
                        &format!("satisfies {}", predicate.name()),
                        "not satisfied",
                        suggestion_for(target.role),
                    )),
                    None => Ok(()),
                }
            }
            Assertion::Text { node, expected } => {
                let Some(target) = view.node(*node) else {
                    return Err(self.failure(
                        assertion,
                        Some(*node),
                        "node exists",
                        "node missing",
                        None,
                    ));
                };
                if target.label == *expected {
                    Ok(())
                } else {
                    Err(self.failure(
                        assertion,
                        Some(*node),
                        expected,
                        &target.label,
                        suggestion_for(target.role),
                    ))
                }
            }
            Assertion::Bounds { node, expect } => {
                let Some(rect) = view.bounds(*node) else {
                    return Err(self.failure(
                        assertion,
                        Some(*node),
                        "node exists",
                        "node missing",
                        None,
                    ));
                };
                if let Some((low, high)) = expect.width {
                    let width = rect.width();
                    if !(width.is_finite()
                        && low.is_finite()
                        && high.is_finite()
                        && width >= low
                        && width <= high)
                    {
                        return Err(self.failure(
                            assertion,
                            Some(*node),
                            &format!("width within [{low}, {high}]"),
                            &format!("width {width}"),
                            None,
                        ));
                    }
                }
                if let Some((low, high)) = expect.height {
                    let height = rect.height();
                    if !(height.is_finite()
                        && low.is_finite()
                        && high.is_finite()
                        && height >= low
                        && height <= high)
                    {
                        return Err(self.failure(
                            assertion,
                            Some(*node),
                            &format!("height within [{low}, {high}]"),
                            &format!("height {height}"),
                            None,
                        ));
                    }
                }
                if let Some(point) = expect.contains {
                    if !point.x.is_finite()
                        || !point.y.is_finite()
                        || !rect.is_finite()
                        || !rect.contains_point(point)
                    {
                        return Err(self.failure(
                            assertion,
                            Some(*node),
                            &format!("rect contains {point:?}"),
                            &format!("rect {rect:?}"),
                            None,
                        ));
                    }
                }
                Ok(())
            }
            Assertion::ColorAt {
                pos,
                expect,
                tolerance,
            } => {
                let Some(actual) = self.sample_pixel(*pos) else {
                    return Err(self.failure(
                        assertion,
                        None,
                        "a pixel sample is available",
                        "no pixel sample is available",
                        Some(
                            "attach a PixelSource to the session and capture a frame before asserting on pixels"
                                .to_owned(),
                        ),
                    ));
                };
                if colors_close(*expect, actual, *tolerance) {
                    Ok(())
                } else {
                    Err(self.failure(
                        assertion,
                        None,
                        &format!("{expect:?}"),
                        &format!("{actual:?}"),
                        Some(format!("tolerance is {tolerance}; widen it and retry")),
                    ))
                }
            }
        }
    }

    fn failure(
        &self,
        assertion: &Assertion,
        node: Option<u64>,
        expected: &str,
        actual: &str,
        suggestion: Option<String>,
    ) -> Box<AssertionFailure> {
        let view = self.view();
        Box::new(AssertionFailure {
            kind: assertion.name(),
            node,
            node_path: node.map(|id| view.path(id)),
            expected: expected.to_owned(),
            actual: actual.to_owned(),
            suggestion,
        })
    }
}

fn suggestion_for(role: Role) -> Option<String> {
    match role {
        Role::Switch | Role::CheckBox => {
            Some("this node can be toggled with the Toggle action".to_owned())
        }
        Role::ComboBox => {
            Some("this node can pick an option directly with the SelectOption action".to_owned())
        }
        Role::TextInput => Some("this node can be filled in with the SetText action".to_owned()),
        Role::Button | Role::MenuItem => {
            Some("this node can be triggered with the Click action".to_owned())
        }
        _ => None,
    }
}

fn colors_close(expect: Color, actual: Color, tolerance: u8) -> bool {
    let tolerance = f32::from(tolerance) / 255.0;
    let diff = |a: f32, b: f32| (a - b).abs() <= tolerance;
    diff(expect.r, actual.r) && diff(expect.g, actual.g) && diff(expect.b, actual.b)
}

#[must_use]
pub fn exists(role: Role, name: &str) -> Assertion {
    Assertion::Exists {
        query: NodeQuery::any().role(role).name(name),
    }
}

#[must_use]
pub fn state(node: u64, predicates: Vec<NodePredicate>) -> Assertion {
    Assertion::State { node, predicates }
}

#[must_use]
pub fn bounds(node: u64, expect: BoundsExpect) -> Assertion {
    Assertion::Bounds { node, expect }
}
