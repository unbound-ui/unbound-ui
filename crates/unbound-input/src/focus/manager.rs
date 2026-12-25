//! 每窗口持久焦点状态机（[`FocusManager`]）。
//!
//! 管理当前逻辑焦点、有界 LRU `last_focused` 跨帧记忆、同帧优先 + 单帧 `PendingFocus` 调和、
//! 4 级确定性失焦自动回退链、`Tab`/`F6`/`Roving` 导航、作用域焦点陷阱与 `ReturnFocusEntry` 恢复栈。

use smallvec::SmallVec;

use super::spatial::{Spatial2D, SpatialNode};
use super::tree::FocusTree;
use super::types::{
    DirectionalNavigationMode, F6Result, FocusCause, FocusChanged, FocusConfig, FocusDirection,
    FocusId, FocusKey, FocusTrap, FocusTrapEntry, FocusTrapLevel, FocusVisualPolicy,
    FocusVisualState, InputSourceKind, ReturnFocus, ReturnFocusEntry, ReturnFocusOutcome,
    RovingKey, RovingOrientation, RovingPolicy, ScopeId, TabNavigationMode, TextInputMode,
};

/// 基于节点边界矩形 `[x, y, width, height]` 执行 XYFocus 2D 方向候选查找与加权评分。
///
/// 评分规则：
/// - 仅接受主轴方向半平面内的节点（候选中心在请求方向上严格领先源中心）；
/// - 侧轴投影存在重叠的候选（tier `0`）严格优于无重叠候选（tier `1`）；
/// - 同 tier 内按 `primary_gap + sec_gap * 2.5 + sec_center_dist * 0.25 + primary_center_delta * 0.1`
///   升序选择，并按 `FocusId::raw()` 升序保证确定性。
#[must_use]
pub fn find_xy_focus_candidate(
    origin_id: FocusId,
    origin_rect: [f32; 4],
    direction: FocusDirection,
    candidates: &[(FocusId, [f32; 4])],
) -> Option<FocusId> {
    let [ox, oy, ow, oh] = origin_rect;
    if !ox.is_finite() || !oy.is_finite() || !ow.is_finite() || !oh.is_finite() {
        return None;
    }
    if ow <= 0.0 || oh <= 0.0 {
        return None;
    }
    let o_min_x = ox;
    let o_min_y = oy;
    let o_max_x = ox + ow;
    let o_max_y = oy + oh;
    let o_cx = ox + ow * 0.5;
    let o_cy = oy + oh * 0.5;

    let mut best: Option<((u8, f32, u64), FocusId)> = None;
    for &(cand_id, [cx, cy, cw, ch]) in candidates {
        if cand_id == origin_id
            || !cx.is_finite()
            || !cy.is_finite()
            || !cw.is_finite()
            || !ch.is_finite()
            || cw <= 0.0
            || ch <= 0.0
        {
            continue;
        }
        let c_min_x = cx;
        let c_min_y = cy;
        let c_max_x = cx + cw;
        let c_max_y = cy + ch;
        let c_cx = cx + cw * 0.5;
        let c_cy = cy + ch * 0.5;

        let (primary_center_delta, primary_gap, sec_overlap, sec_gap, sec_center_dist) =
            match direction {
                FocusDirection::Right => (
                    c_cx - o_cx,
                    (c_min_x - o_max_x).max(0.0),
                    (o_max_y.min(c_max_y) - o_min_y.max(c_min_y)).max(0.0),
                    (c_min_y - o_max_y)
                        .max(0.0)
                        .max((o_min_y - c_max_y).max(0.0)),
                    (c_cy - o_cy).abs(),
                ),
                FocusDirection::Left => (
                    o_cx - c_cx,
                    (o_min_x - c_max_x).max(0.0),
                    (o_max_y.min(c_max_y) - o_min_y.max(c_min_y)).max(0.0),
                    (c_min_y - o_max_y)
                        .max(0.0)
                        .max((o_min_y - c_max_y).max(0.0)),
                    (c_cy - o_cy).abs(),
                ),
                FocusDirection::Down => (
                    c_cy - o_cy,
                    (c_min_y - o_max_y).max(0.0),
                    (o_max_x.min(c_max_x) - o_min_x.max(c_min_x)).max(0.0),
                    (c_min_x - o_max_x)
                        .max(0.0)
                        .max((o_min_x - c_max_x).max(0.0)),
                    (c_cx - o_cx).abs(),
                ),
                FocusDirection::Up => (
                    o_cy - c_cy,
                    (o_min_y - c_max_y).max(0.0),
                    (o_max_x.min(c_max_x) - o_min_x.max(c_min_x)).max(0.0),
                    (c_min_x - o_max_x)
                        .max(0.0)
                        .max((o_min_x - c_max_x).max(0.0)),
                    (c_cx - o_cx).abs(),
                ),
            };
        if primary_center_delta <= 0.0 {
            continue;
        }
        let tier = u8::from(sec_overlap <= 0.0);
        let score =
            primary_gap + sec_gap * 2.5 + sec_center_dist * 0.25 + primary_center_delta * 0.1;
        if !score.is_finite() {
            continue;
        }
        let rank = (tier, score, cand_id.raw());
        let is_better = match best {
            None => true,
            Some((best_rank, _)) => {
                rank.0 < best_rank.0
                    || (rank.0 == best_rank.0
                        && (rank.1 < best_rank.1
                            || (rank.1 == best_rank.1 && rank.2 < best_rank.2)))
            }
        };
        if is_better {
            best = Some((rank, cand_id));
        }
    }
    best.map(|(_, id)| id)
}

/// Maximum depth for `trap_stack` and `return_focus_stack` to prevent unbounded growth.
const MAX_FOCUS_STACK_DEPTH: usize = 256;

/// 用于计算陷阱栈指纹的 FNV-1a 偏移基值。
const TRAP_FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// 用于计算陷阱栈指纹的 FNV-1a 质数。
const TRAP_FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 有界 LRU 作用域焦点记忆表（默认上限 256 条）。
#[derive(Clone, Debug)]
struct LastFocusedLru {
    entries: Vec<(ScopeId, FocusId)>,
    capacity: usize,
}

