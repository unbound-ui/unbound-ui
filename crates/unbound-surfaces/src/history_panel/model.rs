//! 域名无关的历史树只读投影模型与展平算法。
//!
//! 本模块不绑定任何下游业务域枚举或对象标识，由宿主或只读适配器
//! （例如 [`crate::history_panel::topology_undo_to_history_snapshot`]）将原始撤销/重做
//! 状态投影为 [`HistoryTreeSnapshot`]，再通过 [`HistoryTreeSnapshot::flatten_visible`]
//! 生成供虚拟滚动列表直接消费的 [`HistoryFlatRow`] 序列。

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

/// 域名无关的历史节点稳定标识。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HistoryNodeId(pub String);

impl HistoryNodeId {
    /// 从字符串构造历史节点标识。
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// 返回底层字符串切片。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HistoryNodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for HistoryNodeId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for HistoryNodeId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

/// 历史节点可选徽标的语义色调。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistoryBadgeTone {
    /// 中性辅助信息。
    #[default]
    Neutral,
    /// 主强调色（例如当前节点）。
    Primary,
    /// 成功/已提交语义。
    Success,
    /// 警告/可回溯提示语义。
    Warning,
    /// 错误或危险语义。
    Error,
}

/// 历史节点可选徽标槽位数据。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryBadge {
    /// 徽标展示文案（应来自 7 语种词典或宿主已本地化字符串）。
    pub label: String,
    /// 语义色调。
    pub tone: HistoryBadgeTone,
}

impl HistoryBadge {
    /// 构造指定文案与色调的历史徽标。
    #[must_use]
    pub fn new(label: impl Into<String>, tone: HistoryBadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
        }
    }

    /// 构造中性徽标。
    #[must_use]
    pub fn neutral(label: impl Into<String>) -> Self {
        Self::new(label, HistoryBadgeTone::Neutral)
    }

    /// 构造主强调色徽标。
    #[must_use]
    pub fn primary(label: impl Into<String>) -> Self {
        Self::new(label, HistoryBadgeTone::Primary)
    }
}

/// 单条域名无关的历史节点只读投影。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryNodeProjection {
    /// 节点唯一稳定标识。
    pub id: HistoryNodeId,
    /// 主标题文案。
    pub label: String,
    /// 可选次要说明。
    pub detail: Option<String>,
    /// 可选徽标槽位。
    pub badge: Option<HistoryBadge>,
    /// 可选作用域标签（例如节点组 ID、容器标签等通用 ASCII/本地化标签）。
    pub scope_tag: Option<String>,
    /// 是否属于分支节点。
    pub is_branch: bool,
    /// 是否为当前激活（最新已应用）节点。
    pub is_active: bool,
    /// 是否位于重做栈侧（尚未重新应用的未来节点）。
    pub is_redo: bool,
    /// 子节点或折叠组内条目。
    pub children: Vec<HistoryNodeProjection>,
}

