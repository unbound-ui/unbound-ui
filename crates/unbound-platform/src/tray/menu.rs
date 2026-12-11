//! 声明式托盘菜单树模型、结构 diff 计算与单调 revision 跟踪器。

use std::collections::{BTreeMap, BTreeSet};

use unbound_icons::FluentIcon;
use unbound_input::{KeyDisplayDialect, ShortcutDisplaySpec, parse_shortcut_str};

use super::model::{TrayMenuId, TrayRgbaFrame};

/// 托盘菜单项可选图标来源。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuIcon {
    /// 桌面主题图标名称（自绘菜单亦兼容 `"fluent:<PascalName>"` 前缀解析内置 [`FluentIcon`]）。
    ThemeName(String),
    /// 单帧 RGBA8 位图图标。
    Rgba(TrayRgbaFrame),
    /// 内置单色语义矢量图标（[`FluentIcon`]）。
    Fluent(FluentIcon),
}

impl TrayMenuIcon {
    /// 以内置 [`FluentIcon`] 构造托盘菜单图标。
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

/// 声明式托盘菜单树节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuNode {
    /// 常规可触发动作条目。
    Action {
        /// 菜单命令标识。
        id: TrayMenuId,
        /// 展示文案。
        label: String,
        /// 是否可点击启用。
        enabled: bool,
        /// 可选快捷键提示文案（如 `"Ctrl+Q"`）。
        shortcut_hint: Option<String>,
        /// 可选条目图标。
        icon: Option<TrayMenuIcon>,
    },
    /// 可勾选状态条目。
    CheckItem {
        /// 菜单命令标识。
        id: TrayMenuId,
        /// 展示文案。
        label: String,
        /// 是否可点击启用。
        enabled: bool,
        /// 当前是否处于勾选态。
        checked: bool,
        /// 可选快捷键提示文案。
        shortcut_hint: Option<String>,
        /// 可选条目图标。
        icon: Option<TrayMenuIcon>,
    },
    /// 互斥单选条目。
    RadioItem {
        /// 菜单命令标识。
        id: TrayMenuId,
        /// 展示文案。
        label: String,
        /// 是否可点击启用。
        enabled: bool,
        /// 当前是否被选中。
        checked: bool,
        /// 单选分组名称。
        group: String,
        /// 可选快捷键提示文案。
        shortcut_hint: Option<String>,
        /// 可选条目图标。
        icon: Option<TrayMenuIcon>,
    },
    /// 嵌套子菜单容器节点。
    Submenu {
        /// 子菜单节点标识。
        id: TrayMenuId,
        /// 子菜单标题文案。
        label: String,
        /// 是否启用。
        enabled: bool,
        /// 可选条目图标。
        icon: Option<TrayMenuIcon>,
        /// 子菜单内嵌套节点列表。
        children: Vec<TrayMenuNode>,
    },
    /// 菜单分隔线。
    Separator,
}

impl TrayMenuNode {
    /// 构造默认启用的常规动作条目。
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

    /// 构造默认启用的可勾选条目。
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

    /// 构造默认启用的单选分组条目。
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

    /// 构造默认启用的嵌套子菜单节点。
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

    /// 构造菜单分隔线节点。
    #[must_use]
    pub const fn separator() -> Self {
        Self::Separator
    }

    /// 设置当前节点的启用状态（分隔线不受影响）。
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

    /// 设置当前节点的快捷键提示文案（子菜单与分隔线不受影响）。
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

    /// 从结构化 [`ShortcutDisplaySpec`] 设置当前节点的快捷键提示文案。
    #[must_use]
    pub fn with_shortcut_spec(self, spec: &ShortcutDisplaySpec) -> Self {
        if spec.is_empty() {
            self
        } else {
            self.with_shortcut_hint(spec.plain_text(KeyDisplayDialect::host_default()))
        }
    }

    /// 设置当前节点的图标（支持 [`TrayMenuIcon`] 或直接传入 [`FluentIcon`]，分隔线不受影响）。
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

    /// 返回节点关联的菜单命令标识（分隔线返回 `None`）。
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

/// 声明式托盘菜单整树模型。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenuModel {
    /// 顶层菜单节点列表。
    pub items: Vec<TrayMenuNode>,
}

impl TrayMenuModel {
    /// 按顶层节点列表构造菜单模型。
    #[must_use]
    pub fn new(items: Vec<TrayMenuNode>) -> Self {
        Self { items }
    }

    /// 返回菜单是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 返回顶层节点数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }
}

/// 单次整树提交计算得到的菜单差异与修订号。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayMenuDiff {
    /// 本次提交是否相对上一版本存在任意变化。
    pub changed: bool,
    /// 当前生效的单调递增菜单修订号。
    pub revision: u32,
    /// 本次新增或属性发生变更的菜单节点标识（已排序去重）。
    pub updated_ids: Vec<TrayMenuId>,
    /// 本次被移除的菜单节点标识（已排序去重）。
    pub removed_ids: Vec<TrayMenuId>,
    /// 是否存在树结构变化（顺序、层级、节点增删、分隔线位置或节点类型变更）。
    pub structural_change: bool,
}

/// 节点种类标签，用于快速判定同 ID 节点是否发生结构类型切换。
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

/// 用于比较单个节点自身属性（不含子节点）的快照。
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

/// 声明式托盘菜单整树 diff 与单调递增 `revision` 跟踪器。
#[derive(Clone, Debug, Default)]
pub struct TrayMenuTracker {
    current: TrayMenuModel,
    revision: u32,
}

impl TrayMenuTracker {
    /// 创建初始为空、修订号为 `0` 的菜单跟踪器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 使用初始菜单模型构建跟踪器（非空时初始修订号为 `1`，空菜单为 `0`）。
    #[must_use]
    pub fn with_initial(model: TrayMenuModel) -> Self {
        let revision = u32::from(!model.is_empty());
        Self {
            current: model,
            revision,
        }
    }

    /// 返回当前菜单修订号。
    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    /// 返回当前生效的菜单模型只读引用。
    #[must_use]
    pub const fn current(&self) -> &TrayMenuModel {
        &self.current
    }

    /// 提交新的完整菜单树，计算精准结构与属性 diff。
    ///
    /// 若新树与当前树完全相等，返回 `changed: false` 且不递增 `revision`；
    /// 若发生任意变化，单调递增 `revision` 并返回差异详情。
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

/// 根据心跳停滞状态在常规菜单与急救菜单之间选择当前应展示的菜单树。
///
/// 仅当主线程心跳已停滞且急救菜单非空时返回急救菜单，否则回退常规菜单。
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

/// 按目标平台方言（如 [`KeyDisplayDialect::Windows`] / [`KeyDisplayDialect::Linux`]）
/// 统一格式化托盘菜单快捷键提示文案；解析失败时回退为去空白原串。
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
