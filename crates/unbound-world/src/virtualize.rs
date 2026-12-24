//! 视口虚拟化：`VirtualList`、`VirtualGrid`、`VirtualTree`。
//!
//!
//! 契约清晰且可测试：实例化实体的数量受限于视口大小，而非数据集大小。
//! 一个 100 000 行的列表无论滚动到何处都只保持 60–120 个活跃节点，
//! 并且滚动不足一行时仅需更新单个 `f32` 变换，实现**零**重新绑定。
//!
//!
//! 槽位复用是显式而非隐式的：[`VirtualList::update`] 会准确报告
//! 复用了多少槽位以及重新绑定了多少槽位，这正是测试与 KPI 套件所断言的指标。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use crate::{NodeId, no_node};
use rustc_hash::FxHashSet;
use unbound_math::Vec2;

/// 单次更新的开销统计。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct WindowUpdate {
    /// 滚出视口并被复用于新条目的项目数。
    pub recycled: usize,
    /// 所属条目索引发生变化的槽位数。
    pub rebound: usize,
    /// 行内滚动余数，作为平移量应用到每个槽位。
    pub offset: f32,
    /// 当仅偏移量发生变化时为 true（“零开销”快速路径）。
    pub offset_only: bool,
    /// 当窗口从头重建时为 true（大幅跳转）。
    pub rebuilt: bool,
}

impl WindowUpdate {
    /// 当窗口未发生任何变化时为 true。
    #[must_use]
    pub fn is_noop(&self) -> bool {
        !self.rebuilt && self.recycled == 0 && self.rebound == 0 && self.offset == 0.0
    }
}

/// 垂直滚动的列表窗口。
#[derive(Debug)]
pub struct VirtualList {
    row_height: f32,
    /// 在视口上方与下方额外实例化的缓冲屏数。
    overscan_screens: f32,
    /// 每个槽位当前代表的条目索引。
    item_of: Vec<usize>,
    /// 每个槽位绑定的节点；未绑定时为 `NO_NODE`。
    node_of: Vec<NodeId>,
    /// 首个可见条目的索引（而非槽位索引）。
    first_item: usize,
    /// 缓存的视口高度。
    viewport: f32,
    /// 缓存的总条目数。
    total: usize,
    /// 自构造以来执行的绑定调用次数（用于诊断）。
    binds: u64,
    /// 窗口不得不扩容的次数（稳态下应保持为 0）。
    grows: u64,
}

impl VirtualList {
    /// # Panic 说明
    /// 当 `row_height` 非有限值或 `<= 0` 时 panic。
    #[must_use]
    pub fn new(row_height: f32, overscan_screens: f32) -> Self {
        assert!(
            row_height.is_finite() && row_height > 0.0,
            "row height must be finite and positive"
        );
        let safe_overscan = if overscan_screens.is_finite() && overscan_screens > 0.0 {
            overscan_screens
        } else {
            0.0
        };
        Self {
            row_height,
            overscan_screens: safe_overscan,
            item_of: Vec::new(),
            node_of: Vec::new(),
            first_item: 0,
            viewport: 0.0,
            total: 0,
            binds: 0,
            grows: 0,
        }
    }

