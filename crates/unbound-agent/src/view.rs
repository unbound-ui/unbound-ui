//! Agent 看到的界面：语义树的只读投影。

use std::ops::ControlFlow;

use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::{A11yNode, Semantics};
use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};

use crate::query::NodeQuery;

/// 单个语义节点的快照。
///
/// 这是 Agent 实际消费的数据形状：纯值、可序列化、不含引擎内部类型。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    /// 节点标识。
    pub id: u64,
    /// 语义角色（`Button`、`ComboBox`、`Label` …）。
    pub role: String,
    /// 可读名称。
    pub label: String,
    /// 补充说明。
    pub description: String,
    /// 当前值。
    pub value: String,
    /// 屏幕矩形 `[左, 上, 右, 下]`。
    pub bounds: [f32; 4],
    /// 是否禁用。
    pub disabled: bool,
    /// 是否选中。
    pub selected: bool,
    /// 展开态。
    pub expanded: Option<bool>,
    /// 是否可聚焦。
    pub focusable: bool,
    /// 层级。
    pub level: u32,
    /// 可用动作名。
    pub actions: Vec<String>,
    /// 语义路径（自根节点起）。
    pub path: String,
    /// 直接子节点标识。
    pub children: Vec<u64>,
}

/// 语义树快照。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSnapshot {
    /// 根节点标识。
    pub root: u64,
    /// 节点列表，按视觉顺序（深度优先前序）。
    pub nodes: Vec<NodeSnapshot>,
}

impl TreeSnapshot {
    /// 按标识查找节点。
    #[must_use]
    pub fn node(&self, id: u64) -> Option<&NodeSnapshot> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// 节点总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// Agent 看到的界面。
///
/// 它是语义树与命中区域的**只读投影**，不持有所有权，也不做任何转换——
/// 看到的就是屏幕阅读器看到的那棵树。
pub struct AgentView<'a> {
    semantics: &'a Semantics,
    regions: &'a [HitRegion],
    focus: u64,
    viewport: Vec2,
}

impl<'a> AgentView<'a> {
    /// 构造视图。
    #[must_use]
    pub fn new(
        semantics: &'a Semantics,
        regions: &'a [HitRegion],
        focus: u64,
        viewport: Vec2,
    ) -> Self {
        Self {
            semantics,
            regions,
            focus,
            viewport,
        }
    }

