use serde::{Deserialize, Serialize};

use super::drag::{DropPlacement, LinearDropPosition, ReorderDropTarget, ReorderMoveDirection};
use super::keys::UserNodeIdAllocator;
use super::reconcile::sanitize_title;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserGroupKind {
    SectionHeader,
    #[default]
    Collapsible,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReorderNode {
    ItemRef(String),
    UserSeparator {
        id: String,
    },
    UserGroup {
        id: String,
        title: String,
        #[serde(default)]
        kind: UserGroupKind,
        #[serde(default)]
        collapsed: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<ReorderNode>,
    },
}

impl ReorderNode {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::ItemRef(id) | Self::UserSeparator { id } | Self::UserGroup { id, .. } => id,
        }
    }

    #[must_use]
    pub const fn is_item(&self) -> bool {
        matches!(self, Self::ItemRef(_))
    }

    #[must_use]
    pub const fn is_user_separator(&self) -> bool {
        matches!(self, Self::UserSeparator { .. })
    }

    #[must_use]
    pub const fn is_user_group(&self) -> bool {
        matches!(self, Self::UserGroup { .. })
    }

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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReorderLayoutOverlay {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ReorderNode>,
}

impl ReorderLayoutOverlay {
    #[must_use]
    pub const fn new() -> Self {
        Self { nodes: Vec::new() }
    }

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

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[must_use]
    pub fn id_allocator(&self) -> UserNodeIdAllocator {
        let mut alloc = UserNodeIdAllocator::new();
        observe_nodes(&self.nodes, &mut alloc);
        alloc
    }

    #[must_use]
    pub fn next_user_separator_id(&self) -> String {
        let mut alloc = self.id_allocator();
        alloc.alloc_separator_id()
    }

    #[must_use]
    pub fn next_user_group_id(&self) -> String {
        let mut alloc = self.id_allocator();
        alloc.alloc_group_id()
    }

    pub fn append_separator(&mut self) -> String {
        let id = self.next_user_separator_id();
        self.nodes
            .push(ReorderNode::UserSeparator { id: id.clone() });
        id
    }

    pub fn insert_separator_adjacent(&mut self, target_id: &str, after: bool) -> Option<String> {
        let sep_id = self.next_user_separator_id();
        let node = ReorderNode::UserSeparator { id: sep_id.clone() };
        if insert_adjacent_in_slice(&mut self.nodes, target_id, node, after) {
            Some(sep_id)
        } else {
            None
        }
    }

    pub fn remove_user_separator(&mut self, sep_id: &str) -> bool {
        remove_node_matching(
            &mut self.nodes,
            |n| matches!(n, ReorderNode::UserSeparator { id } if id == sep_id),
        )
        .is_some()
    }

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

    pub fn ungroup(&mut self, group_id: &str) -> bool {
        ungroup_in_slice(&mut self.nodes, group_id)
    }

    pub fn move_item_out_of_group(&mut self, item_id: &str) -> bool {
        move_out_of_group_in_slice(&mut self.nodes, item_id)
    }

    #[must_use]
    pub fn find_parent_group_id(&self, node_id: &str) -> Option<&str> {
        find_parent_group_in_slice(&self.nodes, node_id, None)
    }

    #[must_use]
    pub fn contains_group(&self, group_id: &str) -> bool {
        contains_group_in_slice(&self.nodes, group_id)
    }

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

    pub fn reorder_step(&mut self, node_id: &str, direction: ReorderMoveDirection) -> bool {
        reorder_step_in_slice(&mut self.nodes, node_id, direction)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinearOrderNode {
    ItemRef(String),
    UserSeparator { id: String },
}

impl LinearOrderNode {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::ItemRef(id) | Self::UserSeparator { id } => id,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearOrderOverlay {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<LinearOrderNode>,
}

impl LinearOrderOverlay {
    #[must_use]
    pub const fn new() -> Self {
        Self { nodes: Vec::new() }
    }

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

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[must_use]
    pub fn next_user_separator_id(&self) -> String {
        let mut alloc = UserNodeIdAllocator::new();
        for node in &self.nodes {
            alloc.observe_id(node.id());
        }
        alloc.alloc_separator_id()
    }

    pub fn append_separator(&mut self) -> String {
        let id = self.next_user_separator_id();
        self.nodes
            .push(LinearOrderNode::UserSeparator { id: id.clone() });
        id
    }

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedReorderLayout {
    Hierarchical(ReorderLayoutOverlay),
    Linear(LinearOrderOverlay),
}

impl PersistedReorderLayout {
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