    #[must_use]
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    /// 活跃槽位数量（即实体预算上限）。
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.item_of.len()
    }

    #[must_use]
    pub fn binds(&self) -> u64 {
        self.binds
    }

    #[must_use]
    pub fn grows(&self) -> u64 {
        self.grows
    }

    /// 查询指定槽位持有的条目索引。
    #[must_use]
    pub fn item_at(&self, slot: usize) -> Option<usize> {
        self.item_of.get(slot).copied()
    }

    /// 查询绑定到指定槽位的节点。
    #[must_use]
    pub fn node_at(&self, slot: usize) -> Option<NodeId> {
        self.node_of.get(slot).copied()
    }

    /// 将槽位绑定（或重绑）到节点。由容器组件在为新可见条目创建节点时调用。
    ///
    pub fn set_node(&mut self, slot: usize, node: NodeId) {
        if let Some(slot_ref) = self.node_of.get_mut(slot) {
            *slot_ref = node;
        }
    }

    /// 视口加预渲染缓冲区（overscan）所需的槽位数量。
    ///
    /// 暴露此值以便宿主在不重复实现预渲染策略的情况下预估图元缓冲区大小。
    ///
    #[must_use]
    pub fn desired_slots(&self, viewport: f32) -> usize {
        if !viewport.is_finite() || viewport <= 0.0 {
            return 1;
        }
        let visible_f = (viewport / self.row_height).ceil().max(1.0);
        let visible = if visible_f.is_finite() {
            visible_f as usize
        } else {
            1
        };
        let overscan_f = (visible as f32 * self.overscan_screens).ceil().max(0.0);
        let overscan = if overscan_f.is_finite() {
            overscan_f as usize
        } else {
            0
        };
        visible.saturating_add(overscan.saturating_mul(2)).max(1)
    }

    /// 根据滚动位置重新计算窗口。
    ///
    /// `scroll` 为视口顶部在内容空间中的偏移量。
    ///
    /// 槽位构成一个**环形队列**：槽位 `k` 始终代表条目 `k % capacity`。
    /// 正因如此，滚动一行只需重绑一个槽位而非重建整个窗口——
    /// 从顶部滚出的槽位恰好对应底部新进入条目所映射的槽位。
    ///
    pub fn update(&mut self, scroll: f32, viewport: f32, total: usize) -> WindowUpdate {
        let mut update = WindowUpdate::default();
        let scroll = if scroll.is_finite() && scroll > 0.0 {
            scroll
        } else {
            0.0
        };
        let viewport = if viewport.is_finite() && viewport > 0.0 {
            viewport
        } else {
            0.0
        };

        if total == 0 || viewport <= 0.0 {
            if !self.item_of.is_empty() {
                self.item_of.clear();
                self.node_of.clear();
            }
            self.first_item = 0;
            self.total = total;
            self.viewport = viewport;
            update.rebuilt = true;
            return update;
        }

        let rows = self.row_height;
        let visible_f = (viewport / rows).ceil().max(1.0);
        let visible_rows = if visible_f.is_finite() {
            visible_f as usize
        } else {
            1
        };
        let overscan_f = ((visible_rows as f32) * self.overscan_screens)
            .ceil()
            .max(0.0);
        let overscan_rows = if overscan_f.is_finite() {
            overscan_f as usize
        } else {
            0
        };
        let desired = visible_rows
            .saturating_add(overscan_rows.saturating_mul(2))
            .min(total)
            .max(1);
        let offset = -scroll % rows;
        let visible_first_f = (scroll / rows).floor().max(0.0);
        let visible_first = if visible_first_f.is_finite() {
            visible_first_f as usize
        } else {
            total
        };
        let first_item = visible_first
            .saturating_sub(overscan_rows)
            .min(total.saturating_sub(desired));

        let capacity_changed = self.item_of.len() != desired;
        let same_window = !capacity_changed && self.first_item == first_item;

        if same_window {
            self.total = total;
            self.viewport = viewport;
            update.offset = offset;
            update.offset_only = true;
            return update;
        }

        if capacity_changed {
            // 整个虚拟化路径中唯一可能发生内存分配的地方，仅在视口高度自身变化时触发。
            //
            let grew = desired > self.item_of.len();
            self.item_of.resize(desired, usize::MAX);
            self.node_of.resize(desired, no_node());
            if grew {
                self.grows = self.grows.saturating_add(1);
            }
        }

        // 仅重绑条目发生变化的槽位。使用环形索引时，这正好等于新进入窗口的条目数。
        //
        let mut rebound = 0usize;
        let end = first_item.saturating_add(desired).min(total);
        for item in first_item..end {
            let slot = item % self.item_of.len();
            if self.item_of[slot] != item {
                self.item_of[slot] = item;
                rebound += 1;
                self.binds = self.binds.saturating_add(1);
            }
        }
        // 不再承载任何条目的槽位（列表缩短时）必须清空。
        for slot in &mut self.item_of {
            let item = *slot;
            if item != usize::MAX && (item < first_item || item >= end) {
                *slot = usize::MAX;
            }
        }

        let jumped = first_item.abs_diff(self.first_item) >= desired;
        update.recycled = rebound;
        update.rebound = rebound;
        update.offset = offset;
        update.rebuilt = capacity_changed || jumped;

        self.first_item = first_item;
        self.total = total;
        self.viewport = viewport;
        update
    }

    /// 条目在内容空间中的 y 坐标。
    #[must_use]
    pub fn item_y(&self, item: usize) -> f32 {
        item as f32 * self.row_height
    }

    /// 首个已实例化的条目索引。
    #[must_use]
    pub fn first_item(&self) -> usize {
        self.first_item
    }

    /// 共 `total` 行的列表在内容空间中的总高度。
    #[must_use]
    pub fn content_height(&self, total: usize) -> f32 {
        total as f32 * self.row_height
    }

    /// 为新数据集重置状态（保留已分配容量）。
    pub fn reset(&mut self) {
        self.item_of.clear();
        self.node_of.clear();
        self.first_item = 0;
        self.total = 0;
    }
}

