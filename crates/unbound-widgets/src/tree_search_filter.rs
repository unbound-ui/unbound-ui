//! 通用树形检索适配器（`TreeSearchFilter`），基于 [`unbound_text::search::SearchMatcher`]。
//!
//! 提供两种树形检索工作模式：
//! * **模式 A（[`TreeFilterMode::PruneWithAncestors`]，默认）**：输入非空查询时，
//!   自动保存搜索前原始展开集合快照（`saved_expanded`），过滤裁剪仅保留命中节点
//!   及其祖先桥接节点（标注 [`TreeNodeMatchKind::DirectMatch`] 与
//!   [`TreeNodeMatchKind::AncestorBridge`] 及字符高亮区间），并自动展开命中路径分支；
//!   当查询清空时，**100% 无损恢复**搜索前的原始展开/折叠状态。
//! * **模式 B（[`TreeFilterMode::HighlightJump`]）**：保留完整树结构不裁剪，
//!   按深度优先遍历顺序记录所有命中节点，支持 [`TreeSearchFilter::next_match`] 与
//!   [`TreeSearchFilter::prev_match`]（`F3` / `Shift+F3`）循环跳转。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher, SearchOutcome};

/// 树形过滤工作模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TreeFilterMode {
    /// 模式 A（默认）：裁剪未命中分支，仅保留命中节点及其祖先桥接节点，
    /// 并自动展开命中路径；清空查询后无损恢复搜索前原始展开集合。
    #[default]
    PruneWithAncestors,
    /// 模式 B：保留完整树结构不裁剪，记录命中节点顺序并支持 `F3`/`Shift+F3` 循环跳转。
    HighlightJump,
}

/// 树形节点在过滤结果中的匹配角色。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TreeNodeMatchKind {
    /// 节点自身文本命中查询。
    DirectMatch,
    /// 节点自身未命中，但其至少一个后代命中，作为祖先桥接路径保留。
    AncestorBridge,
}

/// 单个树节点的检索命中详情。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNodeMatch {
    /// 匹配角色（直接命中或祖先桥接）。
    pub kind: TreeNodeMatchKind,
    /// 综合检索得分（祖先桥接节点为 `0`）。
    pub score: u32,
    /// 直接命中时的字符半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// 单次树形过滤应用的输出快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeFilterSnapshot {
    /// 当前生效的过滤模式。
    pub mode: TreeFilterMode,
    /// 过滤是否处于激活状态（非空查询）。
    pub active: bool,
    /// 按深度优先顺序排列的直接命中节点 ID 列表。
    pub matched_order: Vec<u64>,
    /// 需要自动展开以展示命中路径的节点 ID 集合。
    pub auto_expanded: FxHashSet<u64>,
    /// 当查询从非空清空时，返回搜索前保存的原始展开集合以供 100% 无损恢复。
    pub restored_expanded: Option<FxHashSet<u64>>,
}

/// 通用树形检索适配器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeSearchFilter {
    mode: TreeFilterMode,
    matcher: SearchMatcher,
    query: String,
    /// 搜索前原始展开集合快照；仅在从非激活进入激活态时保存一次。
    saved_expanded: Option<FxHashSet<u64>>,
    /// 按遍历顺序记录的全部直接命中节点 ID。
    matched_order: Vec<u64>,
    /// 当前跳转高亮的命中下标（索引 `matched_order`）。
    active_match_index: Option<usize>,
    /// 各可见/命中节点的匹配详情。
    matches: FxHashMap<u64, TreeNodeMatch>,
    /// 裁剪模式下应保留的可见节点集合（含直接命中与祖先桥接）。
    visible_set: FxHashSet<u64>,
    /// 命中路径上需要自动展开的祖先节点集合。
    auto_expanded: FxHashSet<u64>,
}

impl Default for TreeSearchFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeSearchFilter {
    /// 使用默认模式（[`TreeFilterMode::PruneWithAncestors`]）与默认 [`SearchMatcher`] 创建适配器。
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

    /// 使用指定过滤模式创建适配器。
    #[must_use]
    pub fn with_mode(mut self, mode: TreeFilterMode) -> Self {
        self.mode = mode;
        self
    }

    /// 使用指定 [`SearchConfig`] 创建适配器。
    #[must_use]
    pub fn with_config(mut self, config: SearchConfig) -> Self {
        self.matcher = SearchMatcher::with_config(config);
        self
    }

    /// 返回当前过滤模式。
    #[must_use]
    pub const fn mode(&self) -> TreeFilterMode {
        self.mode
    }

