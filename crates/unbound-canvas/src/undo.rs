#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::VecDeque;

use rustc_hash::FxHashMap;
use unbound_math::Rect;

#[inline]
fn sanitize_timestamp(now: f64) -> f64 {
    if now.is_finite() { now } else { 0.0 }
}

pub const TEXT_COALESCE_WINDOW: f64 = 0.5;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TransactionKind {
    Discrete,
    Drag,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Geometry {
        id: u32,
        before: Rect,
        after: Rect,
    },
    Text {
        before: String,
        after: String,
    },
    Exist {
        id: u32,
        existed: bool,
        bounds: Rect,
    },
}

impl Edit {
    #[must_use]
    pub fn inverted(&self) -> Self {
        match self {
            Self::Geometry { id, before, after } => Self::Geometry {
                id: *id,
                before: *after,
                after: *before,
            },
            Self::Text { before, after } => Self::Text {
                before: after.clone(),
                after: before.clone(),
            },
            Self::Exist {
                id,
                existed,
                bounds,
            } => Self::Exist {
                id: *id,
                existed: !existed,
                bounds: *bounds,
            },
        }
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        core::mem::size_of::<Self>().saturating_add(match self {
            Self::Text { before, after } => before.len().saturating_add(after.len()),
            _ => 0,
        })
    }

    #[must_use]
    pub fn entity(&self) -> Option<u32> {
        match self {
            Self::Geometry { id, .. } | Self::Exist { id, .. } => Some(*id),
            Self::Text { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Transaction {
    label: &'static str,
    kind: TransactionKind,
    edits: Vec<Edit>,
    geometry_slot: FxHashMap<u32, usize>,
    started: f64,
    last_edit: f64,
}

impl Transaction {
    fn new(label: &'static str, kind: TransactionKind, now: f64) -> Self {
        Self {
            label,
            kind,
            edits: Vec::new(),
            geometry_slot: FxHashMap::default(),
            started: now,
            last_edit: now,
        }
    }

    #[must_use]
    pub fn label(&self) -> &'static str {
        self.label
    }

    #[must_use]
    pub fn kind(&self) -> TransactionKind {
        self.kind
    }

    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    #[must_use]
    pub fn started(&self) -> f64 {
        self.started
    }

    #[must_use]
    pub fn last_edit(&self) -> f64 {
        self.last_edit
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        core::mem::size_of::<Self>() + self.edits.iter().map(Edit::bytes).sum::<usize>()
    }

    fn ends_on_boundary(&self) -> bool {
        match self.edits.last() {
            Some(Edit::Text { after, .. }) => after.chars().last().is_some_and(is_word_boundary),
            _ => false,
        }
    }

    pub fn inverted(&self) -> impl Iterator<Item = Edit> + '_ {
        self.edits.iter().rev().map(Edit::inverted)
    }
}

#[derive(Debug)]
pub struct UndoStack {
    past: VecDeque<Transaction>,
    future: Vec<Transaction>,
    active: Option<Transaction>,
    limit: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(256)
    }
}

impl UndoStack {
    #[must_use]
    pub fn new(limit: usize) -> Self {
        assert!(limit > 0, "history limit must be positive");
        Self {
            past: VecDeque::new(),
            future: Vec::new(),
            active: None,
            limit,
        }
    }

    #[must_use]
    pub fn depth(&self) -> usize {
        self.past.len()
    }

    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.future.len()
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub fn active(&self) -> Option<&Transaction> {
        self.active.as_ref()
    }

    pub fn begin(&mut self, kind: TransactionKind, label: &'static str, now: f64) {
        let now = sanitize_timestamp(now);
        let mergeable = self.active.as_ref().is_some_and(|active| {
            let dt = now - active.last_edit;
            active.kind == TransactionKind::Text
                && kind == TransactionKind::Text
                && dt.is_finite()
                && (0.0..=TEXT_COALESCE_WINDOW).contains(&dt)
                && !active.ends_on_boundary()
        });
        if mergeable {
            return;
        }
        self.commit();
        self.active = Some(Transaction::new(label, kind, now));
    }

    pub fn record_geometry(&mut self, id: u32, before: Rect, after: Rect, now: f64) -> bool {
        if !before.is_finite() || !after.is_finite() || before == after {
            return false;
        }
        let Some(active) = &mut self.active else {
            return false;
        };
        active.last_edit = sanitize_timestamp(now);
        if let Some(&slot) = active.geometry_slot.get(&id) {
            if let Some(Edit::Geometry { after: stored, .. }) = active.edits.get_mut(slot) {
                *stored = after;
            }
            return true;
        }
        let slot = active.edits.len();
        active.edits.push(Edit::Geometry { id, before, after });
        active.geometry_slot.insert(id, slot);
        true
    }

