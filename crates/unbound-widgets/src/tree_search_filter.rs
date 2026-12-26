use rustc_hash::{FxHashMap, FxHashSet};
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, SearchOutcome};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeFilterMode {
    #[default]
    PruneWithAncestors,
    HighlightJump,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TreeNodeMatchKind {
    DirectMatch,
    AncestorBridge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNodeMatch {
    pub kind: TreeNodeMatchKind,
    pub score: u32,
    pub char_ranges: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeFilterSnapshot {
    pub mode: TreeFilterMode,
    pub active: bool,
    pub matched_order: Vec<u64>,
    pub auto_expanded: FxHashSet<u64>,
    pub restored_expanded: Option<FxHashSet<u64>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeSearchFilter {
    mode: TreeFilterMode,
    matcher: SearchMatcher,
    query: String,
    saved_expanded: Option<FxHashSet<u64>>,
    matched_order: Vec<u64>,
    active_match_index: Option<usize>,
    matches: FxHashMap<u64, TreeNodeMatch>,
    visible_set: FxHashSet<u64>,
    auto_expanded: FxHashSet<u64>,
}

impl Default for TreeSearchFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeSearchFilter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            mode: TreeFilterMode::PruneWithAncestors,
            matcher: SearchMatcher::new(),
            query: String::new(),
            saved_expanded: None,
            matched_order: Vec::new(),
            active_match_index: None,
            matches: FxHashMap::default(),
            visible_set: FxHashSet::default(),
            auto_expanded: FxHashSet::default(),
        }
    }

    #[must_use]
    pub fn with_mode(mut self, mode: TreeFilterMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub fn with_config(mut self, config: SearchConfig) -> Self {
        self.matcher = SearchMatcher::with_config(config);
        self
    }

    #[must_use]
    pub const fn mode(&self) -> TreeFilterMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: TreeFilterMode) {
        self.mode = mode;
    }

    #[must_use]
    pub const fn matcher(&self) -> &SearchMatcher {
        &self.matcher
    }

    pub fn set_config(&mut self, config: SearchConfig) {
        self.matcher.set_config(config);
    }

    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    #[must_use]
    pub fn saved_expanded(&self) -> Option<&FxHashSet<u64>> {
        self.saved_expanded.as_ref()
    }

    #[must_use]
    pub fn matched_order(&self) -> &[u64] {
        &self.matched_order
    }

    #[must_use]
    pub fn active_match(&self) -> Option<u64> {
        let idx = self.active_match_index?;
        self.matched_order.get(idx).copied()
    }

    #[must_use]
    pub fn active_match_position(&self) -> Option<(usize, usize)> {
        let idx = self.active_match_index?;
        if idx < self.matched_order.len() {
            Some((idx + 1, self.matched_order.len()))
        } else {
            None
        }
    }

    #[must_use]
    pub fn match_info(&self, id: u64) -> Option<&TreeNodeMatch> {
        self.matches.get(&id)
    }

    #[must_use]
    pub fn is_visible(&self, id: u64) -> bool {
        if !self.is_active() || self.mode == TreeFilterMode::HighlightJump {
            return true;
        }
        self.visible_set.contains(&id)
    }

    #[must_use]
    pub fn auto_expanded(&self) -> &FxHashSet<u64> {
        &self.auto_expanded
    }

    pub fn clear(&mut self) -> Option<FxHashSet<u64>> {
        self.query.clear();
        self.matched_order.clear();
        self.active_match_index = None;
        self.matches.clear();
        self.visible_set.clear();
        self.auto_expanded.clear();
        self.saved_expanded.take()
    }

    pub fn next_match(&mut self) -> Option<u64> {
        let len = self.matched_order.len();
        if len == 0 {
            self.active_match_index = None;
            return None;
        }
        let next = match self.active_match_index {
            Some(idx) => (idx + 1) % len,
            None => 0,
        };
        self.active_match_index = Some(next);
        self.matched_order.get(next).copied()
    }

    pub fn prev_match(&mut self) -> Option<u64> {
        let len = self.matched_order.len();
        if len == 0 {
            self.active_match_index = None;
            return None;
        }
        let prev = match self.active_match_index {
            Some(idx) => (idx + len - 1) % len,
            None => len - 1,
        };
        self.active_match_index = Some(prev);
        self.matched_order.get(prev).copied()
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> Option<u64> {
        match id.as_str() {
            unbound_input::commands::builtin_commands::FIND_NEXT => self.next_match(),
            unbound_input::commands::builtin_commands::FIND_PREV => self.prev_match(),
            _ => None,
        }
    }

    pub fn apply<'a, L, C>(
        &mut self,
        query: &str,
        roots: &[u64],
        current_expanded: &FxHashSet<u64>,
        label_of: L,
        children_of: C,
    ) -> TreeFilterSnapshot
    where
        L: Fn(u64) -> Option<&'a str>,
        C: Fn(u64) -> Vec<u64>,
    {
        self.apply_with_fields(
            query,
            roots,
            current_expanded,
            |id| {
                label_of(id)
                    .map(|text| vec![SearchField::new(text, 100)])
                    .unwrap_or_default()
            },
            children_of,
        )
    }

    pub fn apply_with_fields<'a, F, C>(
        &mut self,
        query: &str,
        roots: &[u64],
        current_expanded: &FxHashSet<u64>,
        fields_of: F,
        children_of: C,
    ) -> TreeFilterSnapshot
    where
        F: Fn(u64) -> Vec<SearchField<'a>>,
        C: Fn(u64) -> Vec<u64>,
    {
        if query.trim().is_empty() {
            let restored = self.clear();
            return TreeFilterSnapshot {
                mode: self.mode,
                active: false,
                matched_order: Vec::new(),
                auto_expanded: FxHashSet::default(),
                restored_expanded: restored,
            };
        }

        if self.saved_expanded.is_none() {
            self.saved_expanded = Some(current_expanded.clone());
        }

        self.query = query.to_owned();
        self.matched_order.clear();
        self.matches.clear();
        self.visible_set.clear();
        self.auto_expanded.clear();

        let mut visited = FxHashSet::default();
        for &root_id in roots {
            self.visit_dfs(root_id, &fields_of, &children_of, &mut visited);
        }

        self.active_match_index = None;

        TreeFilterSnapshot {
            mode: self.mode,
            active: true,
            matched_order: self.matched_order.clone(),
            auto_expanded: self.auto_expanded.clone(),
            restored_expanded: None,
        }
    }

    fn visit_dfs<'a, F, C>(
        &mut self,
        id: u64,
        fields_of: &F,
        children_of: &C,
        visited: &mut FxHashSet<u64>,
    ) -> bool
    where
        F: Fn(u64) -> Vec<SearchField<'a>>,
        C: Fn(u64) -> Vec<u64>,
    {
        if !visited.insert(id) {
            return false;
        }

        let fields = fields_of(id);
        let outcome: Option<SearchOutcome> = if fields.is_empty() {
            None
        } else {
            self.matcher.match_fields(&fields, &self.query)
        };

        let is_direct = outcome.is_some();
        if let Some(ref hit) = outcome {
            let char_ranges = hit
                .field_matches
                .first()
                .map(|fm| fm.char_ranges.clone())
                .unwrap_or_default();
            self.matched_order.push(id);
            self.matches.insert(
                id,
                TreeNodeMatch {
                    kind: TreeNodeMatchKind::DirectMatch,
                    score: hit.score,
                    char_ranges,
                },
            );
        }

        let children = children_of(id);
        let mut has_matching_descendant = false;
        for child_id in children {
            if self.visit_dfs(child_id, fields_of, children_of, visited) {
                has_matching_descendant = true;
            }
        }

        if has_matching_descendant {
            self.auto_expanded.insert(id);
            if !is_direct {
                self.matches.insert(
                    id,
                    TreeNodeMatch {
                        kind: TreeNodeMatchKind::AncestorBridge,
                        score: 0,
                        char_ranges: Vec::new(),
                    },
                );
            }
        }

        let in_subtree = is_direct || has_matching_descendant;
        if in_subtree {
            self.visible_set.insert(id);
        }
        in_subtree
    }
}

