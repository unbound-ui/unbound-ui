use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::types::{
    ActivationPolicy, DirectionalNavigationMode, FocusId, FocusNode, FocusScope, RovingActivation,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChildTarget {
    Node(u32),
    Scope(u32),
}

#[derive(Copy, Clone, Debug)]
struct ChildLink {
    target: ChildTarget,
    next: Option<u32>,
}

#[derive(Copy, Clone, Debug)]
struct ScopeEntry {
    config: FocusScope,
    parent: Option<u32>,
    first_child: Option<u32>,
    last_child: Option<u32>,
    has_nonzero_tab_index: bool,
    effective_enabled: bool,
}

#[derive(Copy, Clone, Debug)]
struct NodeEntry {
    config: FocusNode,
    parent_scope: u32,
    effective_enabled: bool,
}

#[derive(Debug, Default)]
pub(crate) struct TabStopWalk {
    pub stops: Vec<FocusId>,
    pub current_stop_index: Option<usize>,
    pub current_insert_index: Option<usize>,
    pub escape_scope_range: Option<(usize, usize)>,
}

#[derive(Debug)]
pub struct FocusTree {
    scopes: Vec<ScopeEntry>,
    nodes: Vec<NodeEntry>,
    child_links: Vec<ChildLink>,
    scope_map: FxHashMap<ScopeId, u32>,
    node_map: FxHashMap<FocusId, u32>,
    scope_stack: Vec<Option<u32>>,
    explicit_root_open: bool,
    fingerprint: u64,
}

impl Default for FocusTree {
    fn default() -> Self {
        Self::new()
    }
}

impl FocusTree {
    #[must_use]
    pub fn new() -> Self {
        let mut tree = Self {
            scopes: Vec::new(),
            nodes: Vec::new(),
            child_links: Vec::new(),
            scope_map: FxHashMap::default(),
            node_map: FxHashMap::default(),
            scope_stack: Vec::new(),
            explicit_root_open: false,
            fingerprint: FNV_OFFSET_BASIS,
        };
        tree.reset_root();
        tree
    }

    pub fn clear(&mut self) {
        self.scopes.clear();
        self.nodes.clear();
        self.child_links.clear();
        self.scope_map.clear();
        self.node_map.clear();
        self.scope_stack.clear();
        self.explicit_root_open = false;
        self.fingerprint = FNV_OFFSET_BASIS;
        self.reset_root();
    }

    fn reset_root(&mut self) {
        let root_config = FocusScope::new(ScopeId::ROOT).with_navigation(TabNavigationMode::Cycle);
        self.scopes.push(ScopeEntry {
            config: root_config,
            parent: None,
            first_child: None,
            last_child: None,
            has_nonzero_tab_index: false,
            effective_enabled: true,
        });
        self.scope_map.insert(ScopeId::ROOT, 0);
        self.scope_stack.push(Some(0));
        self.mix_scope_fingerprint(1, &root_config);
    }

    pub fn begin_scope(&mut self, scope: FocusScope) {
        if scope.id == ScopeId::ROOT && self.scope_stack.len() == 1 && !self.explicit_root_open {
            if let Some(root) = self.scopes.first_mut() {
                root.config = scope;
                root.effective_enabled = scope.enabled;
            }
            self.explicit_root_open = true;
            self.mix_scope_fingerprint(2, &scope);
            return;
        }

        if let Some(&existing_idx) = self.scope_map.get(&scope.id) {
            self.scope_stack.push(Some(existing_idx));
            return;
        }

        let Some(parent_idx) = self.scope_stack.last().copied().flatten() else {
            self.scope_stack.push(None);
            return;
        };

        let parent_enabled = self
            .scopes
            .get(parent_idx as usize)
            .is_some_and(|entry| entry.effective_enabled);
        let Ok(scope_idx) = u32::try_from(self.scopes.len()) else {
            self.scope_stack.push(None);
            return;
        };

        self.scopes.push(ScopeEntry {
            config: scope,
            parent: Some(parent_idx),
            first_child: None,
            last_child: None,
            has_nonzero_tab_index: false,
            effective_enabled: scope.enabled && parent_enabled,
        });
        self.scope_map.insert(scope.id, scope_idx);
        self.append_child(parent_idx, ChildTarget::Scope(scope_idx));
        self.scope_stack.push(Some(scope_idx));
        self.mix_scope_fingerprint(3, &scope);
    }

    pub fn end_scope(&mut self) {
        if self.scope_stack.len() > 1 {
            if let Some(Some(closed_idx)) = self.scope_stack.pop() {
                if let Some(raw_id) = self
                    .scopes
                    .get(closed_idx as usize)
                    .map(|entry| entry.config.id.raw())
                {
                    self.mix_u64(4);
                    self.mix_u64(raw_id);
                }
            }
        } else if self.explicit_root_open {
            self.explicit_root_open = false;
            self.mix_u64(4);
            self.mix_u64(ScopeId::ROOT.raw());
        }
    }

    pub fn push_node(&mut self, node: FocusNode) {
        if self.node_map.contains_key(&node.id) {
            return;
        }
        let Some(parent_idx) = self.scope_stack.last().copied().flatten() else {
            return;
        };
        let parent_enabled = self
            .scopes
            .get(parent_idx as usize)
            .is_some_and(|entry| entry.effective_enabled);
        let Ok(node_idx) = u32::try_from(self.nodes.len()) else {
            return;
        };

        self.nodes.push(NodeEntry {
            config: node,
            parent_scope: parent_idx,
            effective_enabled: node.enabled && parent_enabled,
        });
        self.node_map.insert(node.id, node_idx);
        if node.tab_index != 0 {
            if let Some(parent) = self.scopes.get_mut(parent_idx as usize) {
                parent.has_nonzero_tab_index = true;
            }
        }
        self.append_child(parent_idx, ChildTarget::Node(node_idx));
        self.mix_node_fingerprint(&node);
    }

    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn scope_count(&self) -> usize {
        self.scopes.len()
    }

    #[must_use]
    pub fn node_capacity(&self) -> usize {
        self.nodes.capacity()
    }

    #[must_use]
    pub fn scope_capacity(&self) -> usize {
        self.scopes.capacity()
    }

    #[must_use]
    pub fn scope(&self, id: ScopeId) -> Option<&FocusScope> {
        let &idx = self.scope_map.get(&id)?;
        self.scopes.get(idx as usize).map(|entry| &entry.config)
    }

    #[must_use]
    pub fn node(&self, id: FocusId) -> Option<&FocusNode> {
        let &idx = self.node_map.get(&id)?;
        self.nodes.get(idx as usize).map(|entry| &entry.config)
    }

    #[must_use]
    pub fn contains(&self, id: FocusId) -> bool {
        if self.node_map.contains_key(&id) {
            return true;
        }
        self.scope_map
            .get(&ScopeId::new(id))
            .and_then(|&idx| self.scopes.get(idx as usize))
            .is_some_and(|entry| entry.config.self_focusable)
    }

    #[must_use]
    pub fn is_focusable(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self.is_node_entry_focusable(node_idx);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self.is_scope_entry_self_focusable(scope_idx);
        }
        false
    }

    #[must_use]
    pub fn is_tab_stop(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self.is_node_entry_tab_stop(node_idx);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self.is_scope_entry_self_focusable(scope_idx);
        }
        false
    }

    #[must_use]
    pub fn parent_scope(&self, id: FocusId) -> Option<ScopeId> {
        if let Some(&node_idx) = self.node_map.get(&id) {
            let entry = self.nodes.get(node_idx as usize)?;
            return self
                .scopes
                .get(entry.parent_scope as usize)
                .map(|scope| scope.config.id);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            let entry = self.scopes.get(scope_idx as usize)?;
            let parent_idx = entry.parent?;
            return self
                .scopes
                .get(parent_idx as usize)
                .map(|scope| scope.config.id);
        }
        None
    }

    #[must_use]
    pub fn ancestors(&self, id: FocusId) -> SmallVec<[ScopeId; 8]> {
        let mut chain = SmallVec::new();
        let mut cursor = if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            Some(scope_idx)
        } else if let Some(&node_idx) = self.node_map.get(&id) {
            self.nodes
                .get(node_idx as usize)
                .map(|entry| entry.parent_scope)
        } else {
            None
        };

        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                chain.push(entry.config.id);
                cursor = entry.parent;
            } else {
                break;
            }
        }
        chain
    }

    #[must_use]
    pub fn node_shortcut_context(&self, id: FocusId) -> Option<&'static str> {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self
                .nodes
                .get(node_idx as usize)
                .and_then(|entry| entry.config.shortcut_context);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self
                .scopes
                .get(scope_idx as usize)
                .and_then(|entry| entry.config.shortcut_context);
        }
        None
    }

    #[must_use]
    pub fn shortcut_contexts(&self, id: FocusId) -> SmallVec<[(&'static str, FocusId); 8]> {
        let mut contexts: SmallVec<[(&'static str, FocusId); 8]> = SmallVec::new();
        let push_dedup = |out: &mut SmallVec<[(&'static str, FocusId); 8]>,
                          ctx: &'static str,
                          owner: FocusId| {
            if let Some(pos) = out.iter().position(|(existing, _)| *existing == ctx) {
                out.remove(pos);
            }
            out.push((ctx, owner));
        };

        for scope_id in self.ancestors(id).into_iter().rev() {
            if let Some(ctx) = self.scope(scope_id).and_then(|s| s.shortcut_context) {
                push_dedup(&mut contexts, ctx, scope_id.as_focus_id());
            }
        }
        if let Some(&node_idx) = self.node_map.get(&id)
            && let Some(ctx) = self
                .nodes
                .get(node_idx as usize)
                .and_then(|entry| entry.config.shortcut_context)
        {
            push_dedup(&mut contexts, ctx, id);
        }
        contexts
    }

    #[must_use]
    pub fn is_scope_in_input_passthrough(&self, scope: ScopeId) -> bool {
        let mut cursor = self.scope_map.get(&scope).copied();
        while let Some(idx) = cursor {
            let Some(entry) = self.scopes.get(idx as usize) else {
                break;
            };
            if entry.config.input_passthrough {
                return true;
            }
            cursor = entry.parent;
        }
        false
    }

    #[must_use]
    pub fn is_node_in_input_passthrough(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id)
            && let Some(entry) = self.nodes.get(node_idx as usize)
        {
            if entry.config.input_passthrough {
                return true;
            }
            let mut cursor = Some(entry.parent_scope);
            while let Some(idx) = cursor {
                let Some(scope_entry) = self.scopes.get(idx as usize) else {
                    break;
                };
                if scope_entry.config.input_passthrough {
                    return true;
                }
                cursor = scope_entry.parent;
            }
            return false;
        }
        self.is_scope_in_input_passthrough(ScopeId::new(id))
    }

    #[must_use]
    pub fn is_within_scope(&self, id: FocusId, scope: ScopeId) -> bool {
        let mut cursor = if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            Some(scope_idx)
        } else if let Some(&node_idx) = self.node_map.get(&id) {
            self.nodes
                .get(node_idx as usize)
                .map(|entry| entry.parent_scope)
        } else {
            None
        };

        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                if entry.config.id == scope {
                    return true;
                }
                cursor = entry.parent;
            } else {
                break;
            }
        }
        false
    }

    #[must_use]
    pub fn is_focus_within(&self, focused: Option<FocusId>, scope: ScopeId) -> bool {
        focused.is_some_and(|id| self.is_within_scope(id, scope))
    }

    #[must_use]
    pub fn is_scope_within(&self, child: ScopeId, ancestor: ScopeId) -> bool {
        let Some(&start_idx) = self.scope_map.get(&child) else {
            return false;
        };
        let mut cursor = Some(start_idx);
        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                if entry.config.id == ancestor {
                    return true;
                }
                cursor = entry.parent;
            } else {
                break;
            }
        }
        false
    }

    #[must_use]
    pub fn text_input_mode(&self, id: FocusId) -> TextInputMode {
        if let Some(&node_idx) = self.node_map.get(&id) {
            let Some(entry) = self.nodes.get(node_idx as usize) else {
                return TextInputMode::None;
            };
            if !entry.effective_enabled {
                return TextInputMode::None;
            }
            return entry.config.text_input;
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            let Some(scope) = self.scopes.get(scope_idx as usize) else {
                return TextInputMode::None;
            };
            if !scope.effective_enabled || !scope.config.self_focusable {
                return TextInputMode::None;
            }
            let mut child = scope.first_child;
            while let Some(child_idx) = child {
                let Some(link) = self.child_links.get(child_idx as usize) else {
                    break;
                };
                if let ChildTarget::Node(node_idx) = link.target
                    && let Some(node) = self.nodes.get(node_idx as usize)
                    && node.effective_enabled
                    && node.config.text_input.is_active()
                {
                    return node.config.text_input;
                }
                child = link.next;
            }
        }
        TextInputMode::None
    }

    #[must_use]
    pub fn landmarks(&self, trap_root: Option<ScopeId>) -> SmallVec<[ScopeId; 8]> {
        let mut out = SmallVec::new();
        let root_idx = match trap_root {
            Some(scope) => match self.scope_map.get(&scope) {
                Some(&idx) => idx,
                None => return out,
            },
            None => 0,
        };
        self.collect_landmarks_recursive(root_idx, 0, &mut out);
        if out.len() > 1 {
            let has_nonzero_order = out.iter().any(|id| {
                self.scope_map
                    .get(id)
                    .and_then(|&idx| self.scopes.get(idx as usize))
                    .is_some_and(|entry| entry.config.landmark_order != 0)
            });
            if has_nonzero_order {
                out.sort_by_key(|id| {
                    self.scope_map
                        .get(id)
                        .and_then(|&idx| self.scopes.get(idx as usize))
                        .map_or(0, |entry| entry.config.landmark_order)
                });
            }
        }
        out
    }

    #[must_use]
    pub(crate) fn is_scope_self_focusable(&self, scope: ScopeId) -> bool {
        let scope_focus_id = scope.as_focus_id();
        !self.node_map.contains_key(&scope_focus_id)
            && self
                .scope_map
                .get(&scope)
                .copied()
                .is_some_and(|idx| self.is_scope_entry_self_focusable(idx))
    }

    #[must_use]
    pub(crate) fn is_scope_enabled(&self, scope: ScopeId) -> bool {
        self.scope_map
            .get(&scope)
            .and_then(|&idx| self.scopes.get(idx as usize))
            .is_some_and(|entry| entry.effective_enabled)
    }

    #[must_use]
    pub(crate) fn scope_parent(&self, scope: ScopeId) -> Option<ScopeId> {
        let &idx = self.scope_map.get(&scope)?;
        let parent_idx = self.scopes.get(idx as usize)?.parent?;
        self.scopes
            .get(parent_idx as usize)
            .map(|entry| entry.config.id)
    }

    #[must_use]
    pub(crate) fn direct_sibling_snapshot(
        &self,
        id: FocusId,
    ) -> (Option<ScopeId>, Option<FocusId>, Option<FocusId>) {
        let Some(parent_scope) = self.parent_scope(id) else {
            return (None, None, None);
        };
        let Some(&parent_idx) = self.scope_map.get(&parent_scope) else {
            return (Some(parent_scope), None, None);
        };
        let children = self.ordered_children(parent_idx);
        let mut focusable_siblings: SmallVec<[FocusId; 16]> = SmallVec::new();
        for child in children {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx) {
                        if let Some(entry) = self.nodes.get(node_idx as usize) {
                            focusable_siblings.push(entry.config.id);
                        }
                    }
                }
                ChildTarget::Scope(scope_idx) => {
                    if self.is_scope_entry_self_focusable(scope_idx) {
                        if let Some(entry) = self.scopes.get(scope_idx as usize) {
                            let scope_focus_id = entry.config.id.as_focus_id();
                            if !self.node_map.contains_key(&scope_focus_id) {
                                focusable_siblings.push(scope_focus_id);
                            }
                        }
                    }
                }
            }
        }

        let Some(pos) = focusable_siblings.iter().position(|&sib| sib == id) else {
            return (Some(parent_scope), None, None);
        };
        let prev = pos
            .checked_sub(1)
            .and_then(|i| focusable_siblings.get(i).copied());
        let next = focusable_siblings.get(pos + 1).copied();
        (Some(parent_scope), prev, next)
    }

    #[must_use]
    pub fn first_focusable_in_scope(&self, scope: ScopeId) -> Option<FocusId> {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx(scope_idx, true, 0)
    }

    #[must_use]
    pub(crate) fn first_focusable_child_in_scope_matching<F>(
        &self,
        scope: ScopeId,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx_matching(scope_idx, false, 0, predicate)
    }

    #[must_use]
    pub(crate) fn first_focusable_in_scope_matching<F>(
        &self,
        scope: ScopeId,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx_matching(scope_idx, true, 0, predicate)
    }

    #[must_use]
    pub fn nearest_roving_scope(
        &self,
        id: FocusId,
        modal_root: Option<ScopeId>,
    ) -> Option<(ScopeId, RovingPolicy)> {
        for anc in self.ancestors(id) {
            if let Some(modal) = modal_root {
                if !self.is_scope_within(anc, modal) {
                    break;
                }
            }
            if let Some(scope) = self.scope(anc) {
                if let Some(policy) = scope.roving {
                    if self.is_scope_enabled(anc) {
                        return Some((anc, policy));
                    }
                }
            }
        }
        None
    }

    #[must_use]
    pub fn nearest_directional_scope(
        &self,
        id: FocusId,
        modal_root: Option<ScopeId>,
    ) -> Option<(ScopeId, DirectionalNavigationMode)> {
        for anc in self.ancestors(id) {
            if let Some(modal) = modal_root {
                if !self.is_scope_within(anc, modal) {
                    break;
                }
            }
            if let Some(scope) = self.scope(anc)
                && scope.directional_navigation.is_enabled()
                && self.is_scope_enabled(anc)
            {
                return Some((anc, scope.directional_navigation));
            }
        }
        None
    }

    #[must_use]
    pub fn roving_items(&self, scope: ScopeId) -> SmallVec<[FocusId; 16]> {
        let mut items = SmallVec::new();
        let Some(&scope_idx) = self.scope_map.get(&scope) else {
            return items;
        };
        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx) {
                        if let Some(entry) = self.nodes.get(node_idx as usize) {
                            items.push(entry.config.id);
                        }
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    if self.is_scope_entry_self_focusable(child_scope_idx) {
                        if let Some(entry) = self.scopes.get(child_scope_idx as usize) {
                            let scope_focus_id = entry.config.id.as_focus_id();
                            if !self.node_map.contains_key(&scope_focus_id) {
                                items.push(scope_focus_id);
                            }
                        }
                    }
                }
            }
        }
        items
    }

    #[must_use]
    pub(crate) fn nearest_cycle_scope(&self, id: FocusId, effective_root: ScopeId) -> ScopeId {
        for anc in self.ancestors(id) {
            if !self.is_scope_within(anc, effective_root) {
                break;
            }
            if anc == effective_root {
                return effective_root;
            }
            if let Some(scope) = self.scope(anc) {
                if scope.navigation == TabNavigationMode::Cycle && self.is_scope_enabled(anc) {
                    return anc;
                }
            }
        }
        effective_root
    }

    pub(crate) fn collect_tab_stops<F>(
        &self,
        traversal_root: ScopeId,
        current_focused: Option<FocusId>,
        escape_scope: Option<ScopeId>,
        last_focused_lookup: &F,
    ) -> TabStopWalk
    where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        let mut walk = TabStopWalk::default();
        let Some(&root_idx) = self.scope_map.get(&traversal_root) else {
            return walk;
        };
        self.walk_tab_stops(
            root_idx,
            true,
            current_focused,
            escape_scope,
            last_focused_lookup,
            &mut walk,
            0,
        );
        walk
    }

    const MAX_TRAVERSAL_DEPTH: usize = 256;

    #[expect(
        clippy::too_many_arguments,
        reason = "internal traversal helper carries bounded recursion depth"
    )]
    fn walk_tab_stops<F>(
        &self,
        scope_idx: u32,
        is_traversal_root: bool,
        current_focused: Option<FocusId>,
        escape_scope: Option<ScopeId>,
        last_focused_lookup: &F,
        walk: &mut TabStopWalk,
        depth: usize,
    ) where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return;
        }
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return;
        };
        if !entry.effective_enabled {
            return;
        }

        let scope_id = entry.config.id;
        let is_escape_target = escape_scope == Some(scope_id);
        let escape_start = walk.stops.len();

        if !is_traversal_root && entry.config.navigation == TabNavigationMode::Once {
            let rep = if let Some(cur) = current_focused {
                if self.is_within_scope(cur, scope_id) {
                    if self.is_focusable(cur) {
                        Some(cur)
                    } else {
                        walk.current_insert_index = Some(walk.stops.len());
                        self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
                    }
                } else {
                    self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
                }
            } else {
                self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
            };

            if let Some(target) = rep {
                let idx = walk.stops.len();
                walk.stops.push(target);
                if current_focused == Some(target) {
                    walk.current_stop_index = Some(idx);
                    walk.current_insert_index = Some(idx);
                }
            }

            if is_escape_target {
                walk.escape_scope_range = Some((escape_start, walk.stops.len()));
            }
            return;
        }

        if entry.config.self_focusable {
            let scope_focus_id = scope_id.as_focus_id();
            if !self.node_map.contains_key(&scope_focus_id) {
                let idx = walk.stops.len();
                walk.stops.push(scope_focus_id);
                if current_focused == Some(scope_focus_id) {
                    walk.current_stop_index = Some(idx);
                    walk.current_insert_index = Some(idx);
                }
            }
        }

        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    let Some(node) = self.nodes.get(node_idx as usize) else {
                        continue;
                    };
                    let node_id = node.config.id;
                    if self.is_node_entry_tab_stop(node_idx) {
                        let idx = walk.stops.len();
                        walk.stops.push(node_id);
                        if current_focused == Some(node_id) {
                            walk.current_stop_index = Some(idx);
                            walk.current_insert_index = Some(idx);
                        }
                    } else if current_focused == Some(node_id) {
                        walk.current_insert_index = Some(walk.stops.len());
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    self.walk_tab_stops(
                        child_scope_idx,
                        false,
                        current_focused,
                        escape_scope,
                        last_focused_lookup,
                        walk,
                        depth + 1,
                    );
                }
            }
        }

        if is_escape_target {
            walk.escape_scope_range = Some((escape_start, walk.stops.len()));
        }
    }

    fn pick_once_representative<F>(
        &self,
        scope_idx: u32,
        scope_id: ScopeId,
        last_focused_lookup: &F,
    ) -> Option<FocusId>
    where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        if let Some(remembered) = last_focused_lookup(scope_id) {
            if self.is_focusable(remembered) && self.is_within_scope(remembered, scope_id) {
                return Some(remembered);
            }
        }
        self.first_focusable_in_scope_idx(scope_idx, true, 0)
    }

    fn first_focusable_in_scope_idx(
        &self,
        scope_idx: u32,
        allow_self: bool,
        depth: usize,
    ) -> Option<FocusId> {
        self.first_focusable_in_scope_idx_matching(scope_idx, allow_self, depth, &|_| true)
    }

    fn first_focusable_in_scope_idx_matching<F>(
        &self,
        scope_idx: u32,
        allow_self: bool,
        depth: usize,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return None;
        }
        let entry = self.scopes.get(scope_idx as usize)?;
        if !entry.effective_enabled {
            return None;
        }
        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx)
                        && let Some(node) = self.nodes.get(node_idx as usize)
                        && predicate(node.config.id)
                    {
                        return Some(node.config.id);
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    if let Some(found) = self.first_focusable_in_scope_idx_matching(
                        child_scope_idx,
                        true,
                        depth + 1,
                        predicate,
                    ) {
                        return Some(found);
                    }
                }
            }
        }
        if allow_self && entry.config.self_focusable {
            let scope_focus_id = entry.config.id.as_focus_id();
            if !self.node_map.contains_key(&scope_focus_id) && predicate(scope_focus_id) {
                return Some(scope_focus_id);
            }
        }
        None
    }

    fn collect_landmarks_recursive(
        &self,
        scope_idx: u32,
        depth: usize,
        out: &mut SmallVec<[ScopeId; 8]>,
    ) {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return;
        }
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return;
        };
        if !entry.effective_enabled {
            return;
        }
        let start_len = out.len();
        let mut link = entry.first_child;
        while let Some(link_idx) = link {
            if let Some(child_link) = self.child_links.get(link_idx as usize) {
                if let ChildTarget::Scope(child_scope_idx) = child_link.target {
                    self.collect_landmarks_recursive(child_scope_idx, depth + 1, out);
                }
                link = child_link.next;
            } else {
                break;
            }
        }
        if out.len() == start_len
            && entry.config.is_landmark
            && self
                .first_focusable_in_scope_idx(scope_idx, true, depth)
                .is_some()
        {
            out.push(entry.config.id);
        }
    }

    fn ordered_children(&self, scope_idx: u32) -> SmallVec<[ChildTarget; 16]> {
        let mut children = SmallVec::new();
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return children;
        };
        let mut link = entry.first_child;
        while let Some(link_idx) = link {
            if let Some(child_link) = self.child_links.get(link_idx as usize) {
                children.push(child_link.target);
                link = child_link.next;
            } else {
                break;
            }
        }
        if entry.has_nonzero_tab_index && children.len() > 1 {
            children.sort_by_key(|target| match *target {
                ChildTarget::Node(node_idx) => self
                    .nodes
                    .get(node_idx as usize)
                    .map_or(0, |n| n.config.tab_index),
                ChildTarget::Scope(_) => 0,
            });
        }
        children
    }

    fn append_child(&mut self, parent_idx: u32, target: ChildTarget) {
        let Ok(link_idx) = u32::try_from(self.child_links.len()) else {
            return;
        };
        self.child_links.push(ChildLink { target, next: None });
        if let Some(parent) = self.scopes.get_mut(parent_idx as usize) {
            if let Some(last_idx) = parent.last_child {
                if let Some(last_link) = self.child_links.get_mut(last_idx as usize) {
                    last_link.next = Some(link_idx);
                }
            } else {
                parent.first_child = Some(link_idx);
            }
            parent.last_child = Some(link_idx);
        }
    }

    fn is_node_entry_focusable(&self, node_idx: u32) -> bool {
        let Some(node) = self.nodes.get(node_idx as usize) else {
            return false;
        };
        if node.effective_enabled {
            return true;
        }
        node.config.focusable_when_disabled
            && self
                .scopes
                .get(node.parent_scope as usize)
                .is_some_and(|parent| parent.effective_enabled)
    }

    fn is_node_entry_tab_stop(&self, node_idx: u32) -> bool {
        self.is_node_entry_focusable(node_idx)
            && self
                .nodes
                .get(node_idx as usize)
                .is_some_and(|node| node.config.tab_stop)
    }

    fn is_scope_entry_self_focusable(&self, scope_idx: u32) -> bool {
        self.scopes
            .get(scope_idx as usize)
            .is_some_and(|entry| entry.config.self_focusable && entry.effective_enabled)
    }

    fn mix_u64(&mut self, value: u64) {
        self.fingerprint ^= value;
        self.fingerprint = self.fingerprint.wrapping_mul(FNV_PRIME);
    }

    fn mix_opt_str(&mut self, value: Option<&str>) {
        match value {
            None => self.mix_u64(0),
            Some(s) => {
                self.mix_u64(1);
                self.mix_u64(s.len() as u64);
                for &b in s.as_bytes() {
                    self.mix_u64(u64::from(b));
                }
            }
        }
    }

    fn mix_scope_fingerprint(&mut self, tag: u64, scope: &FocusScope) {
        self.mix_u64(tag);
        self.mix_u64(scope.id.raw());
        let nav_bits = match scope.navigation {
            TabNavigationMode::Local => 0_u64,
            TabNavigationMode::Cycle => 1_u64,
            TabNavigationMode::Once => 2_u64,
        };
        let flags = nav_bits
            | (u64::from(scope.is_landmark) << 2)
            | (u64::from(scope.self_focusable) << 3)
            | (u64::from(scope.enabled) << 4)
            | (u64::from(scope.input_passthrough) << 5)
            | (u64::from(scope.key_capture.bits()) << 6);
        self.mix_u64(flags);
        match scope.roving {
            None => self.mix_u64(0),
            Some(RovingPolicy::Linear {
                orientation,
                wrap,
                activation,
            }) => {
                let orient_bits = match orientation {
                    RovingOrientation::Horizontal => 1_u64,
                    RovingOrientation::Vertical => 2_u64,
                    RovingOrientation::Both => 3_u64,
                };
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((1 << 8) | (act_bit << 4) | (orient_bits << 1) | u64::from(wrap));
            }
            Some(RovingPolicy::Grid {
                columns,
                wrap,
                activation,
            }) => {
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((2 << 8) | (act_bit << 4) | u64::from(wrap));
                self.mix_u64(columns as u64);
            }
            Some(RovingPolicy::Tree { wrap, activation }) => {
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((3 << 8) | (act_bit << 4) | u64::from(wrap));
            }
        }
        self.mix_opt_str(scope.shortcut_context);
    }

    fn mix_node_fingerprint(&mut self, node: &FocusNode) {
        self.mix_u64(5);
        self.mix_u64(node.id.raw());
        self.mix_u64(node.tab_index as u64);
        let text_bits = match node.text_input {
            TextInputMode::None => 0_u64,
            TextInputMode::Active { ime_allowed, .. } => 1_u64 | (u64::from(ime_allowed) << 1),
        };
        let activation_bits = match node.activation {
            ActivationPolicy::None => 0_u64,
            ActivationPolicy::Button => 1_u64,
            ActivationPolicy::Toggle => 2_u64,
            ActivationPolicy::Link => 3_u64,
            ActivationPolicy::Custom => 4_u64,
        };
        let flags = u64::from(node.tab_stop)
            | (u64::from(node.enabled) << 1)
            | (u64::from(node.focusable_when_disabled) << 2)
            | (text_bits << 3)
            | (activation_bits << 5)
            | (u64::from(node.input_passthrough) << 8);
        self.mix_u64(flags);
        self.mix_opt_str(node.shortcut_context);
    }
}

