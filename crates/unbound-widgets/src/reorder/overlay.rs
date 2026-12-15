//! 双层纯数据布局覆盖层模型与原地编排原语。
//!
//! - [`ReorderLayoutOverlay`]：面向层级/分组控件（`NavigationView`、`unbound-settings` 侧边栏等）；
//! - [`LinearOrderOverlay`]：面向轻量一维控件（`ColumnHeaderBar`、`ListBox`、`Toolbar`）；
//! - [`PersistedReorderLayout`]：供 `PersistedUiStateSnapshot::reorder_layouts` 统一承载的强类型持久化联合体。

use serde::{Deserialize, Serialize};

use super::drag::{DropPlacement, LinearDropPosition, ReorderDropTarget, ReorderMoveDirection};
use super::keys::UserNodeIdAllocator;
use super::reconcile::sanitize_title;

/// 用户自定义分组的视觉与交互形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserGroupKind {
    /// 纯文本不可折叠分区标题头。
    SectionHeader,
    /// 可折叠分组（“新建分组”的默认形态，支持展开/收起与拖入拖出）。
    #[default]
    Collapsible,
}

/// 层级排序覆盖层中的单个节点。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReorderNode {
    /// 指向业务条目的稳定键引用。
    ItemRef(String),
    /// 用户自定义分隔线（键位于 `user_sep:{n}` 命名空间）。
    UserSeparator {
        /// 单调递增的用户分隔线稳定键。
        id: String,
    },
    /// 用户自定义分组（键位于 `user_grp:{n}` 命名空间）。
    UserGroup {
        /// 单调递增的用户分组稳定键。
        id: String,
        /// 分组显示标题。
        title: String,
        /// 分组形态（纯文本分区头或可折叠分组）。
        #[serde(default)]
        kind: UserGroupKind,
        /// 是否处于折叠态（仅 `Collapsible` 有效）。
        #[serde(default)]
        collapsed: bool,
        /// 组内有序子节点列表。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<ReorderNode>,
    },
}

impl ReorderNode {
    /// 返回当前节点的稳定键。
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::ItemRef(id) | Self::UserSeparator { id } | Self::UserGroup { id, .. } => id,
        }
    }

    /// 判断节点是否为业务条目引用。
    #[must_use]
    pub const fn is_item(&self) -> bool {
        matches!(self, Self::ItemRef(_))
    }

    /// 判断节点是否为用户自定义分隔线。
    #[must_use]
    pub const fn is_user_separator(&self) -> bool {
        matches!(self, Self::UserSeparator { .. })
    }

    /// 判断节点是否为用户自定义分组。
    #[must_use]
    pub const fn is_user_group(&self) -> bool {
        matches!(self, Self::UserGroup { .. })
    }

    /// 计算以当前节点为根的子树中包含的最大用户分组嵌套深度。
    ///
    /// - 业务项与用户分隔线深度为 `0`；
    /// - 叶子用户分组深度为 `1`；
    /// - 含子分组的用户分组深度为 `1 + max(child_depth)`。
    #[must_use]
    pub fn max_group_depth(&self) -> usize {
        match self {
            Self::ItemRef(_) | Self::UserSeparator { .. } => 0,
            Self::UserGroup { children, .. } => {
                let child_max = children
                    .iter()
                    .map(Self::max_group_depth)
                    .max()
                    .unwrap_or(0);
                1usize.saturating_add(child_max)
            }
        }
    }
}

/// 面向层级/分组控件的纯数据布局覆盖层。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorderLayoutOverlay {
    /// 顶层有序节点列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ReorderNode>,
}

