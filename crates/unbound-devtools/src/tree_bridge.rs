//! DevTools 三棵树（Elements / Frame / VRAM）与通用 `unbound-widgets::TreeView` 的桥接层。
//!
//! 统一封装：
//! 1. Elements / Frame / VRAM 三棵树的 `TreeRow` 森林构造（无任何深度硬截断）；
//! 2. `TreeViewState` 展开态同步、`reveal_node` 自动展开并滚动定位（含首帧 `pending_reveal` 延迟消费）；
//! 3. 批量展开/折叠与「展开到指定深度」上下文菜单动作分发（强制 `snap_all_animations()` 守住 ADR-0071）；
//! 4. 将 `unbound_widgets::build_tree_context_menu_items` 产出的原生级联 `MenuItem` 转换为
//!    `DevToolsContextMenuItem`（支持二级子菜单）。

use rustc_hash::{FxHashMap, FxHashSet};
use std::ops::{Deref, DerefMut};
use unbound_gpu::{RenderFrameCapture, VramCategory};
use unbound_math::{Rect, Vec2};
use unbound_widgets::menu::MenuItem;
use unbound_widgets::{
    RevealAlign, TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID, TreeContextMenuContext,
    TreeRevealOptions, TreeRow, TreeViewContextAction, TreeViewDensity, TreeViewDesc,
    build_tree_context_menu_items,
};

use super::vram_emit::{
    VramRowsContext, VramVisibleRow, VramVisibleRowKind, build_visible_rows_with_subs,
};
use super::{
    DevToolsContextAction, DevToolsContextMenuItem, DevToolsPanel, DevToolsSnapshot, DevToolsState,
    DevToolsStrings, VramSelection, VramViewMode,
};

/// 对 `unbound_widgets::TreeViewState` 的轻量可克隆封装（供 `DevToolsState` 保持 `Clone + Debug` 语义）。
#[derive(Debug)]
pub struct DevToolsTreeState(pub unbound_widgets::TreeViewState);

impl Default for DevToolsTreeState {
    fn default() -> Self {
        Self(unbound_widgets::TreeViewState::new(
            unbound_widgets::tree_view::TREE_ROW_DENSE,
        ))
    }
}

impl Clone for DevToolsTreeState {
    fn clone(&self) -> Self {
        let mut next =
            unbound_widgets::TreeViewState::new(unbound_widgets::tree_view::TREE_ROW_DENSE);
        next.scroll.set_offset_unclamped(self.0.scroll.offset());
        next.selected = self.0.selected.clone();
        next.focused = self.0.focused;
        next.hovered = self.0.hovered;
        next.context_target = self.0.context_target;
        Self(next)
    }
}

impl Deref for DevToolsTreeState {
    type Target = unbound_widgets::TreeViewState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for DevToolsTreeState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl DevToolsTreeState {
    /// 无动画同步展开键集合（适用于只读绘制前的局部克隆态）。
    pub fn sync_expanded(&mut self, expanded: &FxHashSet<u64>) {
        let stale: Vec<u64> = self
            .0
            .visible_order()
            .iter()
            .filter(|r| self.0.tree.is_expanded(r.id) && !expanded.contains(&r.id))
            .map(|r| r.id)
            .collect();
        for id in stale {
            self.0.tree.set_expanded(id, false);
        }
        for &id in expanded {
            self.0.tree.set_expanded(id, true);
        }
    }

    /// 设置垂直滚动偏移（保留当前水平偏移，无动画瞬切）。
    pub fn set_scroll_offset(&mut self, y: f32) {
        let cur_x = self.0.scroll.offset().x;
        self.0.scroll.set_offset_unclamped(Vec2::new(cur_x, y));
    }

    /// 计算并返回当前视口内的可见树行布局。
    pub fn visible_rows(&mut self, desc: &TreeViewDesc) -> Vec<unbound_widgets::TreeViewRow> {
        self.0.rows(desc)
    }
}

/// VRAM 树分类节点高位标签（稳定 `occurrence_key` 命名空间）。
pub const VRAM_TREE_CAT_TAG: u64 = 0x1000_0000_0000_0000;
/// VRAM 树资源节点高位标签（稳定 `occurrence_key` 命名空间）。
pub const VRAM_TREE_RES_TAG: u64 = 0x2000_0000_0000_0000;
/// VRAM 树图集子项节点高位标签（稳定 `occurrence_key` 命名空间）。
pub const VRAM_TREE_SUB_TAG: u64 = 0x3000_0000_0000_0000;
/// VRAM 树「显示全部」分页叶动作行高位标签。
pub const VRAM_TREE_SHOW_ALL_TAG: u64 = 0x4000_0000_0000_0000;
/// VRAM 树空分类占位行高位标签。
pub const VRAM_TREE_EMPTY_TAG: u64 = 0x5000_0000_0000_0000;
const VRAM_TREE_TAG_MASK: u64 = 0xF000_0000_0000_0000;
const VRAM_TREE_PAYLOAD_MASK: u64 = 0x0FFF_FFFF_FFFF_FFFF;

/// 编码 VRAM 分类节点的稳定 `TreeView` 出现键。
#[must_use]
pub const fn vram_tree_category_key(cat: VramCategory) -> u64 {
    VRAM_TREE_CAT_TAG | (cat.index() as u64)
}

/// 编码 VRAM 资源节点的稳定 `TreeView` 出现键。
#[must_use]
pub const fn vram_tree_resource_key(resource_id: u64) -> u64 {
    VRAM_TREE_RES_TAG | (resource_id & VRAM_TREE_PAYLOAD_MASK)
}

/// 编码 VRAM 图集子项节点的稳定 `TreeView` 出现键。
#[must_use]
pub const fn vram_tree_sub_item_key(resource_id: u64, sub_item_index: u32) -> u64 {
    VRAM_TREE_SUB_TAG
        | (((resource_id & 0x0FFF_FFFF) << 28) | ((sub_item_index as u64) & 0x0FFF_FFFF))
}

/// 编码 VRAM 分页「Show all」叶动作行的稳定 `TreeView` 出现键。
#[must_use]
pub const fn vram_tree_show_all_key(resource_id: u64) -> u64 {
    VRAM_TREE_SHOW_ALL_TAG | (resource_id & VRAM_TREE_PAYLOAD_MASK)
}

/// 编码 VRAM 空分类占位行的稳定 `TreeView` 出现键。
#[must_use]
pub const fn vram_tree_empty_category_key(cat: VramCategory) -> u64 {
    VRAM_TREE_EMPTY_TAG | (cat.index() as u64)
}

/// 将 `VramSelection` 映射为 VRAM 树的稳定 `occurrence_key`。
#[must_use]
pub const fn vram_selection_tree_key(sel: VramSelection) -> u64 {
    match sel {
        VramSelection::Category(cat) => vram_tree_category_key(cat),
        VramSelection::Resource(res_id) => vram_tree_resource_key(res_id),
        VramSelection::SubItem {
            resource_id,
            sub_item_index,
        } => vram_tree_sub_item_key(resource_id, sub_item_index),
        VramSelection::UncapPage(res_id) => vram_tree_show_all_key(res_id),
    }
}

/// 供 `TreeViewState` 使用的只读树森林视图（根节点切片 + 子节点映射表）。
#[derive(Clone, Debug, Default)]
pub struct DevToolsTreeForest {
    /// 顶层根节点列表（`depth == 0`）。
    pub roots: Vec<TreeRow>,
    /// 父节点 `occurrence_key` 到直接子节点列表的映射。
    pub children: FxHashMap<u64, Vec<TreeRow>>,
}

impl DevToolsTreeForest {
    /// 获取指定父节点的直接子节点列表。
    #[must_use]
    pub fn children_of(&self, parent_id: u64) -> Vec<TreeRow> {
        self.children.get(&parent_id).cloned().unwrap_or_default()
    }

