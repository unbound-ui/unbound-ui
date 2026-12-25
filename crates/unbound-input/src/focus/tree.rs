//! 帧态扁平 Arena 焦点拓扑树（[`FocusTree`]）。
//!
//! 每帧视图采集期通过 [`FocusTree::clear`] 复用底层容量（热路径零堆分配），
//! 按声明顺序写入 [`FocusScope`] 与 [`FocusNode`]，并同步维护增量拓扑指纹，
//! 供 [`FocusManager::reconcile`](super::FocusManager::reconcile) 执行 O(1) 脏跳过。

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::types::{
    ActivationPolicy, DirectionalNavigationMode, FocusId, FocusNode, FocusScope, RovingActivation,
    RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};

/// FNV-1a 64-bit 偏移基值，用于增量拓扑指纹计算。
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit 质数乘子。
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Arena 内子项引用目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChildTarget {
    /// 指向 `FocusTree::nodes` 的索引。
    Node(u32),
    /// 指向 `FocusTree::scopes` 的索引。
    Scope(u32),
}

/// 扁平单向链表节点，避免每个作用域各自持有独立 `Vec`。
#[derive(Copy, Clone, Debug)]
struct ChildLink {
    target: ChildTarget,
    next: Option<u32>,
}

/// Arena 中的作用域条目。
#[derive(Copy, Clone, Debug)]
struct ScopeEntry {
    config: FocusScope,
    parent: Option<u32>,
    first_child: Option<u32>,
    last_child: Option<u32>,
    has_nonzero_tab_index: bool,
    effective_enabled: bool,
}

/// Arena 中的叶子节点条目。
#[derive(Copy, Clone, Debug)]
struct NodeEntry {
    config: FocusNode,
    parent_scope: u32,
    effective_enabled: bool,
}

/// 扁平化 `Tab` 停点遍历结果，供 `handle_tab` 与 `focus_*_outside_scope` 复用。
#[derive(Debug, Default)]
pub(crate) struct TabStopWalk {
    /// 按遍历顺序收集的合法 `Tab` 停点。
    pub stops: Vec<FocusId>,
    /// 当前焦点若本身在 `stops` 中，记录其索引。
    pub current_stop_index: Option<usize>,
    /// 当前焦点（即便 `tab_stop == false`）在遍历流中的逻辑插入位置。
    pub current_insert_index: Option<usize>,
    /// 若指定了要逃出的作用域，记录该作用域在 `stops` 中占据的半开区间 `[start, end)`。
    pub escape_scope_range: Option<(usize, usize)>,
}

/// 每帧构建的扁平 Arena 焦点拓扑树。
#[derive(Debug)]
pub struct FocusTree {
    scopes: Vec<ScopeEntry>,
    nodes: Vec<NodeEntry>,
    child_links: Vec<ChildLink>,
    scope_map: FxHashMap<ScopeId, u32>,
    node_map: FxHashMap<FocusId, u32>,
    /// 正在构建中的作用域栈；`None` 表示重复注册而被忽略的嵌套层，确保 `end_scope` 配对安全。
    scope_stack: Vec<Option<u32>>,
    /// 标记调用方是否显式打开了 `ScopeId::ROOT`。
    explicit_root_open: bool,
    /// 当前帧拓扑增量指纹。
    fingerprint: u64,
}

impl Default for FocusTree {
    fn default() -> Self {
        Self::new()
    }
}

impl FocusTree {
    /// 创建包含隐式根作用域（[`ScopeId::ROOT`]，默认 [`TabNavigationMode::Cycle`]）的空焦点树。
    #[must_use]
    pub fn new() -> Self {
        let mut tree = Self {
            scopes: Vec::new(),
            nodes: Vec::new(),
            child_links: Vec::new(),
            scope_map: FxHashMap::default(),
            node_map: FxHashMap::default(),
            scope_stack: Vec::new(),
            explicit_root_open: false,
            fingerprint: FNV_OFFSET_BASIS,
        };
        tree.reset_root();
        tree
    }

    /// 清空当前帧数据并保留所有底层容器容量，实现跨帧零堆分配复用。
    pub fn clear(&mut self) {
        self.scopes.clear();
        self.nodes.clear();
        self.child_links.clear();
        self.scope_map.clear();
        self.node_map.clear();
        self.scope_stack.clear();
        self.explicit_root_open = false;
        self.fingerprint = FNV_OFFSET_BASIS;
        self.reset_root();
    }

    /// 初始化索引 `0` 的隐式根作用域。
    fn reset_root(&mut self) {
        let root_config = FocusScope::new(ScopeId::ROOT).with_navigation(TabNavigationMode::Cycle);
        self.scopes.push(ScopeEntry {
            config: root_config,
            parent: None,
            first_child: None,
            last_child: None,
            has_nonzero_tab_index: false,
            effective_enabled: true,
        });
        self.scope_map.insert(ScopeId::ROOT, 0);
        self.scope_stack.push(Some(0));
        self.mix_scope_fingerprint(1, &root_config);
    }

