use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::LayerTier;
use unbound_input::{
    DefaultActionPolicy, EscapePolicy, FocusCause, FocusChanged, FocusManager, FocusTrapLevel,
    FocusTree, ScopeId,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayEscapeFilter, OverlayEscapeOutcome, OverlayGroupId, OverlayKind,
    OverlayLayerKind, OverlayStack,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayKeyboardSessionKind {
    Menu,
    Select,
    Combobox,
    ModalDialog,
    Popover,
}

impl OverlayKeyboardSessionKind {
    #[must_use]
    pub const fn from_overlay_kind(kind: OverlayKind) -> Option<Self> {
        match kind {
            OverlayKind::Menu => Some(Self::Menu),
            OverlayKind::Modal => Some(Self::ModalDialog),
            OverlayKind::Popover => Some(Self::Popover),
            OverlayKind::FloatingChrome
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::Toast
            | OverlayKind::WindowOverlay => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverlayKeyboardSession {
    pub overlay_node: u64,
    pub kind: OverlayKeyboardSessionKind,
    pub host_node: u64,
    pub default_action: DefaultActionPolicy,
    pub escape_policy: EscapePolicy,
    pub opened_frame_id: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayEscapeResult {
    PassThrough,
    Dismissed(u64),
    SwallowedByStrongModal(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct ManagedPopupDismissTarget<'a> {
    pub owner_key: u64,
    pub own_overlay_keys: &'a [u64],
    pub hit_rects: &'a [Rect],
    pub occluded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagedPopupDismissOutcome {
    pub any_hit: bool,
    pub dismissed_owners: Vec<u64>,
    pub dismissed_overlay_keys: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct OverlayManager {
    stack: OverlayStack,
    overlay_scopes: FxHashMap<u64, ScopeId>,
    sessions: FxHashMap<u64, OverlayKeyboardSession>,
    current_frame_id: u64,
    dismissed: FxHashSet<u64>,
    declarative: FxHashSet<u64>,
    newly_declared: FxHashSet<u64>,
    pending_group_dismissed: Vec<u64>,
    unmounted_anchor_prune_count: usize,
    dismissed_on_same_pointer_down: unbound_widgets::layer_contract::DismissedOnSamePointerDown,
}

impl OverlayManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    #[must_use]
    pub const fn unmounted_anchor_prune_count(&self) -> usize {
        self.unmounted_anchor_prune_count
    }

    #[inline]
    #[must_use]
    fn entry_blur_on_dismiss(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .find(|e| e.node == node)
            .is_none_or(|e| e.blur_on_dismiss)
    }

    #[must_use]
    pub fn stack(&self) -> &OverlayStack {
        &self.stack
    }

    pub fn stack_mut(&mut self) -> &mut OverlayStack {
        &mut self.stack
    }

    pub fn register_layer_overlay(&mut self, id: u64, kind: OverlayLayerKind) -> u64 {
        self.register_layer_overlay_with_escape(
            id,
            kind,
            self.escape_priority(id, kind),
            kind.consumes_escape(),
        )
    }

    pub fn register_layer_overlay_with_escape(
        &mut self,
        id: u64,
        kind: OverlayLayerKind,
        priority: i32,
        escape_dismissible: bool,
    ) -> u64 {
        self.dismissed.remove(&id);
        let escape_policy = if matches!(kind, OverlayLayerKind::Modal) && !escape_dismissible {
            EscapePolicy::StrongModal
        } else {
            EscapePolicy::Dismiss
        };
        self.stack
            .register_layer(id, kind, priority, escape_dismissible, escape_policy)
    }

    pub fn set_frame_id(&mut self, frame_id: u64) {
        self.current_frame_id = frame_id;
    }

    #[must_use]
    pub const fn current_frame_id(&self) -> u64 {
        self.current_frame_id
    }

    pub fn register_keyboard_session(&mut self, mut session: OverlayKeyboardSession) {
        if let Some(existing) = self.sessions.get(&session.overlay_node) {
            session.opened_frame_id = existing.opened_frame_id;
        }
        self.sessions.insert(session.overlay_node, session);
    }

    #[must_use]
    pub fn keyboard_session(&self, node: u64) -> Option<&OverlayKeyboardSession> {
        self.sessions.get(&node)
    }

    #[must_use]
    pub fn top_keyboard_session(&self) -> Option<&OverlayKeyboardSession> {
        let top_id = self
            .stack
            .entries()
            .iter()
            .filter(|entry| self.sessions.contains_key(&entry.node))
            .max_by_key(|entry| {
                (
                    self.stack.layer_priority(entry.node).unwrap_or(0),
                    self.stack.order_of(entry.node).unwrap_or(0),
                )
            })
            .map(|entry| entry.node);
        if let Some(id) = top_id {
            return self.sessions.get(&id);
        }
        self.stack
            .entries()
            .iter()
            .rev()
            .find_map(|entry| self.sessions.get(&entry.node))
    }

    #[must_use]
    pub fn top_modal_node(&self) -> Option<u64> {
        self.stack
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.kind == OverlayKind::Modal)
            .map(|entry| entry.node)
    }

    #[must_use]
    pub fn top_modal_session(&self) -> Option<&OverlayKeyboardSession> {
        let modal_node = self.top_modal_node()?;
        self.sessions.get(&modal_node)
    }

    pub fn unregister_layer_overlay(&mut self, id: u64) -> bool {
        self.sessions.remove(&id);
        self.stack.close(id)
    }

    #[must_use]
    pub fn is_modal_active(&self) -> bool {
        self.stack.focus_scope().is_some()
    }

    #[must_use]
    pub fn has_blocking_overlay(&self) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| !entry.kind.is_non_blocking())
    }

    #[inline]
    #[must_use]
    pub fn should_suppress_hover_preview(&self) -> bool {
        self.has_blocking_overlay()
    }

    #[must_use]
    pub fn top_modal_barrier_z(
        &self,
        effective_z: impl Fn(&[OverlayEntry], usize) -> u16,
    ) -> Option<unbound_abi::PackedZ> {
        let entries = self.stack.entries();
        entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == OverlayKind::Modal)
            .map(|(idx, _)| effective_z(entries, idx))
            .max()
            .map(unbound_abi::PackedZ)
    }

    #[inline]
    pub fn record_dismissed_gesture(&mut self, node: u64) {
        self.dismissed_on_same_pointer_down.record(node);
    }

    #[inline]
    #[must_use]
    pub fn is_click_blocked_by_dismiss(&self, node: u64) -> bool {
        self.dismissed_on_same_pointer_down.is_blocked(node)
    }

    #[inline]
    pub fn clear_dismissed_gesture(&mut self) {
        self.dismissed_on_same_pointer_down.clear();
    }

    #[must_use]
    pub fn has_non_blocking_floating_chrome(&self) -> bool {
        self.stack.entries().iter().any(|entry| {
            matches!(
                entry.kind,
                OverlayKind::FloatingChrome | OverlayKind::WindowOverlay
            )
        })
    }

    #[must_use]
    pub fn is_non_blocking_overlay(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| entry.node == node && entry.kind.is_non_blocking())
    }

    #[must_use]
    pub fn has_wheel_blocking_overlay(&self) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| entry.kind.blocks_sibling_wheel())
    }

    #[must_use]
    pub fn has_tooltip_blocking_overlay(
        &self,
        anchor: Option<u64>,
        is_in_subtree: impl Fn(u64, u64) -> bool,
    ) -> bool {
        for entry in self.stack.entries() {
            if !entry.kind.blocks_tooltips() {
                continue;
            }
            if anchor.is_some_and(|a| is_in_subtree(a, entry.node)) {
                continue;
            }
            return true;
        }
        false
    }

    fn trap_spec_for(entry: &OverlayEntry) -> Option<(ScopeId, FocusTrapLevel)> {
        match entry.kind {
            OverlayKind::Modal => Some((
                entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(entry.node)),
                FocusTrapLevel::Modal,
            )),
            OverlayKind::Menu | OverlayKind::Popover => Some((
                entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(entry.node)),
                FocusTrapLevel::LightDismiss,
            )),
            OverlayKind::FloatingChrome
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::WindowOverlay
            | OverlayKind::Toast => None,
        }
    }

    pub fn open_declared(&mut self, entry: OverlayEntry, focus: &mut FocusManager) -> u64 {
        let node = entry.node;
        if self.dismissed.contains(&node) {
            return node;
        }
        let is_first_declared = self.declarative.insert(node);
        if is_first_declared && !self.stack.contains(node) {
            self.newly_declared.insert(node);
        }
        self.open(entry, focus)
    }

    fn sync_session_from_entry(&mut self, entry: &OverlayEntry, escape_policy: EscapePolicy) {
        let Some(kind) = OverlayKeyboardSessionKind::from_overlay_kind(entry.kind) else {
            return;
        };
        let host_node = entry
            .geometry_anchor
            .or(entry.lifecycle_anchor)
            .unwrap_or(entry.node);
        self.register_keyboard_session(OverlayKeyboardSession {
            overlay_node: entry.node,
            kind,
            host_node,
            default_action: entry.default_action,
            escape_policy,
            opened_frame_id: self.current_frame_id,
        });
    }

    pub fn open_declared_with_escape(
        &mut self,
        mut entry: OverlayEntry,
        escape_dismissible: bool,
        focus: &mut FocusManager,
    ) -> u64 {
        let effective_policy = if !escape_dismissible && entry.kind == OverlayKind::Modal {
            EscapePolicy::StrongModal
        } else {
            entry.escape_policy
        };
        entry.escape_policy = effective_policy;
        self.open_declared_with_escape_policy(entry, escape_dismissible, effective_policy, focus)
    }

    pub fn open_declared_with_escape_policy(
        &mut self,
        mut entry: OverlayEntry,
        escape_dismissible: bool,
        escape_policy: EscapePolicy,
        focus: &mut FocusManager,
    ) -> u64 {
        let node = entry.node;
        if self.dismissed.contains(&node) {
            return node;
        }
        entry.escape_policy = escape_policy;
        let layer_kind = if entry.kind == OverlayKind::WindowOverlay && escape_dismissible {
            OverlayLayerKind::Transient
        } else {
            OverlayLayerKind::from(entry.kind)
        };
        let is_first_declared = self.declarative.insert(node);
        let already_open = self.stack.contains(node);
        if is_first_declared && !already_open {
            self.newly_declared.insert(node);
        }
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        self.register_focus_trap_on_open(&entry, already_open, focus);
        self.sync_session_from_entry(&entry, escape_policy);
        let key = self.stack.push(entry);
        let priority = self.escape_priority(node, layer_kind);
        self.stack.set_layer_meta(
            node,
            layer_kind,
            priority,
            escape_dismissible,
            escape_policy,
        );
        key
    }

    fn escape_priority(&self, node: u64, kind: OverlayLayerKind) -> i32 {
        let modal_idx_before = self
            .stack
            .entries()
            .iter()
            .take_while(|entry| entry.node != node)
            .filter(|entry| entry.kind == OverlayKind::Modal)
            .count();
        match kind {
            OverlayLayerKind::Modal => {
                let z = LayerTier::MODAL_STACK_BASE.saturating_add(
                    u16::try_from(modal_idx_before)
                        .unwrap_or(u16::MAX)
                        .saturating_mul(LayerTier::MODAL_STACK_STRIDE),
                );
                i32::from(z.min(LayerTier::MODAL_STACK_MAX))
            }
            OverlayLayerKind::ContextMenu
            | OverlayLayerKind::Popup
            | OverlayLayerKind::Transient
                if modal_idx_before > 0 =>
            {
                let host_modal_idx = modal_idx_before - 1;
                let modal_z = LayerTier::MODAL_STACK_BASE.saturating_add(
                    u16::try_from(host_modal_idx)
                        .unwrap_or(u16::MAX)
                        .saturating_mul(LayerTier::MODAL_STACK_STRIDE),
                );
                let z = modal_z
                    .saturating_add(LayerTier::MODAL_OWNED_POPUP_OFFSET)
                    .min(LayerTier::MODAL_STACK_MAX);
                i32::from(z)
            }
            _ => 0,
        }
    }

    pub fn open(&mut self, entry: OverlayEntry, focus: &mut FocusManager) -> u64 {
        let node = entry.node;
        let layer_kind = OverlayLayerKind::from(entry.kind);
        let escape_policy = entry.escape_policy;
        let escape_dismissible =
            layer_kind.consumes_escape() && !matches!(escape_policy, EscapePolicy::StrongModal);
        self.dismissed.remove(&node);
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        let already_open = self.stack.contains(node);
        self.register_focus_trap_on_open(&entry, already_open, focus);
        self.sync_session_from_entry(&entry, escape_policy);
        let key = self.stack.push(entry);
        let priority = self.escape_priority(node, layer_kind);
        self.stack.set_layer_meta(
            node,
            layer_kind,
            priority,
            escape_dismissible,
            escape_policy,
        );
        key
    }

    pub fn close(&mut self, node: u64, focus: &mut FocusManager, tree: &FocusTree) -> bool {
        let blur_on_dismiss = self.entry_blur_on_dismiss(node);
        if !self.stack.close(node) {
            return false;
        }
        self.newly_declared.remove(&node);
        self.sessions.remove(&node);
        self.dismissed.insert(node);
        let _ = self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
        true
    }

    pub fn handle_pointer_down(
        &mut self,
        point: Vec2,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Option<u64> {
        let blur_map: FxHashMap<u64, bool> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.blur_on_dismiss))
            .collect();
        let closed = self.stack.close_outside(point)?;
        let blur_on_dismiss = blur_map.get(&closed).copied().unwrap_or(true);
        self.sessions.remove(&closed);
        self.dismissed.insert(closed);
        let _ = self.restore_and_sync_with_cause(closed, focus, tree, !blur_on_dismiss, true);
        Some(closed)
    }

    pub fn handle_pointer_down_cascade(
        &mut self,
        point: Vec2,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
    ) -> Vec<u64> {
        let blur_map: FxHashMap<u64, bool> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.blur_on_dismiss))
            .collect();
        let closed_nodes = self.stack.close_outside_cascade(point);
        let last_idx = closed_nodes.len().saturating_sub(1);
        for (idx, &closed) in closed_nodes.iter().enumerate() {
            let blur_on_dismiss = blur_map.get(&closed).copied().unwrap_or(true);
            self.sessions.remove(&closed);
            self.dismissed.insert(closed);
            let skip_this = skip_restore || !blur_on_dismiss || idx < last_idx;
            let _ = self.restore_and_sync_with_cause(closed, focus, tree, skip_this, true);
        }
        closed_nodes
    }

    pub fn dismiss_outside_targets(
        &mut self,
        point: Vec2,
        targets: &[ManagedPopupDismissTarget<'_>],
        all_or_nothing: bool,
    ) -> ManagedPopupDismissOutcome {
        let mut any_hit = false;
        let mut miss_targets: Vec<&ManagedPopupDismissTarget<'_>> = Vec::new();
        for target in targets {
            if all_or_nothing && target.occluded {
                continue;
            }
            let hit = !target.occluded
                && target
                    .hit_rects
                    .iter()
                    .any(|r| !r.is_empty() && r.contains_point(point));
            if hit {
                any_hit = true;
            } else {
                miss_targets.push(target);
            }
        }
        if all_or_nothing && any_hit {
            return ManagedPopupDismissOutcome {
                any_hit: true,
                dismissed_owners: Vec::new(),
                dismissed_overlay_keys: Vec::new(),
            };
        }
        let mut dismissed_owners = Vec::with_capacity(miss_targets.len());
        let mut dismissed_overlay_keys = Vec::new();
        for target in miss_targets {
            for &overlay_key in target.own_overlay_keys {
                self.unregister_layer_overlay(overlay_key);
                dismissed_overlay_keys.push(overlay_key);
            }
            self.sessions.remove(&target.owner_key);
            dismissed_owners.push(target.owner_key);
        }
        ManagedPopupDismissOutcome {
            any_hit,
            dismissed_owners,
            dismissed_overlay_keys,
        }
    }

    #[must_use]
    pub fn peek_escape_outcome(&self, filter: OverlayEscapeFilter) -> OverlayEscapeResult {
        match self.stack.peek_escape_outcome(filter) {
            OverlayEscapeOutcome::SwallowedByStrongModal(modal_id) => {
                OverlayEscapeResult::SwallowedByStrongModal(modal_id)
            }
            OverlayEscapeOutcome::Dismiss { id, .. } => OverlayEscapeResult::Dismissed(id),
            OverlayEscapeOutcome::PassThrough => OverlayEscapeResult::PassThrough,
        }
    }

    #[must_use]
    pub fn is_escape_swallowed_by_strong_modal(&self) -> bool {
        matches!(
            self.peek_escape_outcome(OverlayEscapeFilter::TransientOnly),
            OverlayEscapeResult::SwallowedByStrongModal(_)
        )
    }

    #[must_use]
    pub fn top_escape_dismissible_layer(&self) -> Option<u64> {
        match self.peek_escape_outcome(OverlayEscapeFilter::TransientOnly) {
            OverlayEscapeResult::Dismissed(id) => Some(id),
            OverlayEscapeResult::SwallowedByStrongModal(_) | OverlayEscapeResult::PassThrough => {
                None
            }
        }
    }

    #[must_use]
    pub fn is_non_modal_popover(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.node == node)
            .is_some_and(|entry| entry.kind == OverlayKind::Popover)
    }

    #[must_use]
    pub fn top_escape_dismissible_kind(&self) -> Option<(u64, OverlayLayerKind)> {
        match self
            .stack
            .peek_escape_outcome(OverlayEscapeFilter::TransientOnly)
        {
            OverlayEscapeOutcome::Dismiss { id, kind, .. } => Some((id, kind)),
            OverlayEscapeOutcome::SwallowedByStrongModal(_) | OverlayEscapeOutcome::PassThrough => {
                None
            }
        }
    }

    #[must_use]
    pub fn has_escape_dismissible_above_focus(
        &self,
        focused: Option<u64>,
        is_descendant_fn: impl FnOnce(u64, u64) -> bool,
    ) -> bool {
        let Some(top_layer) = self.top_escape_dismissible_layer() else {
            return false;
        };
        let Some(focused_key) = focused else {
            return true;
        };
        if focused_key == top_layer {
            return false;
        }
        !is_descendant_fn(focused_key, top_layer)
    }

    #[must_use]
    pub fn has_escape_preempting_overlay_above_focus(
        &self,
        focused: Option<u64>,
        is_descendant_fn: impl FnOnce(u64, u64) -> bool,
    ) -> bool {
        let Some((top_layer, kind)) = self.top_escape_dismissible_kind() else {
            return false;
        };
        if !matches!(
            kind,
            OverlayLayerKind::Modal | OverlayLayerKind::ContextMenu | OverlayLayerKind::Transient
        ) {
            return false;
        }
        let Some(focused_key) = focused else {
            return true;
        };
        if focused_key == top_layer {
            return false;
        }
        !is_descendant_fn(focused_key, top_layer)
    }

    pub fn handle_escape_outcome(
        &mut self,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> OverlayEscapeResult {
        self.handle_escape_outcome_with_filter(OverlayEscapeFilter::TransientOnly, focus, tree)
    }

    pub fn handle_escape_outcome_with_filter(
        &mut self,
        filter: OverlayEscapeFilter,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> OverlayEscapeResult {
        match self.stack.dismiss_top_on_escape_outcome(filter) {
            OverlayEscapeOutcome::SwallowedByStrongModal(modal_id) => {
                OverlayEscapeResult::SwallowedByStrongModal(modal_id)
            }
            OverlayEscapeOutcome::Dismiss { id: closed, .. } => {
                self.sessions.remove(&closed);
                self.dismissed.insert(closed);
                let _ = self.restore_and_sync(closed, focus, tree, false);
                OverlayEscapeResult::Dismissed(closed)
            }
            OverlayEscapeOutcome::PassThrough => OverlayEscapeResult::PassThrough,
        }
    }

    pub fn handle_escape(&mut self, focus: &mut FocusManager, tree: &FocusTree) -> Option<u64> {
        self.handle_escape_with_filter(OverlayEscapeFilter::TransientOnly, focus, tree)
    }

    pub fn handle_escape_with_filter(
        &mut self,
        filter: OverlayEscapeFilter,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Option<u64> {
        match self.handle_escape_outcome_with_filter(filter, focus, tree) {
            OverlayEscapeResult::Dismissed(closed) => Some(closed),
            OverlayEscapeResult::SwallowedByStrongModal(_) | OverlayEscapeResult::PassThrough => {
                None
            }
        }
    }

    pub fn prune_anchors(
        &mut self,
        valid: impl FnMut(u64) -> bool,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Vec<u64> {
        let before_entries: Vec<(u64, Option<u64>, bool)> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.lifecycle_anchor, e.blur_on_dismiss))
            .collect();
        let removed = self.stack.prune_anchors(valid);
        let mut pruned = Vec::with_capacity(removed);
        if removed > 0 {
            for (node, _anchor, blur_on_dismiss) in before_entries {
                if !self.stack.contains(node) {
                    self.sessions.remove(&node);
                    self.newly_declared.remove(&node);
                    self.dismissed.insert(node);
                    self.unmounted_anchor_prune_count =
                        self.unmounted_anchor_prune_count.saturating_add(1);
                    #[cfg(debug_assertions)]
                    eprintln!(
                        "unbound-app warning: overlay node={node} pruned due to unmounted anchor={_anchor:?}"
                    );
                    pruned.push((node, blur_on_dismiss));
                }
            }
            for &(node, blur_on_dismiss) in pruned.iter().rev() {
                let _ =
                    self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
            }
        }
        pruned.into_iter().map(|(node, _)| node).collect()
    }

    #[must_use]
    pub fn is_dismissed(&self, node: u64) -> bool {
        self.dismissed.contains(&node)
    }

    pub fn clear_dismissed(&mut self, node: u64) {
        self.dismissed.remove(&node);
    }

    pub fn dismiss_all_light_dismiss(
        &mut self,
        focus: &mut FocusManager,
        tree: &FocusTree,
        restore_focus: bool,
    ) -> Vec<u64> {
        let targets: Vec<(u64, bool)> = self
            .stack
            .entries()
            .iter()
            .rev()
            .filter(|entry| entry.kind.light_dismiss())
            .map(|entry| (entry.node, entry.blur_on_dismiss))
            .collect();
        let mut closed = Vec::with_capacity(targets.len());
        let last_idx = targets.len().saturating_sub(1);
        for (idx, (node, blur_on_dismiss)) in targets.into_iter().enumerate() {
            if self.stack.close(node) {
                self.sessions.remove(&node);
                self.dismissed.insert(node);
                let skip_restore = !restore_focus || !blur_on_dismiss || idx < last_idx;
                let _ = self.restore_and_sync_with_cause(node, focus, tree, skip_restore, false);
                closed.push(node);
            }
        }
        if !restore_focus {
            let _ = focus.clear_light_dismiss_traps();
        }
        closed
    }

    pub fn sync_declared_overlays(
        &mut self,
        declared: &FxHashSet<u64>,
        seen_keys: &FxHashSet<u64>,
        hit_owners: &FxHashMap<u64, u64>,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Vec<u64> {
        self.dismissed.retain(|node| declared.contains(node));
        let stale_declared: Vec<u64> = self
            .declarative
            .iter()
            .copied()
            .filter(|node| !declared.contains(node))
            .collect();
        for node in stale_declared {
            let blur_on_dismiss = self.entry_blur_on_dismiss(node);
            self.declarative.remove(&node);
            self.newly_declared.remove(&node);
            self.sessions.remove(&node);
            if self.stack.close(node) {
                let _ =
                    self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
            }
        }
        let anchor_alive = |anchor: u64| {
            seen_keys.contains(&anchor)
                || hit_owners
                    .get(&anchor)
                    .is_some_and(|owner| seen_keys.contains(owner))
        };
        for entry in self.stack.entries() {
            if entry.kind != OverlayKind::Popover || !self.newly_declared.contains(&entry.node) {
                continue;
            }
            let Some(anchor) = entry.lifecycle_anchor else {
                continue;
            };
            if !anchor_alive(anchor) {
                tracing::warn!(
                    node = entry.node,
                    anchor,
                    "popover declared with unmounted anchor key; pruned on initial frame"
                );
                #[cfg(debug_assertions)]
                eprintln!(
                    "unbound-app warning: popover node={} declared with unmounted anchor={}; pruned on initial frame",
                    entry.node, anchor
                );
            }
        }
        self.newly_declared.clear();
        let clipped_nodes: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .filter(|entry| entry.anchor_clipped && entry.kind.light_dismiss())
            .map(|entry| entry.node)
            .collect();
        let mut pruned = self.prune_anchors(anchor_alive, focus, tree);
        for node in clipped_nodes {
            if self.close(node, focus, tree) && !pruned.contains(&node) {
                pruned.push(node);
            }
        }
        pruned
    }

    pub fn set_entry_bounds(&mut self, node: u64, bounds: Rect) -> bool {
        self.stack.set_bounds(node, bounds)
    }

    pub fn take_group_dismissed(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.pending_group_dismissed)
    }

    fn dismiss_exclusive_group_peers(
        &mut self,
        group: OverlayGroupId,
        incoming_node: u64,
        focus: &mut FocusManager,
    ) {
        let peers: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .filter(|e| e.node != incoming_node && e.exclusive_group == Some(group))
            .map(|e| e.node)
            .collect();
        let empty_tree = FocusTree::default();
        for peer in peers {
            let closed_stack = self.stack.close(peer);
            self.newly_declared.remove(&peer);
            self.sessions.remove(&peer);
            self.dismissed.insert(peer);
            if let Some(scope) = self.overlay_scopes.remove(&peer) {
                let _ = focus.pop_trap(scope);
                let _ = focus.restore_return_focus(&empty_tree, scope, true);
            }
            if closed_stack && !self.pending_group_dismissed.contains(&peer) {
                self.pending_group_dismissed.push(peer);
            }
        }
    }

    fn register_focus_trap_on_open(
        &mut self,
        entry: &OverlayEntry,
        already_open: bool,
        focus: &mut FocusManager,
    ) {
        let Some((scope, level)) = Self::trap_spec_for(entry) else {
            return;
        };
        if !already_open {
            self.overlay_scopes.insert(entry.node, scope);
            focus.push_return_focus_for(scope);
            focus.push_trap(scope, level);
        } else if let Some(&prev_scope) = self.overlay_scopes.get(&entry.node) {
            if prev_scope != scope {
                let _ = focus.pop_trap(prev_scope);
                self.overlay_scopes.insert(entry.node, scope);
                focus.push_trap(scope, level);
            }
        }
    }

    fn restore_and_sync(
        &mut self,
        closed: u64,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
    ) -> Option<FocusChanged> {
        self.restore_and_sync_with_cause(closed, focus, tree, skip_restore, false)
    }

    fn restore_and_sync_with_cause(
        &mut self,
        closed: u64,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
        pointer_dismiss: bool,
    ) -> Option<FocusChanged> {
        let scope = self.overlay_scopes.remove(&closed)?;
        let _ = focus.pop_trap(scope);
        if !skip_restore {
            if let Some(entry) = focus
                .return_focus_stack()
                .iter()
                .rev()
                .find(|e| e.overlay_scope == scope)
                .copied()
            {
                let inherit_visible = if pointer_dismiss {
                    false
                } else {
                    entry.prior_visual_active
                };
                if let Some(target) = entry.target {
                    if pointer_dismiss {
                        let _ = focus.restore_return_focus(tree, scope, true);
                        if tree.is_focusable(target) {
                            return focus.request_focus_in_tree(
                                tree,
                                target,
                                FocusCause::Restoration {
                                    inherit_visible: false,
                                },
                            );
                        }
                        focus.request_focus(
                            target,
                            FocusCause::Restoration {
                                inherit_visible: false,
                            },
                        );
                        return None;
                    }
                    if !tree.is_focusable(target) {
                        let _ = focus.restore_return_focus(tree, scope, true);
                        focus.request_focus(target, FocusCause::Restoration { inherit_visible });
                        return None;
                    }
                }
            }
        }
        let result = focus.restore_return_focus(tree, scope, skip_restore);
        if !skip_restore
            && result.is_none()
            && focus
                .focused()
                .is_some_and(|id| id.raw() == closed || focus.is_focus_within(tree, scope))
        {
            return focus.blur();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_input::{FocusConfig, FocusId, FocusNode, FocusScope};
    use unbound_math::Rect;

    #[test]
    fn sync_declared_overlays_resolves_sub_hit_anchor_via_hit_owners() {
        const HOST_TABS_KEY: u64 = 1000;
        const SUB_HIT_TAB_KEY: u64 = 1000 ^ 0x5441_4201;
        const MENU_KEY: u64 = 2000;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        manager.open(
            OverlayEntry::menu(
                MENU_KEY,
                SUB_HIT_TAB_KEY,
                Rect::new(20.0, 40.0, 180.0, 120.0),
            ),
            &mut focus,
        );

        let mut declared = FxHashSet::default();
        declared.insert(MENU_KEY);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(HOST_TABS_KEY);
        let mut hit_owners = FxHashMap::default();
        hit_owners.insert(SUB_HIT_TAB_KEY, HOST_TABS_KEY);

        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(MENU_KEY));

        seen_keys.remove(&HOST_TABS_KEY);
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(pruned, vec![MENU_KEY]);
        assert!(!manager.stack().contains(MENU_KEY));
        assert!(manager.is_dismissed(MENU_KEY));
    }

    #[test]
    fn repeated_open_updates_existing_node_without_growing_stack() {
        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        for frame in 0..60u32 {
            let bounds = Rect::new(20.0 + frame as f32, 40.0, 380.0, 300.0);
            let _ = manager.open(
                OverlayEntry::modal(77, bounds, ScopeId::from_raw(77)),
                &mut focus,
            );
        }
        assert_eq!(manager.stack().entries().len(), 1);
        assert_eq!(manager.stack().len(), 1);
        assert_eq!(focus.trap_stack().len(), 1);
        assert_eq!(focus.return_focus_stack().len(), 1);
        assert_eq!(
            manager.stack().entries()[0].bounds,
            Rect::new(79.0, 40.0, 380.0, 300.0)
        );
    }

    #[test]
    fn declarative_unmount_and_anchor_prune_both_restore_return_focus() {
        const TRIGGER: u64 = 100;
        const POPOVER: u64 = 200;
        const POPOVER_BTN: u64 = 201;

        let mut tree = FocusTree::new();
        tree.push_node(FocusNode::new(FocusId::new(TRIGGER)));
        tree.begin_scope(FocusScope::new(ScopeId::from_raw(POPOVER)));
        tree.push_node(FocusNode::new(FocusId::new(POPOVER_BTN)));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(TRIGGER), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(TRIGGER)));

        let mut manager = OverlayManager::new();
        let mut declared = FxHashSet::default();
        declared.insert(POPOVER);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(TRIGGER);
        let hit_owners = FxHashMap::default();

        manager.open_declared(
            OverlayEntry::popover(
                POPOVER,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(TRIGGER),
                ),
                Rect::new(10.0, 10.0, 120.0, 80.0),
            ),
            &mut focus,
        );
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(POPOVER_BTN), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(POPOVER_BTN)));

        declared.clear();
        let _ =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(focus.focused(), Some(FocusId::new(TRIGGER)));
        assert!(focus.focus_visual(FocusId::new(TRIGGER)).show_focus_ring);
    }

    #[test]
    fn overlay_stack_escape_is_focus_independent_and_passes_through_persistent_panels() {
        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        assert_eq!(focus.focused(), None);

        const INFO_PANEL: u64 = 101;
        const PREVIEW_OVERLAY: u64 = 102;
        const POPUP_MENU: u64 = 103;
        const INSPECTOR_HUD: u64 = 104;

        manager.register_layer_overlay(INFO_PANEL, OverlayLayerKind::Persistent);
        manager.register_layer_overlay(PREVIEW_OVERLAY, OverlayLayerKind::Transient);
        manager.register_layer_overlay(POPUP_MENU, OverlayLayerKind::ContextMenu);
        manager.register_layer_overlay(INSPECTOR_HUD, OverlayLayerKind::Persistent);

        assert_eq!(manager.handle_escape(&mut focus, &tree), Some(POPUP_MENU));
        assert!(manager.is_dismissed(POPUP_MENU));
        assert!(manager.stack().contains(INSPECTOR_HUD));

        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(PREVIEW_OVERLAY)
        );
        assert!(manager.is_dismissed(PREVIEW_OVERLAY));

        assert_eq!(manager.handle_escape(&mut focus, &tree), None);
        assert!(manager.stack().contains(INFO_PANEL));
        assert!(manager.stack().contains(INSPECTOR_HUD));
    }

    struct WarnCounter {
        count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl tracing::Subscriber for WarnCounter {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() == tracing::Level::WARN
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.count
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    #[test]
    fn sync_declared_overlays_warns_when_newly_declared_popover_has_unmounted_anchor() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        const POPOVER_KEY: u64 = 3001;
        const UNMOUNTED_ANCHOR: u64 = 9999;

        let warn_count = Arc::new(AtomicUsize::new(0));
        let subscriber = WarnCounter {
            count: Arc::clone(&warn_count),
        };

        tracing::subscriber::with_default(subscriber, || {
            let mut manager = OverlayManager::new();
            let mut focus = FocusManager::new(FocusConfig::default());
            let tree = FocusTree::new();
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let seen_keys = FxHashSet::default();
            let hit_owners = FxHashMap::default();

            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(UNMOUNTED_ANCHOR),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert_eq!(pruned, vec![POPOVER_KEY]);
            assert_eq!(warn_count.load(Ordering::Relaxed), 1);
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));

            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(UNMOUNTED_ANCHOR),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned_again = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert!(pruned_again.is_empty());
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));
            assert_eq!(warn_count.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn sync_declared_overlays_does_not_warn_when_existing_popover_owner_disappears() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        const POPOVER_KEY: u64 = 3002;
        const ANCHOR_KEY: u64 = 4002;

        let warn_count = Arc::new(AtomicUsize::new(0));
        let subscriber = WarnCounter {
            count: Arc::clone(&warn_count),
        };

        tracing::subscriber::with_default(subscriber, || {
            let mut manager = OverlayManager::new();
            let mut focus = FocusManager::new(FocusConfig::default());
            let tree = FocusTree::new();
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let mut seen_keys = FxHashSet::default();
            seen_keys.insert(ANCHOR_KEY);
            let hit_owners = FxHashMap::default();

            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert!(pruned.is_empty());
            assert_eq!(warn_count.load(Ordering::Relaxed), 0);
            assert!(manager.stack().contains(POPOVER_KEY));

            seen_keys.remove(&ANCHOR_KEY);
            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert_eq!(pruned, vec![POPOVER_KEY]);
            assert_eq!(warn_count.load(Ordering::Relaxed), 0);
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));
        });
    }

    #[test]
    fn sync_declared_overlays_marks_anchor_pruned_overlay_dismissed_and_blocks_oscillation() {
        const POPOVER_KEY: u64 = 3003;
        const ANCHOR_KEY: u64 = 4003;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        let bounds = Rect::new(24.0, 32.0, 180.0, 120.0);

        let mut declared = FxHashSet::default();
        declared.insert(POPOVER_KEY);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(ANCHOR_KEY);
        let hit_owners = FxHashMap::default();

        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(POPOVER_KEY));
        assert!(!manager.is_dismissed(POPOVER_KEY));

        seen_keys.remove(&ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(pruned, vec![POPOVER_KEY]);
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        seen_keys.insert(ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        declared.remove(&POPOVER_KEY);
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(!manager.is_dismissed(POPOVER_KEY));

        declared.insert(POPOVER_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(POPOVER_KEY));
        assert!(!manager.is_dismissed(POPOVER_KEY));
    }

    #[test]
    fn has_escape_dismissible_above_focus_distinguishes_inside_and_outside_focus() {
        const MODAL_KEY: u64 = 5001;
        const MODAL_INPUT: u64 = 5002;
        const BG_INPUT: u64 = 5003;
        const MENU_KEY: u64 = 5004;
        const HUD_KEY: u64 = 5005;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());

        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        manager.register_layer_overlay(HUD_KEY, OverlayLayerKind::Persistent);
        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(None, |_, _| false));

        manager.open(
            OverlayEntry::modal(
                MODAL_KEY,
                Rect::new(40.0, 40.0, 320.0, 220.0),
                ScopeId::from_raw(MODAL_KEY),
            ),
            &mut focus,
        );
        assert_eq!(manager.top_escape_dismissible_layer(), Some(MODAL_KEY));
        assert!(manager.has_escape_dismissible_above_focus(None, |_, _| false));
        assert!(manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        assert!(
            !manager.has_escape_dismissible_above_focus(Some(MODAL_INPUT), |focused, top| focused
                == MODAL_INPUT
                && top == MODAL_KEY)
        );

        manager.register_layer_overlay(MENU_KEY, OverlayLayerKind::ContextMenu);
        assert_eq!(manager.top_escape_dismissible_layer(), Some(MENU_KEY));
        assert!(
            manager.has_escape_dismissible_above_focus(Some(MODAL_INPUT), |focused, top| focused
                == MODAL_INPUT
                && top == MODAL_KEY)
        );
        assert!(
            manager.has_escape_preempting_overlay_above_focus(Some(MODAL_INPUT), |focused, top| {
                focused == MODAL_INPUT && top == MODAL_KEY
            }),
            "ContextMenu above focused input must preempt background text input Escape"
        );

        const POPOVER_KEY: u64 = 5006;
        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(BG_INPUT),
                ),
                Rect::new(40.0, 80.0, 220.0, 120.0),
            ),
            &mut focus,
        );
        assert_eq!(
            manager.top_escape_dismissible_kind(),
            Some((POPOVER_KEY, OverlayLayerKind::Popup))
        );
        assert!(manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        assert!(
            !manager.has_escape_preempting_overlay_above_focus(Some(BG_INPUT), |_, _| false),
            "non-modal Popup must preserve focused text input 3-stage Escape downgrade"
        );
    }

    #[test]
    fn exclusive_group_auto_dismisses_previous_peer_and_records_event() {
        const GROUP_RIGHT: OverlayGroupId = OverlayGroupId::new(1);
        const GROUP_LEFT: OverlayGroupId = OverlayGroupId::new(2);
        const OVERLAY_A: u64 = 5001;
        const OVERLAY_B: u64 = 5002;
        const OVERLAY_C: u64 = 5003;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());

        manager.open(
            OverlayEntry::popover(
                OVERLAY_A,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(100),
                ),
                Rect::new(10.0, 10.0, 200.0, 150.0),
            )
            .with_exclusive_group(GROUP_RIGHT),
            &mut focus,
        );
        manager.open(
            OverlayEntry::popover(
                OVERLAY_C,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(101),
                ),
                Rect::new(300.0, 10.0, 200.0, 150.0),
            )
            .with_exclusive_group(GROUP_LEFT),
            &mut focus,
        );
        assert!(manager.stack().contains(OVERLAY_A));
        assert!(manager.stack().contains(OVERLAY_C));
        assert!(manager.take_group_dismissed().is_empty());

        manager.open(
            OverlayEntry::popover(
                OVERLAY_B,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(102),
                ),
                Rect::new(20.0, 20.0, 200.0, 150.0),
            )
            .with_exclusive_group(GROUP_RIGHT),
            &mut focus,
        );
        assert!(!manager.stack().contains(OVERLAY_A));
        assert!(manager.is_dismissed(OVERLAY_A));
        assert!(manager.stack().contains(OVERLAY_B));
        assert!(manager.stack().contains(OVERLAY_C));
        assert_eq!(manager.take_group_dismissed(), vec![OVERLAY_A]);
        assert!(manager.take_group_dismissed().is_empty());
    }

    #[test]
    fn non_blocking_floating_chrome_and_window_overlay_do_not_block_tooltips_focus_or_escape() {
        const HOST_BTN: u64 = 100;
        const ISLAND_KEY: u64 = 6001;
        const ISLAND_BTN: u64 = 6002;
        const WINDOW_OV_KEY: u64 = 6003;
        const POPOVER_KEY: u64 = 6004;
        const POPOVER_BTN: u64 = 6005;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        let tree = FocusTree::new();

        manager.open(
            OverlayEntry::floating_chrome(ISLAND_KEY, Rect::new(20.0, 20.0, 240.0, 44.0)),
            &mut focus,
        );
        manager.open(
            OverlayEntry::window_overlay(WINDOW_OV_KEY, Rect::new(20.0, 80.0, 240.0, 44.0)),
            &mut focus,
        );

        assert!(manager.has_non_blocking_floating_chrome());
        assert!(manager.is_non_blocking_overlay(ISLAND_KEY));
        assert!(manager.is_non_blocking_overlay(WINDOW_OV_KEY));
        assert!(!manager.has_blocking_overlay());
        assert!(!manager.has_wheel_blocking_overlay());
        assert!(!manager.is_modal_active());
        assert!(manager.top_keyboard_session().is_none());

        let in_subtree = |anchor: u64, overlay: u64| {
            (anchor == ISLAND_BTN && overlay == ISLAND_KEY)
                || (anchor == POPOVER_BTN && overlay == POPOVER_KEY)
        };
        assert!(!manager.has_tooltip_blocking_overlay(Some(HOST_BTN), in_subtree));
        assert!(!manager.has_tooltip_blocking_overlay(Some(ISLAND_BTN), in_subtree));

        assert_eq!(
            manager.handle_pointer_down(Vec2::new(500.0, 500.0), &mut focus, &tree),
            None
        );
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::PassThrough
        );
        assert!(manager.stack().contains(ISLAND_KEY));
        assert!(manager.stack().contains(WINDOW_OV_KEY));

        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(HOST_BTN),
                ),
                Rect::new(100.0, 100.0, 200.0, 160.0),
            ),
            &mut focus,
        );
        assert!(manager.has_blocking_overlay());
        assert!(manager.has_wheel_blocking_overlay());
        assert!(manager.has_tooltip_blocking_overlay(Some(HOST_BTN), in_subtree));
        assert!(manager.has_tooltip_blocking_overlay(Some(ISLAND_BTN), in_subtree));
        assert!(!manager.has_tooltip_blocking_overlay(Some(POPOVER_BTN), in_subtree));
    }

    #[test]
    fn stacked_light_dismiss_matrix_toast_non_focus_stealing_and_modal_barrier_inert() {
        const INPUT_KEY: u64 = 8001;
        const POPOVER_KEY: u64 = 8002;
        const SELECT_POPUP_KEY: u64 = 8003;
        const ADDRESS_BAR_DD_KEY: u64 = 8004;
        const SEARCH_BOX_DD_KEY: u64 = 8005;
        const TOAST_KEY: u64 = 8006;
        const MODAL_KEY: u64 = 8007;
        const STRONG_MODAL_KEY: u64 = 8008;

        let mut tree = FocusTree::new();
        tree.push_node(FocusNode::new(FocusId::new(INPUT_KEY)));
        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(INPUT_KEY), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(INPUT_KEY)));

        let mut manager = OverlayManager::new();

        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(INPUT_KEY),
                ),
                Rect::new(10.0, 40.0, 200.0, 100.0),
            ),
            &mut focus,
        );
        manager.register_layer_overlay_with_escape(
            SELECT_POPUP_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.register_layer_overlay_with_escape(
            ADDRESS_BAR_DD_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.register_layer_overlay_with_escape(
            SEARCH_BOX_DD_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.open(
            OverlayEntry::toast(TOAST_KEY, Rect::new(500.0, 20.0, 260.0, 64.0)),
            &mut focus,
        );

        assert_eq!(focus.focused(), Some(FocusId::new(INPUT_KEY)));
        assert!(manager.is_non_blocking_overlay(TOAST_KEY));
        assert!(!manager.is_modal_active());

        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(SEARCH_BOX_DD_KEY)
        );
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(ADDRESS_BAR_DD_KEY)
        );
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(SELECT_POPUP_KEY)
        );
        assert_eq!(manager.handle_escape(&mut focus, &tree), Some(POPOVER_KEY));
        assert!(manager.stack().contains(TOAST_KEY));
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::PassThrough
        );

        const { assert!(LayerTier::GLOBAL_NOTICE_MAX < LayerTier::MODAL_STACK_BASE) };
        let notice_z = unbound_abi::pack_layer_z(
            LayerTier::GlobalNotice,
            0,
            unbound_abi::LocalSlot::NoticeHost,
            0,
        )
        .expect("notice z");
        let modal_z =
            unbound_abi::pack_layer_z(LayerTier::ModalStack, 0, unbound_abi::LocalSlot::Scrim, 0)
                .expect("modal z");
        let topmost_z =
            unbound_abi::pack_layer_z(LayerTier::TopMost, 0, unbound_abi::LocalSlot::Tooltip, 0)
                .expect("topmost z");
        assert!(unbound_widgets::layer_contract::is_node_inert_for_barrier(
            notice_z,
            Some(modal_z)
        ));
        assert!(!unbound_widgets::layer_contract::is_node_inert_for_barrier(
            topmost_z,
            Some(modal_z)
        ));

        manager.open(
            OverlayEntry::modal(
                MODAL_KEY,
                Rect::new(100.0, 100.0, 320.0, 200.0),
                ScopeId::from_raw(MODAL_KEY),
            ),
            &mut focus,
        );
        manager.open_declared_with_escape(
            OverlayEntry::modal(
                STRONG_MODAL_KEY,
                Rect::new(140.0, 120.0, 240.0, 160.0),
                ScopeId::from_raw(STRONG_MODAL_KEY),
            ),
            false,
            &mut focus,
        );
        assert!(manager.is_modal_active());
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::SwallowedByStrongModal(STRONG_MODAL_KEY)
        );
        assert!(manager.stack().contains(MODAL_KEY));
        assert!(manager.stack().contains(STRONG_MODAL_KEY));
    }

    #[test]
    fn dismiss_outside_targets_respects_occlusion_and_batch_mode() {
        const A_OWNER: u64 = 9001;
        const A_OVERLAY: u64 = 9002;
        const B_OWNER: u64 = 9003;
        const B_OVERLAY: u64 = 9004;
        const C_OWNER: u64 = 9005;
        const C_OVERLAY: u64 = 9006;

        let mut manager = OverlayManager::new();
        manager.register_layer_overlay(A_OVERLAY, OverlayLayerKind::Popup);
        manager.register_layer_overlay(B_OVERLAY, OverlayLayerKind::Popup);
        manager.register_layer_overlay(C_OVERLAY, OverlayLayerKind::Popup);

        let a_keys = [A_OVERLAY];
        let b_keys = [B_OVERLAY];
        let c_keys = [C_OVERLAY];
        let a_rects = [Rect::new(10.0, 10.0, 100.0, 40.0)];
        let b_rects = [Rect::new(200.0, 10.0, 100.0, 40.0)];
        let c_rects = [Rect::new(400.0, 10.0, 100.0, 40.0)];

        let targets = [
            ManagedPopupDismissTarget {
                owner_key: A_OWNER,
                own_overlay_keys: &a_keys,
                hit_rects: &a_rects,
                occluded: false,
            },
            ManagedPopupDismissTarget {
                owner_key: B_OWNER,
                own_overlay_keys: &b_keys,
                hit_rects: &b_rects,
                occluded: false,
            },
            ManagedPopupDismissTarget {
                owner_key: C_OWNER,
                own_overlay_keys: &c_keys,
                hit_rects: &c_rects,
                occluded: true,
            },
        ];

        let occluded_only =
            manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets[2..], true);
        assert!(!occluded_only.any_hit);
        assert!(occluded_only.dismissed_owners.is_empty());
        assert!(manager.stack().contains(C_OVERLAY));

        let keep_all = manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets, true);
        assert!(keep_all.any_hit);
        assert!(keep_all.dismissed_owners.is_empty());
        assert!(manager.stack().contains(A_OVERLAY));
        assert!(manager.stack().contains(B_OVERLAY));
        assert!(manager.stack().contains(C_OVERLAY));

        let partial = manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets, false);
        assert!(partial.any_hit);
        assert_eq!(partial.dismissed_owners, vec![B_OWNER, C_OWNER]);
        assert_eq!(partial.dismissed_overlay_keys, vec![B_OVERLAY, C_OVERLAY]);
        assert!(manager.stack().contains(A_OVERLAY));
        assert!(!manager.stack().contains(B_OVERLAY));
        assert!(!manager.stack().contains(C_OVERLAY));
    }

    #[test]
    fn blur_on_dismiss_blurs_child_without_return_target_and_tracks_unmounted_prune() {
        const POPOVER: u64 = 9001;
        const CHILD_INPUT: u64 = 9002;
        const ANCHOR: u64 = 9003;

        let mut tree = FocusTree::default();
        let scope = ScopeId::from_raw(POPOVER);
        tree.begin_scope(FocusScope::new(scope));
        tree.push_node(FocusNode::new(FocusId::new(CHILD_INPUT)).with_tab_index(0));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let mut manager = OverlayManager::new();

        let entry = unbound_widgets::overlay::OverlayEntry::popover(
            POPOVER,
            unbound_widgets::overlay::OverlayAnchor::Mounted(
                unbound_widgets::overlay::MountedKey::from_raw(ANCHOR),
            ),
            Rect::new(20.0, 20.0, 200.0, 120.0),
        );
        manager.open(entry, &mut focus);
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(CHILD_INPUT), FocusCause::Pointer);
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));

        let pruned = manager.prune_anchors(|_| false, &mut focus, &tree);
        assert_eq!(pruned, vec![POPOVER]);
        assert_eq!(manager.unmounted_anchor_prune_count(), 1);
        assert_eq!(focus.focused(), None);
    }

    #[test]
    fn blur_on_dismiss_false_skips_focus_blur_and_restoration_on_close() {
        const POPOVER: u64 = 9101;
        const CHILD_INPUT: u64 = 9102;
        const TRIGGER: u64 = 9103;

        let mut tree = FocusTree::default();
        tree.push_node(FocusNode::new(FocusId::new(TRIGGER)).with_tab_index(0));
        let scope = ScopeId::from_raw(POPOVER);
        tree.begin_scope(FocusScope::new(scope));
        tree.push_node(FocusNode::new(FocusId::new(CHILD_INPUT)).with_tab_index(0));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(TRIGGER), FocusCause::Pointer);
        let mut manager = OverlayManager::new();

        let entry = unbound_widgets::overlay::OverlayEntry::popover(
            POPOVER,
            unbound_widgets::overlay::OverlayAnchor::Mounted(
                unbound_widgets::overlay::MountedKey::from_raw(TRIGGER),
            ),
            Rect::new(20.0, 20.0, 200.0, 120.0),
        )
        .with_blur_on_dismiss(false);
        manager.open(entry, &mut focus);
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(CHILD_INPUT), FocusCause::Pointer);
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));

        assert!(manager.close(POPOVER, &mut focus, &tree));
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));
    }

    #[test]
    fn hover_preview_suppression_modal_barrier_and_dismissed_gesture_contracts() {
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        let mut manager = OverlayManager::new();

        assert!(!manager.should_suppress_hover_preview());
        assert_eq!(manager.top_modal_barrier_z(|_, _| 42_000), None);

        let hp = unbound_widgets::overlay::OverlayEntry::hover_preview(
            1001,
            900,
            Rect::new(0.0, 0.0, 120.0, 80.0),
        );
        manager.open(hp, &mut focus);
        assert!(!manager.should_suppress_hover_preview());

        let menu = unbound_widgets::overlay::OverlayEntry::menu(
            1002,
            901,
            Rect::new(10.0, 10.0, 160.0, 120.0),
        );
        manager.open(menu, &mut focus);
        assert!(manager.should_suppress_hover_preview());
        assert!(manager.close(1002, &mut focus, &tree));
        assert!(!manager.should_suppress_hover_preview());

        let modal_a = unbound_widgets::overlay::OverlayEntry::modal(
            2001,
            Rect::new(50.0, 50.0, 300.0, 200.0),
            ScopeId::new(FocusId::new(2001)),
        );
        let modal_b = unbound_widgets::overlay::OverlayEntry::modal(
            2002,
            Rect::new(60.0, 60.0, 300.0, 200.0),
            ScopeId::new(FocusId::new(2002)),
        );
        manager.open(modal_a, &mut focus);
        manager.open(modal_b, &mut focus);
        assert!(manager.should_suppress_hover_preview());
        let barrier = manager.top_modal_barrier_z(|entries, idx| {
            if entries[idx].node == 2002 {
                41_000
            } else {
                40_000
            }
        });
        assert_eq!(barrier, Some(unbound_abi::PackedZ(41_000)));

        assert!(!manager.is_click_blocked_by_dismiss(901));
        manager.record_dismissed_gesture(901);
        assert!(manager.is_click_blocked_by_dismiss(901));
        manager.clear_dismissed_gesture();
        assert!(!manager.is_click_blocked_by_dismiss(901));
    }
}
