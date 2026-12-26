use rustc_hash::FxHashSet;

use super::keys::{is_user_group_id, is_user_node_id, is_user_separator_id};
use super::overlay::{
    LinearOrderNode, LinearOrderOverlay, ReorderLayoutOverlay, ReorderNode, UserGroupKind,
};

pub const NAV_MAX_USER_GROUP_DEPTH: usize = 2;

pub const SETTINGS_MAX_USER_GROUP_DEPTH: usize = 1;

pub const MAX_USER_NODES_PER_CONTAINER: usize = 128;

pub const DEFAULT_GROUP_FALLBACK_TITLE: &str = "New Group";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizeConfig {
    pub max_group_depth: usize,
    pub max_user_nodes: usize,
    pub fallback_group_title: String,
}

impl Default for SanitizeConfig {
    fn default() -> Self {
        Self::navigation()
    }
}

impl SanitizeConfig {
    #[must_use]
    pub fn navigation() -> Self {
        Self {
            max_group_depth: NAV_MAX_USER_GROUP_DEPTH,
            max_user_nodes: MAX_USER_NODES_PER_CONTAINER,
            fallback_group_title: DEFAULT_GROUP_FALLBACK_TITLE.to_owned(),
        }
    }

    #[must_use]
    pub fn settings_sidebar() -> Self {
        Self {
            max_group_depth: SETTINGS_MAX_USER_GROUP_DEPTH,
            max_user_nodes: MAX_USER_NODES_PER_CONTAINER,
            fallback_group_title: DEFAULT_GROUP_FALLBACK_TITLE.to_owned(),
        }
    }

    #[must_use]
    pub fn with_fallback_group_title(mut self, title: impl Into<String>) -> Self {
        self.fallback_group_title = title.into();
        self
    }
}

#[must_use]
pub fn sanitize_title(raw: &str, fallback: &str) -> String {
    let cleaned = strip_control_and_trim(raw);
    if !cleaned.is_empty() {
        return cleaned;
    }
    let fallback_cleaned = strip_control_and_trim(fallback);
    if !fallback_cleaned.is_empty() {
        fallback_cleaned
    } else {
        DEFAULT_GROUP_FALLBACK_TITLE.to_owned()
    }
}

#[must_use]
pub fn sanitize_reorder_overlay(
    overlay: &ReorderLayoutOverlay,
    config: &SanitizeConfig,
) -> ReorderLayoutOverlay {
    let mut ctx = SanitizeContext {
        config,
        seen_items: FxHashSet::default(),
        seen_user_ids: FxHashSet::default(),
        ancestor_groups: Vec::new(),
        user_node_count: 0,
    };
    let mut out = Vec::with_capacity(overlay.nodes.len());
    ctx.sanitize_slice(&overlay.nodes, 0, &mut out);
    ReorderLayoutOverlay { nodes: out }
}

