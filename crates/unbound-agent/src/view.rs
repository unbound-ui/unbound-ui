use std::ops::ControlFlow;

use accesskit::Role;
use rustc_hash::FxHashSet;
use unbound_a11y::{A11yNode, Semantics};
use unbound_input::HitRegion;
use unbound_math::{Rect, Vec2};

use crate::query::NodeQuery;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    pub id: u64,
    pub role: String,
    pub label: String,
    pub description: String,
    pub value: String,
    pub bounds: [f32; 4],
    pub disabled: bool,
    pub selected: bool,
    pub expanded: Option<bool>,
    pub focusable: bool,
    pub level: u32,
    pub actions: Vec<String>,
    pub path: String,
    pub children: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSnapshot {
    pub root: u64,
    pub nodes: Vec<NodeSnapshot>,
}

impl TreeSnapshot {
    #[must_use]
    pub fn node(&self, id: u64) -> Option<&NodeSnapshot> {
        self.nodes.iter().find(|node| node.id == id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

pub struct AgentView<'a> {
    semantics: &'a Semantics,
    regions: &'a [HitRegion],
    focus: u64,
    viewport: Vec2,
}

impl<'a> AgentView<'a> {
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

    #[must_use]
    pub fn semantics(&self) -> &'a Semantics {
        self.semantics
    }

    #[must_use]
    pub fn regions(&self) -> &'a [HitRegion] {
        self.regions
    }

    #[must_use]
    pub fn focus(&self) -> u64 {
        self.focus
    }

    #[must_use]
    pub fn viewport(&self) -> Vec2 {
        self.viewport
    }

    #[must_use]
    pub fn node(&self, id: u64) -> Option<&'a A11yNode> {
        self.semantics.get(id)
    }

    #[must_use]
    pub fn path(&self, id: u64) -> String {
        self.semantics.path(id)
    }

    #[must_use]
    pub fn bounds(&self, id: u64) -> Option<Rect> {
        self.semantics.get(id).map(|node| node.bounds)
    }

    #[must_use]
    pub fn center(&self, id: u64) -> Option<Vec2> {
        self.bounds(id).map(|rect| rect.center())
    }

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
                continue;
            }
            if visit(current, node).is_break() {
                return;
            }
            let children = self.semantics.children_of(current);
            for child in children.iter().rev() {
                stack.push(*child);
            }
        }
    }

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

    #[must_use]
    pub fn tree_order(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(self.semantics.len());
        self.visit_preorder(self.semantics.root(), false, |id, _| {
            out.push(id);
            ControlFlow::Continue(())
        });
        out
    }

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

    #[must_use]
    pub fn find_unique(&self, query: &NodeQuery) -> Option<u64> {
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

    pub(crate) fn exists(&self, query: &NodeQuery) -> bool {
        self.find_first(query).is_some()
    }

    pub(crate) fn find_first(&self, query: &NodeQuery) -> Option<u64> {
        let mut hit = None;
        self.visit_matches(query, |id| {
            hit = Some(id);
            ControlFlow::Break(())
        });
        hit
    }

    pub(crate) fn count_matches(&self, query: &NodeQuery) -> usize {
        self.count_and_first_match(query).0
    }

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

    #[must_use]
    pub fn to_tree(&self) -> TreeSnapshot {
        self.snapshot(self.semantics.root())
    }

    #[must_use]
    pub fn subtree(&self, id: u64) -> TreeSnapshot {
        self.snapshot(id)
    }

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