    /// 打开一个子 [`FocusScope`]。
    ///
    /// 若在根层级显式传入 [`ScopeId::ROOT`]，则原地覆盖根作用域配置（例如调整根域导航模式或地标属性）。
    pub fn begin_scope(&mut self, scope: FocusScope) {
        if scope.id == ScopeId::ROOT && self.scope_stack.len() == 1 && !self.explicit_root_open {
            if let Some(root) = self.scopes.first_mut() {
                root.config = scope;
                root.effective_enabled = scope.enabled;
            }
            self.explicit_root_open = true;
            self.mix_scope_fingerprint(2, &scope);
            return;
        }

        if let Some(&existing_idx) = self.scope_map.get(&scope.id) {
            self.scope_stack.push(Some(existing_idx));
            return;
        }

        let Some(parent_idx) = self.scope_stack.last().copied().flatten() else {
            self.scope_stack.push(None);
            return;
        };

        let parent_enabled = self
            .scopes
            .get(parent_idx as usize)
            .is_some_and(|entry| entry.effective_enabled);
        let Ok(scope_idx) = u32::try_from(self.scopes.len()) else {
            self.scope_stack.push(None);
            return;
        };

        self.scopes.push(ScopeEntry {
            config: scope,
            parent: Some(parent_idx),
            first_child: None,
            last_child: None,
            has_nonzero_tab_index: false,
            effective_enabled: scope.enabled && parent_enabled,
        });
        self.scope_map.insert(scope.id, scope_idx);
        self.append_child(parent_idx, ChildTarget::Scope(scope_idx));
        self.scope_stack.push(Some(scope_idx));
        self.mix_scope_fingerprint(3, &scope);
    }

    /// 关闭当前栈顶的 [`FocusScope`]。
    pub fn end_scope(&mut self) {
        if self.scope_stack.len() > 1 {
            if let Some(Some(closed_idx)) = self.scope_stack.pop() {
                if let Some(raw_id) = self
                    .scopes
                    .get(closed_idx as usize)
                    .map(|entry| entry.config.id.raw())
                {
                    self.mix_u64(4);
                    self.mix_u64(raw_id);
                }
            }
        } else if self.explicit_root_open {
            self.explicit_root_open = false;
            self.mix_u64(4);
            self.mix_u64(ScopeId::ROOT.raw());
        }
    }

    /// 在当前栈顶作用域下追加一个 [`FocusNode`]。
    ///
    /// 若同一帧内重复推送相同 [`FocusId`]，仅保留首次声明以确保确定性。
    pub fn push_node(&mut self, node: FocusNode) {
        if self.node_map.contains_key(&node.id) {
            return;
        }
        let Some(parent_idx) = self.scope_stack.last().copied().flatten() else {
            return;
        };
        let parent_enabled = self
            .scopes
            .get(parent_idx as usize)
            .is_some_and(|entry| entry.effective_enabled);
        let Ok(node_idx) = u32::try_from(self.nodes.len()) else {
            return;
        };

        self.nodes.push(NodeEntry {
            config: node,
            parent_scope: parent_idx,
            effective_enabled: node.enabled && parent_enabled,
        });
        self.node_map.insert(node.id, node_idx);
        if node.tab_index != 0 {
            if let Some(parent) = self.scopes.get_mut(parent_idx as usize) {
                parent.has_nonzero_tab_index = true;
            }
        }
        self.append_child(parent_idx, ChildTarget::Node(node_idx));
        self.mix_node_fingerprint(&node);
    }

    /// 返回当前帧拓扑的 64 位增量指纹。
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// 返回当前树中的叶子节点总数。
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// 返回当前树中的作用域总数（含隐式根作用域）。
    #[must_use]
    pub fn scope_count(&self) -> usize {
        self.scopes.len()
    }

    /// 底层节点 Arena 容量（便于验证跨帧复用）。
    #[must_use]
    pub fn node_capacity(&self) -> usize {
        self.nodes.capacity()
    }

    /// 底层作用域 Arena 容量（便于验证跨帧复用）。
    #[must_use]
    pub fn scope_capacity(&self) -> usize {
        self.scopes.capacity()
    }

    /// 查询某 [`ScopeId`] 的配置。
    #[must_use]
    pub fn scope(&self, id: ScopeId) -> Option<&FocusScope> {
        let &idx = self.scope_map.get(&id)?;
        self.scopes.get(idx as usize).map(|entry| &entry.config)
    }

    /// 查询某 [`FocusId`] 的叶子节点配置。
    #[must_use]
    pub fn node(&self, id: FocusId) -> Option<&FocusNode> {
        let &idx = self.node_map.get(&id)?;
        self.nodes.get(idx as usize).map(|entry| &entry.config)
    }

    /// 判断 `id` 是否存在于当前树中（作为节点或可自聚焦的作用域）。
    #[must_use]
    pub fn contains(&self, id: FocusId) -> bool {
        if self.node_map.contains_key(&id) {
            return true;
        }
        self.scope_map
            .get(&ScopeId::new(id))
            .and_then(|&idx| self.scopes.get(idx as usize))
            .is_some_and(|entry| entry.config.self_focusable)
    }