    /// 统计目标节点所在层级是否存在可展开/折叠的同级节点。
    #[must_use]
    pub fn has_expandable_siblings(&self, target_id: u64) -> bool {
        if self.roots.iter().any(|r| r.id == target_id) {
            return self.roots.iter().any(|r| r.has_children);
        }
        for siblings in self.children.values() {
            if siblings.iter().any(|r| r.id == target_id) {
                return siblings.iter().any(|r| r.has_children);
            }
        }
        false
    }

    /// 计算全树最大深度（无截断上限）。
    #[must_use]
    pub fn max_depth(&self) -> u16 {
        let mut best = 0u16;
        for r in &self.roots {
            best = best.max(r.depth);
        }
        for list in self.children.values() {
            for r in list {
                best = best.max(r.depth);
            }
        }
        best
    }
}

/// 构造 Elements 面板标准 `TreeViewDesc`（`Dense 24px` + 水平滚动开启 + 缩进参考线）。
#[must_use]
pub fn elements_tree_desc(rect: Rect, _z: u16) -> TreeViewDesc {
    TreeViewDesc::new(rect)
        .with_density(TreeViewDensity::Dense)
        .with_horizontal_scroll(true)
        .with_indent_guides(true)
        .with_selection_indicator(true)
}

/// 构造 Frame 面板标准 `TreeViewDesc`（`Dense 24px` + 水平滚动开启 + 缩进参考线）。
#[must_use]
pub fn frame_tree_desc(rect: Rect, _z: u16) -> TreeViewDesc {
    TreeViewDesc::new(rect)
        .with_density(TreeViewDensity::Dense)
        .with_horizontal_scroll(true)
        .with_indent_guides(true)
        .with_selection_indicator(true)
}

/// 构造 VRAM 面板标准 `TreeViewDesc`（`Dense 24px` + 水平滚动开启 + 缩进参考线）。
#[must_use]
pub fn vram_tree_desc(rect: Rect, _z: u16) -> TreeViewDesc {
    TreeViewDesc::new(rect)
        .with_density(TreeViewDensity::Dense)
        .with_horizontal_scroll(true)
        .with_indent_guides(true)
        .with_selection_indicator(true)
}

/// 将 `DevToolsSnapshot::nodes` 构建为无深度截断的 `DevToolsTreeForest`（支持搜索过滤保留祖先）。
#[must_use]
pub fn build_elements_tree_forest(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> (DevToolsTreeForest, FxHashMap<u64, usize>) {
    let mut key_to_idx: FxHashMap<u64, usize> =
        FxHashMap::with_capacity_and_hasher(snapshot.nodes.len(), Default::default());
    for (idx, node) in snapshot.nodes.iter().enumerate() {
        key_to_idx.entry(node.key).or_insert(idx);
    }

    let query = state.search_query().trim();
    let allowed: Option<FxHashSet<usize>> = if query.is_empty() {
        None
    } else {
        let vis = state.visible_tree_row_indices(&snapshot.nodes);
        Some(vis.into_iter().collect())
    };

    // 先收集每个父节点下的子节点索引，避免因过滤导致 `has_children` 失准。
    let mut raw_children: FxHashMap<u64, Vec<usize>> = FxHashMap::default();
    let mut root_indices: Vec<usize> = Vec::new();
    for (idx, node) in snapshot.nodes.iter().enumerate() {
        if let Some(ref set) = allowed
            && !set.contains(&idx)
        {
            continue;
        }
        match node.parent_key {
            Some(pk)
                if key_to_idx.contains_key(&pk)
                    && allowed.as_ref().is_none_or(|s| {
                        key_to_idx.get(&pk).is_some_and(|p_idx| s.contains(p_idx))
                    }) =>
            {
                raw_children.entry(pk).or_default().push(idx);
            }
            _ => root_indices.push(idx),
        }
    }

    let mut forest = DevToolsTreeForest::default();
    forest.roots.reserve(root_indices.len());
    for &idx in &root_indices {
        let node = &snapshot.nodes[idx];
        let has_children = raw_children.get(&node.key).is_some_and(|c| !c.is_empty());
        forest
            .roots
            .push(TreeRow::new(node.key, node.depth, has_children));
    }
    forest.children.reserve(raw_children.len());
    for (&parent_key, child_indices) in &raw_children {
        let rows = child_indices
            .iter()
            .map(|&c_idx| {
                let node = &snapshot.nodes[c_idx];
                let has_children = if allowed.is_some() {
                    raw_children.get(&node.key).is_some_and(|c| !c.is_empty())
                } else {
                    node.has_children
                };
                TreeRow::new(node.key, node.depth, has_children)
            })
            .collect();
        forest.children.insert(parent_key, rows);
    }

    (forest, key_to_idx)
}

/// 将 `RenderFrameCapture::events` 构建为无深度截断的 `DevToolsTreeForest`（带循环保护）。
#[must_use]
pub fn build_frame_events_tree_forest(
    capture: &RenderFrameCapture,
    search_query: &str,
) -> (DevToolsTreeForest, FxHashMap<u32, usize>) {
    let mut id_to_idx: FxHashMap<u32, usize> =
        FxHashMap::with_capacity_and_hasher(capture.events.len(), Default::default());
    for (idx, ev) in capture.events.iter().enumerate() {
        id_to_idx.entry(ev.event_id).or_insert(idx);
    }

    let query = search_query.trim();
    let mut visited = FxHashSet::default();
    let allowed: Option<FxHashSet<u32>> = if query.is_empty() {
        None
    } else {
        let mut keep = FxHashSet::default();
        let mut id_buf = [0u8; 10];
        for ev in &capture.events {
            let name_match = crate::contains_ascii_ignore_case(&ev.name, query);
            let id_match =
                !name_match && crate::format_u32_stack(ev.event_id, &mut id_buf).contains(query);
            if name_match || id_match {
                keep.insert(ev.event_id);
                let mut cur = ev.parent_id;
                visited.clear();
                while let Some(pid) = cur {
                    if !visited.insert(pid) || !keep.insert(pid) {
                        break;
                    }
                    cur = id_to_idx
                        .get(&pid)
                        .and_then(|&p_idx| capture.events[p_idx].parent_id);
                }
            }
        }
        Some(keep)
    };

    // 预计算无深度截断的真实深度（复用 visited 集合并记忆化，O(N) 且内置环路保护）。
    let mut depths: Vec<Option<u16>> = vec![None; capture.events.len()];
    let mut chain: Vec<usize> = Vec::new();
    for start_idx in 0..capture.events.len() {
        if depths[start_idx].is_some() {
            continue;
        }
        visited.clear();
        chain.clear();
        let mut cur_idx = start_idx;
        let mut base_depth = 0u16;
        loop {
            if let Some(known) = depths[cur_idx] {
                base_depth = known.saturating_add(1);
                break;
            }
            let ev_id = capture.events[cur_idx].event_id;
            if !visited.insert(ev_id) {
                break;
            }
            chain.push(cur_idx);
            let Some(pid) = capture.events[cur_idx].parent_id else {
                break;
            };
            if let Some(&p_idx) = id_to_idx.get(&pid) {
                if !visited.contains(&pid) {
                    cur_idx = p_idx;
                } else {
                    break;
                }
            } else {
                // 父事件不在快照中但仍计入一层缩进，与原逐跳逻辑保持完全一致。
                base_depth = 1;
                break;
            }
        }
        for (offset, &idx) in chain.iter().rev().enumerate() {
            let d = base_depth.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
            depths[idx] = Some(d);
        }
    }
    let compute_depth = |ev_idx: usize| -> u16 { depths[ev_idx].unwrap_or(0) };

    let mut raw_children: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
    let mut root_indices: Vec<usize> = Vec::new();
    for (idx, ev) in capture.events.iter().enumerate() {
        if let Some(ref set) = allowed
            && !set.contains(&ev.event_id)
        {
            continue;
        }
        match ev.parent_id {
            Some(pid)
                if id_to_idx.contains_key(&pid)
                    && allowed.as_ref().is_none_or(|s| s.contains(&pid)) =>
            {
                raw_children.entry(pid).or_default().push(idx);
            }
            _ => root_indices.push(idx),
        }
    }

    let mut forest = DevToolsTreeForest::default();
    for &idx in &root_indices {
        let ev = &capture.events[idx];
        let depth = compute_depth(idx);
        let has_children = raw_children
            .get(&ev.event_id)
            .is_some_and(|c| !c.is_empty());
        forest
            .roots
            .push(TreeRow::new(u64::from(ev.event_id), depth, has_children));
    }
    for (pid, child_indices) in &raw_children {
        let rows = child_indices
            .iter()
            .map(|&c_idx| {
                let ev = &capture.events[c_idx];
                let depth = compute_depth(c_idx);
                let has_children = raw_children
                    .get(&ev.event_id)
                    .is_some_and(|c| !c.is_empty());
                TreeRow::new(u64::from(ev.event_id), depth, has_children)
            })
            .collect();
        forest.children.insert(u64::from(*pid), rows);
    }

    (forest, id_to_idx)
}

/// 将 VRAM 3 层可见结构（Category -> Resource -> SubItem / SubItemShowAll / EmptyCategory）
/// 构建为 `DevToolsTreeForest` 及 `occurrence_key -> (visible_index, VramVisibleRow)` 映射。
#[must_use]
pub(crate) fn build_vram_tree_forest(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> (
    DevToolsTreeForest,
    FxHashMap<u64, (usize, VramVisibleRow)>,
    Vec<VramVisibleRow>,
) {
    let Some(inv) = snapshot.vram_inventory.as_ref() else {
        return (
            DevToolsTreeForest::default(),
            FxHashMap::default(),
            Vec::new(),
        );
    };
    let strings = &DevToolsStrings::for_locale(state.locale);
    let ctx = VramRowsContext {
        snapshot: inv,
        sub_items_map: &snapshot.vram_sub_items,
    };
    let visible_rows = build_visible_rows_with_subs(&ctx, state, strings);
    let mut forest = DevToolsTreeForest::default();
    let mut key_to_row: FxHashMap<u64, (usize, VramVisibleRow)> = FxHashMap::default();

    // 为了让 `TreeViewState` 具备完整的 3 层折叠/展开结构，同时构造所有分类及其资源/子项节点。
    // 当分类未展开时，仅需在 `children` 放入其资源节点，由 `TreeViewState` 自身的展开集合决定可见性。
    let mut expanded_all_probe = state.clone();
    for cat in VramCategory::ALL {
        expanded_all_probe.vram.expanded_categories.insert(cat);
    }
    for res in &inv.resources {
        if snapshot
            .vram_sub_items
            .get(&res.id)
            .is_some_and(|s| !s.is_empty())
        {
            expanded_all_probe.vram.expanded_pages.insert(res.id);
        }
    }
    let full_rows = build_visible_rows_with_subs(&ctx, &expanded_all_probe, strings);

    // 建 vis_idx 查表（与 `VramRow(vis_idx)` 严格一致）
    let mut visible_key_to_vis_idx: FxHashMap<u64, usize> = FxHashMap::default();
    let mut vis_cur_cat: Option<VramCategory> = None;
    for (vis_idx, row) in visible_rows.iter().enumerate() {
        if let VramVisibleRow::Category { category, .. } = *row {
            vis_cur_cat = Some(category);
        }
        let k = vram_visible_row_tree_key(inv, *row, vis_cur_cat);
        visible_key_to_vis_idx.insert(k, vis_idx);
        key_to_row.insert(k, (vis_idx, *row));
    }

    let mut cur_cat_key: Option<u64> = None;
    let mut cur_res_key: Option<u64> = None;
    for row in &full_rows {
        let cur_cat = cur_cat_key.and_then(|ck| {
            let idx = (ck & VRAM_TREE_PAYLOAD_MASK) as usize;
            VramCategory::ALL.get(idx).copied()
        });
        let k = vram_visible_row_tree_key(inv, *row, cur_cat);
        key_to_row.entry(k).or_insert((usize::MAX, *row));
        match *row {
            VramVisibleRow::Category { category, .. } => {
                let ck = vram_tree_category_key(category);
                cur_cat_key = Some(ck);
                cur_res_key = None;
                forest.roots.push(TreeRow::new(ck, 0, true));
            }
            VramVisibleRow::EmptyCategory { .. } => {
                if let Some(ck) = cur_cat_key {
                    let ek = cur_cat.map_or(VRAM_TREE_EMPTY_TAG, vram_tree_empty_category_key);
                    forest
                        .children
                        .entry(ck)
                        .or_default()
                        .push(TreeRow::new(ek, 1, false));
                }
            }
            VramVisibleRow::Resource {
                resource_index,
                depth,
                has_children,
                ..
            } => {
                let res_id = inv.resources[resource_index].id;
                let rk = vram_tree_resource_key(res_id);
                cur_res_key = Some(rk);
                let tree_row = TreeRow::new(rk, depth, has_children);
                if depth == 0 {
                    forest.roots.push(tree_row);
                } else if let Some(ck) = cur_cat_key {
                    forest.children.entry(ck).or_default().push(tree_row);
                } else {
                    forest.roots.push(tree_row);
                }
            }
            VramVisibleRow::SubItem {
                resource_id,
                sub_item_index,
                depth,
            } => {
                let sk = vram_tree_sub_item_key(resource_id, sub_item_index);
                let tree_row = TreeRow::new(sk, depth, false);
                if let Some(rk) = cur_res_key {
                    forest.children.entry(rk).or_default().push(tree_row);
                }
            }
            VramVisibleRow::SubItemShowAll {
                resource_id, depth, ..
            } => {
                let ak = vram_tree_show_all_key(resource_id);
                let tree_row = TreeRow::new(ak, depth, false);
                if let Some(rk) = cur_res_key {
                    forest.children.entry(rk).or_default().push(tree_row);
                }
            }
        }
    }

    (forest, key_to_row, visible_rows)
}

/// 将单条 `VramVisibleRow` 转换为稳定的 `TreeView` `occurrence_key`。
#[must_use]
pub(crate) fn vram_visible_row_tree_key(
    inv: &unbound_gpu::GpuVramInventorySnapshot,
    row: VramVisibleRow,
    parent_category: Option<VramCategory>,
) -> u64 {
    match row {
        VramVisibleRow::Category { category, .. } => vram_tree_category_key(category),
        VramVisibleRow::Resource { resource_index, .. } => {
            vram_tree_resource_key(inv.resources[resource_index].id)
        }
        VramVisibleRow::SubItem {
            resource_id,
            sub_item_index,
            ..
        } => vram_tree_sub_item_key(resource_id, sub_item_index),
        VramVisibleRow::SubItemShowAll { resource_id, .. } => vram_tree_show_all_key(resource_id),
        VramVisibleRow::EmptyCategory { .. } => {
            parent_category.map_or(VRAM_TREE_EMPTY_TAG, vram_tree_empty_category_key)
        }
    }
}

/// 将 `unbound_widgets::build_tree_context_menu_items` 产出的原生级联 `MenuItem` 列表
/// 转换为 `DevToolsContextMenuItem` 列表（保留分组分隔符与「展开到指定深度」二级子菜单）。
#[must_use]
pub fn tree_context_menu_items_to_devtools(
    items: Vec<MenuItem>,
    separator_before_first: bool,
) -> Vec<DevToolsContextMenuItem> {
    let mut out = Vec::with_capacity(items.len());
    let mut pending_sep = separator_before_first;
    for mi in items {
        if mi.separator {
            pending_sep = true;
            continue;
        }
        let id_str = mi.id.as_ref().map(|id| id.0.as_str()).unwrap_or("");
        if id_str == TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID || mi.has_submenu() {
            let children =
                tree_context_menu_items_to_devtools(mi.submenu.unwrap_or_default(), false);
            if !children.is_empty() {
                out.push(DevToolsContextMenuItem {
                    action: DevToolsContextAction::TreeAction(TreeViewContextAction::ExpandAll),
                    label: mi.label,
                    enabled: !mi.disabled,
                    separator_before: pending_sep,
                    submenu: children,
                });
                pending_sep = false;
            }
            continue;
        }
        if let Some(act) = TreeViewContextAction::from_menu_id(id_str) {
            out.push(DevToolsContextMenuItem {
                action: DevToolsContextAction::TreeAction(act),
                label: mi.label,
                enabled: !mi.disabled,
                separator_before: pending_sep,
                submenu: Vec::new(),
            });
            pending_sep = false;
        }
    }
    out
}

/// 基于 `TreeContextMenuContext` 与当前语言构建标准树级联右键菜单项列表。
#[must_use]
pub fn build_devtools_tree_menu_items(
    ctx: TreeContextMenuContext,
    strings: &DevToolsStrings,
    separator_before_first: bool,
) -> Vec<DevToolsContextMenuItem> {
    let raw = build_tree_context_menu_items(ctx, |lbl| strings.tree_context_menu_label(lbl));
    tree_context_menu_items_to_devtools(raw, separator_before_first)
}

impl DevToolsState {
    /// 判断三棵树当前是否存在进行中的补间动画（ADR-0071 静止零空转真源）。
    ///
    /// 仅当前激活面板对应的树允许请求续帧；批量操作与切面板后均为 `false`。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        if !self.open {
            return false;
        }
        if self.panel_tabs_state.is_animating() {
            return true;
        }
        match self.active_panel {
            DevToolsPanel::Elements => self.elements_tree.is_animating(),
            DevToolsPanel::Frame => self.frame.events_tree.is_animating(),
            DevToolsPanel::Vram => self.vram.resource_tree.is_animating(),
            DevToolsPanel::Console | DevToolsPanel::Performance => false,
        }
    }

    /// 立即对齐并终止三棵树的全部进行中动画（切面板、关闭面板或批量展开折叠时调用，守住 ADR-0071）。
    pub fn snap_all_tree_animations(&mut self) {
        self.elements_tree.snap_all_animations();
        self.frame.events_tree.snap_all_animations();
        self.vram.resource_tree.snap_all_animations();
    }

    /// 将当前帧快照同步至激活面板的 `TreeViewState`（重建扁平化行、消费 `pending_reveal` 延迟票据并同步滚动偏移）。
    pub fn prepare_trees_for_frame(&mut self, snapshot: &DevToolsSnapshot) {
        if !self.open {
            return;
        }
        let layout = crate::compute_panel_layout(self, snapshot.viewport);
        match self.active_panel {
            DevToolsPanel::Elements => {
                self.sync_elements_tree(snapshot, Some(layout.tree_rect));
            }
            DevToolsPanel::Frame => {
                if let Some(cap) = snapshot.active_frame_capture.as_ref() {
                    let fl = super::compute_frame_panel_layout(&layout, self, false);
                    let list_rect = if fl.events_rect.size.y > 0.0 {
                        Some(fl.events_rect)
                    } else {
                        None
                    };
                    self.sync_frame_events_tree(cap, list_rect);
                }
            }
            DevToolsPanel::Vram => {
                if self.vram.view_mode == VramViewMode::Tree {
                    let list_rect = if layout.tree_rect.size.y > 0.0 {
                        Some(layout.tree_rect)
                    } else {
                        None
                    };
                    self.sync_vram_tree(snapshot, list_rect);
                }
            }
            DevToolsPanel::Console | DevToolsPanel::Performance => {}
        }
        let dt_secs = self.list_transitions.pending_dt_secs;
        let policy = self.list_transitions.motion_policy;
        let _ = self.step_layout_transitions(snapshot, dt_secs, policy);
    }

    /// 同步 Elements 树至 `self.elements_tree`，可选传入当前帧视口以消费 `pending_reveal`。
    pub fn sync_elements_tree(&mut self, snapshot: &DevToolsSnapshot, tree_rect: Option<Rect>) {
        let (forest, _key_to_idx) = build_elements_tree_forest(snapshot, self);
        let search_active = !self.search_query().trim().is_empty();

        // 将 `expanded_keys`（及默认根节点展开规则）无动画同步至 `elements_tree`。
        for node in &snapshot.nodes {
            if node.has_children {
                let should_expand = search_active || self.is_node_expanded(node);
                self.elements_tree
                    .set_expanded(node.key, should_expand, &forest.roots, |pid| {
                        forest.children_of(pid)
                    });
            }
        }
        self.elements_tree
            .rebuild(&forest.roots, |pid| forest.children_of(pid));
        self.elements_tree.snap_all_animations();

        // 同步旧滚动状态（若宿主通过 `tree_scroll` 更新了滚动偏移）。
        let cur_tree_off = self.tree_scroll.offset();
        if !self.elements_tree.has_pending_reveal()
            && self.pending_elements_reveal.is_none()
            && (self.elements_tree.scroll.offset() - cur_tree_off).length_squared() > 0.01
        {
            self.elements_tree.scroll.set_offset_unclamped(cur_tree_off);
        }

        // 若有待定位节点，立即触发 `reveal_node`（支持 `viewport_height == 0.0` 延迟消费）。
        if let Some(target_key) = self.pending_elements_reveal.take() {
            let _ = self.elements_tree.reveal_node(
                target_key,
                &forest.roots,
                |pid| forest.children_of(pid),
                TreeRevealOptions::instant(RevealAlign::Center),
            );
            self.sync_expanded_keys_from_elements_tree(snapshot);
        }

        // 若当前帧已知视口矩形，调用 `rows(&desc)` 消费 `pending_reveal` 并更新视口宽高与滚动钳制。
        if let Some(rect) = tree_rect
            && rect.size.x > 1.0
            && rect.size.y > 1.0
        {
            let desc = elements_tree_desc(rect, 0);
            self.elements_tree.set_viewport_width(rect.size.x);
            let _ = self.elements_tree.rows(&desc);
            self.tree_scroll
                .set_offset_unclamped(self.elements_tree.scroll_offset_xy());
        }
    }

    /// 选中并自动展开祖先、滚动定位至 Elements 树目标节点（支持首帧未布局场景 `pending_reveal`）。
    pub fn reveal_elements_node(&mut self, snapshot: &DevToolsSnapshot, node_key: u64) -> bool {
        self.expand_ancestors_of(node_key, &snapshot.nodes);
        let (forest, key_to_idx) = build_elements_tree_forest(snapshot, self);
        if !key_to_idx.contains_key(&node_key) {
            self.pending_elements_reveal = Some(node_key);
            return false;
        }
        let search_active = !self.search_query().trim().is_empty();
        for node in &snapshot.nodes {
            if node.has_children {
                let should_expand = search_active || self.is_node_expanded(node);
                self.elements_tree
                    .set_expanded(node.key, should_expand, &forest.roots, |pid| {
                        forest.children_of(pid)
                    });
            }
        }
        self.elements_tree
            .rebuild(&forest.roots, |pid| forest.children_of(pid));
        let revealed = self.elements_tree.reveal_node(
            node_key,
            &forest.roots,
            |pid| forest.children_of(pid),
            TreeRevealOptions::instant(RevealAlign::Center),
        );
        self.elements_tree.snap_all_animations();
        self.sync_expanded_keys_from_elements_tree(snapshot);
        self.tree_scroll
            .set_offset_unclamped(self.elements_tree.scroll_offset_xy());
        revealed
    }

    /// 将 `elements_tree` 的展开集合反向同步至 `expanded_keys` 与 `initialized_roots`。
    fn sync_expanded_keys_from_elements_tree(&mut self, snapshot: &DevToolsSnapshot) {
        self.has_toggled_any = true;
        for node in &snapshot.nodes {
            if node.has_children {
                self.initialized_roots.insert(node.key);
                if self.elements_tree.tree.is_expanded(node.key) {
                    self.expanded_keys.insert(node.key);
                } else {
                    self.expanded_keys.remove(&node.key);
                }
            }
        }
    }

    /// 在 Elements 树上执行通用 `TreeViewContextAction`（批量操作强制 `snap_all_animations()`）。
    pub fn apply_elements_tree_context_action(
        &mut self,
        snapshot: &DevToolsSnapshot,
        node_idx: usize,
        action: TreeViewContextAction,
    ) -> bool {
        let Some(node) = snapshot.nodes.get(node_idx) else {
            return false;
        };
        let target_key = node.key;
        self.sync_elements_tree(snapshot, None);
        let (forest, _) = build_elements_tree_forest(snapshot, self);
        let changed =
            self.elements_tree
                .apply_context_action(action, target_key, &forest.roots, |pid| {
                    forest.children_of(pid)
                });
        self.elements_tree.snap_all_animations();
        self.sync_expanded_keys_from_elements_tree(snapshot);
        self.tree_scroll
            .set_offset_unclamped(self.elements_tree.scroll_offset_xy());
        changed
    }

    /// 同步 Frame 事件树至 `self.frame.events_tree`，并消费 `pending_reveal`。
    pub fn sync_frame_events_tree(
        &mut self,
        capture: &RenderFrameCapture,
        list_rect: Option<Rect>,
    ) {
        let (forest, _id_to_idx) =
            build_frame_events_tree_forest(capture, &self.frame.search_query);
        let search_active = !self.frame.search_query.trim().is_empty();

        // Frame 事件树默认全展开，仅 `collapsed_event_ids` 内的父事件折叠。
        for ev in &capture.events {
            let key = u64::from(ev.event_id);
            if forest.children.contains_key(&key) {
                let should_expand =
                    search_active || !self.frame.collapsed_event_ids.contains(&ev.event_id);
                self.frame
                    .events_tree
                    .set_expanded(key, should_expand, &forest.roots, |pid| {
                        forest.children_of(pid)
                    });
            }
        }
        self.frame
            .events_tree
            .rebuild(&forest.roots, |pid| forest.children_of(pid));
        self.frame.events_tree.snap_all_animations();

        let cur_off = self.frame.events_scroll.offset();
        if !self.frame.events_tree.has_pending_reveal()
            && self.frame.pending_reveal_event_id.is_none()
            && (self.frame.events_tree.scroll.offset() - cur_off).length_squared() > 0.01
        {
            self.frame.events_tree.scroll.set_offset_unclamped(cur_off);
        }

        if let Some(ev_id) = self.frame.pending_reveal_event_id.take() {
            let _ = self.frame.events_tree.reveal_node(
                u64::from(ev_id),
                &forest.roots,
                |pid| forest.children_of(pid),
                TreeRevealOptions::instant(RevealAlign::Center),
            );
            self.sync_collapsed_event_ids_from_frame_tree(capture, &forest);
        }

        if let Some(rect) = list_rect
            && rect.size.x > 1.0
            && rect.size.y > 1.0
        {
            let desc = frame_tree_desc(rect, 0);
            self.frame.events_tree.set_viewport_width(rect.size.x);
            let _ = self.frame.events_tree.rows(&desc);
            self.frame
                .events_scroll
                .set_offset_unclamped(self.frame.events_tree.scroll_offset_xy());
        }
    }

    /// 定位并自动展开祖先、滚动至 Frame 事件树目标事件（供「Locate in Frame」与键盘/点击定位使用）。
    pub fn reveal_frame_event(&mut self, capture: &RenderFrameCapture, event_id: u32) -> bool {
        // 先展开所有祖先并移除 `collapsed_event_ids` 阻塞。
        let mut id_to_parent: FxHashMap<u32, Option<u32>> = FxHashMap::default();
        for ev in &capture.events {
            id_to_parent.insert(ev.event_id, ev.parent_id);
        }
        let mut cur = id_to_parent.get(&event_id).copied().flatten();
        let mut visited = FxHashSet::default();
        while let Some(pid) = cur {
            if !visited.insert(pid) {
                break;
            }
            self.frame.collapsed_event_ids.remove(&pid);
            cur = id_to_parent.get(&pid).copied().flatten();
        }

        self.sync_frame_events_tree(capture, None);
        let (forest, id_to_idx) = build_frame_events_tree_forest(capture, &self.frame.search_query);
        if !id_to_idx.contains_key(&event_id) {
            self.frame.pending_reveal_event_id = Some(event_id);
            return false;
        }
        let revealed = self.frame.events_tree.reveal_node(
            u64::from(event_id),
            &forest.roots,
            |pid| forest.children_of(pid),
            TreeRevealOptions::instant(RevealAlign::Center),
        );
        self.frame.events_tree.snap_all_animations();
        self.sync_collapsed_event_ids_from_frame_tree(capture, &forest);
        self.frame
            .events_scroll
            .set_offset_unclamped(self.frame.events_tree.scroll_offset_xy());
        revealed
    }

    /// 将 `frame.events_tree` 的展开状态反向同步至 `collapsed_event_ids`。
    fn sync_collapsed_event_ids_from_frame_tree(
        &mut self,
        capture: &RenderFrameCapture,
        forest: &DevToolsTreeForest,
    ) {
        for ev in &capture.events {
            let key = u64::from(ev.event_id);
            if forest.children.contains_key(&key) {
                if self.frame.events_tree.tree.is_expanded(key) {
                    self.frame.collapsed_event_ids.remove(&ev.event_id);
                } else {
                    self.frame.collapsed_event_ids.insert(ev.event_id);
                }
            }
        }
    }

    /// 在 Frame 事件树上执行通用 `TreeViewContextAction`（强制 `snap_all_animations()`）。
    pub fn apply_frame_tree_context_action(
        &mut self,
        capture: &RenderFrameCapture,
        event_id: u32,
        action: TreeViewContextAction,
    ) -> bool {
        self.sync_frame_events_tree(capture, None);
        let (forest, _) = build_frame_events_tree_forest(capture, &self.frame.search_query);
        let changed = self.frame.events_tree.apply_context_action(
            action,
            u64::from(event_id),
            &forest.roots,
            |pid| forest.children_of(pid),
        );
        self.frame.events_tree.snap_all_animations();
        self.sync_collapsed_event_ids_from_frame_tree(capture, &forest);
        self.frame
            .events_scroll
            .set_offset_unclamped(self.frame.events_tree.scroll_offset_xy());
        changed
    }

    /// 针对 Frame 事件树行打开级联上下文菜单（含通用树展开折叠与「展开到指定深度」二级子菜单）。
    pub fn open_frame_event_context_menu(
        &mut self,
        capture: &RenderFrameCapture,
        event_id: u32,
        anchor: Vec2,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        self.frame.history_dropdown_open = false;
        self.frame.texture.channel_dropdown_open = false;
        self.frame.compare_slot_b_menu_open = false;

        let strings = &DevToolsStrings::for_locale(self.locale);
        let (forest, id_to_idx) = build_frame_events_tree_forest(capture, &self.frame.search_query);
        if !id_to_idx.contains_key(&event_id) {
            self.close_context_menu();
            return;
        }
        let target_key = u64::from(event_id);
        let has_children = forest.children.contains_key(&target_key);
        let is_expanded = !self.frame.collapsed_event_ids.contains(&event_id);
        let tree_ctx = TreeContextMenuContext {
            has_children,
            is_expanded,
            has_expandable_siblings: forest.has_expandable_siblings(target_key),
            max_depth: forest.max_depth(),
        };

        let mut items = vec![
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::FrameCopyEventName,
                strings.menu_frame_copy_event_name.to_owned(),
                true,
                false,
            ),
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::FrameCopyEventSummary,
                strings.menu_frame_copy_event_summary.to_owned(),
                true,
                false,
            ),
        ];
        items.extend(build_devtools_tree_menu_items(tree_ctx, strings, true));