impl HistoryNodeProjection {
    /// 构造基础历史节点投影。
    #[must_use]
    pub fn new(id: impl Into<HistoryNodeId>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            badge: None,
            scope_tag: None,
            is_branch: false,
            is_active: false,
            is_redo: false,
            children: Vec::new(),
        }
    }

    /// 设置次要说明文案。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// 设置可选徽标槽位。
    #[must_use]
    pub fn with_badge(mut self, badge: HistoryBadge) -> Self {
        self.badge = Some(badge);
        self
    }

    /// 设置可选作用域标签。
    #[must_use]
    pub fn with_scope_tag(mut self, scope_tag: impl Into<String>) -> Self {
        self.scope_tag = Some(scope_tag.into());
        self
    }

    /// 标记是否为分支节点。
    #[must_use]
    pub const fn with_branch(mut self, is_branch: bool) -> Self {
        self.is_branch = is_branch;
        self
    }

    /// 标记是否为当前激活节点。
    #[must_use]
    pub const fn with_active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    /// 标记是否位于重做侧。
    #[must_use]
    pub const fn with_redo(mut self, is_redo: bool) -> Self {
        self.is_redo = is_redo;
        self
    }

    /// 设置子节点列表（非空时自动视为可折叠组节点）。
    #[must_use]
    pub fn with_children(mut self, children: Vec<HistoryNodeProjection>) -> Self {
        self.children = children;
        self
    }

    /// 判断节点是否包含子节点（可作为折叠组展开/收起）。
    #[must_use]
    pub fn is_group(&self) -> bool {
        !self.children.is_empty()
    }

    /// 迭代统计本节点及全部后代节点数量（避免深层嵌套历史树栈溢出）。
    #[must_use]
    pub fn total_node_count(&self) -> usize {
        let mut count = 0usize;
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            count = count.saturating_add(1);
            for child in &node.children {
                stack.push(child);
            }
        }
        count
    }

    fn collect_group_ids(&self, out: &mut BTreeSet<HistoryNodeId>) {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if node.is_group() {
                out.insert(node.id.clone());
                for child in &node.children {
                    stack.push(child);
                }
            }
        }
    }

    fn accumulate_group_summary(
        &self,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        has_groups: &mut bool,
        all_expanded: &mut bool,
        all_collapsed: &mut bool,
    ) {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if !node.is_group() {
                continue;
            }
            *has_groups = true;
            if expanded_ids.contains(&node.id) {
                *all_collapsed = false;
            } else {
                *all_expanded = false;
            }
            for child in &node.children {
                stack.push(child);
            }
        }
    }

    fn find_visible_index(
        &self,
        target: &HistoryNodeId,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        cursor: &mut usize,
    ) -> Option<usize> {
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            let current = *cursor;
            *cursor = cursor.saturating_add(1);
            if &node.id == target {
                return Some(current);
            }
            if node.is_group() && expanded_ids.contains(&node.id) {
                // 逆序压栈以保持前序遍历顺序。
                for child in node.children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        None
    }

    fn flatten_into(
        &self,
        depth: usize,
        expanded_ids: &BTreeSet<HistoryNodeId>,
        out: &mut Vec<HistoryFlatRow>,
    ) {
        let mut stack = vec![(self, depth)];
        while let Some((node, cur_depth)) = stack.pop() {
            let is_group = node.is_group();
            let is_expanded = is_group && expanded_ids.contains(&node.id);
            out.push(HistoryFlatRow {
                node_id: node.id.clone(),
                label: node.label.clone(),
                detail: node.detail.clone(),
                badge: node.badge.clone(),
                scope_tag: node.scope_tag.clone(),
                depth: cur_depth,
                is_branch: node.is_branch,
                is_active: node.is_active,
                is_redo: node.is_redo,
                is_group,
                is_expanded,
                child_count: node.children.len(),
            });
            if is_expanded {
                let next_depth = cur_depth.saturating_add(1);
                // 逆序压栈以保持与递归一致的前序展平顺序。
                for child in node.children.iter().rev() {
                    stack.push((child, next_depth));
                }
            }
        }
    }
}

/// 经展开/折叠展平后供虚拟滚动列表直接消费的扁平行。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryFlatRow {
    /// 对应历史节点标识。
    pub node_id: HistoryNodeId,
    /// 行主标题文案。
    pub label: String,
    /// 可选次要说明。
    pub detail: Option<String>,
    /// 可选徽标槽位。
    pub badge: Option<HistoryBadge>,
    /// 可选作用域标签。
    pub scope_tag: Option<String>,
    /// 缩进层级（根节点为 `0`）。
    pub depth: usize,
    /// 是否为分支节点。
    pub is_branch: bool,
    /// 是否为当前激活节点。
    pub is_active: bool,
    /// 是否位于重做侧。
    pub is_redo: bool,
    /// 是否为包含子节点的可折叠组。
    pub is_group: bool,
    /// 若为组节点，当前是否已展开。
    pub is_expanded: bool,
    /// 直接子节点数量。
    pub child_count: usize,
}