impl LastFocusedLru {
    fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            capacity: capacity.max(1),
        }
    }

    fn record(&mut self, scope: ScopeId, target: FocusId) {
        if let Some(pos) = self.entries.iter().position(|&(s, _)| s == scope) {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.capacity {
            self.entries.remove(0);
        }
        self.entries.push((scope, target));
    }

    fn get(&self, scope: ScopeId) -> Option<FocusId> {
        self.entries
            .iter()
            .rev()
            .find_map(|&(s, id)| (s == scope).then_some(id))
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn capacity(&self) -> usize {
        self.capacity
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// 每窗口持久键盘焦点状态机。
#[derive(Debug)]
pub struct FocusManager {
    focused: Option<FocusId>,
    /// 当前虚拟活动后代 `(host_container, active_descendant)` 单一真源。
    active_descendant: Option<(FocusId, FocusId)>,
    last_focused: LastFocusedLru,
    window_active: bool,
    visual_active: bool,
    visual_policy: FocusVisualPolicy,
    last_input_source: InputSourceKind,
    pending_focus: Option<(FocusId, FocusCause)>,
    trap_stack: Vec<FocusTrapEntry>,
    return_focus_stack: Vec<ReturnFocusEntry>,
    /// 与 `return_focus_stack` 按 `overlay_scope` 对齐的捕获祖先作用域链快照（用于原节点与直接域同被销毁时的确定性回退）。
    return_focus_ancestors: Vec<(ScopeId, SmallVec<[ScopeId; 8]>)>,
    /// 当前焦点在同直接作用域内的前兄弟快照（O(1) 4 级回退 Level 1）。
    prev_sibling: Option<FocusId>,
    /// 当前焦点在同直接作用域内的后兄弟快照（O(1) 4 级回退 Level 1）。
    next_sibling: Option<FocusId>,
    /// 当前焦点所属直接作用域快照。
    direct_scope: Option<ScopeId>,
    /// 当前焦点在最近一次已调和树中的祖先作用域链（由内向外），用于失焦回退与 `left_scopes`。
    focused_scopes: SmallVec<[ScopeId; 8]>,
    /// 上次 `reconcile` 时的树拓扑指纹。
    last_reconciled_tree_fingerprint: Option<u64>,
    /// 上次 `reconcile` 时的陷阱栈指纹。
    last_reconciled_trap_fingerprint: u64,
    /// 外部状态变更标记（例如陷阱栈或焦点在 `reconcile` 外发生变化）。
    reconcile_dirty: bool,
    /// 记录最近一次 `reconcile` 是否命中 O(1) 快速跳过路径。
    last_reconcile_fast_path: bool,
}

impl Default for FocusManager {
    fn default() -> Self {
        Self::new(FocusConfig::default())
    }
}

impl FocusManager {
    /// 按给定配置创建新的每窗口 [`FocusManager`]。
    #[must_use]
    pub fn new(config: FocusConfig) -> Self {
        Self {
            focused: None,
            active_descendant: None,
            last_focused: LastFocusedLru::new(config.last_focused_capacity),
            window_active: true,
            visual_active: false,
            visual_policy: config.visual_policy,
            last_input_source: InputSourceKind::Keyboard,
            pending_focus: None,
            trap_stack: Vec::new(),
            return_focus_stack: Vec::new(),
            return_focus_ancestors: Vec::new(),
            prev_sibling: None,
            next_sibling: None,
            direct_scope: None,
            focused_scopes: SmallVec::new(),
            last_reconciled_tree_fingerprint: None,
            last_reconciled_trap_fingerprint: TRAP_FNV_OFFSET,
            reconcile_dirty: true,
            last_reconcile_fast_path: false,
        }
    }

    /// 返回当前逻辑聚焦节点（窗口失活时仍保留）。
    #[must_use]
    pub const fn focused(&self) -> Option<FocusId> {
        self.focused
    }

    /// 判断指定节点当前是否拥有逻辑焦点。
    #[must_use]
    pub fn is_focused(&self, id: FocusId) -> bool {
        self.focused == Some(id)
    }

    /// 判断当前焦点是否落在 `scope` 作用域内。
    #[must_use]
    pub fn is_focus_within(&self, tree: &FocusTree, scope: ScopeId) -> bool {
        tree.is_focus_within(self.focused, scope)
    }

    /// 判断当前焦点（基于最近一次已提交的焦点祖先链）是否落在 `scope` 作用域内。
    ///
    /// 适用于 `begin_frame` 已清空当帧 `FocusTree`、新帧尚未完成布局的 `view()` 阶段。
    #[must_use]
    pub fn is_focus_within_cached(&self, scope: ScopeId) -> bool {
        self.focused.is_some()
            && (self.focused == Some(scope.as_focus_id()) || self.focused_scopes.contains(&scope))
    }

    /// 返回当前虚拟活动后代 `(host_container, active_descendant)`。
    #[must_use]
    pub const fn active_descendant(&self) -> Option<(FocusId, FocusId)> {
        self.active_descendant
    }

    /// 查询指定宿主容器当前的虚拟活动后代。
    #[must_use]
    pub fn active_descendant_for(&self, host: FocusId) -> Option<FocusId> {
        self.active_descendant
            .and_then(|(current_host, descendant)| (current_host == host).then_some(descendant))
    }

    /// 设置虚拟活动后代 `(host, descendant)`，返回是否发生变化。
    pub fn set_active_descendant(&mut self, host: FocusId, descendant: FocusId) -> bool {
        let next = Some((host, descendant));
        if self.active_descendant == next {
            return false;
        }
        self.active_descendant = next;
        true
    }

    /// 清除当前虚拟活动后代，返回原先是否存在活动后代。
    pub fn clear_active_descendant(&mut self) -> bool {
        self.active_descendant.take().is_some()
    }

    /// 仅当当前虚拟活动后代属于指定宿主 `host` 时将其清除，返回是否发生清除。
    pub fn clear_active_descendant_for(&mut self, host: FocusId) -> bool {
        if matches!(self.active_descendant, Some((current_host, _)) if current_host == host) {
            self.active_descendant = None;
            return true;
        }
        false
    }

    /// 返回当前窗口激活状态。
    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    /// 更新窗口激活状态。
    ///
    /// 窗口失活时保留逻辑焦点、视觉态记忆与 `last_focused`，仅使焦点环隐藏并暂停 IME。
    /// 返回激活状态是否发生变化。
    pub fn set_window_active(&mut self, active: bool) -> bool {
        if self.window_active == active {
            return false;
        }
        self.window_active = active;
        true
    }

    /// 返回当前视觉焦点环是否处于激活记忆态（未受 `window_active` 过滤）。
    #[must_use]
    pub const fn visual_active(&self) -> bool {
        self.visual_active
    }

    /// 返回当前焦点环视觉策略。
    #[must_use]
    pub const fn visual_policy(&self) -> FocusVisualPolicy {
        self.visual_policy
    }

    /// 设置焦点环视觉策略。
    pub fn set_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.visual_policy = policy;
    }

    /// 返回最近一次记录的输入来源类型（供焦点环策略与键鼠/手柄提示图标切换使用）。
    #[must_use]
    pub const fn last_input_source(&self) -> InputSourceKind {
        self.last_input_source
    }

    /// 更新当前输入来源类型；在 [`FocusVisualPolicy::Auto`] 且存在逻辑焦点时同步刷新 `visual_active`。
    ///
    /// 返回输入来源是否发生变化。
    pub fn set_input_source(&mut self, source: InputSourceKind) -> bool {
        let changed = self.last_input_source != source;
        self.last_input_source = source;
        if self.focused.is_some() && self.visual_policy == FocusVisualPolicy::Auto {
            self.visual_active = source.shows_focus_ring();
        }
        changed
    }

    /// 查询单个节点的逻辑焦点与焦点环绘制态。
    #[must_use]
    pub fn focus_visual(&self, id: FocusId) -> FocusVisualState {
        let focused = self.focused == Some(id);
        let show_focus_ring = if !focused || !self.window_active {
            false
        } else {
            match self.visual_policy {
                FocusVisualPolicy::Auto => self.visual_active,
                FocusVisualPolicy::Always => true,
                FocusVisualPolicy::Never => false,
            }
        };
        FocusVisualState {
            focused,
            show_focus_ring,
        }
    }

    /// 返回当前挂起的单帧 `PendingFocus` 请求。
    #[must_use]
    pub const fn pending_focus(&self) -> Option<(FocusId, FocusCause)> {
        self.pending_focus
    }

    /// 查询指定作用域在有界 LRU 记忆表中上次聚焦的节点。
    #[must_use]
    pub fn last_focused_for(&self, scope: ScopeId) -> Option<FocusId> {
        self.last_focused.get(scope)
    }

    /// 返回当前有界 LRU 记忆表的已用条目数。
    #[must_use]
    pub fn last_focused_len(&self) -> usize {
        self.last_focused.len()
    }

    /// 返回有界 LRU 记忆表的容量上限。
    #[must_use]
    pub fn last_focused_capacity(&self) -> usize {
        self.last_focused.capacity()
    }

    /// 清空跨帧作用域焦点记忆表。
    pub fn clear_last_focused(&mut self) {
        self.last_focused.clear();
    }

    /// 返回当前同作用域前兄弟快照。
    #[must_use]
    pub const fn prev_sibling(&self) -> Option<FocusId> {
        self.prev_sibling
    }

    /// 返回当前同作用域后兄弟快照。
    #[must_use]
    pub const fn next_sibling(&self) -> Option<FocusId> {
        self.next_sibling
    }

    /// 返回当前焦点所属直接作用域快照。
    #[must_use]
    pub const fn direct_scope(&self) -> Option<ScopeId> {
        self.direct_scope
    }

    /// 返回最近一次 `reconcile` 是否命中 O(1) 脏指纹快速跳过路径。
    #[must_use]
    pub const fn last_reconcile_was_fast_path(&self) -> bool {
        self.last_reconcile_fast_path
    }

    /// 查询当前聚焦节点的 [`TextInputMode`]。
    #[must_use]
    pub fn text_input_mode(&self, tree: &FocusTree) -> TextInputMode {
        self.focused
            .map_or(TextInputMode::None, |id| tree.text_input_mode(id))
    }

    /// 判断当前焦点是否处于文本编辑保护态（与 `ime_allowed` 解耦）。
    #[must_use]
    pub fn is_text_input_active(&self, tree: &FocusTree) -> bool {
        self.text_input_mode(tree).is_active()
    }

    /// 判断当前是否允许启用平台 IME（窗口失活时自动返回 `false` 以暂停 IME）。
    #[must_use]
    pub fn is_ime_allowed(&self, tree: &FocusTree) -> bool {
        self.window_active && self.text_input_mode(tree).is_ime_allowed()
    }

    /// 挂起一个单帧聚焦请求，等待下一帧 [`FocusManager::reconcile`] 校验并兑现。
    pub fn request_focus(&mut self, id: FocusId, cause: FocusCause) {
        self.pending_focus = Some((id, cause));
        self.reconcile_dirty = true;
    }

    /// 同帧优先请求聚焦：若 `id` 在当前 `tree` 中合法可聚焦且未被活跃模态陷阱阻挡，
    /// 则立即生效并返回 [`FocusChanged`]；否则降级记录为单帧 `PendingFocus`，留待 `reconcile` 兑现。
    pub fn request_focus_in_tree(
        &mut self,
        tree: &FocusTree,
        id: FocusId,
        cause: FocusCause,
    ) -> Option<FocusChanged> {
        if tree.is_focusable(id) && self.is_allowed_by_trap(tree, id) {
            self.pending_focus = None;
            return self.apply_focus(tree, Some(id), cause);
        }
        self.pending_focus = Some((id, cause));
        self.reconcile_dirty = true;
        None
    }

    /// 显式清除当前逻辑焦点（不会触发 4 级失焦自动回退，并自动清零虚拟活动后代）。
    pub fn blur(&mut self) -> Option<FocusChanged> {
        self.pending_focus = None;
        self.active_descendant = None;
        let from = self.focused?;
        let mut left_scopes: SmallVec<[ScopeId; 4]> = SmallVec::new();
        for &scope in &self.focused_scopes {
            left_scopes.push(scope);
        }
        self.focused = None;
        self.visual_active = false;
        self.prev_sibling = None;
        self.next_sibling = None;
        self.direct_scope = None;
        self.focused_scopes.clear();
        self.reconcile_dirty = true;
        Some(FocusChanged {
            from: Some(from),
            to: None,
            cause: FocusCause::Programmatic,
            left_scopes,
            entered_scopes: SmallVec::new(),
        })
    }

    /// 在每帧视图采集完成后将持久焦点状态与新 [`FocusTree`] 调和。
    ///
    /// * 当拓扑指纹、陷阱栈与挂起请求均未变化时走 O(1) 快速路径跳过；
    /// * 先消费单帧 `PendingFocus`（合法且未受陷阱阻挡则兑现）；
    /// * 若当前逻辑焦点在最新树中失效或被活跃模态陷阱阻挡，触发 4 级确定性失焦自动回退链。
    pub fn reconcile(&mut self, tree: &FocusTree) -> Option<FocusChanged> {
        let tree_fp = tree.fingerprint();
        let trap_fp = self.trap_fingerprint();

        if self.pending_focus.is_none()
            && !self.reconcile_dirty
            && self.last_reconciled_tree_fingerprint == Some(tree_fp)
            && self.last_reconciled_trap_fingerprint == trap_fp
        {
            self.last_reconcile_fast_path = true;
            return None;
        }
        self.last_reconcile_fast_path = false;

        // 1. 单帧消费 PendingFocus。
        if let Some((target, cause)) = self.pending_focus.take() {
            if tree.is_focusable(target) && self.is_allowed_by_trap(tree, target) {
                let changed = self.apply_focus(tree, Some(target), cause);
                self.prune_stale_active_descendant(tree);
                self.mark_reconciled(tree_fp, trap_fp);
                return changed;
            }
        }

        // 2. 校验当前焦点是否依然合法。
        if let Some(current) = self.focused {
            if tree.is_focusable(current) && self.is_allowed_by_trap(tree, current) {
                self.refresh_snapshots(tree, current);
                self.prune_stale_active_descendant(tree);
                self.mark_reconciled(tree_fp, trap_fp);
                return None;
            }
            // 当前焦点失效或越出活跃模态边界，执行 4 级确定性回退链。
            let fallback_target = self.resolve_four_level_fallback(tree, current);
            let changed = self.apply_focus(tree, fallback_target, FocusCause::Fallback);
            self.prune_stale_active_descendant(tree);
            self.mark_reconciled(tree_fp, trap_fp);
            return changed;
        }

        self.prune_stale_active_descendant(tree);
        self.mark_reconciled(tree_fp, trap_fp);
        None
    }

    /// 处理 `Tab` / `Shift+Tab` 导航键。
    pub fn handle_key(&mut self, tree: &FocusTree, key: FocusKey) -> Option<FocusChanged> {
        match key {
            FocusKey::Tab => self.handle_tab(tree, false),
            FocusKey::ShiftTab => self.handle_tab(tree, true),
        }
    }

    /// 执行 `Tab`（`backwards == false`）或 `Shift+Tab`（`backwards == true`）遍历。
    ///
    /// 遵循 `Local` / `Cycle` / `Once`、局部 `tab_index` 与活跃模态陷阱边界，
    /// 跳过 `tab_stop == false` 与不可聚焦节点。
    pub fn handle_tab(&mut self, tree: &FocusTree, backwards: bool) -> Option<FocusChanged> {
        let modal_scope = self.active_modal_scope();
        let effective_root = match modal_scope {
            Some(modal) => {
                if !tree.is_scope_enabled(modal) {
                    return None;
                }
                modal
            }
            None => ScopeId::ROOT,
        };

        let mut traversal_root = match self.focused {
            Some(cur) if tree.is_within_scope(cur, effective_root) => {
                tree.nearest_cycle_scope(cur, effective_root)
            }
            _ => effective_root,
        };

        let mut walk = tree.collect_tab_stops(traversal_root, self.focused, None, &|scope| {
            self.last_focused.get(scope)
        });
        // 若内层非模态 `Cycle` 容器已为空（无任何合法 Tab 停点），回退至 `effective_root` 防止键盘导航死锁。
        if walk.stops.is_empty() && traversal_root != effective_root {
            traversal_root = effective_root;
            walk = tree.collect_tab_stops(traversal_root, self.focused, None, &|scope| {
                self.last_focused.get(scope)
            });
        }
        if walk.stops.is_empty() {
            return None;
        }

        let wraps = modal_scope == Some(traversal_root)
            || tree
                .scope(traversal_root)
                .is_some_and(|s| s.navigation == TabNavigationMode::Cycle);

        let len = walk.stops.len();
        let next_idx = if let Some(cur_idx) = walk.current_stop_index {
            if backwards {
                if cur_idx > 0 {
                    Some(cur_idx - 1)
                } else if wraps {
                    Some(len - 1)
                } else {
                    None
                }
            } else if cur_idx + 1 < len {
                Some(cur_idx + 1)
            } else if wraps {
                Some(0)
            } else {
                None
            }
        } else if let Some(insert_idx) = walk.current_insert_index {
            if backwards {
                if insert_idx > 0 {
                    Some(insert_idx - 1)
                } else if wraps {
                    Some(len - 1)
                } else {
                    None
                }
            } else if insert_idx < len {
                Some(insert_idx)
            } else if wraps {
                Some(0)
            } else {
                None
            }
        } else if backwards {
            Some(len - 1)
        } else {
            Some(0)
        }?;

        let target = walk.stops[next_idx];
        self.pending_focus = None;
        self.apply_focus(tree, Some(target), FocusCause::Keyboard)
    }

    /// 供捕获 `Tab` 的编辑器或表格在 `Ctrl+Tab` 时主动逃出当前直接作用域，移至作用域外的下一个停点。
    pub fn focus_next_outside_scope(&mut self, tree: &FocusTree) -> Option<FocusChanged> {
        self.focus_outside_scope(tree, false)
    }

    /// 供捕获 `Tab` 的编辑器或表格在 `Ctrl+Shift+Tab` 时主动逃出当前直接作用域，移至作用域外的上一个停点。
    pub fn focus_prev_outside_scope(&mut self, tree: &FocusTree) -> Option<FocusChanged> {
        self.focus_outside_scope(tree, true)
    }

    /// 处理 `F6` / `Shift+F6` 地标区域（Landmark）环切。
    ///
    /// * 模态内：仅在模态子树内的 Landmark 间环切；`<= 1` 时返回 [`F6Result::Consumed`] 防止逃逸。
    /// * 非模态：Landmark `>= 2` 时环切并恢复目标区 `last_focused`；`<= 1` 时返回 [`F6Result::PassThrough`] 放行。
    pub fn handle_f6(&mut self, tree: &FocusTree, backwards: bool) -> F6Result {
        let modal_scope = self.active_modal_scope();
        let landmarks = tree.landmarks(modal_scope);
        if landmarks.len() <= 1 {
            return if modal_scope.is_some() {
                F6Result::Consumed
            } else {
                F6Result::PassThrough
            };
        }

        // 若当前焦点处于嵌套地标中，定位最内层命中的地标。
        let current_landmark_idx = self.focused.and_then(|focused| {
            let mut matched = None;
            for (idx, &lm) in landmarks.iter().enumerate() {
                if tree.is_within_scope(focused, lm) {
                    matched = Some(idx);
                }
            }
            matched
        });

        let len = landmarks.len();
        let mut target_node = None;
        for step in 1..=len {
            let candidate_idx = match current_landmark_idx {
                Some(idx) if backwards => (idx + len - (step % len)) % len,
                Some(idx) => (idx + step) % len,
                None if backwards => len - step,
                None => step - 1,
            };
            let target_landmark = landmarks[candidate_idx];
            if let Some(found) = self
                .last_focused
                .get(target_landmark)
                .filter(|&id| {
                    tree.is_focusable(id)
                        && tree.is_within_scope(id, target_landmark)
                        && self.is_allowed_by_trap(tree, id)
                })
                .or_else(|| {
                    tree.first_focusable_in_scope_matching(target_landmark, &|id| {
                        self.is_allowed_by_trap(tree, id)
                    })
                })
            {
                target_node = Some(found);
                break;
            }
        }

        let Some(target) = target_node else {
            return F6Result::Consumed;
        };
        self.pending_focus = None;
        match self.apply_focus(tree, Some(target), FocusCause::Keyboard) {
            Some(changed) => F6Result::Moved(changed),
            None => F6Result::Consumed,
        }
    }

    /// 沿当前聚焦节点最近带 [`RovingPolicy`] 的祖先作用域执行方向键漫游步进。
    pub fn handle_roving(
        &mut self,
        tree: &FocusTree,
        direction: RovingKey,
    ) -> Option<FocusChanged> {
        let current = self.focused?;
        let modal_scope = self.active_modal_scope();
        let (roving_scope, policy) = tree.nearest_roving_scope(current, modal_scope)?;
        let items = tree.roving_items(roving_scope);
        let len = items.len();
        if len == 0 {
            return None;
        }
        let cur = items.iter().position(|&id| id == current)?;

        let next_idx = match policy {
            RovingPolicy::Linear {
                orientation, wrap, ..
            } => match (orientation, direction) {
                (_, RovingKey::Home) => Some(0),
                (_, RovingKey::End) => Some(len - 1),
                (RovingOrientation::Horizontal | RovingOrientation::Both, RovingKey::Left)
                | (RovingOrientation::Vertical | RovingOrientation::Both, RovingKey::Up) => {
                    if cur > 0 {
                        Some(cur - 1)
                    } else if wrap {
                        Some(len - 1)
                    } else {
                        None
                    }
                }
                (RovingOrientation::Horizontal | RovingOrientation::Both, RovingKey::Right)
                | (RovingOrientation::Vertical | RovingOrientation::Both, RovingKey::Down) => {
                    if cur + 1 < len {
                        Some(cur + 1)
                    } else if wrap {
                        Some(0)
                    } else {
                        None
                    }
                }
                _ => None,
            },
            RovingPolicy::Grid { columns, wrap, .. } => {
                let cols = columns.max(1);
                match direction {
                    RovingKey::Home => Some(0),
                    RovingKey::End => Some(len - 1),
                    RovingKey::Left => {
                        if cur > 0 {
                            Some(cur - 1)
                        } else if wrap {
                            Some(len - 1)
                        } else {
                            None
                        }
                    }
                    RovingKey::Right => {
                        if cur + 1 < len {
                            Some(cur + 1)
                        } else if wrap {
                            Some(0)
                        } else {
                            None
                        }
                    }
                    RovingKey::Up => cur.checked_sub(cols),
                    RovingKey::Down => (cur + cols < len).then_some(cur + cols),
                }
            }
            RovingPolicy::Tree { wrap, .. } => match direction {
                RovingKey::Home => Some(0),
                RovingKey::End => Some(len - 1),
                RovingKey::Up => {
                    if cur > 0 {
                        Some(cur - 1)
                    } else if wrap {
                        Some(len - 1)
                    } else {
                        None
                    }
                }
                RovingKey::Down => {
                    if cur + 1 < len {
                        Some(cur + 1)
                    } else if wrap {
                        Some(0)
                    } else {
                        None
                    }
                }
                // 树形视图的 Left/Right 交由控件处理节点展开/折叠。
                RovingKey::Left | RovingKey::Right => None,
            },
        }?;

        let target = items[next_idx];
        if target == current || !self.is_allowed_by_trap(tree, target) {
            return None;
        }
        self.pending_focus = None;
        self.apply_focus(tree, Some(target), FocusCause::Keyboard)
    }

    /// 在启用了 [`DirectionalNavigationMode`] 的作用域内执行基于几何边界矩形的 2D 方向键焦点切换。
    ///
    /// 调用方须保证 Step 3（聚焦节点消费）、Step 3.5（`CAPTURE_ARROWS` 让渡）与
    /// Step 4e（`RovingPolicy` 拓扑导航）均未消费该按键。
    /// `node_rects` 中每项为 `(FocusId, [x, y, width, height])`。
    pub fn handle_xy_focus(
        &mut self,
        tree: &FocusTree,
        key: RovingKey,
        node_rects: &[(FocusId, [f32; 4])],
    ) -> Option<FocusChanged> {
        let direction = FocusDirection::from_roving_key(key)?;
        let current = self.focused()?;
        if tree.text_input_mode(current).is_active() {
            return None;
        }
        let modal_root = self.active_modal_scope();
        let (nav_scope_id, mode) = tree.nearest_directional_scope(current, modal_root)?;
        let DirectionalNavigationMode::Enabled {
            cross_scope,
            include_self_focusable,
        } = mode
        else {
            return None;
        };
        let &(_, origin_rect) = node_rects.iter().find(|(id, _)| *id == current)?;
        if !is_valid_rect(origin_rect) {
            return None;
        }

        let current_parent_scope = tree.ancestors(current).into_iter().next();
        let mut candidates: Vec<(FocusId, [f32; 4])> = Vec::with_capacity(node_rects.len());
        for &(cand_id, rect) in node_rects {
            if cand_id == current || !is_valid_rect(rect) {
                continue;
            }
            if !tree.is_focusable(cand_id) || !self.is_allowed_by_trap(tree, cand_id) {
                continue;
            }
            // 若不允许包含 `self_focusable` 作用域容器，则跳过与其 `ScopeId` 同键的容器节点。
            if !include_self_focusable
                && tree
                    .scope(ScopeId::new(cand_id))
                    .is_some_and(|s| s.self_focusable)
            {
                continue;
            }
            let cand_ancestors = tree.ancestors(cand_id);
            if !cand_ancestors.contains(&nav_scope_id) {
                continue;
            }
            if !cross_scope && cand_ancestors.into_iter().next() != current_parent_scope {
                continue;
            }
            candidates.push((cand_id, rect));
        }

        let target = find_xy_focus_candidate(current, origin_rect, direction, &candidates)?;
        self.pending_focus = None;
        self.apply_focus(tree, Some(target), FocusCause::Keyboard)
    }

    /// 使用 [`Spatial2D`] 在启用了 [`DirectionalNavigationMode`] 的作用域内执行确定性 2D 空间寻路
    /// （支持显式邻居覆写、角度锥权重、重叠边界分级与输入来源标记）。
    pub fn handle_spatial_2d(
        &mut self,
        tree: &FocusTree,
        direction: FocusDirection,
        nodes: &[SpatialNode],
        spatial: Spatial2D,
        source: InputSourceKind,
    ) -> Option<FocusChanged> {
        let (origin, candidates) = self.collect_spatial_2d_candidates(tree, nodes)?;
        // 即使边缘撞墙未切换焦点，也同步更新输入来源与自动焦点环可见性。
        self.set_input_source(source);
        let target = spatial.find_next(&origin, direction, &candidates)?;
        self.pending_focus = None;
        self.apply_focus(tree, Some(target), source.to_focus_cause())
    }

    /// 使用 [`Spatial2D`] 按任意二维方向向量（例如手柄左摇杆）执行确定性 2D 空间寻路。
    pub fn handle_spatial_2d_vector(
        &mut self,
        tree: &FocusTree,
        direction_vec: [f32; 2],
        nodes: &[SpatialNode],
        spatial: Spatial2D,
        source: InputSourceKind,
    ) -> Option<FocusChanged> {
        let [vx, vy] = direction_vec;
        if !vx.is_finite() || !vy.is_finite() {
            return None;
        }
        let len = vx.hypot(vy);
        if !len.is_finite() || len <= 1e-6 {
            return None;
        }
        let (origin, candidates) = self.collect_spatial_2d_candidates(tree, nodes)?;
        // 有效方向输入即使边缘撞墙未命中候选，也同步更新输入来源与自动焦点环可见性。
        self.set_input_source(source);
        let target = spatial.find_next_by_vector(&origin, direction_vec, &candidates)?;
        self.pending_focus = None;
        self.apply_focus(tree, Some(target), source.to_focus_cause())
    }

    /// 收集当前聚焦节点在活跃空间导航作用域内的合法 [`SpatialNode`] 候选列表。
    fn collect_spatial_2d_candidates(
        &self,
        tree: &FocusTree,
        nodes: &[SpatialNode],
    ) -> Option<(SpatialNode, Vec<SpatialNode>)> {
        let current = self.focused?;
        if tree.text_input_mode(current).is_active() {
            return None;
        }
        let modal_root = self.active_modal_scope();
        let (nav_scope_id, mode) = tree.nearest_directional_scope(current, modal_root)?;
        let DirectionalNavigationMode::Enabled {
            cross_scope,
            include_self_focusable,
        } = mode
        else {
            return None;
        };
        let origin = *nodes.iter().find(|n| n.id == current)?;
        if !is_valid_rect(origin.rect) {
            return None;
        }

        let current_parent_scope = tree.ancestors(current).into_iter().next();
        let mut candidates: Vec<SpatialNode> = Vec::with_capacity(nodes.len());
        for &cand in nodes {
            if cand.id == current || !is_valid_rect(cand.rect) {
                continue;
            }
            if !tree.is_focusable(cand.id) || !self.is_allowed_by_trap(tree, cand.id) {
                continue;
            }
            if !include_self_focusable
                && tree
                    .scope(ScopeId::new(cand.id))
                    .is_some_and(|s| s.self_focusable)
            {
                continue;
            }
            let cand_ancestors = tree.ancestors(cand.id);
            if !cand_ancestors.contains(&nav_scope_id) {
                continue;
            }
            if !cross_scope && cand_ancestors.into_iter().next() != current_parent_scope {
                continue;
            }
            candidates.push(cand);
        }
        Some((origin, candidates))
    }

    /// 推入一个作用域焦点陷阱（若同 `scope` 已存在则更新级别并置顶）。
    pub fn push_trap(&mut self, scope: ScopeId, level: FocusTrapLevel) {
        if let Some(pos) = self.trap_stack.iter().position(|e| e.scope == scope) {
            self.trap_stack.remove(pos);
        } else if self.trap_stack.len() >= MAX_FOCUS_STACK_DEPTH {
            self.trap_stack.remove(0);
        }
        self.trap_stack.push(FocusTrapEntry { scope, level });
        self.reconcile_dirty = true;
    }

    /// 弹出指定作用域的焦点陷阱，并自动清零关联虚拟活动后代。
    pub fn pop_trap(&mut self, scope: ScopeId) -> Option<FocusTrapEntry> {
        let pos = self.trap_stack.iter().rposition(|e| e.scope == scope)?;
        self.active_descendant = None;
        self.reconcile_dirty = true;
        Some(self.trap_stack.remove(pos))
    }

    /// 弹出栈顶焦点陷阱，并自动清零关联虚拟活动后代。
    pub fn pop_top_trap(&mut self) -> Option<FocusTrapEntry> {
        let entry = self.trap_stack.pop()?;
        self.active_descendant = None;
        self.reconcile_dirty = true;
        Some(entry)
    }

    /// 移除全部 [`FocusTrapLevel::LightDismiss`] 轻关闭浮层（通常用于窗口失活清理）。
    pub fn clear_light_dismiss_traps(&mut self) -> SmallVec<[ScopeId; 4]> {
        let mut removed = SmallVec::new();
        self.trap_stack.retain(|entry| {
            if entry.level == FocusTrapLevel::LightDismiss {
                removed.push(entry.scope);
                false
            } else {
                true
            }
        });
        if !removed.is_empty() {
            self.active_descendant = None;
            self.reconcile_dirty = true;
        }
        removed
    }

    /// 清空全部作用域焦点陷阱并重置虚拟活动后代（用于停靠↔独立窗热切换原子清栈）。
    pub fn clear_traps(&mut self) {
        if !self.trap_stack.is_empty() {
            self.trap_stack.clear();
            self.active_descendant = None;
            self.reconcile_dirty = true;
        }
    }

    /// 返回当前陷阱栈切片（由底到顶）。
    #[must_use]
    pub fn trap_stack(&self) -> &[FocusTrapEntry] {
        &self.trap_stack
    }

    /// 返回栈顶焦点陷阱条目。
    #[must_use]
    pub fn active_trap(&self) -> Option<FocusTrapEntry> {
        self.trap_stack.last().copied()
    }

    /// 返回最顶层 [`FocusTrapLevel::Modal`] 模态陷阱的作用域标识。
    #[must_use]
    pub fn active_modal_scope(&self) -> Option<ScopeId> {
        self.trap_stack
            .iter()
            .rev()
            .find_map(|entry| (entry.level == FocusTrapLevel::Modal).then_some(entry.scope))
    }

    /// 校验节点 `id` 是否被当前活跃模态陷阱放行（供指针点击防穿透与程序化聚焦统一调用）。
    ///
    /// 最顶层 [`FocusTrapLevel::Modal`] 及其之上叠加的 [`FocusTrapLevel::LightDismiss`] 浮层均放行；
    /// 位于该模态之下的作用域仍被严格隔离。
    #[must_use]
    pub fn is_allowed_by_trap(&self, tree: &FocusTree, id: FocusId) -> bool {
        let Some(modal_idx) = self
            .trap_stack
            .iter()
            .rposition(|entry| entry.level == FocusTrapLevel::Modal)
        else {
            return true;
        };
        self.trap_stack[modal_idx..]
            .iter()
            .any(|entry| tree.is_within_scope(id, entry.scope))
    }

    /// 原子进入嵌套作用域焦点陷阱（Modal / Popup）：
    /// 1. 仅在同 `trap.scope` 尚未登记陷阱与恢复记录时捕获外部焦点、完整祖先作用域链与视觉态（防止重入覆写外部恢复目标）；
    /// 2. 压入或原地更新 [`FocusTrapEntry`]（重入时保持既有栈序不破坏嵌套层级）；
    /// 3. 若重入且当前焦点已合法位于该陷阱作用域内并受陷阱放行，则保持现状不打断用户导航；
    /// 4. 否则按 `initial_focus` -> 作用域 `last_focused` -> 作用域首个可聚焦节点顺序捕获焦点；
    /// 5. 若首帧浮层尚未入树导致无可用初始目标：若有 `initial_focus` 则挂起单帧 `pending_focus`，且若当前焦点被活跃模态陷阱阻挡则立即清焦防越界残留。
    pub fn enter_focus_trap(
        &mut self,
        tree: &FocusTree,
        trap: FocusTrap,
        cause: FocusCause,
    ) -> Option<FocusChanged> {
        let already_trapped = self
            .trap_stack
            .iter()
            .any(|entry| entry.scope == trap.scope);
        let has_return_entry = self
            .return_focus_stack
            .iter()
            .any(|entry| entry.overlay_scope == trap.scope);
        if !already_trapped && !has_return_entry {
            self.push_return_focus_for(trap.scope);
        }

        if let Some(existing) = self
            .trap_stack
            .iter_mut()
            .find(|entry| entry.scope == trap.scope)
        {
            if existing.level != trap.level {
                existing.level = trap.level;
                self.reconcile_dirty = true;
            }
        } else {
            self.push_trap(trap.scope, trap.level);
        }

        let is_top_trap = self
            .trap_stack
            .last()
            .is_some_and(|entry| entry.scope == trap.scope);
        if already_trapped
            && (!is_top_trap
                || self.focused.is_some_and(|cur| {
                    tree.is_focusable(cur)
                        && tree.is_within_scope(cur, trap.scope)
                        && self.is_allowed_by_trap(tree, cur)
                }))
        {
            return None;
        }

        let initial_target = trap
            .initial_focus
            .filter(|&id| {
                tree.is_focusable(id)
                    && tree.is_within_scope(id, trap.scope)
                    && self.is_allowed_by_trap(tree, id)
            })
            .or_else(|| {
                self.last_focused.get(trap.scope).filter(|&id| {
                    tree.is_focusable(id)
                        && tree.is_within_scope(id, trap.scope)
                        && self.is_allowed_by_trap(tree, id)
                })
            })
            .or_else(|| {
                tree.first_focusable_in_scope(trap.scope)
                    .filter(|&id| self.is_allowed_by_trap(tree, id))
            });

        if let Some(target) = initial_target {
            self.pending_focus = None;
            self.apply_focus(tree, Some(target), cause)
        } else {
            if let Some(requested) = trap.initial_focus {
                self.pending_focus = Some((requested, cause));
                self.reconcile_dirty = true;
            } else {
                self.pending_focus = None;
            }
            if self
                .focused
                .is_some_and(|cur| !self.is_allowed_by_trap(tree, cur))
            {
                self.apply_focus(tree, None, cause)
            } else {
                None
            }
        }
    }

    /// 原子退出指定作用域焦点陷阱并按 [`ReturnFocus`] 规则精确恢复或确定性回退焦点。
    pub fn exit_focus_trap(
        &mut self,
        tree: &FocusTree,
        overlay_scope: ScopeId,
        skip_restore: bool,
    ) -> Option<ReturnFocus> {
        self.pop_trap(overlay_scope);
        self.restore_return_focus_detailed(tree, overlay_scope, skip_restore)
    }

    /// 原子退出栈顶焦点陷阱并按 [`ReturnFocus`] 规则恢复焦点。
    pub fn exit_top_focus_trap(
        &mut self,
        tree: &FocusTree,
        skip_restore: bool,
    ) -> Option<ReturnFocus> {
        let top = self.pop_top_trap()?;
        self.restore_return_focus_detailed(tree, top.scope, skip_restore)
    }

    /// 推入一条浮层焦点恢复记录（若同 `overlay_scope` 已存在则原地更新并置顶）。
    pub fn push_return_focus(&mut self, entry: ReturnFocusEntry) {
        if let Some(pos) = self
            .return_focus_stack
            .iter()
            .position(|e| e.overlay_scope == entry.overlay_scope)
        {
            self.return_focus_stack.remove(pos);
        } else if self.return_focus_stack.len() >= MAX_FOCUS_STACK_DEPTH {
            let evicted = self.return_focus_stack.remove(0);
            self.remove_return_focus_ancestors(evicted.overlay_scope);
        }
        self.return_focus_stack.push(entry);
    }

    /// 自动捕获当前逻辑焦点、完整祖先作用域链与视觉态，推入一条 [`ReturnFocusEntry`]。
    pub fn push_return_focus_for(&mut self, overlay_scope: ScopeId) {
        let ancestors = self.focused_scopes.clone();
        self.push_return_focus(ReturnFocusEntry {
            overlay_scope,
            target: self.focused,
            fallback_scope: self.direct_scope,
            prior_visual_active: self.visual_active,
        });
        self.record_return_focus_ancestors(overlay_scope, ancestors);
    }

    /// 返回当前焦点恢复栈切片。
    #[must_use]
    pub fn return_focus_stack(&self) -> &[ReturnFocusEntry] {
        &self.return_focus_stack
    }

    /// 清空全部焦点恢复栈条目（用于停靠↔独立窗热切换原子清栈）。
    pub fn clear_return_focus_stack(&mut self) {
        self.return_focus_stack.clear();
        self.return_focus_ancestors.clear();
    }

    /// 按谓词剪枝焦点恢复栈（用于切面板或卸载作用域时清除失效条目）。
    pub fn retain_return_focus(&mut self, mut predicate: impl FnMut(&ReturnFocusEntry) -> bool) {
        self.return_focus_stack.retain(|entry| predicate(entry));
        let remaining = &self.return_focus_stack;
        self.return_focus_ancestors
            .retain(|(scope, _)| remaining.iter().any(|entry| entry.overlay_scope == *scope));
    }

    /// 浮层关闭时从恢复栈弹出对应条目并还原焦点，返回携带恢复路径分类的 [`ReturnFocus`] 报告。
    ///
    /// 回退优先级（严格截断于当前活跃外层模态边界）：
    /// 1. 原聚焦节点仍合法可聚焦 -> [`ReturnFocusOutcome::Exact`]；
    /// 2. 沿 `fallback_scope` 与压栈时捕获的完整祖先作用域链由内向外寻找最近有效祖先 ->
    ///    [`ReturnFocusOutcome::NearestAncestor`]；
    /// 3. 回退至当前有效根（外层模态或窗口根）的默认焦点 -> [`ReturnFocusOutcome::DefaultFallback`]；
    /// 4. 无任何可用焦点 -> [`ReturnFocusOutcome::Cleared`]。
    pub fn restore_return_focus_detailed(
        &mut self,
        tree: &FocusTree,
        overlay_scope: ScopeId,
        skip_restore: bool,
    ) -> Option<ReturnFocus> {
        let pos = self
            .return_focus_stack
            .iter()
            .rposition(|e| e.overlay_scope == overlay_scope)?;
        let entry = self.return_focus_stack.remove(pos);
        let captured_ancestors = self.take_return_focus_ancestors(overlay_scope);
        // 嵌套模态乱序关闭时，将本层捕获的恢复链拼接传递给依赖本层作用域的上层浮层，避免归还链断裂。
        let closed_under_higher_overlay = pos < self.return_focus_stack.len();
        if closed_under_higher_overlay {
            self.splice_return_focus_chain(tree, pos, overlay_scope, entry, &captured_ancestors);
        }
        self.active_descendant = None;
        if skip_restore {
            return Some(ReturnFocus {
                overlay_scope,
                outcome: ReturnFocusOutcome::Skipped,
                changed: None,
            });
        }

        // 若乱序关闭下层浮层时，当前焦点仍合法落在剩余活跃前景陷阱内，保持前景焦点不被抢占。
        if closed_under_higher_overlay
            && self.focused.is_some_and(|cur| {
                tree.is_focusable(cur)
                    && self.is_allowed_by_trap(tree, cur)
                    && self
                        .trap_stack
                        .iter()
                        .any(|trap| tree.is_within_scope(cur, trap.scope))
            })
        {
            return Some(ReturnFocus {
                overlay_scope,
                outcome: ReturnFocusOutcome::Skipped,
                changed: None,
            });
        }

        let cause = FocusCause::Restoration {
            inherit_visible: entry.prior_visual_active,
        };
        self.pending_focus = None;

        // 1. 优先精确恢复原聚焦节点。
        if let Some(target) = entry.target
            && tree.is_focusable(target)
            && self.is_allowed_by_trap(tree, target)
        {
            let changed = self.apply_focus(tree, Some(target), cause);
            return Some(ReturnFocus {
                overlay_scope,
                outcome: ReturnFocusOutcome::Exact(target),
                changed,
            });
        }

        // 2. 原节点失效时，先沿实时树 fallback_scope 父链，再沿压栈时捕获的完整祖先链回退（截断于活跃模态）。
        let modal_scope = self.active_modal_scope();
        if let Some(start_scope) = entry.fallback_scope
            && let Some((scope, recovered)) = self.fallback_from_scope_chain_with_scope(
                tree,
                start_scope,
                entry.target,
                modal_scope,
            )
        {
            let outcome = if scope == ScopeId::ROOT && modal_scope.is_none() {
                ReturnFocusOutcome::DefaultFallback(recovered)
            } else {
                ReturnFocusOutcome::NearestAncestor {
                    scope,
                    target: recovered,
                }
            };
            let changed = self.apply_focus(tree, Some(recovered), cause);
            return Some(ReturnFocus {
                overlay_scope,
                outcome,
                changed,
            });
        }

        for &anc in &captured_ancestors {
            if anc == ScopeId::ROOT && modal_scope.is_none() {
                continue;
            }
            if !self.is_scope_allowed_by_modal(tree, anc, modal_scope) {
                if self.is_scope_outside_modal(tree, anc, modal_scope) {
                    break;
                }
                continue;
            }
            if let Some(recovered) = self.pick_scope_fallback(tree, anc, entry.target, modal_scope)
            {
                let changed = self.apply_focus(tree, Some(recovered), cause);
                return Some(ReturnFocus {
                    overlay_scope,
                    outcome: ReturnFocusOutcome::NearestAncestor {
                        scope: anc,
                        target: recovered,
                    },
                    changed,
                });
            }
            if modal_scope == Some(anc) {
                break;
            }
        }

        // 3. 若打开浮层前存在目标或祖先链但均已失效，回退至当前有效模态或根域默认焦点。
        if entry.target.is_some()
            || entry.fallback_scope.is_some()
            || !captured_ancestors.is_empty()
        {
            let root = modal_scope.unwrap_or(ScopeId::ROOT);
            if let Some(recovered) = self.pick_scope_fallback(tree, root, entry.target, modal_scope)
            {
                let changed = self.apply_focus(tree, Some(recovered), cause);
                return Some(ReturnFocus {
                    overlay_scope,
                    outcome: ReturnFocusOutcome::DefaultFallback(recovered),
                    changed,
                });
            }
        }

        let changed = self.apply_focus(tree, None, cause);
        Some(ReturnFocus {
            overlay_scope,
            outcome: ReturnFocusOutcome::Cleared,
            changed,
        })
    }

    /// 浮层关闭时从恢复栈弹出对应条目并还原焦点。
    ///
    /// * 当 `skip_restore == true`（例如点击了外部另一个可聚焦控件触发轻关闭）时，仅出栈不覆盖焦点；
    /// * 当原 `target` 已失效时，自动沿 `fallback_scope` 与捕获祖先链确定性回退；
    /// * 恢复原因固定为 [`FocusCause::Restoration`] 并携带 `prior_visual_active`。
    pub fn restore_return_focus(
        &mut self,
        tree: &FocusTree,
        overlay_scope: ScopeId,
        skip_restore: bool,
    ) -> Option<FocusChanged> {
        self.restore_return_focus_detailed(tree, overlay_scope, skip_restore)
            .and_then(|report| report.changed)
    }

    /// 记录与 `overlay_scope` 绑定的压栈时刻祖先作用域链快照。
    fn record_return_focus_ancestors(
        &mut self,
        overlay_scope: ScopeId,
        ancestors: SmallVec<[ScopeId; 8]>,
    ) {
        self.remove_return_focus_ancestors(overlay_scope);
        if self.return_focus_ancestors.len() >= MAX_FOCUS_STACK_DEPTH {
            self.return_focus_ancestors.remove(0);
        }
        self.return_focus_ancestors.push((overlay_scope, ancestors));
    }

    /// 移除指定 `overlay_scope` 的祖先链快照。
    fn remove_return_focus_ancestors(&mut self, overlay_scope: ScopeId) {
        if let Some(pos) = self
            .return_focus_ancestors
            .iter()
            .rposition(|(scope, _)| *scope == overlay_scope)
        {
            self.return_focus_ancestors.remove(pos);
        }
    }

    /// 取出指定 `overlay_scope` 的祖先链快照。
    fn take_return_focus_ancestors(&mut self, overlay_scope: ScopeId) -> SmallVec<[ScopeId; 8]> {
        if let Some(pos) = self
            .return_focus_ancestors
            .iter()
            .rposition(|(scope, _)| *scope == overlay_scope)
        {
            self.return_focus_ancestors.remove(pos).1
        } else {
            SmallVec::new()
        }
    }

    /// 下层浮层乱序退出时，将已弹出的恢复条目与祖先链拼接给上方直接依赖它的浮层条目。
    fn splice_return_focus_chain(
        &mut self,
        tree: &FocusTree,
        start_pos: usize,
        closed_scope: ScopeId,
        closed_entry: ReturnFocusEntry,
        closed_ancestors: &SmallVec<[ScopeId; 8]>,
    ) {
        let mut spliced_scopes: SmallVec<[ScopeId; 4]> = SmallVec::new();
        for higher in &mut self.return_focus_stack[start_pos..] {
            let higher_ancestors_contains_closed = self
                .return_focus_ancestors
                .iter()
                .rev()
                .find(|(scope, _)| *scope == higher.overlay_scope)
                .is_some_and(|(_, anc)| anc.contains(&closed_scope));
            let depends_on_closed = higher.fallback_scope == Some(closed_scope)
                || higher_ancestors_contains_closed
                || higher.target.is_some_and(|target| {
                    target == closed_scope.as_focus_id()
                        || tree.is_within_scope(target, closed_scope)
                });
            if depends_on_closed {
                higher.target = closed_entry.target;
                higher.fallback_scope = closed_entry.fallback_scope;
                higher.prior_visual_active = closed_entry.prior_visual_active;
                spliced_scopes.push(higher.overlay_scope);
            }
        }
        for scope in spliced_scopes {
            self.record_return_focus_ancestors(scope, closed_ancestors.clone());
        }
    }

    /// 逃出当前直接作用域的内部共享实现。
    fn focus_outside_scope(&mut self, tree: &FocusTree, backwards: bool) -> Option<FocusChanged> {
        let current = self.focused?;
        let modal_scope = self.active_modal_scope();
        let effective_root = match modal_scope {
            Some(modal) => {
                if !tree.is_scope_enabled(modal) {
                    return None;
                }
                modal
            }
            None => ScopeId::ROOT,
        };

        let escape_scope = tree.parent_scope(current)?;
        if escape_scope == effective_root || !tree.is_scope_within(escape_scope, effective_root) {
            return None;
        }

        let walk =
            tree.collect_tab_stops(effective_root, self.focused, Some(escape_scope), &|scope| {
                self.last_focused.get(scope)
            });
        let (range_start, range_end) = walk.escape_scope_range?;
        let len = walk.stops.len();
        if len == 0 {
            return None;
        }

        let wraps = modal_scope == Some(effective_root)
            || tree
                .scope(effective_root)
                .is_some_and(|s| s.navigation == TabNavigationMode::Cycle);

        let candidate = if backwards {
            // 先从 escape_scope 之前逆向查找，未找到且允许回绕则从尾部查到 range_end。
            (0..range_start)
                .rev()
                .find_map(|i| {
                    let id = walk.stops[i];
                    (!tree.is_within_scope(id, escape_scope)).then_some(id)
                })
                .or_else(|| {
                    if !wraps {
                        return None;
                    }
                    (range_end..len).rev().find_map(|i| {
                        let id = walk.stops[i];
                        (!tree.is_within_scope(id, escape_scope)).then_some(id)
                    })
                })
        } else {
            // 先从 escape_scope 之后正向查找，未找到且允许回绕则从头部查到 range_start。
            (range_end..len)
                .find_map(|i| {
                    let id = walk.stops[i];
                    (!tree.is_within_scope(id, escape_scope)).then_some(id)
                })
                .or_else(|| {
                    if !wraps {
                        return None;
                    }
                    (0..range_start).find_map(|i| {
                        let id = walk.stops[i];
                        (!tree.is_within_scope(id, escape_scope)).then_some(id)
                    })
                })
        }?;

        self.pending_focus = None;
        self.apply_focus(tree, Some(candidate), FocusCause::Keyboard)
    }

    /// 4 级确定性失焦自动回退链。
    fn resolve_four_level_fallback(&self, tree: &FocusTree, lost_id: FocusId) -> Option<FocusId> {
        let modal_scope = self.active_modal_scope();

        // Level 1：同作用域相邻兄弟优先（next_sibling -> prev_sibling）。
        if let Some(next) = self.next_sibling {
            if next != lost_id && tree.is_focusable(next) && self.is_allowed_by_trap(tree, next) {
                return Some(next);
            }
        }
        if let Some(prev) = self.prev_sibling {
            if prev != lost_id && tree.is_focusable(prev) && self.is_allowed_by_trap(tree, prev) {
                return Some(prev);
            }
        }

        // Level 2：所属作用域 last_focused 历史仍存活节点 -> 若 self_focusable 则落至作用域自身。
        if let Some(scope) = self.direct_scope {
            if self.is_scope_allowed_by_modal(tree, scope, modal_scope) {
                if let Some(remembered) = self.last_focused.get(scope) {
                    if remembered != lost_id
                        && tree.is_focusable(remembered)
                        && tree.is_within_scope(remembered, scope)
                        && self.is_allowed_by_trap(tree, remembered)
                    {
                        return Some(remembered);
                    }
                }
                if tree.is_scope_self_focusable(scope) {
                    let scope_focus_id = scope.as_focus_id();
                    if scope_focus_id != lost_id && self.is_allowed_by_trap(tree, scope_focus_id) {
                        return Some(scope_focus_id);
                    }
                }
            }
        }

        // Level 3：沿祖先 FocusScope 链逐级向上回退（严格截断于当前活跃模态陷阱边界）。
        let mut crossed_modal = false;
        let mut checked_root = false;
        for &anc in &self.focused_scopes {
            if anc == ScopeId::ROOT {
                checked_root = true;
            }
            if Some(anc) == self.direct_scope {
                // 若所属域不可自聚焦且 last_focused 失效，在离开前检查其是否还有其他可用子节点。
                if self.is_scope_allowed_by_modal(tree, anc, modal_scope) {
                    if let Some(child) = tree.first_focusable_child_in_scope_matching(anc, &|id| {
                        id != lost_id && self.is_allowed_by_trap(tree, id)
                    }) {
                        return Some(child);
                    }
                }
                if modal_scope == Some(anc) {
                    crossed_modal = true;
                    break;
                }
                continue;
            }
            if !self.is_scope_allowed_by_modal(tree, anc, modal_scope) {
                if self.is_scope_outside_modal(tree, anc, modal_scope) {
                    break;
                }
                continue;
            }
            if let Some(found) = self.pick_scope_fallback(tree, anc, Some(lost_id), modal_scope) {
                return Some(found);
            }
            if modal_scope == Some(anc) {
                crossed_modal = true;
                break;
            }
        }

        // 若焦点原本位于新推入的模态陷阱之外，则将回退落入该模态陷阱内部；
        // 非模态场景下若缓存祖先链未覆盖根域，补充探测根域避免悬空清焦。
        if let Some(modal) = modal_scope {
            if !crossed_modal {
                if let Some(found) =
                    self.pick_scope_fallback(tree, modal, Some(lost_id), modal_scope)
                {
                    return Some(found);
                }
            }
        } else if !checked_root {
            if let Some(found) = self.pick_scope_fallback(tree, ScopeId::ROOT, Some(lost_id), None)
            {
                return Some(found);
            }
        }

        // Level 4：活跃模态或整树无可用节点，合法归 None。
        None
    }

    /// 从指定作用域起沿树内父链向上回退（截断于活跃模态边界），返回命中的 `(scope, focus_id)`。
    fn fallback_from_scope_chain_with_scope(
        &self,
        tree: &FocusTree,
        start_scope: ScopeId,
        exclude: Option<FocusId>,
        modal_scope: Option<ScopeId>,
    ) -> Option<(ScopeId, FocusId)> {
        let mut cursor = Some(start_scope);
        while let Some(scope) = cursor {
            if !self.is_scope_allowed_by_modal(tree, scope, modal_scope) {
                if self.is_scope_outside_modal(tree, scope, modal_scope) {
                    break;
                }
                cursor = tree.scope_parent(scope);
                continue;
            }
            if let Some(found) = self.pick_scope_fallback(tree, scope, exclude, modal_scope) {
                return Some((scope, found));
            }
            if modal_scope == Some(scope) {
                break;
            }
            cursor = tree.scope_parent(scope);
        }
        None
    }

    /// 单个作用域层的回退探测：`last_focused` -> 首个可用子节点 -> 作用域自身（若 `self_focusable`）。
    fn pick_scope_fallback(
        &self,
        tree: &FocusTree,
        scope: ScopeId,
        exclude: Option<FocusId>,
        modal_scope: Option<ScopeId>,
    ) -> Option<FocusId> {
        if !self.is_scope_allowed_by_modal(tree, scope, modal_scope) {
            return None;
        }
        if let Some(remembered) = self.last_focused.get(scope) {
            if Some(remembered) != exclude
                && tree.is_focusable(remembered)
                && tree.is_within_scope(remembered, scope)
                && self.is_allowed_by_trap(tree, remembered)
            {
                return Some(remembered);
            }
        }
        if let Some(child) = tree.first_focusable_child_in_scope_matching(scope, &|id| {
            Some(id) != exclude && self.is_allowed_by_trap(tree, id)
        }) {
            return Some(child);
        }
        if tree.is_scope_self_focusable(scope) {
            let scope_focus_id = scope.as_focus_id();
            if Some(scope_focus_id) != exclude && self.is_allowed_by_trap(tree, scope_focus_id) {
                return Some(scope_focus_id);
            }
        }
        None
    }

    fn is_scope_allowed_by_modal(
        &self,
        tree: &FocusTree,
        scope: ScopeId,
        modal_scope: Option<ScopeId>,
    ) -> bool {
        if !tree.is_scope_enabled(scope) {
            return false;
        }
        match modal_scope {
            Some(modal) => tree.is_scope_within(scope, modal),
            None => true,
        }
    }

    /// 判断 `scope` 是否确实存在于树中且位于活跃模态边界之外（区分已移除/禁用中间作用域与真正越界）。
    fn is_scope_outside_modal(
        &self,
        tree: &FocusTree,
        scope: ScopeId,
        modal_scope: Option<ScopeId>,
    ) -> bool {
        match modal_scope {
            Some(modal) => tree.scope(scope).is_some() && !tree.is_scope_within(scope, modal),
            None => false,
        }
    }

    /// 统一提交逻辑焦点迁移，计算 `left_scopes` / `entered_scopes` 并刷新记忆与快照。
    fn apply_focus(
        &mut self,
        tree: &FocusTree,
        to: Option<FocusId>,
        cause: FocusCause,
    ) -> Option<FocusChanged> {
        match cause {
            FocusCause::Keyboard => {
                self.last_input_source = InputSourceKind::Keyboard;
            }
            FocusCause::Gamepad => {
                self.last_input_source = InputSourceKind::Gamepad;
            }
            FocusCause::Pointer => {
                if self.last_input_source != InputSourceKind::Touch {
                    self.last_input_source = InputSourceKind::Mouse;
                }
            }
            FocusCause::Programmatic | FocusCause::Restoration { .. } | FocusCause::Fallback => {}
        }

        let next_visual = match (to, cause) {
            (None, _) => false,
            (Some(_), FocusCause::Keyboard | FocusCause::Gamepad) => true,
            (Some(_), FocusCause::Pointer | FocusCause::Programmatic) => false,
            (Some(_), FocusCause::Restoration { inherit_visible }) => inherit_visible,
            (Some(_), FocusCause::Fallback) => self.visual_active,
        };

        if self.focused == to {
            self.visual_active = next_visual;
            if let Some(id) = to {
                self.refresh_snapshots(tree, id);
            }
            return None;
        }

        let from = self.focused;
        let new_scopes = to.map_or_else(SmallVec::new, |id| tree.ancestors(id));

        let mut left_scopes: SmallVec<[ScopeId; 4]> = SmallVec::new();
        for &old_scope in &self.focused_scopes {
            if !new_scopes.contains(&old_scope) {
                left_scopes.push(old_scope);
            }
        }

        let mut entered_scopes: SmallVec<[ScopeId; 4]> = SmallVec::new();
        for &new_scope in new_scopes.iter().rev() {
            if !self.focused_scopes.contains(&new_scope) {
                entered_scopes.push(new_scope);
            }
        }

        self.focused = to;
        self.visual_active = next_visual;
        self.focused_scopes = new_scopes;

        // 失焦或焦点移出虚拟活动后代所属宿主时自动清零，防止产生悬空 ID。
        match (to, self.active_descendant) {
            (None, Some(_)) => {
                self.active_descendant = None;
            }
            (Some(target), Some((host, _))) => {
                if target != host && !tree.is_within_scope(target, ScopeId::new(host)) {
                    self.active_descendant = None;
                }
            }
            (_, None) => {}
        }

        if let Some(target) = to {
            for &scope in &self.focused_scopes {
                self.last_focused.record(scope, target);
            }
            let (direct_scope, prev_sib, next_sib) = tree.direct_sibling_snapshot(target);
            self.direct_scope = direct_scope;
            self.prev_sibling = prev_sib;
            self.next_sibling = next_sib;
        } else {
            self.direct_scope = None;
            self.prev_sibling = None;
            self.next_sibling = None;
        }

        Some(FocusChanged {
            from,
            to,
            cause,
            left_scopes,
            entered_scopes,
        })
    }

    /// 校验当前虚拟活动后代宿主在最新焦点树中是否仍存活且未被活跃模态陷阱阻挡。
    fn prune_stale_active_descendant(&mut self, tree: &FocusTree) {
        let Some((host, _)) = self.active_descendant else {
            return;
        };
        let host_alive = tree.is_focusable(host) || tree.is_scope_enabled(ScopeId::new(host));
        if !host_alive || !self.is_allowed_by_trap(tree, host) {
            self.active_descendant = None;
        }
    }

    /// 焦点未变化但树拓扑变化时，刷新邻接兄弟与祖先链快照。
    fn refresh_snapshots(&mut self, tree: &FocusTree, id: FocusId) {
        self.focused_scopes = tree.ancestors(id);
        let (direct_scope, prev_sib, next_sib) = tree.direct_sibling_snapshot(id);
        self.direct_scope = direct_scope;
        self.prev_sibling = prev_sib;
        self.next_sibling = next_sib;
    }

    fn mark_reconciled(&mut self, tree_fp: u64, trap_fp: u64) {
        self.last_reconciled_tree_fingerprint = Some(tree_fp);
        self.last_reconciled_trap_fingerprint = trap_fp;
        self.reconcile_dirty = false;
    }

    fn trap_fingerprint(&self) -> u64 {
        let mut h = TRAP_FNV_OFFSET;
        for entry in &self.trap_stack {
            h ^= entry.scope.raw();
            h = h.wrapping_mul(TRAP_FNV_PRIME);
            let level_bit = match entry.level {
                FocusTrapLevel::Modal => 1_u64,
                FocusTrapLevel::LightDismiss => 2_u64,
            };
            h ^= level_bit;
            h = h.wrapping_mul(TRAP_FNV_PRIME);
        }
        h
    }
}

/// 校验布局矩形 `[x, y, width, height]` 坐标与尺寸均为有限值且宽高严格为正（拒绝 `NaN`/`Inf`）。
#[inline]
fn is_valid_rect(rect: [f32; 4]) -> bool {
    let [x, y, w, h] = rect;
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

#[cfg(test)]
mod hardening_tests {
    use super::*;

    #[test]
    fn xy_focus_ignores_non_finite_origin_and_candidate_rects() {
        let origin = FocusId::new(1);
        let bad_cand = FocusId::new(2);
        let good_cand = FocusId::new(3);

        assert_eq!(
            find_xy_focus_candidate(
                origin,
                [f32::NAN, 0.0, 20.0, 20.0],
                FocusDirection::Right,
                &[(good_cand, [40.0, 0.0, 20.0, 20.0])],
            ),
            None
        );

        assert_eq!(
            find_xy_focus_candidate(
                origin,
                [0.0, 0.0, 20.0, 20.0],
                FocusDirection::Right,
                &[
                    (bad_cand, [30.0, 0.0, f32::NAN, 20.0]),
                    (good_cand, [60.0, 0.0, 20.0, 20.0]),
                ],
            ),
            Some(good_cand)
        );
    }

    #[test]
    fn trap_and_return_focus_stacks_stay_bounded() {
        let mut mgr = FocusManager::default();
        for i in 1..=(MAX_FOCUS_STACK_DEPTH as u64 + 16) {
            let scope = ScopeId::from_raw(i);
            mgr.push_trap(scope, FocusTrapLevel::Modal);
            mgr.push_return_focus_for(scope);
        }
        assert_eq!(mgr.trap_stack().len(), MAX_FOCUS_STACK_DEPTH);
        assert_eq!(mgr.return_focus_stack().len(), MAX_FOCUS_STACK_DEPTH);
    }
}
