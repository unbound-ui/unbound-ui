#![forbid(unsafe_op_in_unsafe_fn)]

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{SemanticIntent, SemanticRegion};
use unbound_input::ScopeId;
use unbound_theme::ThemeKind;
use unbound_world::NodeId;

use crate::i18n::{LayoutDirection, Locale};
use crate::key_scope::KeyScope;
use crate::state_store::WidgetStateStore;
use crate::{PendingWidget, ViewContext};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoStats {
    pub hits: u64,
    pub misses: u64,
    pub bails: u64,
    pub evictions: u64,
    pub hits_last_frame: u32,
    pub misses_last_frame: u32,
    pub bails_last_frame: u32,
    pub cached_entries: usize,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MemoContextStamp {
    pub parent: NodeId,
    pub depth: u16,
    pub z_base: u16,
    pub key_scope: KeyScope,
    pub in_tooltip_overlay: bool,
    pub theme: ThemeKind,
    pub theme_transition_remaining_bits: u32,
    pub locale: Locale,
    pub direction: LayoutDirection,
    pub date_time_format_fingerprint: u64,
    pub effective_scale_bits: u32,
    pub font_scale_bits: u32,
    pub window_focused: bool,
    pub window_maximized: bool,
    pub window_fullscreen: bool,
    pub backdrop_active: bool,
    pub drag_generation: u64,
}

impl MemoContextStamp {
    #[must_use]
    pub fn capture(
        parent: NodeId,
        depth: u16,
        z_base: u16,
        key_scope: KeyScope,
        in_tooltip_overlay: bool,
        ctx: &ViewContext,
    ) -> Self {
        Self {
            parent,
            depth,
            z_base,
            key_scope,
            in_tooltip_overlay,
            theme: ctx.theme,
            theme_transition_remaining_bits: ctx.theme_transition_remaining_secs.to_bits(),
            locale: ctx.locale,
            direction: ctx.direction,
            date_time_format_fingerprint: ctx.date_time_format_fingerprint,
            effective_scale_bits: ctx.effective_scale.to_bits(),
            font_scale_bits: ctx.font_scale.to_bits(),
            window_focused: ctx.window_focused,
            window_maximized: ctx.window_maximized,
            window_fullscreen: ctx.window_fullscreen,
            backdrop_active: ctx.backdrop_active,
            drag_generation: ctx.drag_generation,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoInteractionStamp {
    pub hovered: Option<u64>,
    pub pressed: Option<u64>,
    pub focused: Option<u64>,
    pub focus_visible: bool,
    pub active_tooltip_anchor: Option<u64>,
}

impl MemoInteractionStamp {
    #[must_use]
    pub fn capture(
        ctx: &ViewContext,
        active_managed_tooltip_anchor: Option<u64>,
        subtree_key_set: &FxHashSet<u64>,
    ) -> Self {
        let hovered = ctx
            .hovered
            .filter(|k| subtree_key_set.contains(k))
            .or_else(|| {
                ctx.hovered_ancestors()
                    .iter()
                    .copied()
                    .find(|k| subtree_key_set.contains(k))
            });
        let pressed = ctx
            .pressed
            .filter(|k| subtree_key_set.contains(k))
            .or_else(|| {
                ctx.pressed_ancestors()
                    .iter()
                    .copied()
                    .find(|k| subtree_key_set.contains(k))
            });
        let focused = ctx.focused.filter(|k| subtree_key_set.contains(k));
        let focus_visible = focused.is_some() && ctx.focus_visible;
        let active_tooltip_anchor =
            active_managed_tooltip_anchor.filter(|k| subtree_key_set.contains(k));
        Self {
            hovered,
            pressed,
            focused,
            focus_visible,
            active_tooltip_anchor,
        }
    }

    #[must_use]
    pub const fn has_active_interaction(&self) -> bool {
        self.hovered.is_some()
            || self.pressed.is_some()
            || self.focused.is_some()
            || self.active_tooltip_anchor.is_some()
    }
}

#[derive(Clone, Debug)]
pub struct MemoEntry {
    pub generation: u64,
    pub context_stamp: MemoContextStamp,
    pub interaction_stamp: MemoInteractionStamp,
    pub cacheable: bool,
    pub root_nodes: Vec<NodeId>,
    pub subtree_keys: Vec<u64>,
    pub subtree_key_set: FxHashSet<u64>,
    pub pending_widgets: Vec<PendingWidget>,
    pub retained_state_keys: Vec<u64>,
    pub semantic_intents: Vec<(u64, SemanticIntent)>,
    pub semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
    pub scope_shortcut_contexts: Vec<(ScopeId, String)>,
    pub managed_tooltip_anchors: Vec<(u64, u64)>,
    pub title_bar_slot_shields: Vec<u64>,
    pub child_memo_keys: Vec<u64>,
    pub last_seen_frame: u64,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoStackFrame {
    pub memo_key: u64,
    pub local_seq: u64,
}

#[derive(Default, Debug)]
struct MemoCaptureLog {
    seen_keys: Vec<u64>,
    child_memo_keys: Vec<u64>,
    semantic_intents: Vec<(u64, SemanticIntent)>,
    scope_shortcut_contexts: Vec<(ScopeId, String)>,
    managed_tooltip_anchors: Vec<(u64, u64)>,
    title_bar_slot_shields: Vec<u64>,
}

impl MemoCaptureLog {
    fn clear(&mut self) {
        self.seen_keys.clear();
        self.child_memo_keys.clear();
        self.semantic_intents.clear();
        self.scope_shortcut_contexts.clear();
        self.managed_tooltip_anchors.clear();
        self.title_bar_slot_shields.clear();
    }

    fn truncate(&mut self, mark: MemoCaptureMark) {
        self.seen_keys.truncate(mark.seen_keys_len);
        self.child_memo_keys.truncate(mark.child_memo_keys_len);
        self.semantic_intents.truncate(mark.semantic_intents_len);
        self.scope_shortcut_contexts
            .truncate(mark.scope_shortcut_contexts_len);
        self.managed_tooltip_anchors
            .truncate(mark.managed_tooltip_anchors_len);
        self.title_bar_slot_shields
            .truncate(mark.title_bar_slot_shields_len);
    }
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoCaptureMark {
    seen_keys_len: usize,
    child_memo_keys_len: usize,
    semantic_intents_len: usize,
    scope_shortcut_contexts_len: usize,
    managed_tooltip_anchors_len: usize,
    title_bar_slot_shields_len: usize,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoUnwindState {
    stack_len: usize,
    capture_mark: MemoCaptureMark,
}

pub(crate) struct MemoReplayTargets<'a> {
    pub parent: NodeId,
    pub seen_keys: &'a mut FxHashSet<u64>,
    pub declared_children: &'a mut FxHashMap<NodeId, Vec<NodeId>>,
    pub pending: &'a mut Vec<PendingWidget>,
    pub widget_state: &'a mut WidgetStateStore,
    pub semantic_intents: &'a mut FxHashMap<u64, SemanticIntent>,
    pub semantic_regions: &'a mut Vec<(Option<NodeId>, SemanticRegion)>,
    pub scope_shortcut_contexts: &'a mut FxHashMap<ScopeId, String>,
    pub managed_tooltip_anchors: &'a mut FxHashMap<u64, u64>,
    pub title_bar_slot_shields: &'a mut FxHashSet<u64>,
}

pub(crate) struct MemoCaptureCommit {
    pub effective_memo_key: u64,
    pub generation: u64,
    pub context_stamp: MemoContextStamp,
    pub root_nodes: Vec<NodeId>,
    pub pending_widgets: Vec<PendingWidget>,
    pub retained_state_keys: Vec<u64>,
    pub semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
}

#[derive(Default, Debug)]
pub struct ViewMemoCache {
    entries: FxHashMap<u64, MemoEntry>,
    seen_this_pass: FxHashSet<u64>,
    stack: Vec<MemoStackFrame>,
    capture: MemoCaptureLog,
    current_frame: u64,
    stats: MemoStats,
}

impl ViewMemoCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn stats(&self) -> MemoStats {
        let mut snapshot = self.stats;
        snapshot.cached_entries = self.entries.len();
        snapshot
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.seen_this_pass.clear();
        self.stack.clear();
        self.capture.clear();
    }

    pub(crate) fn begin_frame(&mut self, frame_index: u64) {
        self.current_frame = frame_index;
        self.stats.hits_last_frame = 0;
        self.stats.misses_last_frame = 0;
        self.stats.bails_last_frame = 0;
    }

    pub(crate) fn begin_pass(&mut self) {
        self.seen_this_pass.clear();
        self.stack.clear();
        self.capture.clear();
    }

    #[must_use]
    #[inline]
    pub(crate) fn is_capturing(&self) -> bool {
        !self.stack.is_empty()
    }

    #[inline]
    pub(crate) fn top_frame_mut(&mut self) -> Option<&mut MemoStackFrame> {
        self.stack.last_mut()
    }

    #[must_use]
    #[inline]
    pub(crate) fn seen_in_pass(&self, effective_memo_key: u64) -> bool {
        self.seen_this_pass.contains(&effective_memo_key)
    }

    #[must_use]
    #[inline]
    pub(crate) fn get(&self, effective_memo_key: u64) -> Option<&MemoEntry> {
        self.entries.get(&effective_memo_key)
    }

    #[inline]
    pub(crate) fn record_seen_key(&mut self, key: u64) {
        if !self.stack.is_empty() {
            self.capture.seen_keys.push(key);
        }
    }

    #[inline]
    pub(crate) fn record_semantic_intent(&mut self, key: u64, intent: &SemanticIntent) {
        if !self.stack.is_empty() {
            self.capture.semantic_intents.push((key, intent.clone()));
        }
    }

    #[inline]
    pub(crate) fn record_scope_shortcut_context(&mut self, scope: ScopeId, context: &str) {
        if !self.stack.is_empty() {
            self.capture
                .scope_shortcut_contexts
                .push((scope, context.to_owned()));
        }
    }

    #[inline]
    pub(crate) fn record_managed_tooltip_anchor(&mut self, anchor: u64, delay_ms: u64) {
        if !self.stack.is_empty() {
            self.capture
                .managed_tooltip_anchors
                .push((anchor, delay_ms));
        }
    }

    #[inline]
    pub(crate) fn record_title_bar_slot_shield(&mut self, key: u64) {
        if !self.stack.is_empty() {
            self.capture.title_bar_slot_shields.push(key);
        }
    }

    #[must_use]
    pub(crate) fn capture_unwind_state(&self) -> MemoUnwindState {
        MemoUnwindState {
            stack_len: self.stack.len(),
            capture_mark: self.current_capture_mark(),
        }
    }

    pub(crate) fn restore_unwind_state(&mut self, state: MemoUnwindState) {
        self.stack.truncate(state.stack_len);
        if self.stack.is_empty() {
            self.capture.clear();
        } else {
            self.capture.truncate(state.capture_mark);
        }
    }

    pub(crate) fn begin_capture(&mut self, effective_memo_key: u64) -> MemoCaptureMark {
        let mark = self.current_capture_mark();
        self.stack.push(MemoStackFrame {
            memo_key: effective_memo_key,
            local_seq: 0,
        });
        mark
    }

    pub(crate) fn replay_hit(
        &mut self,
        effective_memo_key: u64,
        targets: &mut MemoReplayTargets<'_>,
    ) -> bool {
        let child_keys = {
            let Some(entry) = self.entries.get_mut(&effective_memo_key) else {
                return false;
            };
            entry.last_seen_frame = self.current_frame;
            self.seen_this_pass.insert(effective_memo_key);

            targets.seen_keys.extend(entry.subtree_keys.iter().copied());
            targets
                .declared_children
                .entry(targets.parent)
                .or_default()
                .extend(entry.root_nodes.iter().copied());
            targets
                .pending
                .extend(entry.pending_widgets.iter().cloned());
            for &state_key in &entry.retained_state_keys {
                targets.widget_state.retain_key(state_key);
            }
            for (k, intent) in &entry.semantic_intents {
                targets.semantic_intents.insert(*k, intent.clone());
            }
            targets
                .semantic_regions
                .extend(entry.semantic_regions.iter().cloned());
            for (scope, ctx_name) in &entry.scope_shortcut_contexts {
                targets
                    .scope_shortcut_contexts
                    .insert(*scope, ctx_name.clone());
            }
            for &(anchor, delay_ms) in &entry.managed_tooltip_anchors {
                targets.managed_tooltip_anchors.insert(anchor, delay_ms);
            }
            targets
                .title_bar_slot_shields
                .extend(entry.title_bar_slot_shields.iter().copied());

            if !self.stack.is_empty() {
                self.capture
                    .seen_keys
                    .extend(entry.subtree_keys.iter().copied());
                self.capture.child_memo_keys.push(effective_memo_key);
                self.capture
                    .child_memo_keys
                    .extend(entry.child_memo_keys.iter().copied());
                self.capture
                    .semantic_intents
                    .extend(entry.semantic_intents.iter().cloned());
                self.capture
                    .scope_shortcut_contexts
                    .extend(entry.scope_shortcut_contexts.iter().cloned());
                self.capture
                    .managed_tooltip_anchors
                    .extend(entry.managed_tooltip_anchors.iter().copied());
                self.capture
                    .title_bar_slot_shields
                    .extend(entry.title_bar_slot_shields.iter().copied());
            }

            if entry.child_memo_keys.is_empty() {
                Vec::new()
            } else {
                entry.child_memo_keys.clone()
            }
        };

        for child_key in child_keys {
            if let Some(child_entry) = self.entries.get_mut(&child_key) {
                child_entry.last_seen_frame = self.current_frame;
            }
        }

        self.stats.hits = self.stats.hits.saturating_add(1);
        self.stats.hits_last_frame = self.stats.hits_last_frame.saturating_add(1);
        true
    }

    pub(crate) fn finish_capture(
        &mut self,
        mark: MemoCaptureMark,
        commit: MemoCaptureCommit,
        ctx: &ViewContext,
        active_managed_tooltip_anchor: Option<u64>,
    ) {
        let _ = self.stack.pop();
        self.seen_this_pass.insert(commit.effective_memo_key);

        let mut subtree_keys = Vec::new();
        let mut subtree_key_set = FxHashSet::default();
        if mark.seen_keys_len < self.capture.seen_keys.len() {
            for &key in &self.capture.seen_keys[mark.seen_keys_len..] {
                if subtree_key_set.insert(key) {
                    subtree_keys.push(key);
                }
            }
        }

        let mut child_memo_keys = Vec::new();
        if mark.child_memo_keys_len < self.capture.child_memo_keys.len() {
            child_memo_keys
                .extend_from_slice(&self.capture.child_memo_keys[mark.child_memo_keys_len..]);
            child_memo_keys.sort_unstable();
            child_memo_keys.dedup();
        }

        let semantic_intents = if mark.semantic_intents_len < self.capture.semantic_intents.len() {
            self.capture.semantic_intents[mark.semantic_intents_len..].to_vec()
        } else {
            Vec::new()
        };

        let scope_shortcut_contexts =
            if mark.scope_shortcut_contexts_len < self.capture.scope_shortcut_contexts.len() {
                self.capture.scope_shortcut_contexts[mark.scope_shortcut_contexts_len..].to_vec()
            } else {
                Vec::new()
            };

        let managed_tooltip_anchors =
            if mark.managed_tooltip_anchors_len < self.capture.managed_tooltip_anchors.len() {
                self.capture.managed_tooltip_anchors[mark.managed_tooltip_anchors_len..].to_vec()
            } else {
                Vec::new()
            };

        let title_bar_slot_shields =
            if mark.title_bar_slot_shields_len < self.capture.title_bar_slot_shields.len() {
                let mut shields =
                    self.capture.title_bar_slot_shields[mark.title_bar_slot_shields_len..].to_vec();
                shields.sort_unstable();
                shields.dedup();
                shields
            } else {
                Vec::new()
            };

        let interaction_stamp =
            MemoInteractionStamp::capture(ctx, active_managed_tooltip_anchor, &subtree_key_set);

        let entry = MemoEntry {
            generation: commit.generation,
            context_stamp: commit.context_stamp,
            interaction_stamp,
            cacheable: true,
            root_nodes: commit.root_nodes,
            subtree_keys,
            subtree_key_set,
            pending_widgets: commit.pending_widgets,
            retained_state_keys: commit.retained_state_keys,
            semantic_intents,
            semantic_regions: commit.semantic_regions,
            scope_shortcut_contexts,
            managed_tooltip_anchors,
            title_bar_slot_shields,
            child_memo_keys,
            last_seen_frame: self.current_frame,
        };
        self.entries.insert(commit.effective_memo_key, entry);

        if self.stack.is_empty() {
            self.capture.clear();
        } else {
            self.capture.child_memo_keys.push(commit.effective_memo_key);
        }

        self.stats.misses = self.stats.misses.saturating_add(1);
        self.stats.misses_last_frame = self.stats.misses_last_frame.saturating_add(1);
    }

    pub(crate) fn finish_bail(&mut self, effective_memo_key: u64, remove_existing_entry: bool) {
        let _ = self.stack.pop();
        if remove_existing_entry {
            self.entries.remove(&effective_memo_key);
            self.seen_this_pass.insert(effective_memo_key);
        }
        if self.stack.is_empty() {
            self.capture.clear();
        }
        self.stats.misses = self.stats.misses.saturating_add(1);
        self.stats.misses_last_frame = self.stats.misses_last_frame.saturating_add(1);
        self.stats.bails = self.stats.bails.saturating_add(1);
        self.stats.bails_last_frame = self.stats.bails_last_frame.saturating_add(1);
    }

    pub fn evict_unseen(&mut self, current_frame: u64) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, entry| entry.last_seen_frame == current_frame);
        let evicted = before.saturating_sub(self.entries.len());
        self.stats.evictions = self.stats.evictions.saturating_add(evicted as u64);
        evicted
    }

    fn current_capture_mark(&self) -> MemoCaptureMark {
        MemoCaptureMark {
            seen_keys_len: self.capture.seen_keys.len(),
            child_memo_keys_len: self.capture.child_memo_keys.len(),
            semantic_intents_len: self.capture.semantic_intents.len(),
            scope_shortcut_contexts_len: self.capture.scope_shortcut_contexts.len(),
            managed_tooltip_anchors_len: self.capture.managed_tooltip_anchors.len(),
            title_bar_slot_shields_len: self.capture.title_bar_slot_shields.len(),
        }
    }
}