/// 域名无关的只读历史树快照。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryTreeSnapshot {
    /// 可选作用域/数据源标识（如 `"workspace.topology"`），零下游业务枚举耦合。
    pub domain_id: Option<String>,
    /// 顶层历史节点集合（按展示顺序排列）。
    pub roots: Vec<HistoryNodeProjection>,
    /// 当前激活节点标识。
    pub active_id: Option<HistoryNodeId>,
    /// 可撤销条目计数。
    pub undo_count: usize,
    /// 可重做条目计数。
    pub redo_count: usize,
    /// 数据集代际号（切换数据源、清空或整树重建时递增，用于抑制虚拟列表 Ghost 动画）。
    pub dataset_epoch: u64,
}

impl HistoryTreeSnapshot {
    /// 构造空历史树快照。
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// 以给定顶层节点构造历史树快照。
    #[must_use]
    pub fn new(roots: Vec<HistoryNodeProjection>) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    /// 设置可选数据源域标识。
    #[must_use]
    pub fn with_domain_id(mut self, domain_id: impl Into<String>) -> Self {
        self.domain_id = Some(domain_id.into());
        self
    }

    /// 设置当前激活节点标识。
    #[must_use]
    pub fn with_active_id(mut self, active_id: Option<HistoryNodeId>) -> Self {
        self.active_id = active_id;
        self
    }

    /// 设置撤销/重做计数。
    #[must_use]
    pub const fn with_counts(mut self, undo_count: usize, redo_count: usize) -> Self {
        self.undo_count = undo_count;
        self.redo_count = redo_count;
        self
    }

    /// 设置数据集代际号。
    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    /// 判断快照是否不包含任何节点。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// 递归统计整棵历史树的节点总数（不受折叠状态影响）。
    #[must_use]
    pub fn total_count(&self) -> usize {
        self.roots
            .iter()
            .map(HistoryNodeProjection::total_node_count)
            .sum()
    }

    /// 判断当前是否允许执行撤销。
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo_count > 0
    }

    /// 判断当前是否允许执行重做。
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        self.redo_count > 0
    }

    /// 收集树内全部包含子节点的可折叠组节点标识。
    #[must_use]
    pub fn collect_group_ids(&self) -> BTreeSet<HistoryNodeId> {
        let mut out = BTreeSet::new();
        for root in &self.roots {
            root.collect_group_ids(&mut out);
        }
        out
    }

    /// 零分配单趟汇总分组展开状态：返回 `(has_groups, all_expanded, all_collapsed)`。
    #[must_use]
    pub(crate) fn group_expansion_summary(
        &self,
        expanded_ids: &BTreeSet<HistoryNodeId>,
    ) -> (bool, bool, bool) {
        let mut has_groups = false;
        let mut all_expanded = true;
        let mut all_collapsed = true;
        for root in &self.roots {
            root.accumulate_group_summary(
                expanded_ids,
                &mut has_groups,
                &mut all_expanded,
                &mut all_collapsed,
            );
        }
        (has_groups, has_groups && all_expanded, all_collapsed)
    }

    /// 零分配定位目标节点在当前展开态下的可见行索引。
    #[must_use]
    pub(crate) fn visible_index_of(
        &self,
        target: &HistoryNodeId,
        expanded_ids: &BTreeSet<HistoryNodeId>,
    ) -> Option<usize> {
        let mut cursor = 0usize;
        for root in &self.roots {
            if let Some(found) = root.find_visible_index(target, expanded_ids, &mut cursor) {
                return Some(found);
            }
        }
        None
    }

    /// 根据当前展开集合展平全部可见行，供虚拟滚动窗口直接切片。
    #[must_use]
    pub fn flatten_visible(&self, expanded_ids: &BTreeSet<HistoryNodeId>) -> Vec<HistoryFlatRow> {
        let mut rows = Vec::with_capacity(self.roots.len());
        for root in &self.roots {
            root.flatten_into(0, expanded_ids, &mut rows);
        }
        rows
    }
}