    pub fn record_text(&mut self, before: &str, after: &str, now: f64) -> bool {
        if before == after {
            return false;
        }
        let Some(active) = &mut self.active else {
            return false;
        };
        active.last_edit = sanitize_timestamp(now);
        if active.kind != TransactionKind::Text {
            active.edits.push(Edit::Text {
                before: before.to_owned(),
                after: after.to_owned(),
            });
            return true;
        }
        if let Some(Edit::Text {
            after: previous, ..
        }) = active.edits.last_mut()
        {
            let extends = after.starts_with(previous.as_str()) && after.len() > previous.len();
            let appended_is_word = after
                .strip_prefix(previous.as_str())
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| !is_word_boundary(c));
            if extends && appended_is_word {
                previous.clear();
                previous.push_str(after);
                return true;
            }
        }
        active.edits.push(Edit::Text {
            before: before.to_owned(),
            after: after.to_owned(),
        });
        true
    }

    pub fn record_exist(&mut self, id: u32, existed: bool, bounds: Rect, now: f64) -> bool {
        if !bounds.is_finite() {
            return false;
        }
        let Some(active) = &mut self.active else {
            return false;
        };
        active.last_edit = sanitize_timestamp(now);
        active.edits.push(Edit::Exist {
            id,
            existed,
            bounds,
        });
        true
    }

    pub fn commit(&mut self) -> Option<&Transaction> {
        let mut active = self.active.take()?;
        if active.is_empty() {
            return None;
        }
        active.geometry_slot = FxHashMap::default();
        self.past.push_back(active);
        self.future.clear();
        while self.past.len() > self.limit {
            self.past.pop_front();
        }
        self.past.back()
    }

    pub fn abort(&mut self) -> Vec<Edit> {
        let Some(active) = self.active.take() else {
            return Vec::new();
        };
        active.edits.iter().rev().map(Edit::inverted).collect()
    }

    pub fn undo(&mut self) -> Option<&Transaction> {
        if self.active.is_some() {
            self.commit();
        }
        let entry = self.past.pop_back()?;
        self.future.push(entry);
        self.future.last()
    }

    pub fn redo(&mut self) -> Option<&Transaction> {
        let entry = self.future.pop()?;
        self.past.push_back(entry);
        self.past.back()
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        self.past
            .iter()
            .map(Transaction::bytes)
            .fold(0usize, usize::saturating_add)
            .saturating_add(
                self.future
                    .iter()
                    .map(Transaction::bytes)
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(self.active.as_ref().map_or(0, Transaction::bytes))
    }

    #[must_use]
    pub fn undo_label(&self) -> Option<&'static str> {
        self.past.back().map(Transaction::label)
    }

    #[must_use]
    pub fn redo_label(&self) -> Option<&'static str> {
        self.future.last().map(Transaction::label)
    }
}

#[must_use]
pub fn is_word_boundary(c: char) -> bool {
    c.is_whitespace() || c.is_ascii_punctuation() || is_cjk_punctuation(c)
}

