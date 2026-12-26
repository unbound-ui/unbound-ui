use std::fmt::Write as _;

use crate::action::SemanticAction;
use crate::gesture::{
    GesturePointerButton, SemanticAnchor, SemanticAnchorTarget, StagedGestureAction,
};
use crate::log::{ActionLog, RecordedEvent, RecordedStep};

#[derive(Clone, Debug, PartialEq)]
pub struct MinimalReproduction {
    pub steps: Vec<RecordedStep>,
    pub script: String,
}

impl MinimalReproduction {
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

fn ddmin_vec<T: Clone, F>(mut test: Vec<T>, mut accept: F) -> Vec<T>
where
    F: FnMut(&[T]) -> bool,
{
    let mut granularity = 2usize;
    let mut scratch: Vec<T> = Vec::with_capacity(test.len());
    while test.len() >= 2 {
        let len = test.len();
        let chunk_size = len.div_ceil(granularity);
        let chunk_count = len.div_ceil(chunk_size);

        let mut reduced = false;
        for chunk_idx in 0..chunk_count {
            let start = chunk_idx * chunk_size;
            let end = (start + chunk_size).min(len);
            if accept(&test[start..end]) {
                test = test[start..end].to_vec();
                granularity = 2;
                reduced = true;
                break;
            }
        }
        if reduced {
            continue;
        }

        for skip_idx in 0..chunk_count {
            let skip_start = skip_idx * chunk_size;
            let skip_end = (skip_start + chunk_size).min(len);
            scratch.clear();
            scratch.extend_from_slice(&test[..skip_start]);
            scratch.extend_from_slice(&test[skip_end..]);
            if !scratch.is_empty() && accept(&scratch) {
                std::mem::swap(&mut test, &mut scratch);
                granularity = granularity.saturating_sub(1).max(2);
                reduced = true;
                break;
            }
        }
        if reduced {
            continue;
        }

        if granularity < len && chunk_count >= 2 {
            for first_idx in 0..chunk_count - 1 {
                let start = first_idx * chunk_size;
                let end = ((first_idx + 2) * chunk_size).min(len);
                if end - start < len && accept(&test[start..end]) {
                    test = test[start..end].to_vec();
                    granularity = granularity.saturating_sub(1).max(2);
                    reduced = true;
                    break;
                }
            }
            if reduced {
                continue;
            }
        }

        if granularity >= len {
            break;
        }
        granularity = (granularity * 2).min(len);
    }

    test
}

#[must_use]
pub fn minimize_failing_steps<F>(steps: &[RecordedStep], mut still_fails: F) -> Vec<RecordedStep>
where
    F: FnMut(&[RecordedStep]) -> bool,
{
    let test: Vec<RecordedStep> = steps.to_vec();
    if !still_fails(&test) {
        return Vec::new();
    }

    ddmin_vec(test, still_fails)
}

#[must_use]
fn is_gesture_lifecycle_valid(events: &[RecordedEvent]) -> bool {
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

fn partition_event_blocks(events: &[RecordedEvent]) -> Vec<Vec<RecordedEvent>> {
    let mut blocks: Vec<Vec<RecordedEvent>> = Vec::new();
    let mut current_gesture: Option<Vec<RecordedEvent>> = None;

    for event in events {
        if current_gesture.is_some() {
            if let Some(group) = current_gesture.as_mut() {
                group.push(event.clone());
            }
            if matches!(
                event,
                RecordedEvent::StagedGesture(
                    StagedGestureAction::Commit | StagedGestureAction::Cancel
                )
            ) {
                if let Some(finished) = current_gesture.take() {
                    blocks.push(finished);
                }
            }
        } else if matches!(
            event,
            RecordedEvent::StagedGesture(StagedGestureAction::Begin { .. })
        ) {
            current_gesture = Some(vec![event.clone()]);
        } else {
            blocks.push(vec![event.clone()]);
        }
    }

    if let Some(unclosed) = current_gesture {
        blocks.push(unclosed);
    }

    blocks
}

#[must_use]
pub fn minimize_failing_events<F>(
    events: &[RecordedEvent],
    mut still_fails: F,
) -> Vec<RecordedEvent>
where
    F: FnMut(&[RecordedEvent]) -> bool,
{
    let original: Vec<RecordedEvent> = events.to_vec();
    if !still_fails(&original) {
        return Vec::new();
    }

    let enforce_valid = is_gesture_lifecycle_valid(&original);

    let blocks = partition_event_blocks(&original);
    let mut flat_scratch: Vec<RecordedEvent> = Vec::with_capacity(original.len());
    let reduced_blocks = ddmin_vec(blocks, |candidate_blocks| {
        flat_scratch.clear();
        for block in candidate_blocks {
            flat_scratch.extend_from_slice(block);
        }
        if enforce_valid && !is_gesture_lifecycle_valid(&flat_scratch) {
            return false;
        }
        still_fails(&flat_scratch)
    });

    let after_blocks: Vec<RecordedEvent> = reduced_blocks.into_iter().flatten().collect();

    ddmin_vec(after_blocks, |candidate| {
        if enforce_valid && !is_gesture_lifecycle_valid(candidate) {
            return false;
        }
        still_fails(candidate)
    })
}

#[must_use]
pub fn script_of(steps: &[RecordedStep]) -> String {
    ActionLog::script_of(steps)
}

#[must_use]
pub fn ctl_script_of_events(events: &[RecordedEvent]) -> String {
    let mut out = String::new();
    for event in events {
        out.push_str(&format_ctl_event(event));
        out.push('\n');
    }
    out
}

#[must_use]
pub fn rust_regression_skeleton_of_events(test_name: &str, events: &[RecordedEvent]) -> String {
    let fn_name = sanitize_rust_ident(test_name);
    let mut out = String::new();
    let _ = writeln!(out, "#[test]");
    let _ = writeln!(out, "fn {fn_name}() {{");
    let _ = writeln!(out, "    let mut log = unbound_agent::ActionLog::new();");
    for (index, event) in events.iter().enumerate() {
        let _ = writeln!(out, "    // step {index}: {}", event.name());
        write_rust_event_statement(&mut out, event);
    }
    let _ = writeln!(out, "    assert_eq!(log.events().len(), {});", events.len());
    let _ = writeln!(out, "}}");
    out
}

fn format_ctl_event(event: &RecordedEvent) -> String {
    match event {
        RecordedEvent::Semantic(action) => format_ctl_semantic(action),
        RecordedEvent::StagedGesture(action) => format_ctl_gesture(action),
        RecordedEvent::ClockAdvance { ms } => format!("<app> ctl clock advance --ms {ms}"),
        RecordedEvent::DndInject { kind, detail } => {
            let sub = normalize_dnd_inject_subcommand(kind);
            let trimmed = detail.trim();
            if trimmed.is_empty() {
                format!("<app> ctl dnd {sub}")
            } else {
                format!("<app> ctl dnd {sub} {trimmed}")
            }
        }
        RecordedEvent::DndInterrupt { kind } => {
            let flag = normalize_dnd_interrupt_flag(kind);
            format!("<app> ctl dnd interrupt {flag}")
        }
    }
}

fn format_ctl_semantic(action: &SemanticAction) -> String {
    match action {
        SemanticAction::Click { node } => format!("<app> ctl click {node}"),
        SemanticAction::Focus { node } => format!("<app> ctl act focus {node}"),
        SemanticAction::Toggle { node } => format!("<app> ctl act toggle {node}"),
        SemanticAction::SetText { node, text } => {
            format!("<app> ctl type {node} {}", quote_cli_arg(text))
        }
        SemanticAction::SelectOption { node, option } => {
            format!(
                "<app> ctl act select-option {node} {}",
                quote_cli_arg(option)
            )
        }
        SemanticAction::SetValue { node, value } => {
            format!("<app> ctl act set-value {node} {value}")
        }
        SemanticAction::Expand { node, expanded } => {
            format!("<app> ctl act expand {node} {expanded}")
        }
        SemanticAction::ScrollIntoView { node } => {
            format!("<app> ctl act scroll-into-view {node}")
        }
        SemanticAction::Scroll { node, delta } => {
            format!("<app> ctl scroll {node} {} {}", delta.x, delta.y)
        }
    }
}

fn format_ctl_gesture(action: &StagedGestureAction) -> String {
    match action {
        StagedGestureAction::Begin { target, button } => {
            let mut cmd = format!(
                "<app> ctl gesture begin {}",
                format_ctl_gesture_target(target)
            );
            match button {
                GesturePointerButton::Left => {}
                GesturePointerButton::Right => cmd.push_str(" --button right"),
                GesturePointerButton::Middle => cmd.push_str(" --button middle"),
            }
            cmd
        }
        StagedGestureAction::Move { target, steps } => {
            format!(
                "<app> ctl gesture move {} --steps {steps}",
                format_ctl_gesture_target(target)
            )
        }
        StagedGestureAction::Hover { ms } => format!("<app> ctl gesture hover --ms {ms}"),
        StagedGestureAction::Modifier {
            alt,
            ctrl,
            shift,
            meta,
        } => format!(
            "<app> ctl gesture modifier --alt {alt} --ctrl {ctrl} --shift {shift} --meta {meta}"
        ),
        StagedGestureAction::Key { key, pressed } => format!(
            "<app> ctl gesture key --key {} --pressed {pressed}",
            quote_cli_arg(key)
        ),
        StagedGestureAction::Wheel { dx, dy } => {
            format!("<app> ctl gesture wheel --wheel {dx},{dy}")
        }
        StagedGestureAction::Status => "<app> ctl gesture status".to_owned(),
        StagedGestureAction::Commit => "<app> ctl gesture commit".to_owned(),
        StagedGestureAction::Cancel => "<app> ctl gesture cancel".to_owned(),
    }
}

fn format_ctl_gesture_target(target: &SemanticAnchorTarget) -> String {
    match target {
        SemanticAnchorTarget::Node {
            node,
            anchor,
            offset_dp,
            ..
        } => {
            let mut flags = format!("--node {node} --anchor {}", anchor.name());
            if offset_dp[0] != 0.0 || offset_dp[1] != 0.0 {
                let _ = write!(flags, " --offset {},{}", offset_dp[0], offset_dp[1]);
            }
            flags
        }
        SemanticAnchorTarget::OutsideWindow { window, dx, dy } => {
            format!("--outside-window {window} --dx {dx} --dy {dy}")
        }
        SemanticAnchorTarget::RawWindowPoint { window, x, y } => {
            format!("--raw-window {window} --x {x} --y {y} --allow-raw-coords")
        }
    }
}

fn normalize_dnd_inject_subcommand(kind: &str) -> String {
    let trimmed = kind.trim();
    if trimmed.starts_with("inject-") {
        return trimmed.to_owned();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "enter" => "inject-enter".to_owned(),
        "move" => "inject-move".to_owned(),
        "drop" => "inject-drop".to_owned(),
        "leave" => "inject-leave".to_owned(),
        other => format!("inject-{other}"),
    }
}

fn normalize_dnd_interrupt_flag(kind: &str) -> String {
    let trimmed = kind.trim();
    if trimmed.starts_with("--") {
        return trimmed.to_owned();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "alt-tab" | "alttab" => "--alt-tab".to_owned(),
        "target-switched" | "targetswitched" => "--target-switched".to_owned(),
        "capture-lost" | "capturelost" | "capture-changed" => "--capture-lost".to_owned(),
        "right-click" | "rightclick" => "--right-click".to_owned(),
        "lock" | "session-locked" => "--lock".to_owned(),
        other => format!("--{other}"),
    }
}

fn quote_cli_arg(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fmt_rust_f32(v: f32) -> String {
    if v.is_nan() {
        "f32::NAN".to_owned()
    } else if v.is_infinite() {
        if v.is_sign_positive() {
            "f32::INFINITY".to_owned()
        } else {
            "f32::NEG_INFINITY".to_owned()
        }
    } else {
        format!("{v:?}")
    }
}

fn sanitize_rust_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "repro_regression".to_owned()
    } else if trimmed.as_bytes()[0].is_ascii_digit() {
        format!("test_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn write_rust_event_statement(out: &mut String, event: &RecordedEvent) {
    match event {
        RecordedEvent::Semantic(action) => {
            let _ = writeln!(out, "    log.record({});", format_rust_semantic(action));
        }
        RecordedEvent::StagedGesture(action) => {
            let _ = writeln!(
                out,
                "    log.record_gesture({});",
                format_rust_gesture(action)
            );
        }
        RecordedEvent::ClockAdvance { ms } => {
            let _ = writeln!(out, "    log.record_clock_advance({ms});");
        }
        RecordedEvent::DndInject { kind, detail } => {
            let _ = writeln!(out, "    log.record_dnd_inject({kind:?}, {detail:?});");
        }
        RecordedEvent::DndInterrupt { kind } => {
            let _ = writeln!(out, "    log.record_dnd_interrupt({kind:?});");
        }
    }
}

fn format_rust_semantic(action: &SemanticAction) -> String {
    match action {
        SemanticAction::Click { node } => {
            format!("unbound_agent::SemanticAction::Click {{ node: {node} }}")
        }
        SemanticAction::Focus { node } => {
            format!("unbound_agent::SemanticAction::Focus {{ node: {node} }}")
        }
        SemanticAction::Toggle { node } => {
            format!("unbound_agent::SemanticAction::Toggle {{ node: {node} }}")
        }
        SemanticAction::SetText { node, text } => format!(
            "unbound_agent::SemanticAction::SetText {{ node: {node}, text: {text:?}.to_owned() }}"
        ),
        SemanticAction::SelectOption { node, option } => format!(
            "unbound_agent::SemanticAction::SelectOption {{ node: {node}, option: {option:?}.to_owned() }}"
        ),
        SemanticAction::SetValue { node, value } => {
            format!(
                "unbound_agent::SemanticAction::SetValue {{ node: {node}, value: {} }}",
                fmt_rust_f32(*value)
            )
        }
        SemanticAction::Expand { node, expanded } => format!(
            "unbound_agent::SemanticAction::Expand {{ node: {node}, expanded: {expanded} }}"
        ),
        SemanticAction::ScrollIntoView { node } => {
            format!("unbound_agent::SemanticAction::ScrollIntoView {{ node: {node} }}")
        }
        SemanticAction::Scroll { node, delta } => format!(
            "unbound_agent::SemanticAction::Scroll {{ node: {node}, delta: unbound_math::Vec2::new({}, {}) }}",
            fmt_rust_f32(delta.x),
            fmt_rust_f32(delta.y)
        ),
    }
}

fn format_rust_gesture(action: &StagedGestureAction) -> String {
    match action {
        StagedGestureAction::Begin { target, button } => format!(
            "unbound_agent::StagedGestureAction::Begin {{ target: {}, button: {} }}",
            format_rust_target(target),
            format_rust_button(*button)
        ),
        StagedGestureAction::Move { target, steps } => format!(
            "unbound_agent::StagedGestureAction::Move {{ target: {}, steps: {steps} }}",
            format_rust_target(target)
        ),
        StagedGestureAction::Hover { ms } => {
            format!("unbound_agent::StagedGestureAction::Hover {{ ms: {ms} }}")
        }
        StagedGestureAction::Modifier {
            alt,
            ctrl,
            shift,
            meta,
        } => format!(
            "unbound_agent::StagedGestureAction::Modifier {{ alt: {alt}, ctrl: {ctrl}, shift: {shift}, meta: {meta} }}"
        ),
        StagedGestureAction::Key { key, pressed } => format!(
            "unbound_agent::StagedGestureAction::Key {{ key: {key:?}.to_owned(), pressed: {pressed} }}"
        ),
        StagedGestureAction::Wheel { dx, dy } => {
            format!(
                "unbound_agent::StagedGestureAction::Wheel {{ dx: {}, dy: {} }}",
                fmt_rust_f32(*dx),
                fmt_rust_f32(*dy)
            )
        }
        StagedGestureAction::Status => "unbound_agent::StagedGestureAction::Status".to_owned(),
        StagedGestureAction::Commit => "unbound_agent::StagedGestureAction::Commit".to_owned(),
        StagedGestureAction::Cancel => "unbound_agent::StagedGestureAction::Cancel".to_owned(),
    }
}

fn format_rust_target(target: &SemanticAnchorTarget) -> String {
    match target {
        SemanticAnchorTarget::Node {
            node,
            anchor,
            offset_dp,
            window,
        } => format!(
            "unbound_agent::SemanticAnchorTarget::Node {{ node: {node}, anchor: {}, offset_dp: [{}, {}], window: {window:?} }}",
            format_rust_anchor(*anchor),
            fmt_rust_f32(offset_dp[0]),
            fmt_rust_f32(offset_dp[1])
        ),
        SemanticAnchorTarget::OutsideWindow { window, dx, dy } => format!(
            "unbound_agent::SemanticAnchorTarget::OutsideWindow {{ window: {window}, dx: {}, dy: {} }}",
            fmt_rust_f32(*dx),
            fmt_rust_f32(*dy)
        ),
        SemanticAnchorTarget::RawWindowPoint { window, x, y } => format!(
            "unbound_agent::SemanticAnchorTarget::RawWindowPoint {{ window: {window}, x: {}, y: {} }}",
            fmt_rust_f32(*x),
            fmt_rust_f32(*y)
        ),
    }
}

fn format_rust_anchor(anchor: SemanticAnchor) -> &'static str {
    match anchor {
        SemanticAnchor::Center => "unbound_agent::SemanticAnchor::Center",
        SemanticAnchor::LeftEdge => "unbound_agent::SemanticAnchor::LeftEdge",
        SemanticAnchor::RightEdge => "unbound_agent::SemanticAnchor::RightEdge",
        SemanticAnchor::TopEdge => "unbound_agent::SemanticAnchor::TopEdge",
        SemanticAnchor::BottomEdge => "unbound_agent::SemanticAnchor::BottomEdge",
        SemanticAnchor::TabBar => "unbound_agent::SemanticAnchor::TabBar",
        SemanticAnchor::Gutter => "unbound_agent::SemanticAnchor::Gutter",
    }
}

fn format_rust_button(button: GesturePointerButton) -> &'static str {
    match button {
        GesturePointerButton::Left => "unbound_agent::GesturePointerButton::Left",
        GesturePointerButton::Right => "unbound_agent::GesturePointerButton::Right",
        GesturePointerButton::Middle => "unbound_agent::GesturePointerButton::Middle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_cli_arg_escapes_control_characters_and_quotes() {
        let quoted = quote_cli_arg("line1\nline2\r\t\"\\end\0");
        assert_eq!(quoted, "\"line1\\nline2\\r\\t\\\"\\\\end\\0\"");
    }

    #[test]
    fn rust_skeleton_emits_compilable_non_finite_floats() {
        let events = vec![
            RecordedEvent::Semantic(SemanticAction::SetValue {
                node: 7,
                value: f32::NAN,
            }),
            RecordedEvent::StagedGesture(StagedGestureAction::Wheel {
                dx: f32::INFINITY,
                dy: f32::NEG_INFINITY,
            }),
        ];
        let code = rust_regression_skeleton_of_events("non finite test", &events);
        assert!(code.contains("value: f32::NAN"), "{code}");
        assert!(code.contains("dx: f32::INFINITY"), "{code}");
        assert!(code.contains("dy: f32::NEG_INFINITY"), "{code}");
    }
}
