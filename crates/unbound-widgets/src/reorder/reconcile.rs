//! 水合安全清洗器与无损调和（Layout Reconcile）引擎。
//!
//! 严格守卫两组核心不变量：
//! 1. **水合安全清洗**：
//!    - 层级深度硬限：`NavigationView` 最多 2 层用户分组、`Settings` 侧边栏最多 1 层用户分组，
//!      超限嵌套分组自动平铺提级至合法父级且绝不丢失业务项；
//!    - 零环形引用：阻断同祖先分组 ID 的循环嵌套；
//!    - 单容器用户自定义节点硬限 `<= 128`（截断超额分隔线与分组，同时保留被截断分组内的业务项）；
//!    - 剥离非法控制字符，空/全空白标题回退至本地化默认标题。
//! 2. **无损调和四条不变量**：
//!    - 源码新增、未出现在旧快照中的业务项按声明顺序自动追加至原父级或末尾，绝不丢失；
//!    - 源码已移除或暂时卸载的业务项在渲染投影中静默跳过，导出快照中原样保留孤立引用；
//!    - 快照中重复出现的业务 ID 仅保留首次出现；
//!    - 渲染投影自动折叠首尾及连续孤儿分隔线。

use rustc_hash::FxHashSet;

use super::keys::{is_user_group_id, is_user_node_id, is_user_separator_id};
use super::overlay::{
    LinearOrderNode, LinearOrderOverlay, ReorderLayoutOverlay, ReorderNode, UserGroupKind,
};

/// `NavigationView` 用户自定义分组最大嵌套深度（2 层）。
pub const NAV_MAX_USER_GROUP_DEPTH: usize = 2;

/// `Settings` 侧边栏用户自定义分组最大嵌套深度（1 层）。
pub const SETTINGS_MAX_USER_GROUP_DEPTH: usize = 1;

/// 单容器允许保留的用户自定义节点（分组 + 分隔线）上限。
pub const MAX_USER_NODES_PER_CONTAINER: usize = 128;

/// 默认英文分组回退标题（符合代码语言守卫；上层可通过 [`SanitizeConfig`] 注入本地化回退名）。
pub const DEFAULT_GROUP_FALLBACK_TITLE: &str = "New Group";

/// 水合安全清洗配置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizeConfig {
    /// 允许的最大用户分组嵌套深度（`NavigationView` 为 `2`，`Settings` 侧边栏为 `1`）。
    pub max_group_depth: usize,
    /// 单容器允许的最大用户自定义节点总数（默认 `128`）。
    pub max_user_nodes: usize,
    /// 分组标题清洗为空或全空白时的回退标题。
    pub fallback_group_title: String,
}

impl Default for SanitizeConfig {
    fn default() -> Self {
        Self::navigation()
    }
}

impl SanitizeConfig {
    /// `NavigationView` 预设（最多 2 层分组、单容器 `<= 128` 用户节点）。
    #[must_use]
    pub fn navigation() -> Self {
        Self {
            max_group_depth: NAV_MAX_USER_GROUP_DEPTH,
            max_user_nodes: MAX_USER_NODES_PER_CONTAINER,
            fallback_group_title: DEFAULT_GROUP_FALLBACK_TITLE.to_owned(),
        }
    }

    /// `Settings` 侧边栏预设（硬限 1 层分组、单容器 `<= 128` 用户节点）。
    #[must_use]
    pub fn settings_sidebar() -> Self {
        Self {
            max_group_depth: SETTINGS_MAX_USER_GROUP_DEPTH,
            max_user_nodes: MAX_USER_NODES_PER_CONTAINER,
            fallback_group_title: DEFAULT_GROUP_FALLBACK_TITLE.to_owned(),
        }
    }

    /// 覆写空标题回退文案（供上层传入当前语言环境默认分组名）。
    #[must_use]
    pub fn with_fallback_group_title(mut self, title: impl Into<String>) -> Self {
        self.fallback_group_title = title.into();
        self
    }
}

/// 清洗用户输入的分组标题：剥离全部控制字符并裁去首尾空白；若为空则回退至 `fallback`。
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

/// 对层级排序覆盖层执行水合安全清洗（纯函数，绝不修改脏标或版本号）。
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

/// 对一维排序覆盖层执行水合安全清洗（去重、命名空间校验与用户节点上限截断）。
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

/// 源码声明的当前活跃业务条目描述。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceItem {
    /// 业务条目稳定键。
    pub id: String,
    /// 可选默认父分组稳定键（新增条目若匹配现存分组则优先追加至原父级，否则追加至顶层末尾）。
    pub default_parent_id: Option<String>,
}

impl SourceItem {
    /// 构造顶层默认业务条目。
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            default_parent_id: None,
        }
    }

    /// 构造带默认父分组提示的业务条目。
    #[must_use]
    pub fn with_parent(id: impl Into<String>, parent_id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            default_parent_id: Some(parent_id.into()),
        }
    }
}

/// 经过无损调和后的层级渲染投影节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconciledNode {
    /// 活跃业务条目稳定键。
    Item(String),
    /// 有效用户分隔线（首尾与连续孤儿分隔线已被折叠）。
    UserSeparator {
        /// 用户分隔线稳定键。
        id: String,
    },
    /// 用户自定义分组及其已调和的子节点投影。
    UserGroup {
        /// 用户分组稳定键。
        id: String,
        /// 已清洗的分组标题。
        title: String,
        /// 分组形态。
        kind: UserGroupKind,
        /// 折叠状态。
        collapsed: bool,
        /// 组内渲染投影子节点。
        children: Vec<ReconciledNode>,
    },
}

/// 层级无损调和结果：同时产出渲染投影与保留孤立引用的导出快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReconcileResult {
    /// 供控件直接渲染的投影树（跳过已卸载项、折叠孤儿分隔线）。
    pub projected: Vec<ReconciledNode>,
    /// 供持久化导出的无损覆盖层（保留已卸载项的孤立引用，同时纳入新增项与去重结果）。
    pub export_overlay: ReorderLayoutOverlay,
}

/// 执行层级无损调和，严格满足全部四条调和不变量与水合安全约束。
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

    // 不变量 1：源码新增、未出现在旧快照中的业务项按声明序追加至原父级或顶层末尾，绝不丢失。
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

    // 不变量 2 & 4：渲染投影静默跳过已卸载业务项，并递归折叠首尾与连续孤儿分隔线。
    let projected = project_nodes(&export_overlay.nodes, &live_ids);

    ReconcileResult {
        projected,
        export_overlay,
    }
}

/// 经过无损调和后的一维渲染投影节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinearReconciledNode {
    /// 活跃业务条目稳定键。
    Item(String),
    /// 有效用户分隔线。
    UserSeparator {
        /// 用户分隔线稳定键。
        id: String,
    },
}

/// 一维无损调和结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinearReconcileResult {
    /// 供控件直接渲染的一维投影列表。
    pub projected: Vec<LinearReconciledNode>,
    /// 供持久化导出的无损一维覆盖层（保留孤立引用并纳入新增业务项）。
    pub export_overlay: LinearOrderOverlay,
}

/// 执行一维无损调和（适用于 `ColumnHeaderBar`、`ListBox`、`Toolbar`）。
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

                    // 环形引用、超限嵌套、超额节点或非法/重复分组 ID 一律降级平铺：
                    // 不创建非法分组外壳，但递归提级其内部业务项以严格守卫“业务项零丢失”。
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