        self.context_menu = super::DevToolsContextMenuState::opened(
            anchor,
            super::DevToolsContextTarget::FrameEvent { event_id },
            items,
        );
    }

    /// 同步 VRAM 树至 `self.vram.resource_tree`，并消费 `pending_scroll_to_selection` / `pending_reveal`。
    pub fn sync_vram_tree(&mut self, snapshot: &DevToolsSnapshot, list_rect: Option<Rect>) {
        let Some(inv) = snapshot.vram_inventory.as_ref() else {
            return;
        };
        let (forest, _key_to_row, _visible) = build_vram_tree_forest(snapshot, self);
        let force_expand_cat =
            !self.vram.search_query().trim().is_empty() || self.vram.category_filter.is_some();

        for cat in VramCategory::ALL {
            let ck = vram_tree_category_key(cat);
            let expanded = force_expand_cat || self.vram.expanded_categories.contains(&cat);
            self.vram
                .resource_tree
                .set_expanded(ck, expanded, &forest.roots, |pid| forest.children_of(pid));
        }
        for res in &inv.resources {
            let rk = vram_tree_resource_key(res.id);
            if forest.children.contains_key(&rk) {
                let expanded = self.vram.expanded_pages.contains(&res.id);
                self.vram
                    .resource_tree
                    .set_expanded(rk, expanded, &forest.roots, |pid| forest.children_of(pid));
            }
        }
        self.vram
            .resource_tree
            .rebuild(&forest.roots, |pid| forest.children_of(pid));
        self.vram.resource_tree.snap_all_animations();

        let cur_off = self.vram.list_scroll.offset();
        if !self.vram.resource_tree.has_pending_reveal()
            && !self.vram.pending_scroll_to_selection
            && (self.vram.resource_tree.scroll.offset() - cur_off).length_squared() > 0.01
        {
            self.vram.resource_tree.scroll.set_offset_unclamped(cur_off);
        }

        if self.vram.pending_scroll_to_selection {
            self.vram.pending_scroll_to_selection = false;
            if let Some(sel) = self.vram.selection {
                let target_key = vram_selection_tree_key(sel);
                let _ = self.vram.resource_tree.reveal_node(
                    target_key,
                    &forest.roots,
                    |pid| forest.children_of(pid),
                    TreeRevealOptions::instant(RevealAlign::Center),
                );
                self.sync_vram_expanded_from_tree(inv);
            }
        }

        if let Some(rect) = list_rect
            && rect.size.x > 1.0
            && rect.size.y > 1.0
        {
            let desc = vram_tree_desc(rect, 0);
            self.vram.resource_tree.set_viewport_width(rect.size.x);
            let _ = self.vram.resource_tree.rows(&desc);
            self.vram
                .list_scroll
                .set_offset_unclamped(self.vram.resource_tree.scroll_offset_xy());
        }
    }

    /// 将 `vram.resource_tree` 的展开状态反向同步至 `expanded_categories` 与 `expanded_pages`。
    fn sync_vram_expanded_from_tree(&mut self, inv: &unbound_gpu::GpuVramInventorySnapshot) {
        for cat in VramCategory::ALL {
            let ck = vram_tree_category_key(cat);
            self.vram.initialized_categories.insert(cat);
            if self.vram.resource_tree.tree.is_expanded(ck) {
                self.vram.expanded_categories.insert(cat);
            } else {
                self.vram.expanded_categories.remove(&cat);
            }
        }
        for res in &inv.resources {
            let rk = vram_tree_resource_key(res.id);
            if self.vram.resource_tree.tree.is_expanded(rk) {
                self.vram.expanded_pages.insert(res.id);
            } else {
                self.vram.expanded_pages.remove(&res.id);
            }
        }
    }

    /// 在 VRAM 树上执行通用 `TreeViewContextAction`（强制 `snap_all_animations()`）。
    pub fn apply_vram_tree_context_action(
        &mut self,
        snapshot: &DevToolsSnapshot,
        kind: VramVisibleRowKind,
        action: TreeViewContextAction,
    ) -> bool {
        let Some(inv) = snapshot.vram_inventory.as_ref() else {
            return false;
        };
        let target_key = match kind {
            VramVisibleRowKind::Category(cat) => vram_tree_category_key(cat),
            VramVisibleRowKind::Resource(res_id) => vram_tree_resource_key(res_id),
            VramVisibleRowKind::SubItem {
                resource_id,
                sub_item_index,
            } => vram_tree_sub_item_key(resource_id, sub_item_index),
            VramVisibleRowKind::UncapPage(res_id) => vram_tree_show_all_key(res_id),
            VramVisibleRowKind::EmptyCategory => return false,
        };
        self.sync_vram_tree(snapshot, None);
        let (forest, _, _) = build_vram_tree_forest(snapshot, self);
        let changed = self.vram.resource_tree.apply_context_action(
            action,
            target_key,
            &forest.roots,
            |pid| forest.children_of(pid),
        );
        self.vram.resource_tree.snap_all_animations();
        self.sync_vram_expanded_from_tree(inv);
        self.vram
            .list_scroll
            .set_offset_unclamped(self.vram.resource_tree.scroll_offset_xy());
        changed
    }

    /// 解码 VRAM 树出现键的类别标签（调试/测试辅助）。
    #[must_use]
    pub const fn vram_tree_key_tag(key: u64) -> u64 {
        key & VRAM_TREE_TAG_MASK
    }

    /// 读取并重置指定滚动区域的二维滚动偏移（支持 Elements / Frame / VRAM 树双向滚动）。
    #[must_use]
    pub fn tree_scroll_offset_xy(&self, owner_key: u64) -> Option<Vec2> {
        if owner_key == super::devtools_tree_scroll_key() {
            Some(self.elements_tree.scroll_offset_xy())
        } else if owner_key == super::devtools_frame_events_scroll_key() {
            Some(self.frame.events_tree.scroll_offset_xy())
        } else if owner_key == super::devtools_vram_list_scroll_key() {
            Some(self.vram.resource_tree.scroll_offset_xy())
        } else {
            None
        }
    }

    /// 写入指定树滚动区的水平滚动偏移，并同步镜像滚动状态。
    pub fn set_tree_scroll_offset_x(&mut self, owner_key: u64, next_x: f32, max_x: f32) -> bool {
        let clamped_x = if next_x.is_finite() {
            next_x.clamp(0.0, max_x.max(0.0))
        } else {
            0.0
        };
        if owner_key == super::devtools_tree_scroll_key() {
            let cur = self.elements_tree.scroll_offset_xy();
            if (cur.x - clamped_x).abs() <= 0.01 {
                return false;
            }
            let next = Vec2::new(clamped_x, cur.y);
            self.elements_tree.scroll.set_offset_unclamped(next);
            self.tree_scroll.set_offset_unclamped(next);
            true
        } else if owner_key == super::devtools_frame_events_scroll_key() {
            let cur = self.frame.events_tree.scroll_offset_xy();
            if (cur.x - clamped_x).abs() <= 0.01 {
                return false;
            }
            let next = Vec2::new(clamped_x, cur.y);
            self.frame.events_tree.scroll.set_offset_unclamped(next);
            self.frame.events_scroll.set_offset_unclamped(next);
            true
        } else if owner_key == super::devtools_vram_list_scroll_key() {
            let cur = self.vram.resource_tree.scroll_offset_xy();
            if (cur.x - clamped_x).abs() <= 0.01 {
                return false;
            }
            let next = Vec2::new(clamped_x, cur.y);
            self.vram.resource_tree.scroll.set_offset_unclamped(next);
            self.vram.list_scroll.set_offset_unclamped(next);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX, DevToolsAction, DevToolsNodeItem,
        DevToolsPanel, DevToolsSnapshot, DevToolsState, ExplodedZBand, emit_devtools_panel,
        is_devtools_key,
    };
    use std::sync::Arc;
    use unbound_gpu::{
        CaptureMode, DualLayerEpoch, GpuMemoryLedger, GpuMetricAvailability,
        GpuVramInventorySnapshot, PassEventKind, PassEventNode, RenderFrameCapture,
        TransientRingInventoryInfo, VramBudgetAvailability, VramBudgetSummary, VramCategory,
        VramResourceKind, VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
    };
    use unbound_i18n::Locale;
    use unbound_input::DEBUG_LAYER;
    use unbound_widgets::scroll::ScrollPersistence;

    fn make_deep_elements_snapshot(depth_count: usize) -> DevToolsSnapshot {
        let mut nodes = Vec::with_capacity(depth_count);
        for i in 0..depth_count {
            let key = 0x100 + i as u64;
            let parent_key = if i == 0 {
                None
            } else {
                Some(0x100 + (i - 1) as u64)
            };
            nodes.push(DevToolsNodeItem {
                key,
                parent_key,
                depth: i as u16,
                tag: format!("Node{i}"),
                label: format!("deep_label_{i}"),
                display_name: None,
                semantic_id: None,
                tree_path: format!("root/node_{i}"),
                world_rect: Rect::new(0.0, 0.0, 120.0, 24.0),
                clip_rect: None,
                has_children: i + 1 < depth_count,
                primitive_count: 2,
                is_hidden: false,
                has_violation: i == depth_count - 1,
                is_portal: false,
                exploded_layer: 0,
                z_band: ExplodedZBand::Flow,
            });
        }
        DevToolsSnapshot {
            viewport: Vec2::new(1024.0, 768.0),
            nodes,
            ..DevToolsSnapshot::default()
        }
    }

    fn make_deep_frame_capture(depth_count: u32) -> RenderFrameCapture {
        let mut events = Vec::with_capacity(depth_count as usize);
        for i in 0..depth_count {
            events.push(PassEventNode {
                event_id: i + 1,
                parent_id: if i == 0 { None } else { Some(i) },
                name: format!("PassLevel_{i}"),
                kind: if i == 0 {
                    PassEventKind::FrameRoot
                } else {
                    PassEventKind::Upload
                },
                start_mark: None,
                end_mark: None,
                gpu_ms: Some(0.25),
                primitive_start: 0,
                primitive_count: 1,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            });
        }
        let mut cap = RenderFrameCapture::unavailable(
            CaptureMode::Inspect,
            1,
            DualLayerEpoch::default(),
            (1024, 768),
        );
        cap.gpu_timing_availability = GpuMetricAvailability::Available;
        cap.events = events;
        cap
    }

    #[test]
    fn elements_deep_20_levels_no_truncation_and_isolation_invariants() {
        let snap = make_deep_elements_snapshot(20);
        let mut state = DevToolsState {
            open: true,
            ..Default::default()
        };
        // 展开全部 20 层
        assert!(state.apply_elements_tree_context_action(
            &snap,
            0,
            TreeViewContextAction::ExpandAll,
        ));
        // ADR-0071：批量展开后必须静止零空转
        assert!(!state.is_animating());

        state.prepare_trees_for_frame(&snap);
        let out = emit_devtools_panel(&snap, &state);
        // 100% is_devtools_key() + DEBUG_LAYER + Z 区间 + Ephemeral
        for hit in &out.output.sub_hits {
            assert!(
                is_devtools_key(hit.node),
                "non-devtools hit key leaked: {:#x}",
                hit.node
            );
            assert_eq!(hit.layer, DEBUG_LAYER);
        }
        for &(a11y_key, _) in &out.output.sub_a11y {
            assert!(
                is_devtools_key(a11y_key),
                "non-devtools a11y key leaked: {:#x}",
                a11y_key
            );
        }
        for prim in &out.output.primitives {
            let z = prim.depth_u16();
            assert!(
                (DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX).contains(&z),
                "primitive z out of DevTools band: {z}"
            );
        }
        for area in &out.output.scroll_areas {
            assert_eq!(area.persistence, ScrollPersistence::Ephemeral);
        }
        // 20 层深树森林最大深度应为 19（无 12 层截断）
        let (forest, _) = build_elements_tree_forest(&snap, &state);
        assert_eq!(forest.max_depth(), 19);
    }

    #[test]
    fn elements_cascading_context_menu_bilingual_and_submenu_invariants() {
        let snap = make_deep_elements_snapshot(14);
        for locale in [Locale::EnUs, Locale::ZhCn] {
            let mut state = DevToolsState {
                open: true,
                locale,
                ..Default::default()
            };
            state.open_tree_context_menu_with_source(&snap, 0, Vec2::new(120.0, 120.0), true);
            let depth_idx = state
                .context_menu
                .items
                .iter()
                .position(|item| item.has_submenu())
                .expect("Expand to Depth submenu item must exist");
            // 14 层树（max_depth = 13 > 10）：应含 1..=10 + deepest 项（共 11 项）
            let sub_len = state.context_menu.items[depth_idx].submenu.len();
            assert_eq!(
                sub_len, 11,
                "expected 10 inline depths + 1 deepest overflow item"
            );
            state.context_menu.open_submenu(depth_idx);
            state.context_menu.submenu_hovered_index = Some(0);

            let out = emit_devtools_panel(&snap, &state);
            assert!(out.context_submenu_rect.is_some());
            assert_eq!(out.context_submenu_item_rects.len(), 11);
            for hit in &out.output.sub_hits {
                assert!(is_devtools_key(hit.node));
                assert_eq!(hit.layer, DEBUG_LAYER);
            }
            for &(a11y_key, _) in &out.output.sub_a11y {
                assert!(is_devtools_key(a11y_key));
            }
        }
    }

    #[test]
    fn elements_and_frame_reveal_node_and_pending_reveal_closure() {
        let snap = make_deep_elements_snapshot(20);
        let mut state = DevToolsState {
            open: true,
            ..Default::default()
        };
        // 全部折叠后触发 reveal 最深节点
        assert!(state.apply_elements_tree_context_action(
            &snap,
            0,
            TreeViewContextAction::CollapseAll,
        ));
        let deepest_key = snap.nodes[19].key;
        state.reveal_elements_node(&snap, deepest_key);
        // 首帧 viewport_height == 0 时写入 pending_elements_reveal，prepare_trees_for_frame 应消费之
        state.prepare_trees_for_frame(&snap);
        assert!(state.pending_elements_reveal.is_none());
        assert!(!state.is_animating());

        // Frame 20 层深事件树同样无 16 层截断且支持 reveal_frame_event
        let cap = make_deep_frame_capture(20);
        let (forest, _) = build_frame_events_tree_forest(&cap, "");
        assert_eq!(forest.max_depth(), 19);
        assert!(
            state.apply_frame_tree_context_action(&cap, 1, TreeViewContextAction::CollapseAll,)
        );
        assert!(!state.is_animating());
        state.reveal_frame_event(&cap, 20);
        assert!(!state.frame.collapsed_event_ids.contains(&1));
        assert!(!state.frame.collapsed_event_ids.contains(&19));
    }

    #[test]
    fn panel_switch_snaps_tree_animations_for_adr0071() {
        let mut state = DevToolsState {
            open: true,
            ..Default::default()
        };
        state.apply_action(
            DevToolsAction::SelectPanel(DevToolsPanel::Frame),
            Vec2::new(1024.0, 768.0),
        );
        assert!(!state.is_animating());
    }

    #[test]
    fn vram_tree_forest_and_context_menu_work_with_sub_items() {
        let mut category_bytes = [0u64; VramCategory::ALL.len()];
        category_bytes[VramCategory::ImageAtlas.index()] = 4096;
        let inv = GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes,
            pipeline_internal_bytes: 0,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: 4096,
                pipeline_internal_bytes: 0,
                suballocator_slack_bytes: 0,
                driver_usage_bytes: None,
                driver_budget_bytes: None,
                uncategorized_delta_bytes: None,
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo::default(),
            resources: vec![VramResourceSummary {
                id: 42,
                kind: VramResourceKind::ImageAtlasPage,
                category: VramCategory::ImageAtlas,
                debug_label: Some("AtlasPage0".into()),
                format: "R8G8B8A8_SRGB".into(),
                width: 256,
                height: 256,
                allocation_bytes: 4096,
                estimated_bytes: 4096,
                is_estimated_only: false,
                bindless_slot: Some(7),
                layer_index: Some(0),
                occupancy_ratio: Some(0.5),
                sub_item_count: 1,
                previewable: true,
                unsampleable_reason: None,
                generation: 1,
            }],
        };
        let mut snap = DevToolsSnapshot {
            viewport: Vec2::new(1024.0, 768.0),
            vram_inventory: Some(inv),
            ..DevToolsSnapshot::default()
        };
        snap.vram_sub_items.insert(
            42,
            Arc::from(vec![VramSubItem {
                label: "icon_home".into(),
                pixel_rect: VramSubItemRect {
                    x: 0,
                    y: 0,
                    width: 32,
                    height: 32,
                },
                uv_rect: [0.0, 0.0, 0.125, 0.125],
                bytes: 512,
                meta: "RGBA8".into(),
            }]),
        );
        let mut state = DevToolsState {
            open: true,
            active_panel: DevToolsPanel::Vram,
            ..Default::default()
        };
        state
            .vram
            .expanded_categories
            .insert(VramCategory::ImageAtlas);
        state.vram.expanded_pages.insert(42);
        state.prepare_trees_for_frame(&snap);
        let out = emit_devtools_panel(&snap, &state);
        for hit in &out.output.sub_hits {
            assert!(is_devtools_key(hit.node));
            assert_eq!(hit.layer, DEBUG_LAYER);
        }
        assert!(state.apply_vram_tree_context_action(
            &snap,
            crate::vram_emit::VramVisibleRowKind::Category(VramCategory::ImageAtlas),
            TreeViewContextAction::CollapseAll,
        ));
        assert!(!state.is_animating());
    }
}