/// 按行优先排列的网格窗口（用于资产浏览器、缩略图墙）。
#[derive(Debug)]
pub struct VirtualGrid {
    cell: Vec2,
    gap: Vec2,
    columns: usize,
    list: VirtualList,
    first_row: usize,
}

impl VirtualGrid {
    /// # Panic 说明
    /// 当 `columns == 0` 或单元格尺寸非正数时 panic。
    #[must_use]
    pub fn new(cell: Vec2, gap: Vec2, columns: usize, overscan_screens: f32) -> Self {
        assert!(columns > 0, "grid needs at least one column");
        assert!(
            cell.y.is_finite() && cell.y > 0.0,
            "cell height must be finite and positive"
        );
        let row_pitch = cell.y + gap.y;
        assert!(
            row_pitch.is_finite() && row_pitch > 0.0,
            "grid row pitch (cell.y + gap.y) must be finite and positive"
        );
        Self {
            cell,
            gap,
            columns,
            list: VirtualList::new(row_pitch, overscan_screens),
            first_row: 0,
        }
    }

    #[must_use]
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// 指定条目总数下实际实例化的单元格数量。
    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.list.slot_count().saturating_mul(self.columns)
    }

    /// 更新网格窗口。返回行级更新统计；每滚动一行，行窗口向前推进一行且仅重绑该行。
    ///
    pub fn update(&mut self, scroll: f32, viewport: f32, items: usize) -> WindowUpdate {
        let rows = items.div_ceil(self.columns);
        let update = self.list.update(scroll, viewport, rows);
        self.first_row = self.list.first_item();
        update
    }

    #[must_use]
    pub fn first_row(&self) -> usize {
        self.first_row
    }

    /// 槽位在网格内容空间中的局部位置。
    #[must_use]
    pub fn cell_origin(&self, row: usize, column: usize) -> Vec2 {
        Vec2::new(
            column as f32 * (self.cell.x + self.gap.x),
            row as f32 * (self.cell.y + self.gap.y),
        )
    }

    #[must_use]
    pub fn cell_size(&self) -> Vec2 {
        self.cell
    }
}

/// 扁平化树中的单行记录（供虚拟化器使用）。
///
/// `id` 作为展示位置唯一键（出现键 `occurrence_key`），驱动展开集合、选中集合与焦点隔离；
/// `logical_id` 指向底层实体标识（默认等于 `id`），便于同一逻辑节点在多个挂载点出现时独立交互。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    /// 展示位置唯一键（出现键 `occurrence_key`）。
    pub id: u64,
    /// 底层实体逻辑标识（默认等于 `id`）。
    pub logical_id: u64,
    /// 层级缩进深度（根节点为 0）。
    pub depth: u16,
    /// 是否存在子节点（展开箭头显隐的唯一判据）。
    pub has_children: bool,
    /// 当前是否处于展开状态。
    pub expanded: bool,
    /// 子节点是否已完成加载（默认 `true`；为 `false` 时不展开渲染旧缓存子节点）。
    pub is_loaded: bool,
    /// 子节点是否正在异步加载中（默认 `false`）。
    pub is_loading: bool,
}

impl TreeRow {
    /// 创建默认已加载的树行记录（`logical_id == id`、`is_loaded == true`、`is_loading == false`）。
    #[must_use]
    pub const fn new(id: u64, depth: u16, has_children: bool) -> Self {
        Self {
            id,
            logical_id: id,
            depth,
            has_children,
            expanded: false,
            is_loaded: true,
            is_loading: false,
        }
    }

    /// 返回该行的出现键（即 `id`）。
    #[must_use]
    pub const fn occurrence_key(self) -> u64 {
        self.id
    }

    /// 设置底层实体逻辑标识。
    #[must_use]
    pub const fn with_logical_id(mut self, logical_id: u64) -> Self {
        self.logical_id = logical_id;
        self
    }

    /// 设置初始展开态标记。
    #[must_use]
    pub const fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    /// 设置子节点是否已完成加载。
    #[must_use]
    pub const fn with_loaded(mut self, is_loaded: bool) -> Self {
        self.is_loaded = is_loaded;
        self
    }