    /// 判断 `id` 在当前帧是否合法可聚焦。
    #[must_use]
    pub fn is_focusable(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self.is_node_entry_focusable(node_idx);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self.is_scope_entry_self_focusable(scope_idx);
        }
        false
    }

    /// 判断 `id` 是否为可参与 `Tab` 遍历的停点。
    #[must_use]
    pub fn is_tab_stop(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self.is_node_entry_tab_stop(node_idx);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self.is_scope_entry_self_focusable(scope_idx);
        }
        false
    }

    /// 返回 `id` 所属的直接父作用域。
    ///
    /// 对于叶子节点返回包裹它的作用域；对于自聚焦作用域返回其上层父作用域。
    #[must_use]
    pub fn parent_scope(&self, id: FocusId) -> Option<ScopeId> {
        if let Some(&node_idx) = self.node_map.get(&id) {
            let entry = self.nodes.get(node_idx as usize)?;
            return self
                .scopes
                .get(entry.parent_scope as usize)
                .map(|scope| scope.config.id);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            let entry = self.scopes.get(scope_idx as usize)?;
            let parent_idx = entry.parent?;
            return self
                .scopes
                .get(parent_idx as usize)
                .map(|scope| scope.config.id);
        }
        None
    }

    /// 返回 `id` 的祖先作用域链（由内向外，包含自聚焦作用域自身）。
    ///
    /// 供 Step 5 作用域快捷键由内向外冒泡匹配与 `is_focus_within` 查询使用。
    #[must_use]
    pub fn ancestors(&self, id: FocusId) -> SmallVec<[ScopeId; 8]> {
        let mut chain = SmallVec::new();
        let mut cursor = if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            Some(scope_idx)
        } else if let Some(&node_idx) = self.node_map.get(&id) {
            self.nodes
                .get(node_idx as usize)
                .map(|entry| entry.parent_scope)
        } else {
            None
        };

        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                chain.push(entry.config.id);
                cursor = entry.parent;
            } else {
                break;
            }
        }
        chain
    }

    /// 查询节点或自聚焦作用域自身声明的快捷键语义上下文（ADR-0119）。
    #[must_use]
    pub fn node_shortcut_context(&self, id: FocusId) -> Option<&'static str> {
        if let Some(&node_idx) = self.node_map.get(&id) {
            return self
                .nodes
                .get(node_idx as usize)
                .and_then(|entry| entry.config.shortcut_context);
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            return self
                .scopes
                .get(scope_idx as usize)
                .and_then(|entry| entry.config.shortcut_context);
        }
        None
    }

    /// 沿焦点祖先链自动收集快捷键语义上下文列表（外层在前、内层在后，每项携带声明者的 [`FocusId`]）。
    ///
    /// 顺序严格对应：根祖先 `FocusScope` → 嵌套 `FocusScope` → 当前聚焦 `FocusNode`（最内层）；
    /// 若内外层声明了同名上下文，保留更内层声明者的条目以符合由内向外冒泡路由（ADR-0119）。
    #[must_use]
    pub fn shortcut_contexts(&self, id: FocusId) -> SmallVec<[(&'static str, FocusId); 8]> {
        let mut contexts: SmallVec<[(&'static str, FocusId); 8]> = SmallVec::new();
        let push_dedup = |out: &mut SmallVec<[(&'static str, FocusId); 8]>,
                          ctx: &'static str,
                          owner: FocusId| {
            if let Some(pos) = out.iter().position(|(existing, _)| *existing == ctx) {
                out.remove(pos);
            }
            out.push((ctx, owner));
        };

        for scope_id in self.ancestors(id).into_iter().rev() {
            if let Some(ctx) = self.scope(scope_id).and_then(|s| s.shortcut_context) {
                push_dedup(&mut contexts, ctx, scope_id.as_focus_id());
            }
        }
        if let Some(&node_idx) = self.node_map.get(&id)
            && let Some(ctx) = self
                .nodes
                .get(node_idx as usize)
                .and_then(|entry| entry.config.shortcut_context)
        {
            push_dedup(&mut contexts, ctx, id);
        }
        contexts
    }

    /// 判断作用域 `scope` 自身或其任意祖先作用域是否标记为局部输入直通域。
    #[must_use]
    pub fn is_scope_in_input_passthrough(&self, scope: ScopeId) -> bool {
        let mut cursor = self.scope_map.get(&scope).copied();
        while let Some(idx) = cursor {
            let Some(entry) = self.scopes.get(idx as usize) else {
                break;
            };
            if entry.config.input_passthrough {
                return true;
            }
            cursor = entry.parent;
        }
        false
    }

    /// 判断节点 `id` 自身（含自聚焦作用域）或其任意祖先作用域是否标记为局部输入直通域。
    #[must_use]
    pub fn is_node_in_input_passthrough(&self, id: FocusId) -> bool {
        if let Some(&node_idx) = self.node_map.get(&id)
            && let Some(entry) = self.nodes.get(node_idx as usize)
        {
            if entry.config.input_passthrough {
                return true;
            }
            let mut cursor = Some(entry.parent_scope);
            while let Some(idx) = cursor {
                let Some(scope_entry) = self.scopes.get(idx as usize) else {
                    break;
                };
                if scope_entry.config.input_passthrough {
                    return true;
                }
                cursor = scope_entry.parent;
            }
            return false;
        }
        self.is_scope_in_input_passthrough(ScopeId::new(id))
    }

    /// 判断节点 `id` 是否位于作用域 `scope` 内部（包含自聚焦作用域自身）。
    #[must_use]
    pub fn is_within_scope(&self, id: FocusId, scope: ScopeId) -> bool {
        let mut cursor = if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            Some(scope_idx)
        } else if let Some(&node_idx) = self.node_map.get(&id) {
            self.nodes
                .get(node_idx as usize)
                .map(|entry| entry.parent_scope)
        } else {
            None
        };

        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                if entry.config.id == scope {
                    return true;
                }
                cursor = entry.parent;
            } else {
                break;
            }
        }
        false
    }

    /// 判断 `focused` 是否落在指定作用域 `scope` 内。
    #[must_use]
    pub fn is_focus_within(&self, focused: Option<FocusId>, scope: ScopeId) -> bool {
        focused.is_some_and(|id| self.is_within_scope(id, scope))
    }

    /// 判断作用域 `child` 是否等于或嵌套在 `ancestor` 之内。
    #[must_use]
    pub fn is_scope_within(&self, child: ScopeId, ancestor: ScopeId) -> bool {
        let Some(&start_idx) = self.scope_map.get(&child) else {
            return false;
        };
        let mut cursor = Some(start_idx);
        while let Some(scope_idx) = cursor {
            if let Some(entry) = self.scopes.get(scope_idx as usize) {
                if entry.config.id == ancestor {
                    return true;
                }
                cursor = entry.parent;
            } else {
                break;
            }
        }
        false
    }

    /// 查询节点 `id` 的文本输入与 IME 模式。
    ///
    /// 若节点不存在或处于禁用态（即便设置了 `focusable_when_disabled`），统一返回 [`TextInputMode::None`]。
    #[must_use]
    pub fn text_input_mode(&self, id: FocusId) -> TextInputMode {
        if let Some(&node_idx) = self.node_map.get(&id) {
            let Some(entry) = self.nodes.get(node_idx as usize) else {
                return TextInputMode::None;
            };
            if !entry.effective_enabled {
                return TextInputMode::None;
            }
            return entry.config.text_input;
        }
        if let Some(&scope_idx) = self.scope_map.get(&ScopeId::new(id)) {
            let Some(scope) = self.scopes.get(scope_idx as usize) else {
                return TextInputMode::None;
            };
            if !scope.effective_enabled || !scope.config.self_focusable {
                return TextInputMode::None;
            }
            let mut child = scope.first_child;
            while let Some(child_idx) = child {
                let Some(link) = self.child_links.get(child_idx as usize) else {
                    break;
                };
                if let ChildTarget::Node(node_idx) = link.target
                    && let Some(node) = self.nodes.get(node_idx as usize)
                    && node.effective_enabled
                    && node.config.text_input.is_active()
                {
                    return node.config.text_input;
                }
                child = link.next;
            }
        }
        TextInputMode::None
    }

    /// 收集有效叶子地标作用域（Landmark），并按 `landmark_order` 升序稳定排序。
    ///
    /// 若某个地标作用域的子树内已存在有效子地标，则父地标会被折叠，仅保留有效子地标；
    /// 若无有效子地标且父作用域有效并包含可聚焦目标，则父地标自动退化为有效叶子地标。
    /// 当 `trap_root` 为 `Some(scope)` 时，仅收集并折叠该模态子树内的地标。
    #[must_use]
    pub fn landmarks(&self, trap_root: Option<ScopeId>) -> SmallVec<[ScopeId; 8]> {
        let mut out = SmallVec::new();
        let root_idx = match trap_root {
            Some(scope) => match self.scope_map.get(&scope) {
                Some(&idx) => idx,
                None => return out,
            },
            None => 0,
        };
        self.collect_landmarks_recursive(root_idx, 0, &mut out);
        if out.len() > 1 {
            let has_nonzero_order = out.iter().any(|id| {
                self.scope_map
                    .get(id)
                    .and_then(|&idx| self.scopes.get(idx as usize))
                    .is_some_and(|entry| entry.config.landmark_order != 0)
            });
            if has_nonzero_order {
                out.sort_by_key(|id| {
                    self.scope_map
                        .get(id)
                        .and_then(|&idx| self.scopes.get(idx as usize))
                        .map_or(0, |entry| entry.config.landmark_order)
                });
            }
        }
        out
    }

    /// 判断作用域自身是否处于可聚焦状态（与同名叶子节点冲突时以叶子节点为准）。
    #[must_use]
    pub(crate) fn is_scope_self_focusable(&self, scope: ScopeId) -> bool {
        let scope_focus_id = scope.as_focus_id();
        !self.node_map.contains_key(&scope_focus_id)
            && self
                .scope_map
                .get(&scope)
                .copied()
                .is_some_and(|idx| self.is_scope_entry_self_focusable(idx))
    }

    /// 判断作用域在树中存在且有效启用。
    #[must_use]
    pub(crate) fn is_scope_enabled(&self, scope: ScopeId) -> bool {
        self.scope_map
            .get(&scope)
            .and_then(|&idx| self.scopes.get(idx as usize))
            .is_some_and(|entry| entry.effective_enabled)
    }

    /// 返回某作用域的父作用域。
    #[must_use]
    pub(crate) fn scope_parent(&self, scope: ScopeId) -> Option<ScopeId> {
        let &idx = self.scope_map.get(&scope)?;
        let parent_idx = self.scopes.get(idx as usize)?.parent?;
        self.scopes
            .get(parent_idx as usize)
            .map(|entry| entry.config.id)
    }

    /// 返回焦点节点在同直接作用域内的 `(direct_scope, prev_sibling, next_sibling)` 快照。
    #[must_use]
    pub(crate) fn direct_sibling_snapshot(
        &self,
        id: FocusId,
    ) -> (Option<ScopeId>, Option<FocusId>, Option<FocusId>) {
        let Some(parent_scope) = self.parent_scope(id) else {
            return (None, None, None);
        };
        let Some(&parent_idx) = self.scope_map.get(&parent_scope) else {
            return (Some(parent_scope), None, None);
        };
        let children = self.ordered_children(parent_idx);
        let mut focusable_siblings: SmallVec<[FocusId; 16]> = SmallVec::new();
        for child in children {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx) {
                        if let Some(entry) = self.nodes.get(node_idx as usize) {
                            focusable_siblings.push(entry.config.id);
                        }
                    }
                }
                ChildTarget::Scope(scope_idx) => {
                    if self.is_scope_entry_self_focusable(scope_idx) {
                        if let Some(entry) = self.scopes.get(scope_idx as usize) {
                            let scope_focus_id = entry.config.id.as_focus_id();
                            if !self.node_map.contains_key(&scope_focus_id) {
                                focusable_siblings.push(scope_focus_id);
                            }
                        }
                    }
                }
            }
        }

        let Some(pos) = focusable_siblings.iter().position(|&sib| sib == id) else {
            return (Some(parent_scope), None, None);
        };
        let prev = pos
            .checked_sub(1)
            .and_then(|i| focusable_siblings.get(i).copied());
        let next = focusable_siblings.get(pos + 1).copied();
        (Some(parent_scope), prev, next)
    }

    /// 查找作用域内首个可聚焦目标（按局部 `tab_index` 顺序深度优先；无子节点时回退到自聚焦自身）。
    #[must_use]
    pub fn first_focusable_in_scope(&self, scope: ScopeId) -> Option<FocusId> {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx(scope_idx, true, 0)
    }

    /// 查找作用域内首个满足谓词 `predicate` 的可聚焦目标（不含作用域自身，但包含可自聚焦子作用域）。
    #[must_use]
    pub(crate) fn first_focusable_child_in_scope_matching<F>(
        &self,
        scope: ScopeId,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx_matching(scope_idx, false, 0, predicate)
    }

    /// 查找作用域内首个满足谓词 `predicate` 的可聚焦目标（无子节点时可回退至自聚焦自身）。
    #[must_use]
    pub(crate) fn first_focusable_in_scope_matching<F>(
        &self,
        scope: ScopeId,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        let &scope_idx = self.scope_map.get(&scope)?;
        self.first_focusable_in_scope_idx_matching(scope_idx, true, 0, predicate)
    }

    /// 查找包含 `id` 且距离最近的带 [`RovingPolicy`] 的祖先作用域（不越过 `modal_root`）。
    #[must_use]
    pub fn nearest_roving_scope(
        &self,
        id: FocusId,
        modal_root: Option<ScopeId>,
    ) -> Option<(ScopeId, RovingPolicy)> {
        for anc in self.ancestors(id) {
            if let Some(modal) = modal_root {
                if !self.is_scope_within(anc, modal) {
                    break;
                }
            }
            if let Some(scope) = self.scope(anc) {
                if let Some(policy) = scope.roving {
                    if self.is_scope_enabled(anc) {
                        return Some((anc, policy));
                    }
                }
            }
        }
        None
    }

    /// 查找包含 `id` 且距离最近的启用了 2D 空间导航（XYFocus）的祖先作用域（不越过 `modal_root`）。
    #[must_use]
    pub fn nearest_directional_scope(
        &self,
        id: FocusId,
        modal_root: Option<ScopeId>,
    ) -> Option<(ScopeId, DirectionalNavigationMode)> {
        for anc in self.ancestors(id) {
            if let Some(modal) = modal_root {
                if !self.is_scope_within(anc, modal) {
                    break;
                }
            }
            if let Some(scope) = self.scope(anc)
                && scope.directional_navigation.is_enabled()
                && self.is_scope_enabled(anc)
            {
                return Some((anc, scope.directional_navigation));
            }
        }
        None
    }

    /// 收集漫游作用域内有序的可聚焦条目列表。
    #[must_use]
    pub fn roving_items(&self, scope: ScopeId) -> SmallVec<[FocusId; 16]> {
        let mut items = SmallVec::new();
        let Some(&scope_idx) = self.scope_map.get(&scope) else {
            return items;
        };
        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx) {
                        if let Some(entry) = self.nodes.get(node_idx as usize) {
                            items.push(entry.config.id);
                        }
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    if self.is_scope_entry_self_focusable(child_scope_idx) {
                        if let Some(entry) = self.scopes.get(child_scope_idx as usize) {
                            let scope_focus_id = entry.config.id.as_focus_id();
                            if !self.node_map.contains_key(&scope_focus_id) {
                                items.push(scope_focus_id);
                            }
                        }
                    }
                }
            }
        }
        items
    }

    /// 查找 `id` 在 `effective_root` 内部最近的 [`TabNavigationMode::Cycle`] 祖先作用域。
    #[must_use]
    pub(crate) fn nearest_cycle_scope(&self, id: FocusId, effective_root: ScopeId) -> ScopeId {
        for anc in self.ancestors(id) {
            if !self.is_scope_within(anc, effective_root) {
                break;
            }
            if anc == effective_root {
                return effective_root;
            }
            if let Some(scope) = self.scope(anc) {
                if scope.navigation == TabNavigationMode::Cycle && self.is_scope_enabled(anc) {
                    return anc;
                }
            }
        }
        effective_root
    }

    /// 扁平化收集 `traversal_root` 下的 `Tab` 停点列表。
    pub(crate) fn collect_tab_stops<F>(
        &self,
        traversal_root: ScopeId,
        current_focused: Option<FocusId>,
        escape_scope: Option<ScopeId>,
        last_focused_lookup: &F,
    ) -> TabStopWalk
    where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        let mut walk = TabStopWalk::default();
        let Some(&root_idx) = self.scope_map.get(&traversal_root) else {
            return walk;
        };
        self.walk_tab_stops(
            root_idx,
            true,
            current_focused,
            escape_scope,
            last_focused_lookup,
            &mut walk,
            0,
        );
        walk
    }

    /// Maximum recursive traversal depth in [`FocusTree`] to prevent call-stack
    /// overflow on pathologically deep scope hierarchies.
    const MAX_TRAVERSAL_DEPTH: usize = 256;

    /// 递归遍历作用域并按 `Local` / `Cycle` / `Once` 与局部 `tab_index` 产出 `Tab` 停点。
    #[expect(
        clippy::too_many_arguments,
        reason = "internal traversal helper carries bounded recursion depth"
    )]
    fn walk_tab_stops<F>(
        &self,
        scope_idx: u32,
        is_traversal_root: bool,
        current_focused: Option<FocusId>,
        escape_scope: Option<ScopeId>,
        last_focused_lookup: &F,
        walk: &mut TabStopWalk,
        depth: usize,
    ) where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return;
        }
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return;
        };
        if !entry.effective_enabled {
            return;
        }

        let scope_id = entry.config.id;
        let is_escape_target = escape_scope == Some(scope_id);
        let escape_start = walk.stops.len();

        // 非遍历根的 `Once` 作用域折叠为单个 Tab 停点。
        if !is_traversal_root && entry.config.navigation == TabNavigationMode::Once {
            let rep = if let Some(cur) = current_focused {
                if self.is_within_scope(cur, scope_id) {
                    if self.is_focusable(cur) {
                        Some(cur)
                    } else {
                        // 当前焦点虽仍位于该 `Once` 域内但已失活，记录插入点并尝试挑选仍存活的代表停点。
                        walk.current_insert_index = Some(walk.stops.len());
                        self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
                    }
                } else {
                    self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
                }
            } else {
                self.pick_once_representative(scope_idx, scope_id, last_focused_lookup)
            };

            if let Some(target) = rep {
                let idx = walk.stops.len();
                walk.stops.push(target);
                if current_focused == Some(target) {
                    walk.current_stop_index = Some(idx);
                    walk.current_insert_index = Some(idx);
                }
            }

            if is_escape_target {
                walk.escape_scope_range = Some((escape_start, walk.stops.len()));
            }
            return;
        }

        // 自聚焦作用域自身在子节点之前作为一个停点（避免与同 ID 叶子节点重复）。
        if entry.config.self_focusable {
            let scope_focus_id = scope_id.as_focus_id();
            if !self.node_map.contains_key(&scope_focus_id) {
                let idx = walk.stops.len();
                walk.stops.push(scope_focus_id);
                if current_focused == Some(scope_focus_id) {
                    walk.current_stop_index = Some(idx);
                    walk.current_insert_index = Some(idx);
                }
            }
        }

        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    let Some(node) = self.nodes.get(node_idx as usize) else {
                        continue;
                    };
                    let node_id = node.config.id;
                    if self.is_node_entry_tab_stop(node_idx) {
                        let idx = walk.stops.len();
                        walk.stops.push(node_id);
                        if current_focused == Some(node_id) {
                            walk.current_stop_index = Some(idx);
                            walk.current_insert_index = Some(idx);
                        }
                    } else if current_focused == Some(node_id) {
                        walk.current_insert_index = Some(walk.stops.len());
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    self.walk_tab_stops(
                        child_scope_idx,
                        false,
                        current_focused,
                        escape_scope,
                        last_focused_lookup,
                        walk,
                        depth + 1,
                    );
                }
            }
        }

        if is_escape_target {
            walk.escape_scope_range = Some((escape_start, walk.stops.len()));
        }
    }

    /// 为 [`TabNavigationMode::Once`] 作用域挑选代表停点：优先 `last_focused`，否则首个可聚焦目标。
    fn pick_once_representative<F>(
        &self,
        scope_idx: u32,
        scope_id: ScopeId,
        last_focused_lookup: &F,
    ) -> Option<FocusId>
    where
        F: Fn(ScopeId) -> Option<FocusId>,
    {
        if let Some(remembered) = last_focused_lookup(scope_id) {
            if self.is_focusable(remembered) && self.is_within_scope(remembered, scope_id) {
                return Some(remembered);
            }
        }
        self.first_focusable_in_scope_idx(scope_idx, true, 0)
    }

    /// 递归查找作用域内首个可聚焦目标。
    fn first_focusable_in_scope_idx(
        &self,
        scope_idx: u32,
        allow_self: bool,
        depth: usize,
    ) -> Option<FocusId> {
        self.first_focusable_in_scope_idx_matching(scope_idx, allow_self, depth, &|_| true)
    }

    /// 递归查找作用域内首个满足谓词 `predicate` 的可聚焦目标。
    fn first_focusable_in_scope_idx_matching<F>(
        &self,
        scope_idx: u32,
        allow_self: bool,
        depth: usize,
        predicate: &F,
    ) -> Option<FocusId>
    where
        F: Fn(FocusId) -> bool,
    {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return None;
        }
        let entry = self.scopes.get(scope_idx as usize)?;
        if !entry.effective_enabled {
            return None;
        }
        for child in self.ordered_children(scope_idx) {
            match child {
                ChildTarget::Node(node_idx) => {
                    if self.is_node_entry_focusable(node_idx)
                        && let Some(node) = self.nodes.get(node_idx as usize)
                        && predicate(node.config.id)
                    {
                        return Some(node.config.id);
                    }
                }
                ChildTarget::Scope(child_scope_idx) => {
                    if let Some(found) = self.first_focusable_in_scope_idx_matching(
                        child_scope_idx,
                        true,
                        depth + 1,
                        predicate,
                    ) {
                        return Some(found);
                    }
                }
            }
        }
        if allow_self && entry.config.self_focusable {
            let scope_focus_id = entry.config.id.as_focus_id();
            if !self.node_map.contains_key(&scope_focus_id) && predicate(scope_focus_id) {
                return Some(scope_focus_id);
            }
        }
        None
    }

    /// 递归按后序收集有效叶子 Landmark（子地标有效时折叠父地标）。
    fn collect_landmarks_recursive(
        &self,
        scope_idx: u32,
        depth: usize,
        out: &mut SmallVec<[ScopeId; 8]>,
    ) {
        if depth >= Self::MAX_TRAVERSAL_DEPTH {
            return;
        }
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return;
        };
        if !entry.effective_enabled {
            return;
        }
        let start_len = out.len();
        let mut link = entry.first_child;
        while let Some(link_idx) = link {
            if let Some(child_link) = self.child_links.get(link_idx as usize) {
                if let ChildTarget::Scope(child_scope_idx) = child_link.target {
                    self.collect_landmarks_recursive(child_scope_idx, depth + 1, out);
                }
                link = child_link.next;
            } else {
                break;
            }
        }
        if out.len() == start_len
            && entry.config.is_landmark
            && self
                .first_focusable_in_scope_idx(scope_idx, true, depth)
                .is_some()
        {
            out.push(entry.config.id);
        }
    }

    /// 返回指定作用域的子项列表；全 `tab_index == 0` 时走免排序快路径，否则执行稳定升序排序。
    fn ordered_children(&self, scope_idx: u32) -> SmallVec<[ChildTarget; 16]> {
        let mut children = SmallVec::new();
        let Some(entry) = self.scopes.get(scope_idx as usize) else {
            return children;
        };
        let mut link = entry.first_child;
        while let Some(link_idx) = link {
            if let Some(child_link) = self.child_links.get(link_idx as usize) {
                children.push(child_link.target);
                link = child_link.next;
            } else {
                break;
            }
        }
        if entry.has_nonzero_tab_index && children.len() > 1 {
            children.sort_by_key(|target| match *target {
                ChildTarget::Node(node_idx) => self
                    .nodes
                    .get(node_idx as usize)
                    .map_or(0, |n| n.config.tab_index),
                ChildTarget::Scope(_) => 0,
            });
        }
        children
    }

    /// 向父作用域的扁平子链表尾部追加一个子项。
    fn append_child(&mut self, parent_idx: u32, target: ChildTarget) {
        let Ok(link_idx) = u32::try_from(self.child_links.len()) else {
            return;
        };
        self.child_links.push(ChildLink { target, next: None });
        if let Some(parent) = self.scopes.get_mut(parent_idx as usize) {
            if let Some(last_idx) = parent.last_child {
                if let Some(last_link) = self.child_links.get_mut(last_idx as usize) {
                    last_link.next = Some(link_idx);
                }
            } else {
                parent.first_child = Some(link_idx);
            }
            parent.last_child = Some(link_idx);
        }
    }

    fn is_node_entry_focusable(&self, node_idx: u32) -> bool {
        let Some(node) = self.nodes.get(node_idx as usize) else {
            return false;
        };
        if node.effective_enabled {
            return true;
        }
        node.config.focusable_when_disabled
            && self
                .scopes
                .get(node.parent_scope as usize)
                .is_some_and(|parent| parent.effective_enabled)
    }

    fn is_node_entry_tab_stop(&self, node_idx: u32) -> bool {
        self.is_node_entry_focusable(node_idx)
            && self
                .nodes
                .get(node_idx as usize)
                .is_some_and(|node| node.config.tab_stop)
    }

    fn is_scope_entry_self_focusable(&self, scope_idx: u32) -> bool {
        self.scopes
            .get(scope_idx as usize)
            .is_some_and(|entry| entry.config.self_focusable && entry.effective_enabled)
    }

    fn mix_u64(&mut self, value: u64) {
        self.fingerprint ^= value;
        self.fingerprint = self.fingerprint.wrapping_mul(FNV_PRIME);
    }

    fn mix_opt_str(&mut self, value: Option<&str>) {
        match value {
            None => self.mix_u64(0),
            Some(s) => {
                self.mix_u64(1);
                self.mix_u64(s.len() as u64);
                for &b in s.as_bytes() {
                    self.mix_u64(u64::from(b));
                }
            }
        }
    }

    fn mix_scope_fingerprint(&mut self, tag: u64, scope: &FocusScope) {
        self.mix_u64(tag);
        self.mix_u64(scope.id.raw());
        let nav_bits = match scope.navigation {
            TabNavigationMode::Local => 0_u64,
            TabNavigationMode::Cycle => 1_u64,
            TabNavigationMode::Once => 2_u64,
        };
        let flags = nav_bits
            | (u64::from(scope.is_landmark) << 2)
            | (u64::from(scope.self_focusable) << 3)
            | (u64::from(scope.enabled) << 4)
            | (u64::from(scope.input_passthrough) << 5)
            | (u64::from(scope.key_capture.bits()) << 6);
        self.mix_u64(flags);
        match scope.roving {
            None => self.mix_u64(0),
            Some(RovingPolicy::Linear {
                orientation,
                wrap,
                activation,
            }) => {
                let orient_bits = match orientation {
                    RovingOrientation::Horizontal => 1_u64,
                    RovingOrientation::Vertical => 2_u64,
                    RovingOrientation::Both => 3_u64,
                };
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((1 << 8) | (act_bit << 4) | (orient_bits << 1) | u64::from(wrap));
            }
            Some(RovingPolicy::Grid {
                columns,
                wrap,
                activation,
            }) => {
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((2 << 8) | (act_bit << 4) | u64::from(wrap));
                self.mix_u64(columns as u64);
            }
            Some(RovingPolicy::Tree { wrap, activation }) => {
                let act_bit = match activation {
                    RovingActivation::ManualActivate => 0_u64,
                    RovingActivation::FollowFocus => 1_u64,
                };
                self.mix_u64((3 << 8) | (act_bit << 4) | u64::from(wrap));
            }
        }
        self.mix_opt_str(scope.shortcut_context);
    }

    fn mix_node_fingerprint(&mut self, node: &FocusNode) {
        self.mix_u64(5);
        self.mix_u64(node.id.raw());
        self.mix_u64(node.tab_index as u64);
        let text_bits = match node.text_input {
            TextInputMode::None => 0_u64,
            TextInputMode::Active { ime_allowed, .. } => 1_u64 | (u64::from(ime_allowed) << 1),
        };
        let activation_bits = match node.activation {
            ActivationPolicy::None => 0_u64,
            ActivationPolicy::Button => 1_u64,
            ActivationPolicy::Toggle => 2_u64,
            ActivationPolicy::Link => 3_u64,
            ActivationPolicy::Custom => 4_u64,
        };
        let flags = u64::from(node.tab_stop)
            | (u64::from(node.enabled) << 1)
            | (u64::from(node.focusable_when_disabled) << 2)
            | (text_bits << 3)
            | (activation_bits << 5)
            | (u64::from(node.input_passthrough) << 8);
        self.mix_u64(flags);
        self.mix_opt_str(node.shortcut_context);
    }
}