    /// 切换过滤模式。
    pub fn set_mode(&mut self, mode: TreeFilterMode) {
        self.mode = mode;
    }

    /// 返回内部 [`SearchMatcher`] 引用。
    #[must_use]
    pub const fn matcher(&self) -> &SearchMatcher {
        &self.matcher
    }

    /// 更新内部 [`SearchConfig`]。
    pub fn set_config(&mut self, config: SearchConfig) {
        self.matcher.set_config(config);
    }

    /// 返回当前查询文本。
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// 当前是否处于非空过滤激活态。
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// 返回搜索前保存的原始展开集合快照（若当前处于激活态）。
    #[must_use]
    pub fn saved_expanded(&self) -> Option<&FxHashSet<u64>> {
        self.saved_expanded.as_ref()
    }

    /// 返回按深度优先顺序排列的直接命中节点 ID 列表。
    #[must_use]
    pub fn matched_order(&self) -> &[u64] {
        &self.matched_order
    }

    /// 返回当前跳转焦点的命中节点 ID。
    #[must_use]
    pub fn active_match(&self) -> Option<u64> {
        let idx = self.active_match_index?;
        self.matched_order.get(idx).copied()
    }

    /// 返回当前跳转焦点的 1-based 位置 `(current_1_based, total)`。
    #[must_use]
    pub fn active_match_position(&self) -> Option<(usize, usize)> {
        let idx = self.active_match_index?;
        if idx < self.matched_order.len() {
            Some((idx + 1, self.matched_order.len()))
        } else {
            None
        }
    }

    /// 查询指定节点在当前过滤结果中的匹配详情。
    #[must_use]
    pub fn match_info(&self, id: u64) -> Option<&TreeNodeMatch> {
        self.matches.get(&id)
    }

    /// 判断节点在当前模式与查询下是否应当可见。
    ///
    /// * 查询为空或处于 [`TreeFilterMode::HighlightJump`] 模式时恒返回 `true`；
    /// * 处于 [`TreeFilterMode::PruneWithAncestors`] 模式且查询非空时，仅命中节点及其祖先返回 `true`。
    #[must_use]
    pub fn is_visible(&self, id: u64) -> bool {
        if !self.is_active() || self.mode == TreeFilterMode::HighlightJump {
            return true;
        }
        self.visible_set.contains(&id)
    }

    /// 返回当前需要自动展开的祖先节点集合。
    #[must_use]
    pub fn auto_expanded(&self) -> &FxHashSet<u64> {
        &self.auto_expanded
    }

    /// 清空查询并重置过滤状态；若此前保存过原始展开快照，则取出返回以供无损恢复。
    pub fn clear(&mut self) -> Option<FxHashSet<u64>> {
        self.query.clear();
        self.matched_order.clear();
        self.active_match_index = None;
        self.matches.clear();
        self.visible_set.clear();
        self.auto_expanded.clear();
        self.saved_expanded.take()
    }

    /// 循环跳转到下一个命中节点（对应 `F3`），返回新焦点节点 ID。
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

    /// 循环跳转到上一个命中节点（对应 `Shift+F3`），返回新焦点节点 ID。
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

    /// 处理统一命令系统的查找跳转命令（`FIND_NEXT` / `FIND_PREV`），返回跳转后的节点 ID。
    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> Option<u64> {
        match id.as_str() {
            unbound_input::commands::builtin_commands::FIND_NEXT => self.next_match(),
            unbound_input::commands::builtin_commands::FIND_PREV => self.prev_match(),
            _ => None,
        }
    }

    /// 对单字段标签树执行过滤或高亮匹配。
    ///
    /// * `current_expanded`：调用方在本次搜索/更新前持有的当前展开节点集合；
    ///   仅在首次进入非空搜索态时拍摄快照，连续修改查询词不会覆盖原始快照。
    /// * `label_of`：返回节点的展示文本，若返回 `None` 则视为无文本可匹配（仅可作为祖先桥接）。
    /// * `children_of`：返回节点的有序子节点 ID 列表。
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

    /// 对多字段节点树执行过滤或高亮匹配（例如 `TreeTable` 多列文本）。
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

        // 仅在首次从非激活态进入搜索态时保存原始展开集合快照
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

    /// 深度优先遍历单个子树，返回该子树是否包含直接命中节点。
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

        // 搜索前仅展开节点 5（docs），节点 1/2 折叠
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

        // 连续修改查询不应覆盖最初的 expanded 快照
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

        // 清空查询后必须 100% 恢复搜索前的 original_expanded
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
        // HighlightJump 模式不裁剪任何节点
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