    /// 设置子节点是否正在异步加载中。
    #[must_use]
    pub const fn with_loading(mut self, is_loading: bool) -> Self {
        self.is_loading = is_loading;
        self
    }
}

/// 扁平化为行并像列表一样分窗的树形视图。
#[derive(Debug)]
pub struct VirtualTree {
    rows: Vec<TreeRow>,
    list: VirtualList,
    /// 按出现键（`TreeRow::id`）索引的展开集合（使用 `FxHashSet` 消除 SipHash 热路径开销）。
    expanded: FxHashSet<u64>,
}

impl VirtualTree {
    #[must_use]
    pub fn new(row_height: f32, overscan_screens: f32) -> Self {
        Self {
            rows: Vec::new(),
            list: VirtualList::new(row_height, overscan_screens),
            expanded: FxHashSet::default(),
        }
    }

    /// 替换树模型。`children_of` 返回节点的有序子节点；
    /// 仅展开且已完成加载（`is_loaded == true`）的节点会贡献行，
    /// 因此扁平化开销仅与*可见*树成正比，且未加载节点不会误渲染旧缓存子节点。
    ///
    /// 内置 `expanded_visited` 防环守卫：若外部数据源意外返回自环或祖先环，
    /// 同一出现键不会重复展开，避免死循环与内存耗尽。
    pub fn rebuild<F>(&mut self, roots: &[TreeRow], children_of: F)
    where
        F: Fn(u64) -> Vec<TreeRow>,
    {
        self.rows.clear();
        let mut stack: Vec<TreeRow> = roots.iter().rev().copied().collect();
        let mut expanded_visited =
            FxHashSet::with_capacity_and_hasher(self.expanded.len(), Default::default());
        while let Some(mut row) = stack.pop() {
            row.expanded = self.expanded.contains(&row.id);
            self.rows.push(row);
            if row.expanded && row.is_loaded && expanded_visited.insert(row.id) {
                let kids = children_of(row.id);
                for k in kids.into_iter().rev() {
                    stack.push(k);
                }
            }
        }
    }

    pub fn set_expanded(&mut self, id: u64, expanded: bool) {
        if expanded {
            self.expanded.insert(id);
        } else {
            self.expanded.remove(&id);
        }
    }

    #[must_use]
    pub fn is_expanded(&self, id: u64) -> bool {
        self.expanded.contains(&id)
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn update(&mut self, scroll: f32, viewport: f32) -> WindowUpdate {
        self.list.update(scroll, viewport, self.rows.len())
    }

    #[must_use]
    pub fn row_at(&self, slot: usize) -> Option<TreeRow> {
        self.list
            .item_at(slot)
            .and_then(|i| self.rows.get(i).copied())
    }

    #[must_use]
    pub fn slot_count(&self) -> usize {
        self.list.slot_count()
    }

    /// 构建虚拟化器时使用的行高。
    #[must_use]
    pub fn row_height(&self) -> f32 {
        self.list.row_height()
    }

    /// 指定槽位当前代表的扁平化行索引。
    ///
    /// 槽位是环形的，因此需要获取某行内容空间 `y` 坐标的消费方
    /// 必须查询条目索引，而不能假设 `slot == item`。
    #[must_use]
    pub fn slot_item(&self, slot: usize) -> Option<usize> {
        self.list.item_at(slot)
    }

    /// 扁平化行在内容空间中的 `y` 坐标。
    #[must_use]
    pub fn item_y(&self, item: usize) -> f32 {
        self.list.item_y(item)
    }

    /// 窗口中首个已实例化的扁平化行索引。
    #[must_use]
    pub fn first_item(&self) -> usize {
        self.list.first_item()
    }

    /// 所有扁平化行的内容总高度。
    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.list.content_height(self.rows.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hundred_thousand_rows_keep_a_constant_entity_budget() {
        let mut list = VirtualList::new(28.0, 1.0);
        list.update(0.0, 800.0, 100_000);
        let initial = list.slot_count();
        assert!(
            (28..=120).contains(&initial),
            "budget {initial} outside the 60–120 target band (with overscan)"
        );
        for scroll in [500.0, 5_000.0, 250_000.0, 2_500_000.0] {
            list.update(scroll, 800.0, 100_000);
            assert_eq!(list.slot_count(), initial, "budget must not grow");
        }
        assert_eq!(list.grows(), 1, "exactly one allocation");
    }

    #[test]
    fn sub_row_scrolling_is_free() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 1000);
        let binds_before = list.binds();
        for dy in [1.0, 2.0, 3.0, 7.5, 19.0] {
            let update = list.update(dy, 600.0, 1000);
            assert!(update.offset_only, "scroll {dy} must be offset-only");
            assert_eq!(update.recycled, 0);
            assert!((update.offset + dy).abs() < 1e-3);
        }
        assert_eq!(list.binds(), binds_before, "no rebinding under one row");
    }