impl ReorderLayoutOverlay {
    /// 创建空覆盖层。
    #[must_use]
    pub const fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// 基于一组业务条目 ID 构造初始平铺覆盖层。
    #[must_use]
    pub fn from_item_ids<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            nodes: ids
                .into_iter()
                .map(|id| ReorderNode::ItemRef(id.into()))
                .collect(),
        }
    }

    /// 判断覆盖层是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// 扫描现有节点构建与当前覆盖层无冲突的单调 ID 分配器。
    #[must_use]
    pub fn id_allocator(&self) -> UserNodeIdAllocator {
        let mut alloc = UserNodeIdAllocator::new();
        observe_nodes(&self.nodes, &mut alloc);
        alloc
    }

    /// 分配下一个不会与现有节点冲突的用户分隔线 ID。
    #[must_use]
    pub fn next_user_separator_id(&self) -> String {
        let mut alloc = self.id_allocator();
        alloc.alloc_separator_id()
    }

    /// 分配下一个不会与现有节点冲突的用户分组 ID。
    #[must_use]
    pub fn next_user_group_id(&self) -> String {
        let mut alloc = self.id_allocator();
        alloc.alloc_group_id()
    }

    /// 在顶层末尾追加一条用户分隔线并返回其稳定键。
    pub fn append_separator(&mut self) -> String {
        let id = self.next_user_separator_id();
        self.nodes
            .push(ReorderNode::UserSeparator { id: id.clone() });
        id
    }

    /// 在目标节点之前或之后插入一条用户分隔线；未找到目标时返回 `None`。
    pub fn insert_separator_adjacent(&mut self, target_id: &str, after: bool) -> Option<String> {
        let sep_id = self.next_user_separator_id();
        let node = ReorderNode::UserSeparator { id: sep_id.clone() };
        if insert_adjacent_in_slice(&mut self.nodes, target_id, node, after) {
            Some(sep_id)
        } else {
            None
        }
    }

    /// 删除指定稳定键的用户分隔线，返回是否实际删除。
    pub fn remove_user_separator(&mut self, sep_id: &str) -> bool {
        remove_node_matching(
            &mut self.nodes,
            |n| matches!(n, ReorderNode::UserSeparator { id } if id == sep_id),
        )
        .is_some()
    }

    /// 新建用户分组（默认 `Collapsible`）。
    ///
    /// - 若传入 `initial_item_id` 且该条目位于覆盖层中：在满足 `max_group_depth` 的前提下，
    ///   将其原地包裹进新建分组；若所在层级已达深度上限则拒绝创建并返回 `None`；
    /// - 若 `initial_item_id` 为 `None`：在顶层末尾创建空分组（需 `max_group_depth >= 1`）。
    pub fn create_group(
        &mut self,
        title: &str,
        fallback_title: &str,
        kind: UserGroupKind,
        initial_item_id: Option<&str>,
        max_group_depth: usize,
    ) -> Option<String> {
        if max_group_depth == 0 {
            return None;
        }
        let clean_title = sanitize_title(title, fallback_title);
        let group_id = self.next_user_group_id();

        if let Some(item_id) = initial_item_id {
            if let Some(depth) = find_node_container_depth(&self.nodes, item_id, 0) {
                if depth >= max_group_depth {
                    return None;
                }
                let group = ReorderNode::UserGroup {
                    id: group_id.clone(),
                    title: clean_title,
                    kind,
                    collapsed: false,
                    children: vec![ReorderNode::ItemRef(item_id.to_owned())],
                };
                if replace_item_with_node(&mut self.nodes, item_id, group) {
                    return Some(group_id);
                }
                return None;
            }
            // 目标业务项尚未落入覆盖层时，直接在顶层创建并纳入该业务项。
            self.nodes.push(ReorderNode::UserGroup {
                id: group_id.clone(),
                title: clean_title,
                kind,
                collapsed: false,
                children: vec![ReorderNode::ItemRef(item_id.to_owned())],
            });
            return Some(group_id);
        }

        self.nodes.push(ReorderNode::UserGroup {
            id: group_id.clone(),
            title: clean_title,
            kind,
            collapsed: false,
            children: Vec::new(),
        });
        Some(group_id)
    }

    /// 重命名指定用户分组（自动清洗控制字符并在空白时回退 `fallback_title`）。
    pub fn rename_group(&mut self, group_id: &str, new_title: &str, fallback_title: &str) -> bool {
        let clean = sanitize_title(new_title, fallback_title);
        if let Some(ReorderNode::UserGroup { title, .. }) =
            find_group_mut(&mut self.nodes, group_id)
        {
            *title = clean;
            true
        } else {
            false
        }
    }

    /// 设置指定可折叠分组的折叠态。
    pub fn set_group_collapsed(&mut self, group_id: &str, collapsed: bool) -> bool {
        if let Some(ReorderNode::UserGroup {
            kind,
            collapsed: slot,
            ..
        }) = find_group_mut(&mut self.nodes, group_id)
        {
            if *kind != UserGroupKind::Collapsible {
                return false;
            }
            *slot = collapsed;
            true
        } else {
            false
        }
    }

    /// 切换指定可折叠分组的折叠态，返回切换后的新值。
    pub fn toggle_group_collapsed(&mut self, group_id: &str) -> Option<bool> {
        if let Some(ReorderNode::UserGroup {
            kind, collapsed, ..
        }) = find_group_mut(&mut self.nodes, group_id)
        {
            if *kind != UserGroupKind::Collapsible {
                return None;
            }
            *collapsed = !*collapsed;
            Some(*collapsed)
        } else {
            None
        }
    }

    /// 解散指定用户分组，将其所有子节点按原序安全退回父级原位，绝不丢失业务项。
    pub fn ungroup(&mut self, group_id: &str) -> bool {
        ungroup_in_slice(&mut self.nodes, group_id)
    }

    /// 将指定节点从其直接所属的用户分组移出至该分组紧后方的父级位置。
    pub fn move_item_out_of_group(&mut self, item_id: &str) -> bool {
        move_out_of_group_in_slice(&mut self.nodes, item_id)
    }

    /// 查找指定节点所属直接父分组的稳定键；若位于顶层或不存在则返回 `None`。
    #[must_use]
    pub fn find_parent_group_id(&self, node_id: &str) -> Option<&str> {
        find_parent_group_in_slice(&self.nodes, node_id, None)
    }

    /// 判断覆盖层中是否存在指定稳定键的用户分组。
    #[must_use]
    pub fn contains_group(&self, group_id: &str) -> bool {
        contains_group_in_slice(&self.nodes, group_id)
    }

    /// 按拖拽落点移动节点，自动拦截自投放、环形引用与超限嵌套。
    pub fn move_node(
        &mut self,
        source_id: &str,
        target: &ReorderDropTarget,
        max_group_depth: usize,
    ) -> bool {
        if source_id == target.target_id {
            return false;
        }
        let Some(source_ref) = find_node_ref(&self.nodes, source_id) else {
            return false;
        };
        // 严禁将分组拖入其自身后代中（零环形引用不变量）。
        if subtree_contains_id(source_ref, &target.target_id) {
            return false;
        }
        let source_depth = source_ref.max_group_depth();

        let Some(target_container_depth) =
            find_node_container_depth(&self.nodes, &target.target_id, 0)
        else {
            return false;
        };

        let destination_depth = match target.placement {
            DropPlacement::Before | DropPlacement::After => target_container_depth,
            DropPlacement::IntoGroup => {
                if !matches!(
                    find_node_ref(&self.nodes, &target.target_id),
                    Some(ReorderNode::UserGroup { .. })
                ) {
                    return false;
                }
                target_container_depth.saturating_add(1)
            }
        };

        if destination_depth.saturating_add(source_depth) > max_group_depth {
            return false;
        }

        let Some(extracted) = remove_node_matching(&mut self.nodes, |n| n.id() == source_id) else {
            return false;
        };

        match target.placement {
            DropPlacement::Before => {
                insert_adjacent_in_slice(&mut self.nodes, &target.target_id, extracted, false)
            }
            DropPlacement::After => {
                insert_adjacent_in_slice(&mut self.nodes, &target.target_id, extracted, true)
            }
            DropPlacement::IntoGroup => {
                if let Some(ReorderNode::UserGroup { children, .. }) =
                    find_group_mut(&mut self.nodes, &target.target_id)
                {
                    children.push(extracted);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// 沿同级容器执行一次键盘原子重排（`Up` / `Down` / `Top` / `Bottom`），返回位置是否实际变化。
    pub fn reorder_step(&mut self, node_id: &str, direction: ReorderMoveDirection) -> bool {
        reorder_step_in_slice(&mut self.nodes, node_id, direction)
    }
}

/// 一维排序覆盖层中的单个节点。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinearOrderNode {
    /// 指向业务条目的稳定键引用。
    ItemRef(String),
    /// 可选用户自定义分隔线（键位于 `user_sep:{n}` 命名空间，供 `Toolbar` 等一维容器使用）。
    UserSeparator {
        /// 单调递增的用户分隔线稳定键。
        id: String,
    },
}

impl LinearOrderNode {
    /// 返回当前节点的稳定键。
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::ItemRef(id) | Self::UserSeparator { id } => id,
        }
    }
}