#[cfg(test)]
mod shortcut_context_tests {
    use super::*;

    #[test]
    fn collects_shortcut_contexts_from_outer_scope_to_focused_node() {
        let mut tree = FocusTree::new();
        let outer_scope = ScopeId::from_raw(100);
        let inner_scope = ScopeId::from_raw(200);
        let leaf = FocusId::new(300);

        tree.begin_scope(FocusScope::new(outer_scope).with_shortcut_context("Workspace"));
        tree.begin_scope(FocusScope::new(inner_scope).with_shortcut_context("ReorderableItem"));
        tree.push_node(FocusNode::new(leaf).with_shortcut_context("TextInput"));
        tree.end_scope();
        tree.end_scope();

        assert_eq!(tree.node_shortcut_context(leaf), Some("TextInput"));
        let collected = tree.shortcut_contexts(leaf);
        assert_eq!(
            collected.as_slice(),
            &[
                ("Workspace", outer_scope.as_focus_id()),
                ("ReorderableItem", inner_scope.as_focus_id()),
                ("TextInput", leaf),
            ]
        );
    }

    #[test]
    fn inner_duplicate_context_overrides_outer_target_owner() {
        let mut tree = FocusTree::new();
        let outer_scope = ScopeId::from_raw(10);
        let inner_node = FocusId::new(20);

        tree.begin_scope(FocusScope::new(outer_scope).with_shortcut_context("List"));
        tree.push_node(FocusNode::new(inner_node).with_shortcut_context("List"));
        tree.end_scope();

        let collected = tree.shortcut_contexts(inner_node);
        assert_eq!(collected.as_slice(), &[("List", inner_node)]);
    }