#[cfg(test)]
mod shortcut_context_tests {
    use super::*;

    #[test]
    fn collects_shortcut_contexts_from_outer_scope_to_focused_node() {
        let mut tree = FocusTree::new();
        let outer_scope = ScopeId::from_raw(100);
        let inner_scope = ScopeId::from_raw(200);
        let leaf = FocusId::new(300);

        tree.begin_scope(FocusScope::new(outer_scope).with_shortcut_context("Workspace"));
        tree.begin_scope(FocusScope::new(inner_scope).with_shortcut_context("ReorderableItem"));
        tree.push_node(FocusNode::new(leaf).with_shortcut_context("TextInput"));
        tree.end_scope();
        tree.end_scope();

        assert_eq!(tree.node_shortcut_context(leaf), Some("TextInput"));
        let collected = tree.shortcut_contexts(leaf);
        assert_eq!(
            collected.as_slice(),
            &[
                ("Workspace", outer_scope.as_focus_id()),
                ("ReorderableItem", inner_scope.as_focus_id()),
                ("TextInput", leaf),
            ]
        );
    }

    #[test]
    fn inner_duplicate_context_overrides_outer_target_owner() {
        let mut tree = FocusTree::new();
        let outer_scope = ScopeId::from_raw(10);
        let inner_node = FocusId::new(20);

        tree.begin_scope(FocusScope::new(outer_scope).with_shortcut_context("List"));
        tree.push_node(FocusNode::new(inner_node).with_shortcut_context("List"));
        tree.end_scope();

        let collected = tree.shortcut_contexts(inner_node);
        assert_eq!(collected.as_slice(), &[("List", inner_node)]);
    }

    #[test]
    fn shortcut_context_change_updates_tree_fingerprint() {
        let mut tree_a = FocusTree::new();
        tree_a.push_node(FocusNode::new(FocusId::new(1)).with_shortcut_context("List"));

        let mut tree_b = FocusTree::new();
        tree_b.push_node(FocusNode::new(FocusId::new(1)).with_shortcut_context("TreeView"));

        assert_ne!(tree_a.fingerprint(), tree_b.fingerprint());
    }

    #[test]
    fn deeply_nested_scopes_stay_bounded_without_stack_overflow() {
        let mut tree = FocusTree::new();
        let depth = FocusTree::MAX_TRAVERSAL_DEPTH + 32;
        for i in 1..=depth {
            tree.begin_scope(FocusScope::new(ScopeId::from_raw(i as u64)).with_landmark(true));
        }
        tree.push_node(FocusNode::new(FocusId::new(99_999)));
        for _ in 0..depth {
            tree.end_scope();
        }
        let walk = tree.collect_tab_stops(ScopeId::ROOT, None, None, &|_| None);
        assert!(walk.stops.is_empty());
        assert_eq!(tree.first_focusable_in_scope(ScopeId::ROOT), None);
        assert!(tree.landmarks(None).is_empty());
    }
}