/// 面向一维控件（`ColumnHeaderBar`、`ListBox`、`Toolbar`）的轻量布局覆盖层。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearOrderOverlay {
    /// 一维有序节点列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<LinearOrderNode>,
}

impl LinearOrderOverlay {
    /// 创建空一维覆盖层。
    #[must_use]
    pub const fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// 基于一组业务条目 ID 构造初始一维覆盖层。
    #[must_use]
    pub fn from_item_ids<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            nodes: ids
                .into_iter()
                .map(|id| LinearOrderNode::ItemRef(id.into()))
                .collect(),
        }
    }

    /// 判断覆盖层是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// 分配下一个不会与现有节点冲突的用户分隔线 ID。
    #[must_use]
    pub fn next_user_separator_id(&self) -> String {
        let mut alloc = UserNodeIdAllocator::new();
        for node in &self.nodes {
            alloc.observe_id(node.id());
        }
        alloc.alloc_separator_id()
    }

    /// 在末尾追加一条用户分隔线并返回其稳定键。
    pub fn append_separator(&mut self) -> String {
        let id = self.next_user_separator_id();
        self.nodes
            .push(LinearOrderNode::UserSeparator { id: id.clone() });
        id
    }

    /// 在目标节点之前或之后插入一条用户分隔线；未找到目标时返回 `None`。
    pub fn insert_separator_adjacent(&mut self, target_id: &str, after: bool) -> Option<String> {
        let idx = self.nodes.iter().position(|n| n.id() == target_id)?;
        let sep_id = self.next_user_separator_id();
        let insert_at = if after { idx.saturating_add(1) } else { idx };
        self.nodes.insert(
            insert_at,
            LinearOrderNode::UserSeparator { id: sep_id.clone() },
        );
        Some(sep_id)
    }

    /// 删除指定稳定键的用户分隔线，返回是否实际删除。
    pub fn remove_user_separator(&mut self, sep_id: &str) -> bool {
        if let Some(idx) = self
            .nodes
            .iter()
            .position(|n| matches!(n, LinearOrderNode::UserSeparator { id } if id == sep_id))
        {
            self.nodes.remove(idx);
            true
        } else {
            false
        }
    }

    /// 将 `source_id` 移动至 `target_id` 之前或之后，返回是否实际移动。
    pub fn move_node(
        &mut self,
        source_id: &str,
        target_id: &str,
        position: LinearDropPosition,
    ) -> bool {
        if source_id == target_id {
            return false;
        }
        let Some(src_idx) = self.nodes.iter().position(|n| n.id() == source_id) else {
            return false;
        };
        if !self.nodes.iter().any(|n| n.id() == target_id) {
            return false;
        }
        let node = self.nodes.remove(src_idx);
        let Some(target_idx) = self.nodes.iter().position(|n| n.id() == target_id) else {
            self.nodes.insert(src_idx, node);
            return false;
        };
        let insert_at = match position {
            LinearDropPosition::Before => target_idx,
            LinearDropPosition::After => target_idx.saturating_add(1),
        };
        self.nodes.insert(insert_at, node);
        true
    }

    /// 沿一维列表执行一次键盘原子重排，返回位置是否实际变化。
    pub fn reorder_step(&mut self, node_id: &str, direction: ReorderMoveDirection) -> bool {
        let Some(idx) = self.nodes.iter().position(|n| n.id() == node_id) else {
            return false;
        };
        let len = self.nodes.len();
        let new_idx = compute_step_target_index(idx, len, direction);
        if new_idx == idx {
            return false;
        }
        let node = self.nodes.remove(idx);
        self.nodes.insert(new_idx, node);
        true
    }
}