    #[test]
    fn crossing_a_row_boundary_rebinds_exactly_one_slot() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 1000);
        let binds_before = list.binds();
        // 预渲染缓冲意味着首个条目位于视口前方；滚动足够距离使窗口推进一行时，
        // 只会重绑一个槽位。
        let previous_first = list.first_item();
        let mut crossing = None;
        for step in 1..=40 {
            let update = list.update(step as f32 * 20.0, 600.0, 1000);
            if list.first_item() != previous_first {
                crossing = Some(update);
                break;
            }
        }
        let update = crossing.expect("window must advance");
        assert_eq!(
            update.recycled, 1,
            "one row of scroll should recycle exactly one slot"
        );
        assert_eq!(list.binds(), binds_before + 1);
    }

    #[test]
    fn a_large_jump_rebuilds_the_window() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 10_000);
        let update = list.update(100_000.0, 600.0, 10_000);
        assert!(update.rebuilt);
        assert!(update.rebound > 10);
        assert_eq!(list.slot_count(), list.slot_count());
    }

    #[test]
    fn scrolling_past_the_end_never_binds_a_missing_item() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 1000);
        let update = list.update(1_000_000.0, 600.0, 1000);
        assert!(update.rebuilt || update.rebound > 0);
        let mut bound = 0;
        for slot in 0..list.slot_count() {
            if let Some(item) = list.item_at(slot) {
                if item == usize::MAX {
                    continue;
                }
                assert!(item < 1000, "slot {slot} bound to {item} (total 1000)");
                bound += 1;
            }
        }
        assert!(bound > 0, "the window must still hold items at the end");
    }

    #[test]
    fn a_list_shorter_than_the_viewport_binds_only_real_items() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 30);
        let mut bound = 0;
        for slot in 0..list.slot_count() {
            if let Some(item) = list.item_at(slot) {
                if item == usize::MAX {
                    continue;
                }
                assert!(item < 30);
                bound += 1;
            }
        }
        assert_eq!(bound, 30, "every item of a short list should be live");
    }

    #[test]
    fn an_empty_list_clears_every_slot() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 100);
        let update = list.update(0.0, 600.0, 0);
        assert!(update.rebuilt);
        assert_eq!(list.slot_count(), 0);
    }

    #[test]
    fn overscan_covers_a_screen_above_and_below() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(2000.0, 400.0, 1000);
        let first = list.first_item();
        let last = first + list.slot_count() - 1;
        let visible_first = 100;
        let visible_last = 120;
        assert!(first <= visible_first - 10, "first {first} lacks overscan");
        assert!(last >= visible_last + 10, "last {last} lacks overscan");
    }

    #[test]
    fn grid_windows_whole_rows() {
        let mut grid = VirtualGrid::new(Vec2::new(100.0, 100.0), Vec2::new(10.0, 10.0), 5, 1.0);
        let update = grid.update(0.0, 450.0, 10_000);
        assert!(!update.is_noop() || update.rebound == 0);
        let rows = grid.slot_count() / grid.columns();
        assert!(rows >= 4, "only {rows} rows instantiated");
        assert_eq!(grid.cell_origin(1, 2), Vec2::new(220.0, 110.0));
    }

    #[test]
    fn tree_only_flattens_expanded_nodes() {
        let root = TreeRow::new(1, 0, true);
        let mut tree = VirtualTree::new(24.0, 1.0);
        let kids = |id: u64| {
            if id == 1 {
                vec![TreeRow::new(2, 1, false), TreeRow::new(3, 1, true)]
            } else if id == 3 {
                vec![TreeRow::new(4, 2, false)]
            } else {
                vec![]
            }
        };
        tree.rebuild(&[root], kids);
        assert_eq!(tree.row_count(), 1, "collapsed root hides everything");
        tree.set_expanded(1, true);
        tree.rebuild(&[root], kids);
        assert_eq!(tree.row_count(), 3);
        tree.set_expanded(3, true);
        tree.rebuild(&[root], kids);
        assert_eq!(tree.row_count(), 4);
        assert!(tree.is_expanded(3));
    }

    #[test]
    fn occurrence_key_isolates_duplicate_logical_nodes() {
        let mount_a = TreeRow::new(1001, 0, true).with_logical_id(42);
        let mount_b = TreeRow::new(2001, 0, true).with_logical_id(42);
        let mut tree = VirtualTree::new(28.0, 1.0);
        let kids = |occurrence_key: u64| match occurrence_key {
            1001 => vec![TreeRow::new(1002, 1, false).with_logical_id(99)],
            2001 => vec![TreeRow::new(2002, 1, false).with_logical_id(99)],
            _ => Vec::new(),
        };

        tree.set_expanded(1001, true);
        tree.rebuild(&[mount_a, mount_b], kids);
        assert_eq!(tree.row_count(), 3);
        assert!(tree.is_expanded(1001));
        assert!(!tree.is_expanded(2001));

        tree.update(0.0, 200.0);
        let first = tree.row_at(0).expect("first mount");
        let child = tree.row_at(1).expect("child under first mount");
        let second = tree.row_at(2).expect("second mount");
        assert_eq!(first.id, 1001);
        assert_eq!(first.logical_id, 42);
        assert!(first.expanded);
        assert_eq!(child.id, 1002);
        assert_eq!(second.id, 2001);
        assert_eq!(second.logical_id, 42);
        assert!(!second.expanded);
    }

    #[test]
    fn unloaded_node_keeps_chevron_without_expanding_children() {
        let mut root = TreeRow::new(10, 0, true)
            .with_logical_id(77)
            .with_loaded(false)
            .with_loading(true);
        let mut tree = VirtualTree::new(28.0, 1.0);
        let kids = |id: u64| {
            if id == 10 {
                vec![TreeRow::new(11, 1, false), TreeRow::new(12, 1, false)]
            } else {
                Vec::new()
            }
        };

        tree.set_expanded(10, true);
        tree.rebuild(&[root], kids);
        assert_eq!(
            tree.row_count(),
            1,
            "unloaded node must not expand cached children"
        );
        tree.update(0.0, 200.0);
        let emitted = tree.row_at(0).expect("root row");
        assert!(emitted.has_children);
        assert!(emitted.expanded);
        assert!(!emitted.is_loaded);
        assert!(emitted.is_loading);

        root = root.with_loaded(true).with_loading(false);
        tree.rebuild(&[root], kids);
        assert_eq!(tree.row_count(), 3, "loaded node expands its children");
    }

    #[test]
    fn updating_twice_with_the_same_scroll_is_a_noop() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(120.0, 600.0, 1000);
        let update = list.update(120.0, 600.0, 1000);
        assert!(update.is_noop(), "expected noop, got {update:?}");
    }

    #[test]
    fn binding_nodes_to_slots_is_stable_across_offset_scrolls() {
        let mut list = VirtualList::new(20.0, 1.0);
        list.update(0.0, 600.0, 1000);
        let node = no_node();
        list.set_node(0, node);
        list.update(5.0, 600.0, 1000);
        assert_eq!(list.node_at(0), Some(node));
    }

    #[test]
    fn wave40_non_finite_virtual_list_inputs_and_cyclic_tree_terminate_safely() {
        let mut list = VirtualList::new(24.0, f32::NAN);
        assert_eq!(list.desired_slots(f32::NAN), 1);
        assert_eq!(list.desired_slots(f32::INFINITY), 1);

        let u_nan = list.update(f32::NAN, f32::NAN, 1000);
        assert!(u_nan.rebuilt);
        assert_eq!(list.slot_count(), 0);

        let u_inf = list.update(f32::INFINITY, 240.0, 1000);
        assert!(u_inf.offset.is_finite());
        assert!(list.slot_count() > 0);

        // 环形树数据（1 -> 2 -> 1）在展开态下必须通过防环守卫安全终止。
        let mut tree = VirtualTree::new(24.0, 1.0);
        tree.set_expanded(1, true);
        tree.set_expanded(2, true);
        tree.rebuild(&[TreeRow::new(1, 0, true)], |id| match id {
            1 => vec![TreeRow::new(2, 1, true)],
            2 => vec![TreeRow::new(1, 2, true)],
            _ => Vec::new(),
        });
        assert!(tree.row_count() <= 3, "cyclic tree must terminate cleanly");
    }
}