fn is_cjk_punctuation(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{303F}'
        | '\u{FF00}'..='\u{FF65}'
        | '\u{2018}'..='\u{201F}'
        | '\u{2026}' | '\u{2014}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    #[test]
    fn a_drag_of_many_frames_is_one_undo_step() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        let start = rect(0.0, 0.0, 10.0, 10.0);
        for frame in 1..=120u32 {
            let now = rect(f32::from(frame as u16), 0.0, 10.0, 10.0);
            stack.record_geometry(7, start, now, f64::from(frame) / 120.0);
        }
        stack.commit();
        assert_eq!(stack.depth(), 1);
        let txn = &stack.past[0];
        assert_eq!(txn.edits().len(), 1, "one entity, one entry");
        match &txn.edits()[0] {
            Edit::Geometry { before, after, .. } => {
                assert_eq!(*before, start);
                assert_eq!(*after, rect(120.0, 0.0, 10.0, 10.0));
            }
            other => panic!("unexpected edit {other:?}"),
        }
    }

    #[test]
    fn a_click_without_movement_records_nothing() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        assert!(!stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(0.0, 0.0, 1.0, 1.0), 0.1));
        assert!(stack.commit().is_none());
        assert_eq!(stack.depth(), 0);
        assert!(!stack.can_undo());
    }

    #[test]
    fn abort_discards_the_open_transaction() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(5.0, 5.0, 1.0, 1.0), 0.1);
        stack.abort();
        assert!(!stack.is_open());
        assert_eq!(stack.depth(), 0);
    }

    #[test]
    fn undo_and_redo_walk_the_history() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "move a", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(10.0, 0.0, 1.0, 1.0), 0.1);
        stack.commit();
        stack.begin(TransactionKind::Drag, "move b", 0.2);
        stack.record_geometry(2, rect(0.0, 0.0, 1.0, 1.0), rect(20.0, 0.0, 1.0, 1.0), 0.3);
        stack.commit();

        let undo = stack.undo().unwrap();
        assert_eq!(undo.label(), "move b");
        let inverse: Vec<_> = undo.inverted().collect();
        assert_eq!(
            inverse[0],
            Edit::Geometry {
                id: 2,
                before: rect(20.0, 0.0, 1.0, 1.0),
                after: rect(0.0, 0.0, 1.0, 1.0)
            }
        );
        assert_eq!(stack.redo_depth(), 1);

        stack.undo();
        assert!(!stack.can_undo());
        assert_eq!(stack.redo_depth(), 2);

        let redo = stack.redo().unwrap();
        assert_eq!(redo.label(), "move a");
        assert_eq!(stack.depth(), 1);
        assert_eq!(stack.redo_depth(), 1);
    }

    #[test]
    fn a_new_commit_clears_the_redo_stack() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Discrete, "a", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(1.0, 0.0, 1.0, 1.0), 0.1);
        stack.commit();
        stack.undo();
        assert_eq!(stack.redo_depth(), 1);
        stack.begin(TransactionKind::Discrete, "b", 0.2);
        stack.record_geometry(1, rect(1.0, 0.0, 1.0, 1.0), rect(2.0, 0.0, 1.0, 1.0), 0.3);
        stack.commit();
        assert_eq!(stack.redo_depth(), 0, "branching must drop the redo tail");
    }

    #[test]
    fn typing_merges_into_one_step() {
        let mut stack = UndoStack::new(16);
        let mut now = 0.0;
        let mut text = String::new();
        for c in "hello".chars() {
            stack.begin(TransactionKind::Text, "type", now);
            let before = text.clone();
            text.push(c);
            assert!(stack.record_text(&before, &text, now));
            now += 0.1;
        }
        stack.commit();
        assert_eq!(stack.depth(), 1, "five keystrokes must be one step");
        match &stack.past[0].edits()[0] {
            Edit::Text { before, after } => {
                assert_eq!(before, "");
                assert_eq!(after, "hello");
            }
            other => panic!("unexpected edit {other:?}"),
        }
    }

    #[test]
    fn a_space_starts_a_new_undo_step() {
        let mut stack = UndoStack::new(16);
        let mut now = 0.0;
        let mut text = String::new();
        for c in "ab cd".chars() {
            stack.begin(TransactionKind::Text, "type", now);
            let before = text.clone();
            text.push(c);
            stack.record_text(&before, &text, now);
            now += 0.1;
        }
        stack.commit();
        assert_eq!(stack.depth(), 2, "{:?}", stack.past);
    }

    #[test]
    fn a_long_pause_starts_a_new_undo_step() {
        let mut stack = UndoStack::new(16);
        let mut text = String::new();
        stack.begin(TransactionKind::Text, "type", 0.0);
        let before = text.clone();
        text.push('a');
        stack.record_text(&before, &text, 0.0);
        stack.commit();

        stack.begin(TransactionKind::Text, "type", 10.0);
        let before = text.clone();
        text.push('b');
        stack.record_text(&before, &text, 10.0);
        stack.commit();
        assert_eq!(stack.depth(), 2);
    }

    #[test]
    fn a_non_extension_starts_a_new_edit_within_the_transaction() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Text, "type", 0.0);
        stack.record_text("ab", "abc", 0.1);
        stack.record_text("abc", "Xabc", 0.2);
        stack.commit();
        assert_eq!(stack.past[0].edits().len(), 2);
    }

    #[test]
    fn history_respects_its_limit() {
        let mut stack = UndoStack::new(3);
        for i in 0..10u32 {
            stack.begin(TransactionKind::Discrete, "step", f64::from(i));
            stack.record_geometry(
                i,
                rect(0.0, 0.0, 1.0, 1.0),
                rect(1.0, 0.0, 1.0, 1.0),
                f64::from(i),
            );
            stack.commit();
        }
        assert_eq!(stack.depth(), 3);
    }

    #[test]
    fn a_drag_on_a_million_node_canvas_costs_bytes_not_megabytes() {
        let mut stack = UndoStack::new(128);
        stack.begin(TransactionKind::Drag, "drag 3", 0.0);
        for frame in 0..600u32 {
            for id in [11u32, 22, 33] {
                let x = frame as f32;
                stack.record_geometry(
                    id,
                    rect(0.0, id as f32, 10.0, 10.0),
                    rect(x, id as f32, 10.0, 10.0),
                    f64::from(frame) / 120.0,
                );
            }
        }
        stack.commit();
        assert_eq!(stack.past[0].edits().len(), 3);
        assert!(
            stack.bytes() < 1024,
            "history grew to {} bytes",
            stack.bytes()
        );
    }

    #[test]
    fn opening_a_second_transaction_commits_the_first() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(3.0, 0.0, 1.0, 1.0), 0.1);
        stack.begin(TransactionKind::Discrete, "delete", 0.2);
        assert_eq!(stack.depth(), 1, "the interrupted drag must be preserved");
        assert!(stack.is_open());
    }

    #[test]
    fn undo_commits_an_open_transaction_first() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(3.0, 0.0, 1.0, 1.0), 0.1);
        let undone = stack.undo().unwrap();
        assert_eq!(undone.label(), "drag");
        assert!(!stack.is_open());
    }

    #[test]
    fn existence_edits_invert_cleanly() {
        let bounds = rect(1.0, 2.0, 3.0, 4.0);
        let edit = Edit::Exist {
            id: 4,
            existed: true,
            bounds,
        };
        assert_eq!(
            edit.inverted(),
            Edit::Exist {
                id: 4,
                existed: false,
                bounds,
            }
        );
        assert_eq!(edit.entity(), Some(4));
    }

    #[test]
    fn an_undone_deletion_restores_the_bounds() {
        let mut stack = UndoStack::new(16);
        let bounds = rect(10.0, 20.0, 30.0, 40.0);
        stack.begin(TransactionKind::Discrete, "delete", 0.0);
        stack.record_exist(7, false, bounds, 0.1);
        stack.commit();
        let transaction = stack.undo().expect("a step to undo");
        let edits: Vec<Edit> = transaction.inverted().collect();
        assert_eq!(
            edits,
            vec![Edit::Exist {
                id: 7,
                existed: true,
                bounds,
            }],
            "undoing a deletion must restore the entity's geometry"
        );
    }

    #[test]
    fn aborting_returns_the_edits_that_revert_it() {
        let mut stack = UndoStack::new(16);
        stack.begin(TransactionKind::Drag, "drag", 0.0);
        stack.record_geometry(1, rect(0.0, 0.0, 1.0, 1.0), rect(5.0, 5.0, 1.0, 1.0), 0.1);
        let reverted = stack.abort();
        assert_eq!(
            reverted,
            vec![Edit::Geometry {
                id: 1,
                before: rect(5.0, 5.0, 1.0, 1.0),
                after: rect(0.0, 0.0, 1.0, 1.0),
            }],
            "aborting must revert the edits, not forget them"
        );
        assert!(!stack.is_open());
        assert_eq!(stack.depth(), 0);
    }

    #[test]
    fn word_boundaries_cover_ascii_and_cjk() {
        assert!(is_word_boundary(' '));
        assert!(is_word_boundary('\n'));
        assert!(is_word_boundary(','));
        assert!(is_word_boundary('，')); // lang-ok: CJK word boundary
        assert!(is_word_boundary('。')); // lang-ok: CJK word boundary
        assert!(!is_word_boundary('a'));
        assert!(!is_word_boundary('中')); // lang-ok: CJK non-boundary
    }

    #[test]
    fn guards_non_finite_inputs_and_evicts_oldest_in_order() {
        let mut stack = UndoStack::new(3);
        stack.begin(TransactionKind::Drag, "bad-rect", 1.0);
        stack.record_geometry(
            1,
            rect(f32::NAN, 0.0, 10.0, 10.0),
            rect(1.0, 1.0, 10.0, 10.0),
            1.1,
        );
        stack.record_exist(2, true, rect(0.0, 0.0, f32::INFINITY, 10.0), 1.2);
        stack.commit();
        assert_eq!(stack.depth(), 0, "non-finite rects must not be recorded");

        stack.begin(TransactionKind::Text, "t1", 10.0);
        stack.record_text("", "a", 10.0);
        stack.commit();
        stack.begin(TransactionKind::Text, "t2", 9.0);
        stack.record_text("a", "ab", 9.0);
        stack.commit();
        stack.begin(TransactionKind::Text, "t3", f64::NAN);
        stack.record_text("ab", "abc", f64::NAN);
        stack.commit();
        assert_eq!(stack.depth(), 3);

        for (idx, label) in [(1u32, "step-1"), (2u32, "step-2")] {
            stack.begin(TransactionKind::Discrete, label, 20.0 + f64::from(idx));
            stack.record_geometry(
                idx,
                rect(0.0, 0.0, 10.0, 10.0),
                rect(f32::from(idx as u8), 0.0, 10.0, 10.0),
                20.0 + f64::from(idx),
            );
            stack.commit();
            assert!(
                stack
                    .past
                    .back()
                    .expect("committed tx")
                    .geometry_slot
                    .is_empty(),
                "committed transaction must release geometry_slot map"
            );
        }
        assert_eq!(stack.depth(), 3);
        assert_eq!(stack.undo().expect("u1").label, "step-2");
        assert_eq!(stack.undo().expect("u2").label, "step-1");
        assert_eq!(stack.undo().expect("u3").label, "t3");
        assert!(stack.undo().is_none());
    }
}