/// 统一承载在 `PersistedUiStateSnapshot::reorder_layouts` 中的强类型排序布局载荷。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedReorderLayout {
    /// 层级/分组布局覆盖层（`NavigationView`、`Settings` 侧边栏等）。
    Hierarchical(ReorderLayoutOverlay),
    /// 一维布局覆盖层（`ColumnHeaderBar`、`ListBox`、`Toolbar` 等）。
    Linear(LinearOrderOverlay),
}

impl PersistedReorderLayout {
    /// 判断持久化布局载荷是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Hierarchical(overlay) => overlay.is_empty(),
            Self::Linear(overlay) => overlay.is_empty(),
        }
    }
}

fn observe_nodes(nodes: &[ReorderNode], alloc: &mut UserNodeIdAllocator) {
    for node in nodes {
        alloc.observe_id(node.id());
        if let ReorderNode::UserGroup { children, .. } = node {
            observe_nodes(children, alloc);
        }
    }
}

fn insert_adjacent_in_slice(
    nodes: &mut Vec<ReorderNode>,
    target_id: &str,
    new_node: ReorderNode,
    after: bool,
) -> bool {
    if let Some(idx) = nodes.iter().position(|n| n.id() == target_id) {
        let insert_at = if after { idx.saturating_add(1) } else { idx };
        nodes.insert(insert_at, new_node);
        return true;
    }
    for node in nodes.iter_mut() {
        if let ReorderNode::UserGroup { children, .. } = node
            && find_node_ref(children, target_id).is_some()
        {
            return insert_adjacent_in_slice(children, target_id, new_node, after);
        }
    }
    false
}