    /// 底层语义树。
    #[must_use]
    pub fn semantics(&self) -> &'a Semantics {
        self.semantics
    }

    /// 命中区域。
    #[must_use]
    pub fn regions(&self) -> &'a [HitRegion] {
        self.regions
    }

    /// 当前焦点节点。
    #[must_use]
    pub fn focus(&self) -> u64 {
        self.focus
    }

    /// 视口尺寸（逻辑像素）。
    #[must_use]
    pub fn viewport(&self) -> Vec2 {
        self.viewport
    }

    /// 节点详情。
    #[must_use]
    pub fn node(&self, id: u64) -> Option<&'a A11yNode> {
        self.semantics.get(id)
    }

    /// 节点的语义路径（`Window "…"/Group "…"/Button "…"`）。
    #[must_use]
    pub fn path(&self, id: u64) -> String {
        self.semantics.path(id)
    }

    /// 节点的屏幕矩形。
    #[must_use]
    pub fn bounds(&self, id: u64) -> Option<Rect> {
        self.semantics.get(id).map(|node| node.bounds)
    }

    /// 节点中心点。
    ///
    /// 这是**唯一**允许出现坐标的地方：坐标由节点矩形算出，用于注入合成事件。
    /// 对外接口一律以节点标识寻址。
    #[must_use]
    pub fn center(&self, id: u64) -> Option<Vec2> {
        self.bounds(id).map(|rect| rect.center())
    }

    /// 流式深度优先前序遍历（带已访问集合防环），支持提前短路退出。
    ///
    /// - `require_node == true` 时仅访问在 `semantics` 中真实存在的节点；
    /// - `require_node == false` 时与 [`Self::tree_order`] 保持一致，即使节点表缺失也会产出节点 ID。
    fn visit_preorder<F>(&self, root: u64, require_node: bool, mut visit: F)
    where
        F: FnMut(u64, Option<&'a A11yNode>) -> ControlFlow<()>,
    {
        let mut seen = FxHashSet::default();
        let mut stack = vec![root];
        while let Some(current) = stack.pop() {
            let node = self.semantics.get(current);
            if require_node && node.is_none() {
                continue;
            }
            if !seen.insert(current) {
                // 已访问过：说明出现环，停止深入。
                continue;
            }
            if visit(current, node).is_break() {
                return;
            }
            let children = self.semantics.children_of(current);
            // 逆序压栈，保证弹出顺序与子节点顺序一致。
            for child in children.iter().rev() {
                stack.push(*child);
            }
        }
    }

    /// 将查询中的空间锚点前置解析一次；锚点缺失返回 `Err(())` 以便调用方直接返回空集。
    fn resolve_relative_anchor(
        &self,
        query: &NodeQuery,
    ) -> Result<Option<(Rect, crate::query::SpatialRelation)>, ()> {
        match query.relative_to {
            Some((anchor, relation)) => {
                let anchor_node = self.semantics.get(anchor).ok_or(())?;
                Ok(Some((anchor_node.bounds, relation)))
            }
            None => Ok(None),
        }
    }

    /// 流式遍历所有满足 `query` 的节点，支持提前短路退出且避免构造全量候选 `Vec`。
    fn visit_matches<F>(&self, query: &NodeQuery, mut on_match: F)
    where
        F: FnMut(u64) -> ControlFlow<()>,
    {
        let Ok(relative) = self.resolve_relative_anchor(query) else {
            return;
        };
        let start = query.within.unwrap_or_else(|| self.semantics.root());
        self.visit_preorder(start, true, |id, node| {
            let Some(node) = node else {
                return ControlFlow::Continue(());
            };
            if !query.matches(node, id == self.focus) {
                return ControlFlow::Continue(());
            }
            if let Some((anchor_bounds, relation)) = relative {
                if !relation.holds(anchor_bounds, node.bounds) {
                    return ControlFlow::Continue(());
                }
            }
            on_match(id)
        });
    }

    /// 按视觉顺序（深度优先前序）列出全部节点标识。
    ///
    /// 遍历带**已访问集合**：语义树若因外部数据错乱而成环，输出长度依然有界。
    /// 这条保证是刻意保留的最后一道防线——Agent 框架与宿主同进程，一次无界的
    /// 收集就足以把整机拖死。
    #[must_use]
    pub fn tree_order(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(self.semantics.len());
        self.visit_preorder(self.semantics.root(), false, |id, _| {
            out.push(id);
            ControlFlow::Continue(())
        });
        out
    }

    /// 按条件查找节点，返回**全部**匹配项。
    ///
    /// 返回全部匹配而非第一个，是刻意的设计：Agent 拿到候选列表与各自的
    /// 语义路径后自行消歧，比框架替它猜一个更可靠。
    #[must_use]
    pub fn query(&self, query: &NodeQuery) -> Vec<u64> {
        let mut out = if query.limit > 0 {
            Vec::with_capacity(query.limit.min(self.semantics.len()))
        } else {
            Vec::new()
        };
        self.visit_matches(query, |id| {
            out.push(id);
            if query.limit > 0 && out.len() >= query.limit {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        out
    }

    /// 查找唯一匹配的节点。
    ///
    /// 命中零个或多个都返回 `None`——歧义必须由调用方显式消解，
    /// 而不是让框架替它挑一个。
    #[must_use]
    pub fn find_unique(&self, query: &NodeQuery) -> Option<u64> {
        // 若显式设置 `limit == 1`，保持与原先 `self.query(query)` 相同的语义：
        // 至多收集 1 个即停止并返回该命中。
        let mut found = None;
        let mut ambiguous = false;
        self.visit_matches(query, |id| {
            if found.is_none() {
                found = Some(id);
                if query.limit == 1 {
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            } else {
                ambiguous = true;
                ControlFlow::Break(())
            }
        });
        if ambiguous { None } else { found }
    }

    /// 判断是否存在至少一个匹配 `query` 的节点（零结果集分配，首命中即短路）。
    pub(crate) fn exists(&self, query: &NodeQuery) -> bool {
        self.find_first(query).is_some()
    }

    /// Returns the first node matching `query` without allocating a result `Vec`.
    pub(crate) fn find_first(&self, query: &NodeQuery) -> Option<u64> {
        let mut hit = None;
        self.visit_matches(query, |id| {
            hit = Some(id);
            ControlFlow::Break(())
        });
        hit
    }

    /// Counts matching nodes (respecting `query.limit`) without allocating a result `Vec`.
    pub(crate) fn count_matches(&self, query: &NodeQuery) -> usize {
        self.count_and_first_match(query).0
    }

    /// Counts matching nodes and records the first matched ID without allocating a result `Vec`.
    pub(crate) fn count_and_first_match(&self, query: &NodeQuery) -> (usize, Option<u64>) {
        let mut count = 0usize;
        let mut first = None;
        self.visit_matches(query, |id| {
            if first.is_none() {
                first = Some(id);
            }
            count += 1;
            if query.limit > 0 && count >= query.limit {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        (count, first)
    }

    /// Visits every live node in visual preorder together with its child slice in a single pass.
    pub(crate) fn visit_semantics_entries<F>(&self, mut on_entry: F)
    where
        F: FnMut(u64, &'a A11yNode, &'a [u64]),
    {
        self.visit_preorder(self.semantics.root(), true, |id, node| {
            if let Some(node) = node {
                on_entry(id, node, self.semantics.children_of(id));
            }
            ControlFlow::Continue(())
        });
    }

    /// 统计 `label` 包含 `needle` 的节点总数（零临时字符串与 `Vec` 分配）。
    pub(crate) fn count_label_contains(&self, needle: &str) -> usize {
        let mut count = 0usize;
        self.visit_preorder(self.semantics.root(), true, |_, node| {
            if let Some(node) = node {
                if node.label.contains(needle) {
                    count += 1;
                }
            }
            ControlFlow::Continue(())
        });
        count
    }

    /// 导出整棵语义树快照。
    #[must_use]
    pub fn to_tree(&self) -> TreeSnapshot {
        self.snapshot(self.semantics.root())
    }

    /// 导出以 `id` 为根的子树快照。
    #[must_use]
    pub fn subtree(&self, id: u64) -> TreeSnapshot {
        self.snapshot(id)
    }

    /// 生成快照。
    ///
    /// 遍历带已访问集合，成环的语义树不会让快照无限膨胀；路径在 DFS 过程中
    /// 增量拼接并复用已格式化的角色名，深树（> 64 层）或父指针异常时自动回退至
    /// [`Semantics::path`] 以确保输出逐字节一致。
    fn snapshot(&self, root: u64) -> TreeSnapshot {
        const MAX_SEMANTIC_PATH_DEPTH: usize = 64;

        let estimated = if root == self.semantics.root() {
            self.semantics.len()
        } else {
            0
        };
        let mut nodes: Vec<NodeSnapshot> = Vec::with_capacity(estimated);
        let mut seen = FxHashSet::with_capacity_and_hasher(estimated, Default::default());
        struct SnapshotFrame {
            id: u64,
            parent: Option<(u64, usize)>,
            depth: usize,
        }
        let mut stack = vec![SnapshotFrame {
            id: root,
            parent: None,
            depth: 0,
        }];
        while let Some(SnapshotFrame {
            id: current,
            parent: parent_info,
            depth,
        }) = stack.pop()
        {
            let Some(node) = self.semantics.get(current) else {
                continue;
            };
            if !seen.insert(current) {
                continue;
            }
            let role = format!("{:?}", node.role);
            let (path, current_depth) = match parent_info {
                None => {
                    if self.semantics.parent_of(current).is_none() {
                        (format_path_segment(&role, &node.label), 1)
                    } else {
                        let mut d = 1usize;
                        let mut cursor = self.semantics.parent_of(current);
                        while let Some(pid) = cursor {
                            d += 1;
                            if d > MAX_SEMANTIC_PATH_DEPTH {
                                break;
                            }
                            cursor = self.semantics.parent_of(pid);
                        }
                        (self.semantics.path(current), d)
                    }
                }
                Some((parent_id, parent_idx)) => {
                    if depth <= MAX_SEMANTIC_PATH_DEPTH
                        && self.semantics.parent_of(current) == Some(parent_id)
                    {
                        let parent_path = &nodes[parent_idx].path;
                        (append_path_segment(parent_path, &role, &node.label), depth)
                    } else {
                        (self.semantics.path(current), depth)
                    }
                }
            };

            let children_slice = self.semantics.children_of(current);
            let current_idx = nodes.len();
            nodes.push(NodeSnapshot {
                id: current,
                role,
                label: node.label.clone(),
                description: node.description.clone(),
                value: node.value.clone(),
                bounds: [
                    node.bounds.min().x,
                    node.bounds.min().y,
                    node.bounds.max().x,
                    node.bounds.max().y,
                ],
                disabled: node.disabled,
                selected: node.selected,
                expanded: node.expanded,
                focusable: node.focusable,
                level: node.level,
                actions: node
                    .actions
                    .iter()
                    .map(|action| action.name().to_owned())
                    .collect(),
                path,
                children: children_slice.to_vec(),
            });
            let next_depth = current_depth.saturating_add(1);
            for child in children_slice.iter().rev() {
                stack.push(SnapshotFrame {
                    id: *child,
                    parent: Some((current, current_idx)),
                    depth: next_depth,
                });
            }
        }
        TreeSnapshot { root, nodes }
    }

    /// 列出树中所有文本内容。
    ///
    /// Agent 常需要「界面上都写了什么」这一整体印象——逐个节点翻找既慢又容易
    /// 漏掉嵌套在容器里的说明文字。
    ///
    /// 节点的**名称与当前值都会列出**：只给其一，Agent 就得靠猜。例如读数类
    /// 数据的名称是「显存读数」、值是「12.4 GB」，两者都是界面上真实存在的信息。
    #[must_use]
    pub fn all_text(&self) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        self.visit_preorder(self.semantics.root(), true, |id, node| {
            if let Some(node) = node {
                if !node.label.is_empty() {
                    out.push((id, node.label.clone()));
                }
                if !node.value.is_empty() && node.value != node.label {
                    out.push((id, node.value.clone()));
                }
            }
            ControlFlow::Continue(())
        });
        out
    }

    /// 判断某个角色是否出现在树中。
    #[must_use]
    pub fn has_role(&self, role: Role) -> bool {
        let mut found = false;
        self.visit_preorder(self.semantics.root(), true, |_, node| {
            if let Some(node) = node {
                if node.role == role {
                    found = true;
                    return ControlFlow::Break(());
                }
            }
            ControlFlow::Continue(())
        });
        found
    }
}

fn format_path_segment(role: &str, label: &str) -> String {
    if label.is_empty() {
        role.to_owned()
    } else {
        let mut out = String::with_capacity(role.len() + label.len() + 3);
        out.push_str(role);
        out.push_str(" \"");
        out.push_str(label);
        out.push('"');
        out
    }
}

fn append_path_segment(parent_path: &str, role: &str, label: &str) -> String {
    let extra = if label.is_empty() {
        1 + role.len()
    } else {
        1 + role.len() + 3 + label.len()
    };
    let mut out = String::with_capacity(parent_path.len() + extra);
    out.push_str(parent_path);
    out.push('/');
    out.push_str(role);
    if !label.is_empty() {
        out.push_str(" \"");
        out.push_str(label);
        out.push('"');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::SpatialRelation;

    fn make_node(role: Role, label: &str, value: &str, bounds: Rect) -> A11yNode {
        A11yNode {
            role,
            label: label.to_owned(),
            value: value.to_owned(),
            bounds,
            ..A11yNode::default()
        }
    }

    #[test]
    fn empty_tree_and_missing_anchors_behave_safely() {
        let sem = Semantics::new(1);
        let view = AgentView::new(&sem, &[], 0, Vec2::new(800.0, 600.0));

        assert!(view.query(&NodeQuery::any()).is_empty());
        assert!(view.query(&NodeQuery::any().within(999)).is_empty());
        assert!(
            view.query(&NodeQuery::any().relative_to(999, SpatialRelation::RightOf))
                .is_empty()
        );
        assert_eq!(view.find_unique(&NodeQuery::any()), None);
        assert!(!view.has_role(Role::Button));
        assert!(!view.exists(&NodeQuery::any()));
        assert_eq!(view.count_label_contains("any"), 0);
        assert!(view.all_text().is_empty());
        assert!(view.to_tree().is_empty());
        assert!(view.subtree(999).is_empty());
    }

    #[test]
    fn deep_tree_snapshot_matches_semantics_path_byte_for_byte() {
        let mut sem = Semantics::new(1);
        sem.upsert(
            1,
            make_node(Role::Window, "Root", "", Rect::new(0.0, 0.0, 800.0, 600.0)),
        );
        // 构造超过 64 层的深树（72 层），覆盖增量路径拼接与 >64 层 `...` 截断回退路径。
        for depth in 2..=72u64 {
            let label = if depth % 3 == 0 {
                String::new()
            } else {
                format!("Node-{depth}")
            };
            sem.upsert(
                depth,
                make_node(
                    Role::Group,
                    &label,
                    "",
                    Rect::new(depth as f32, 0.0, 10.0, 10.0),
                ),
            );
            sem.set_children(depth - 1, &[depth]);
        }

        let view = AgentView::new(&sem, &[], 72, Vec2::new(800.0, 600.0));
        let tree = view.to_tree();
        assert_eq!(tree.len(), 72);
        for snap in &tree.nodes {
            assert_eq!(
                snap.path,
                sem.path(snap.id),
                "snapshot path diverged at depth {}",
                snap.id
            );
        }

        // 子树快照（从第 10 层起步）同样必须与 `Semantics::path` 逐字节一致。
        let sub = view.subtree(10);
        assert_eq!(sub.len(), 63);
        for snap in &sub.nodes {
            assert_eq!(
                snap.path,
                sem.path(snap.id),
                "subtree snapshot path diverged at depth {}",
                snap.id
            );
        }
    }

    #[test]
    fn streaming_query_limit_find_unique_and_has_role_short_circuit_accurately() {
        let mut sem = Semantics::new(1);
        sem.upsert(
            1,
            make_node(Role::Window, "App", "", Rect::new(0.0, 0.0, 400.0, 300.0)),
        );
        sem.upsert(
            2,
            make_node(Role::Button, "Save", "", Rect::new(10.0, 10.0, 80.0, 30.0)),
        );
        sem.upsert(
            3,
            make_node(
                Role::Button,
                "Save As",
                "",
                Rect::new(110.0, 10.0, 80.0, 30.0),
            ),
        );
        sem.upsert(
            4,
            make_node(
                Role::Label,
                "Status",
                "Ready",
                Rect::new(10.0, 60.0, 120.0, 20.0),
            ),
        );
        sem.set_children(1, &[2, 3, 4]);

        let view = AgentView::new(&sem, &[], 2, Vec2::new(400.0, 300.0));

        assert_eq!(
            view.query(&NodeQuery::any().role(Role::Button).limit(1)),
            vec![2]
        );
        assert_eq!(view.query(&NodeQuery::any().role(Role::Button)), vec![2, 3]);
        assert_eq!(view.find_unique(&NodeQuery::any().role(Role::Button)), None);
        assert_eq!(
            view.find_unique(&NodeQuery::any().role(Role::Button).limit(1)),
            Some(2)
        );
        assert_eq!(
            view.find_unique(&NodeQuery::any().role(Role::Button).name("Save")),
            Some(2)
        );
        assert!(view.has_role(Role::Label));
        assert!(!view.has_role(Role::Slider));
        assert!(view.exists(&NodeQuery::any().role(Role::Button)));
        assert_eq!(view.count_label_contains("Save"), 2);
        assert_eq!(
            view.query(&NodeQuery::any().relative_to(2, SpatialRelation::RightOf)),
            vec![3]
        );
        assert!(
            view.query(&NodeQuery::any().relative_to(999, SpatialRelation::RightOf))
                .is_empty()
        );
    }
}