#[must_use]
pub fn sanitize_linear_overlay(
    overlay: &LinearOrderOverlay,
    max_user_nodes: usize,
) -> LinearOrderOverlay {
    let mut seen_items: FxHashSet<String> = FxHashSet::default();
    let mut seen_seps: FxHashSet<String> = FxHashSet::default();
    let mut sep_count: usize = 0;
    let mut out = Vec::with_capacity(overlay.nodes.len());

    for node in &overlay.nodes {
        match node {
            LinearOrderNode::ItemRef(id) => {
                if !id.is_empty() && !is_user_node_id(id) && seen_items.insert(id.clone()) {
                    out.push(LinearOrderNode::ItemRef(id.clone()));
                }
            }
            LinearOrderNode::UserSeparator { id } => {
                if sep_count < max_user_nodes
                    && is_user_separator_id(id)
                    && seen_seps.insert(id.clone())
                {
                    sep_count = sep_count.saturating_add(1);
                    out.push(LinearOrderNode::UserSeparator { id: id.clone() });
                }
            }
        }
    }

    LinearOrderOverlay { nodes: out }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItem {
    pub id: String,
    pub default_parent_id: Option<String>,
}

impl SourceItem {
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            default_parent_id: None,
        }
    }

    #[must_use]
    pub fn with_parent(id: impl Into<String>, parent_id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            default_parent_id: Some(parent_id.into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconciledNode {
    Item(String),
    UserSeparator {
        id: String,
    },
    UserGroup {
        id: String,
        title: String,
        kind: UserGroupKind,
        collapsed: bool,
        children: Vec<ReconciledNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconcileResult {
    pub projected: Vec<ReconciledNode>,
    pub export_overlay: ReorderLayoutOverlay,
}

#[must_use]
pub fn reconcile_hierarchical(
    source_items: &[SourceItem],
    overlay: &ReorderLayoutOverlay,
    config: &SanitizeConfig,
) -> ReconcileResult {
    let mut export_overlay = sanitize_reorder_overlay(overlay, config);

    let mut live_ids: FxHashSet<&str> = FxHashSet::default();
    for item in source_items {
        if !item.id.is_empty() && !is_user_node_id(&item.id) {
            live_ids.insert(item.id.as_str());
        }
    }

    let mut present_items: FxHashSet<String> = FxHashSet::default();
    collect_item_ids(&export_overlay.nodes, &mut present_items);

    for item in source_items {
        if item.id.is_empty() || is_user_node_id(&item.id) {
            continue;
        }
        if !present_items.insert(item.id.clone()) {
            continue;
        }
        let new_ref = ReorderNode::ItemRef(item.id.clone());
        let appended_to_parent = item.default_parent_id.as_deref().is_some_and(|parent_id| {
            append_to_group(&mut export_overlay.nodes, parent_id, new_ref.clone())
        });
        if !appended_to_parent {
            export_overlay.nodes.push(new_ref);
        }
    }

    let projected = project_nodes(&export_overlay.nodes, &live_ids);

    ReconcileResult {
        projected,
        export_overlay,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinearReconciledNode {
    Item(String),
    UserSeparator { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinearReconcileResult {
    pub projected: Vec<LinearReconciledNode>,
    pub export_overlay: LinearOrderOverlay,
}

#[must_use]
pub fn reconcile_linear<S: AsRef<str>>(
    source_ids: &[S],
    overlay: &LinearOrderOverlay,
    max_user_nodes: usize,
) -> LinearReconcileResult {
    let mut export_overlay = sanitize_linear_overlay(overlay, max_user_nodes);

    let mut live_ids: FxHashSet<&str> = FxHashSet::default();
    for id in source_ids {
        let s = id.as_ref();
        if !s.is_empty() && !is_user_node_id(s) {
            live_ids.insert(s);
        }
    }

    let mut present_items: FxHashSet<String> = FxHashSet::default();
    for node in &export_overlay.nodes {
        if let LinearOrderNode::ItemRef(id) = node {
            present_items.insert(id.clone());
        }
    }

    for id in source_ids {
        let s = id.as_ref();
        if s.is_empty() || is_user_node_id(s) {
            continue;
        }
        if present_items.insert(s.to_owned()) {
            export_overlay
                .nodes
                .push(LinearOrderNode::ItemRef(s.to_owned()));
        }
    }

    let mut raw_projected = Vec::with_capacity(export_overlay.nodes.len());
    for node in &export_overlay.nodes {
        match node {
            LinearOrderNode::ItemRef(id) => {
                if live_ids.contains(id.as_str()) {
                    raw_projected.push(LinearReconciledNode::Item(id.clone()));
                }
            }
            LinearOrderNode::UserSeparator { id } => {
                raw_projected.push(LinearReconciledNode::UserSeparator { id: id.clone() });
            }
        }
    }
    let projected = collapse_linear_separators(raw_projected);

    LinearReconcileResult {
        projected,
        export_overlay,
    }
}

struct SanitizeContext<'a> {
    config: &'a SanitizeConfig,
    seen_items: FxHashSet<String>,
    seen_user_ids: FxHashSet<String>,
    ancestor_groups: Vec<String>,
    user_node_count: usize,
}

impl SanitizeContext<'_> {
    fn sanitize_slice(
        &mut self,
        nodes: &[ReorderNode],
        current_group_depth: usize,
        out: &mut Vec<ReorderNode>,
    ) {
        for node in nodes {
            match node {
                ReorderNode::ItemRef(id) => {
                    if !id.is_empty() && !is_user_node_id(id) && self.seen_items.insert(id.clone())
                    {
                        out.push(ReorderNode::ItemRef(id.clone()));
                    }
                }
                ReorderNode::UserSeparator { id } => {
                    if self.user_node_count < self.config.max_user_nodes
                        && is_user_separator_id(id)
                        && self.seen_user_ids.insert(id.clone())
                    {
                        self.user_node_count = self.user_node_count.saturating_add(1);
                        out.push(ReorderNode::UserSeparator { id: id.clone() });
                    }
                }
                ReorderNode::UserGroup {
                    id,
                    title,
                    kind,
                    collapsed,
                    children,
                } => {
                    let is_cycle = self.ancestor_groups.iter().any(|anc| anc == id);
                    let exceeds_depth = current_group_depth >= self.config.max_group_depth;
                    let exceeds_budget = self.user_node_count >= self.config.max_user_nodes;
                    let valid_id = is_user_group_id(id) && !self.seen_user_ids.contains(id);

                    if is_cycle || exceeds_depth || exceeds_budget || !valid_id {
                        self.sanitize_slice(children, current_group_depth, out);
                        continue;
                    }

                    self.user_node_count = self.user_node_count.saturating_add(1);
                    self.seen_user_ids.insert(id.clone());
                    self.ancestor_groups.push(id.clone());

                    let clean_title = sanitize_title(title, &self.config.fallback_group_title);
                    let mut clean_children = Vec::with_capacity(children.len());
                    self.sanitize_slice(
                        children,
                        current_group_depth.saturating_add(1),
                        &mut clean_children,
                    );

                    self.ancestor_groups.pop();

                    out.push(ReorderNode::UserGroup {
                        id: id.clone(),
                        title: clean_title,
                        kind: *kind,
                        collapsed: *collapsed,
                        children: clean_children,
                    });
                }
            }
        }
    }
}

fn strip_control_and_trim(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn collect_item_ids(nodes: &[ReorderNode], out: &mut FxHashSet<String>) {
    for node in nodes {
        match node {
            ReorderNode::ItemRef(id) => {
                out.insert(id.clone());
            }
            ReorderNode::UserSeparator { .. } => {}
            ReorderNode::UserGroup { children, .. } => {
                collect_item_ids(children, out);
            }
        }
    }
}

fn append_to_group(nodes: &mut [ReorderNode], parent_id: &str, new_node: ReorderNode) -> bool {
    for node in nodes.iter_mut() {
        if let ReorderNode::UserGroup { id, children, .. } = node {
            if id == parent_id {
                children.push(new_node);
                return true;
            }
            if contains_group_id(children, parent_id) {
                return append_to_group(children, parent_id, new_node);
            }
        }
    }
    false
}

fn contains_group_id(nodes: &[ReorderNode], group_id: &str) -> bool {
    for node in nodes {
        if let ReorderNode::UserGroup { id, children, .. } = node {
            if id == group_id || contains_group_id(children, group_id) {
                return true;
            }
        }
    }
    false
}

fn project_nodes(nodes: &[ReorderNode], live_ids: &FxHashSet<&str>) -> Vec<ReconciledNode> {
    let mut raw = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            ReorderNode::ItemRef(id) => {
                if live_ids.contains(id.as_str()) {
                    raw.push(ReconciledNode::Item(id.clone()));
                }
            }
            ReorderNode::UserSeparator { id } => {
                raw.push(ReconciledNode::UserSeparator { id: id.clone() });
            }
            ReorderNode::UserGroup {
                id,
                title,
                kind,
                collapsed,
                children,
            } => {
                let projected_children = project_nodes(children, live_ids);
                raw.push(ReconciledNode::UserGroup {
                    id: id.clone(),
                    title: title.clone(),
                    kind: *kind,
                    collapsed: *collapsed,
                    children: projected_children,
                });
            }
        }
    }
    collapse_hierarchical_separators(raw)
}

fn collapse_hierarchical_separators(nodes: Vec<ReconciledNode>) -> Vec<ReconciledNode> {
    let mut collapsed = Vec::with_capacity(nodes.len());
    for node in nodes {
        if matches!(node, ReconciledNode::UserSeparator { .. })
            && (collapsed.is_empty()
                || matches!(collapsed.last(), Some(ReconciledNode::UserSeparator { .. })))
        {
            continue;
        }
        collapsed.push(node);
    }
    while matches!(collapsed.last(), Some(ReconciledNode::UserSeparator { .. })) {
        collapsed.pop();
    }
    collapsed
}

fn collapse_linear_separators(nodes: Vec<LinearReconciledNode>) -> Vec<LinearReconciledNode> {
    let mut collapsed = Vec::with_capacity(nodes.len());
    for node in nodes {
        if matches!(node, LinearReconciledNode::UserSeparator { .. })
            && (collapsed.is_empty()
                || matches!(
                    collapsed.last(),
                    Some(LinearReconciledNode::UserSeparator { .. })
                ))
        {
            continue;
        }
        collapsed.push(node);
    }
    while matches!(
        collapsed.last(),
        Some(LinearReconciledNode::UserSeparator { .. })
    ) {
        collapsed.pop();
    }
    collapsed
}