fn remove_node_matching<F>(nodes: &mut Vec<ReorderNode>, pred: F) -> Option<ReorderNode>
where
    F: Fn(&ReorderNode) -> bool + Copy,
{
    if let Some(idx) = nodes.iter().position(pred) {
        return Some(nodes.remove(idx));
    }
    for node in nodes.iter_mut() {
        if let ReorderNode::UserGroup { children, .. } = node
            && let Some(found) = remove_node_matching(children, pred)
        {
            return Some(found);
        }
    }
    None
}

fn find_node_ref<'a>(nodes: &'a [ReorderNode], target_id: &str) -> Option<&'a ReorderNode> {
    for node in nodes {
        if node.id() == target_id {
            return Some(node);
        }
        if let ReorderNode::UserGroup { children, .. } = node
            && let Some(found) = find_node_ref(children, target_id)
        {
            return Some(found);
        }
    }
    None
}

fn find_group_mut<'a>(nodes: &'a mut [ReorderNode], group_id: &str) -> Option<&'a mut ReorderNode> {
    for node in nodes {
        if let ReorderNode::UserGroup { id, .. } = node
            && id == group_id
        {
            return Some(node);
        }
        if let ReorderNode::UserGroup { children, .. } = node
            && let Some(found) = find_group_mut(children, group_id)
        {
            return Some(found);
        }
    }
    None
}

fn contains_group_in_slice(nodes: &[ReorderNode], group_id: &str) -> bool {
    for node in nodes {
        if let ReorderNode::UserGroup { id, children, .. } = node {
            if id == group_id || contains_group_in_slice(children, group_id) {
                return true;
            }
        }
    }
    false
}