    #[test]
    fn shortcut_context_change_updates_tree_fingerprint() {
        let mut tree_a = FocusTree::new();
        tree_a.push_node(FocusNode::new(FocusId::new(1)).with_shortcut_context("List"));

        let mut tree_b = FocusTree::new();
        tree_b.push_node(FocusNode::new(FocusId::new(1)).with_shortcut_context("TreeView"));

        assert_ne!(tree_a.fingerprint(), tree_b.fingerprint());
    }

    #[test]
    fn deeply_nested_scopes_stay_bounded_without_stack_overflow() {
        let mut tree = FocusTree::new();
        let depth = FocusTree::MAX_TRAVERSAL_DEPTH + 32;
        for i in 1..=depth {
            tree.begin_scope(FocusScope::new(ScopeId::from_raw(i as u64)).with_landmark(true));
        }
        tree.push_node(FocusNode::new(FocusId::new(99_999)));
        for _ in 0..depth {
            tree.end_scope();
        }
        // None of the recursive traversals may overflow the stack.
        let walk = tree.collect_tab_stops(ScopeId::ROOT, None, None, &|_| None);
        assert!(walk.stops.is_empty());
        assert_eq!(tree.first_focusable_in_scope(ScopeId::ROOT), None);
        assert!(tree.landmarks(None).is_empty());
    }
}