#[cfg(test)]
mod tests {
    use rustc_hash::{FxHashMap, FxHashSet};

    use super::{TreeFilterMode, TreeNodeMatchKind, TreeSearchFilter};

    type SampleTree = (
        Vec<u64>,
        FxHashMap<u64, &'static str>,
        FxHashMap<u64, Vec<u64>>,
    );

    fn sample_tree() -> SampleTree {
        let mut labels = FxHashMap::default();
        labels.insert(1, "src");
        labels.insert(2, "widgets");
        labels.insert(3, "search_box.rs");
        labels.insert(4, "button.rs");
        labels.insert(5, "docs");
        labels.insert(6, "readme.md");

        let mut children = FxHashMap::default();
        children.insert(1, vec![2]);
        children.insert(2, vec![3, 4]);
        children.insert(5, vec![6]);

        (vec![1, 5], labels, children)
    }

    #[test]
    fn prune_mode_keeps_ancestors_and_restores_expanded_losslessly() {
        let (roots, labels, children) = sample_tree();
        let mut filter = TreeSearchFilter::new();

        let mut original_expanded = FxHashSet::default();
        original_expanded.insert(5);

        let snap1 = filter.apply(
            "search",
            &roots,
            &original_expanded,
            |id| labels.get(&id).copied(),
            |id| children.get(&id).cloned().unwrap_or_default(),
        );
        assert!(snap1.active);
        assert_eq!(snap1.matched_order, vec![3]);
        assert!(filter.is_visible(1));
        assert!(filter.is_visible(2));
        assert!(filter.is_visible(3));
        assert!(!filter.is_visible(4));
        assert!(!filter.is_visible(5));
        assert!(snap1.auto_expanded.contains(&1));
        assert!(snap1.auto_expanded.contains(&2));
        assert_eq!(
            filter.match_info(1).map(|m| m.kind),
            Some(TreeNodeMatchKind::AncestorBridge)
        );
        assert_eq!(
            filter.match_info(3).map(|m| m.kind),
            Some(TreeNodeMatchKind::DirectMatch)
        );

        let mut mutated_expanded = original_expanded.clone();
        mutated_expanded.insert(1);
        mutated_expanded.insert(2);
        let _snap2 = filter.apply(
            "box",
            &roots,
            &mutated_expanded,
            |id| labels.get(&id).copied(),
            |id| children.get(&id).cloned().unwrap_or_default(),
        );

        let cleared = filter.apply(
            "   ",
            &roots,
            &mutated_expanded,
            |id| labels.get(&id).copied(),
            |id| children.get(&id).cloned().unwrap_or_default(),
        );
        assert!(!cleared.active);
        assert_eq!(cleared.restored_expanded, Some(original_expanded));
        assert!(filter.is_visible(4));
        assert!(filter.is_visible(5));
    }