fn find_node_container_depth(
    nodes: &[ReorderNode],
    target_id: &str,
    current_depth: usize,
) -> Option<usize> {
    for node in nodes {
        if node.id() == target_id {
            return Some(current_depth);
        }
        if let ReorderNode::UserGroup { children, .. } = node
            && let Some(depth) =
                find_node_container_depth(children, target_id, current_depth.saturating_add(1))
        {
            return Some(depth);
        }
    }
    None
}

fn subtree_contains_id(node: &ReorderNode, target_id: &str) -> bool {
    if node.id() == target_id {
        return true;
    }
    if let ReorderNode::UserGroup { children, .. } = node {
        return children
            .iter()
            .any(|child| subtree_contains_id(child, target_id));
    }
    false
}

fn replace_item_with_node(
    nodes: &mut [ReorderNode],
    item_id: &str,
    replacement: ReorderNode,
) -> bool {
    for node in nodes.iter_mut() {
        if matches!(node, ReorderNode::ItemRef(id) if id == item_id) {
            *node = replacement;
            return true;
        }
        if let ReorderNode::UserGroup { children, .. } = node
            && find_node_ref(children, item_id).is_some()
        {
            return replace_item_with_node(children, item_id, replacement);
        }
    }
    false
}

fn ungroup_in_slice(nodes: &mut Vec<ReorderNode>, group_id: &str) -> bool {
    if let Some(idx) = nodes
        .iter()
        .position(|n| matches!(n, ReorderNode::UserGroup { id, .. } if id == group_id))
    {
        let removed = nodes.remove(idx);
        if let ReorderNode::UserGroup { children, .. } = removed {
            nodes.splice(idx..idx, children);
        }
        return true;
    }
    for node in nodes.iter_mut() {
        if let ReorderNode::UserGroup { children, .. } = node
            && ungroup_in_slice(children, group_id)
        {
            return true;
        }
    }
    false
}

fn move_out_of_group_in_slice(nodes: &mut Vec<ReorderNode>, item_id: &str) -> bool {
    for idx in 0..nodes.len() {
        if let Some(ReorderNode::UserGroup { children, .. }) = nodes.get_mut(idx) {
            if let Some(child_idx) = children.iter().position(|c| c.id() == item_id) {
                let extracted = children.remove(child_idx);
                nodes.insert(idx.saturating_add(1), extracted);
                return true;
            }
            if move_out_of_group_in_slice(children, item_id) {
                return true;
            }
        }
    }
    false
}

fn find_parent_group_in_slice<'a>(
    nodes: &'a [ReorderNode],
    node_id: &str,
    current_group: Option<&'a str>,
) -> Option<&'a str> {
    for node in nodes {
        if node.id() == node_id {
            return current_group;
        }
        if let ReorderNode::UserGroup { id, children, .. } = node
            && let Some(found) = find_parent_group_in_slice(children, node_id, Some(id.as_str()))
        {
            return Some(found);
        }
    }
    None
}

fn reorder_step_in_slice(
    nodes: &mut Vec<ReorderNode>,
    node_id: &str,
    direction: ReorderMoveDirection,
) -> bool {
    if let Some(idx) = nodes.iter().position(|n| n.id() == node_id) {
        let new_idx = compute_step_target_index(idx, nodes.len(), direction);
        if new_idx == idx {
            return false;
        }
        let node = nodes.remove(idx);
        nodes.insert(new_idx, node);
        return true;
    }
    for node in nodes.iter_mut() {
        if let ReorderNode::UserGroup { children, .. } = node
            && reorder_step_in_slice(children, node_id, direction)
        {
            return true;
        }
    }
    false
}

const fn compute_step_target_index(
    idx: usize,
    len: usize,
    direction: ReorderMoveDirection,
) -> usize {
    if len <= 1 {
        return idx;
    }
    match direction {
        ReorderMoveDirection::Up => idx.saturating_sub(1),
        ReorderMoveDirection::Down => {
            let last = len.saturating_sub(1);
            if idx < last { idx + 1 } else { last }
        }
        ReorderMoveDirection::Top => 0,
        ReorderMoveDirection::Bottom => len.saturating_sub(1),
    }
}
