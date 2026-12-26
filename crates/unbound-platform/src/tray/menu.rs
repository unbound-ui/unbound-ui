use std::collections::{BTreeMap, BTreeSet};

use unbound_icons::FluentIcon;
use unbound_input::{KeyDisplayDialect, ShortcutDisplaySpec, parse_shortcut_str};

use super::model::{TrayMenuId, TrayRgbaFrame};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuIcon {
    ThemeName(String),
    Rgba(TrayRgbaFrame),
    Fluent(FluentIcon),
}

impl TrayMenuIcon {
    #[must_use]
    pub const fn fluent(icon: FluentIcon) -> Self {
        Self::Fluent(icon)
    }
}

impl From<FluentIcon> for TrayMenuIcon {
    fn from(icon: FluentIcon) -> Self {
        Self::Fluent(icon)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuNode {
    Action {
        id: TrayMenuId,
        label: String,
        enabled: bool,
        shortcut_hint: Option<String>,
        icon: Option<TrayMenuIcon>,
    },
    CheckItem {
        id: TrayMenuId,
        label: String,
        enabled: bool,
        checked: bool,
        shortcut_hint: Option<String>,
        icon: Option<TrayMenuIcon>,
    },
    RadioItem {
        id: TrayMenuId,
        label: String,
        enabled: bool,
        checked: bool,
        group: String,
        shortcut_hint: Option<String>,
        icon: Option<TrayMenuIcon>,
    },
    Submenu {
        id: TrayMenuId,
        label: String,
        enabled: bool,
        icon: Option<TrayMenuIcon>,
        children: Vec<TrayMenuNode>,
    },
    Separator,
}

impl TrayMenuNode {
    #[must_use]
    pub fn action(id: impl Into<TrayMenuId>, label: impl Into<String>) -> Self {
        Self::Action {
            id: id.into(),
            label: label.into(),
            enabled: true,
            shortcut_hint: None,
            icon: None,
        }
    }

    #[must_use]
    pub fn check_item(id: impl Into<TrayMenuId>, label: impl Into<String>, checked: bool) -> Self {
        Self::CheckItem {
            id: id.into(),
            label: label.into(),
            enabled: true,
            checked,
            shortcut_hint: None,
            icon: None,
        }
    }

    #[must_use]
    pub fn radio_item(
        id: impl Into<TrayMenuId>,
        label: impl Into<String>,
        group: impl Into<String>,
        checked: bool,
    ) -> Self {
        Self::RadioItem {
            id: id.into(),
            label: label.into(),
            enabled: true,
            checked,
            group: group.into(),
            shortcut_hint: None,
            icon: None,
        }
    }

    #[must_use]
    pub fn submenu(
        id: impl Into<TrayMenuId>,
        label: impl Into<String>,
        children: Vec<Self>,
    ) -> Self {
        Self::Submenu {
            id: id.into(),
            label: label.into(),
            enabled: true,
            icon: None,
            children,
        }
    }

    #[must_use]
    pub const fn separator() -> Self {
        Self::Separator
    }

    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        match &mut self {
            Self::Action { enabled: flag, .. }
            | Self::CheckItem { enabled: flag, .. }
            | Self::RadioItem { enabled: flag, .. }
            | Self::Submenu { enabled: flag, .. } => {
                *flag = enabled;
            }
            Self::Separator => {}
        }
        self
    }

    #[must_use]
    pub fn with_shortcut_hint(mut self, hint: impl Into<String>) -> Self {
        let hint = Some(hint.into());
        match &mut self {
            Self::Action { shortcut_hint, .. }
            | Self::CheckItem { shortcut_hint, .. }
            | Self::RadioItem { shortcut_hint, .. } => {
                *shortcut_hint = hint;
            }
            Self::Submenu { .. } | Self::Separator => {}
        }
        self
    }

    #[must_use]
    pub fn with_shortcut_spec(self, spec: &ShortcutDisplaySpec) -> Self {
        if spec.is_empty() {
            self
        } else {
            self.with_shortcut_hint(spec.plain_text(KeyDisplayDialect::host_default()))
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<TrayMenuIcon>) -> Self {
        let icon = Some(icon.into());
        match &mut self {
            Self::Action { icon: slot, .. }
            | Self::CheckItem { icon: slot, .. }
            | Self::RadioItem { icon: slot, .. }
            | Self::Submenu { icon: slot, .. } => {
                *slot = icon;
            }
            Self::Separator => {}
        }
        self
    }

    #[must_use]
    pub const fn id(&self) -> Option<TrayMenuId> {
        match *self {
            Self::Action { id, .. }
            | Self::CheckItem { id, .. }
            | Self::RadioItem { id, .. }
            | Self::Submenu { id, .. } => Some(id),
            Self::Separator => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenuModel {
    pub items: Vec<TrayMenuNode>,
}

impl TrayMenuModel {
    #[must_use]
    pub fn new(items: Vec<TrayMenuNode>) -> Self {
        Self { items }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenuDiff {
    pub changed: bool,
    pub revision: u32,
    pub updated_ids: Vec<TrayMenuId>,
    pub removed_ids: Vec<TrayMenuId>,
    pub structural_change: bool,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum NodeKindTag {
    Action,
    CheckItem,
    RadioItem,
    Submenu,
    Separator,
}

impl NodeKindTag {
    const fn of(node: &TrayMenuNode) -> Self {
        match node {
            TrayMenuNode::Action { .. } => Self::Action,
            TrayMenuNode::CheckItem { .. } => Self::CheckItem,
            TrayMenuNode::RadioItem { .. } => Self::RadioItem,
            TrayMenuNode::Submenu { .. } => Self::Submenu,
            TrayMenuNode::Separator => Self::Separator,
        }
    }
}

#[derive(PartialEq, Eq)]
struct NodePropsSnapshot<'a> {
    kind: NodeKindTag,
    label: &'a str,
    enabled: bool,
    checked: Option<bool>,
    group: Option<&'a str>,
    shortcut_hint: Option<&'a str>,
    icon: Option<&'a TrayMenuIcon>,
}

impl<'a> NodePropsSnapshot<'a> {
    fn from_node(node: &'a TrayMenuNode) -> Option<(TrayMenuId, Self)> {
        match node {
            TrayMenuNode::Action {
                id,
                label,
                enabled,
                shortcut_hint,
                icon,
            } => Some((
                *id,
                Self {
                    kind: NodeKindTag::Action,
                    label: label.as_str(),
                    enabled: *enabled,
                    checked: None,
                    group: None,
                    shortcut_hint: shortcut_hint.as_deref(),
                    icon: icon.as_ref(),
                },
            )),
            TrayMenuNode::CheckItem {
                id,
                label,
                enabled,
                checked,
                shortcut_hint,
                icon,
            } => Some((
                *id,
                Self {
                    kind: NodeKindTag::CheckItem,
                    label: label.as_str(),
                    enabled: *enabled,
                    checked: Some(*checked),
                    group: None,
                    shortcut_hint: shortcut_hint.as_deref(),
                    icon: icon.as_ref(),
                },
            )),
            TrayMenuNode::RadioItem {
                id,
                label,
                enabled,
                checked,
                group,
                shortcut_hint,
                icon,
            } => Some((
                *id,
                Self {
                    kind: NodeKindTag::RadioItem,
                    label: label.as_str(),
                    enabled: *enabled,
                    checked: Some(*checked),
                    group: Some(group.as_str()),
                    shortcut_hint: shortcut_hint.as_deref(),
                    icon: icon.as_ref(),
                },
            )),
            TrayMenuNode::Submenu {
                id,
                label,
                enabled,
                icon,
                ..
            } => Some((
                *id,
                Self {
                    kind: NodeKindTag::Submenu,
                    label: label.as_str(),
                    enabled: *enabled,
                    checked: None,
                    group: None,
                    shortcut_hint: None,
                    icon: icon.as_ref(),
                },
            )),
            TrayMenuNode::Separator => None,
        }
    }
}

fn collect_node_props<'a>(
    nodes: &'a [TrayMenuNode],
    out: &mut BTreeMap<TrayMenuId, NodePropsSnapshot<'a>>,
) {
    for node in nodes {
        if let Some((id, snapshot)) = NodePropsSnapshot::from_node(node) {
            out.insert(id, snapshot);
        }
        if let TrayMenuNode::Submenu { children, .. } = node {
            collect_node_props(children, out);
        }
    }
}

fn has_structural_diff(old_nodes: &[TrayMenuNode], next_nodes: &[TrayMenuNode]) -> bool {
    if old_nodes.len() != next_nodes.len() {
        return true;
    }
    for (old, next) in old_nodes.iter().zip(next_nodes.iter()) {
        if NodeKindTag::of(old) != NodeKindTag::of(next) || old.id() != next.id() {
            return true;
        }
        if let (
            TrayMenuNode::Submenu {
                children: old_children,
                ..
            },
            TrayMenuNode::Submenu {
                children: next_children,
                ..
            },
        ) = (old, next)
        {
            if has_structural_diff(old_children, next_children) {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Debug, Default)]
pub struct TrayMenuTracker {
    current: TrayMenuModel,
    revision: u32,
}

impl TrayMenuTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_initial(model: TrayMenuModel) -> Self {
        let revision = u32::from(!model.is_empty());
        Self {
            current: model,
            revision,
        }
    }

    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    #[must_use]
    pub const fn current(&self) -> &TrayMenuModel {
        &self.current
    }

    pub fn submit(&mut self, next: TrayMenuModel) -> TrayMenuDiff {
        if self.current == next {
            return TrayMenuDiff {
                changed: false,
                revision: self.revision,
                updated_ids: Vec::new(),
                removed_ids: Vec::new(),
                structural_change: false,
            };
        }

        let mut old_props = BTreeMap::new();
        let mut next_props = BTreeMap::new();
        collect_node_props(&self.current.items, &mut old_props);
        collect_node_props(&next.items, &mut next_props);

        let mut updated_set = BTreeSet::new();
        for (id, next_snap) in &next_props {
            if old_props.get(id) != Some(next_snap) {
                updated_set.insert(*id);
            }
        }

        let mut removed_set = BTreeSet::new();
        for id in old_props.keys() {
            if !next_props.contains_key(id) {
                removed_set.insert(*id);
            }
        }

        let structural_change = has_structural_diff(&self.current.items, &next.items);

        self.revision = self.revision.saturating_add(1);
        self.current = next;

        TrayMenuDiff {
            changed: true,
            revision: self.revision,
            updated_ids: updated_set.into_iter().collect(),
            removed_ids: removed_set.into_iter().collect(),
            structural_change,
        }
    }
}

#[must_use]
pub fn select_active_menu<'a>(
    stalled: bool,
    normal: &'a TrayMenuModel,
    rescue: &'a TrayMenuModel,
) -> &'a TrayMenuModel {
    if stalled && !rescue.is_empty() {
        rescue
    } else {
        normal
    }
}

#[must_use]
pub fn format_shortcut_hint_for_dialect(raw: &str, dialect: KeyDisplayDialect) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match parse_shortcut_str(trimmed) {
        Ok(spec) if !spec.is_empty() => spec.plain_text(dialect),
        _ => trimmed.to_owned(),
    }
}