    #[test]
    fn highlight_jump_mode_preserves_full_tree_and_cycles_f3() {
        let (roots, labels, children) = sample_tree();
        let mut filter = TreeSearchFilter::new().with_mode(TreeFilterMode::HighlightJump);
        let expanded = FxHashSet::default();

        let snap = filter.apply(
            ".rs",
            &roots,
            &expanded,
            |id| labels.get(&id).copied(),
            |id| children.get(&id).cloned().unwrap_or_default(),
        );
        assert_eq!(snap.matched_order, vec![3, 4]);
        assert!(filter.is_visible(1));
        assert!(filter.is_visible(5));
        assert!(filter.is_visible(6));
        assert_eq!(filter.next_match(), Some(3));
        assert_eq!(filter.active_match(), Some(3));
        assert_eq!(filter.active_match_position(), Some((1, 2)));

        let find_next =
            unbound_input::CommandId::new(unbound_input::commands::builtin_commands::FIND_NEXT);
        let find_prev =
            unbound_input::CommandId::new(unbound_input::commands::builtin_commands::FIND_PREV);
        assert_eq!(filter.handle_command(&find_next), Some(4));
        assert_eq!(filter.active_match_position(), Some((2, 2)));
        assert_eq!(filter.handle_command(&find_next), Some(3));
        assert_eq!(filter.handle_command(&find_prev), Some(4));
    }
}
