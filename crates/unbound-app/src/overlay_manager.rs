//! 运行时覆盖层栈与焦点陷阱管理器。
//!
//! 封装 [`OverlayStack`] 与不依赖焦点链的确定性 [`OverlayHub`]，协调 [`FocusManager`]
//! 焦点陷阱、点击外部轻关闭、按 [`OverlayEscapeFilter`] 过滤的 `Escape` 逐层退栈
//! 以及将焦点归还至触发元素。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_input::{FocusCause, FocusManager};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayEscapeFilter, OverlayGroupId, OverlayHub, OverlayKind, OverlayLayerKind,
    OverlayStack,
};

/// 协调已打开的覆盖层、确定性 [`OverlayHub`] 退栈表、模态焦点陷阱与焦点恢复。
#[derive(Debug, Default)]
pub struct OverlayManager {
    stack: OverlayStack,
    hub: OverlayHub,
    return_focus: Vec<(u64, Option<u64>)>,
    dismissed: FxHashSet<u64>,
    declarative: FxHashSet<u64>,
    newly_declared: FxHashSet<u64>,
    pending_group_dismissed: Vec<u64>,
}

impl OverlayManager {
    /// 创建空的覆盖层管理器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 借用底层的 [`OverlayStack`]。
    #[must_use]
    pub fn stack(&self) -> &OverlayStack {
        &self.stack
    }

    /// 可变借用底层的 [`OverlayStack`]。
    pub fn stack_mut(&mut self) -> &mut OverlayStack {
        &mut self.stack
    }

    /// 借用确定性分层退栈注册表 [`OverlayHub`]。
    #[must_use]
    pub fn hub(&self) -> &OverlayHub {
        &self.hub
    }

    /// 可变借用确定性分层退栈注册表 [`OverlayHub`]。
    pub fn hub_mut(&mut self) -> &mut OverlayHub {
        &mut self.hub
    }

    /// 向 [`OverlayHub`] 注册一个不依赖焦点链的浮层条目，返回其注册序号。
    pub fn register_hub_overlay(&mut self, id: u64, kind: OverlayLayerKind) -> u64 {
        self.dismissed.remove(&id);
        self.hub.register(id, kind)
    }

    /// 向 [`OverlayHub`] 注册带显式优先级与 `Esc` 消费开关的浮层条目，返回其注册序号。
    pub fn register_hub_overlay_with_escape(
        &mut self,
        id: u64,
        kind: OverlayLayerKind,
        priority: i32,
        escape_dismissible: bool,
    ) -> u64 {
        self.dismissed.remove(&id);
        self.hub
            .register_with_escape(id, kind, priority, escape_dismissible)
    }

    /// 从 [`OverlayHub`] 注销指定浮层。
    pub fn unregister_hub_overlay(&mut self, id: u64) -> bool {
        self.hub.unregister(id)
    }

    /// 当前是否存在模态覆盖层正在捕获焦点并锁定背景滚动。
    #[must_use]
    pub fn is_modal_active(&self) -> bool {
        self.stack.focus_scope().is_some()
    }

    /// 声明式打开覆盖层（由 `ViewBuilder::overlay_layer` 调用），并标记为声明式托管。
    ///
    /// 当后续帧不再声明该浮层时，`sync_declared_overlays` 会自动将其从浮层栈与 `OverlayHub` 中移除，
    /// 避免残留幽灵浮层导致再次点击触发按钮时被误判为外部点击。
    pub fn open_declared(&mut self, entry: OverlayEntry, focus: &mut FocusManager) -> u64 {
        let node = entry.node;
        // 已被关闭（含锚点裁剪）的声明式浮层在应用停止声明前不得静默复活。
        if self.dismissed.contains(&node) {
            return node;
        }
        let is_first_declared = self.declarative.insert(node);
        if is_first_declared && !self.stack.contains(node) {
            self.newly_declared.insert(node);
        }
        self.open(entry, focus)
    }

    /// 声明式打开覆盖层并显式控制 `Esc` 关闭开关（用于标准弹窗与模态框）。
    pub fn open_declared_with_escape(
        &mut self,
        entry: OverlayEntry,
        escape_dismissible: bool,
        focus: &mut FocusManager,
    ) -> u64 {
        let node = entry.node;
        // 已被关闭（含锚点裁剪）的声明式浮层在应用停止声明前不得静默复活。
        if self.dismissed.contains(&node) {
            return node;
        }
        let layer_kind = OverlayLayerKind::from(entry.kind);
        let is_first_declared = self.declarative.insert(node);
        if is_first_declared && !self.stack.contains(node) {
            self.newly_declared.insert(node);
        }
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        let prev = focus.focused();
        if !self.stack.contains(node) {
            self.return_focus.push((node, prev));
        }
        let key = self.stack.push(entry);
        let _ = self
            .hub
            .register_with_escape(node, layer_kind, 0, escape_dismissible);
        self.sync_focus_trap(focus);
        key
    }

    /// 打开覆盖层，记录当前焦点以便后续恢复，并在存在活跃模态作用域时安装焦点陷阱。
    ///
    /// 若同 `entry.node` 已存在于浮层栈中，则原地更新该条目而非重复压栈，
    /// 确保 `stack.entries().len()` 与返回焦点记录严格有界。
    pub fn open(&mut self, entry: OverlayEntry, focus: &mut FocusManager) -> u64 {
        let node = entry.node;
        let layer_kind = OverlayLayerKind::from(entry.kind);
        self.dismissed.remove(&node);
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        let prev = focus.focused();
        if !self.stack.contains(node) {
            self.return_focus.push((node, prev));
        }
        let key = self.stack.push(entry);
        let _ = self.hub.register(node, layer_kind);
        self.sync_focus_trap(focus);
        key
    }

    /// 按 `node` 关闭指定覆盖层，恢复其触发元素焦点并更新陷阱。
    pub fn close(&mut self, node: u64, focus: &mut FocusManager) -> bool {
        let closed_stack = self.stack.close(node);
        let closed_hub = self.hub.unregister(node);
        if !closed_stack && !closed_hub {
            return false;
        }
        self.newly_declared.remove(&node);
        self.dismissed.insert(node);
        if closed_stack {
            self.restore_and_sync(node, focus);
        }
        true
    }

    /// 处理 `point` 处的主指针按下事件，若点击落在最顶层可轻关闭覆盖层之外则将其关闭。
    pub fn handle_pointer_down(&mut self, point: Vec2, focus: &mut FocusManager) -> Option<u64> {
        let closed = self.stack.close_outside(point)?;
        self.hub.unregister(closed);
        self.dismissed.insert(closed);
        self.restore_and_sync(closed, focus);
        Some(closed)
    }

    /// 处理 `point` 处的主指针按下事件，自栈顶向下多层级联关闭所有未命中的可轻关闭覆盖层。
    pub fn handle_pointer_down_cascade(
        &mut self,
        point: Vec2,
        focus: &mut FocusManager,
    ) -> Vec<u64> {
        let closed_nodes = self.stack.close_outside_cascade(point);
        for &closed in &closed_nodes {
            self.hub.unregister(closed);
            self.dismissed.insert(closed);
            self.restore_and_sync(closed, focus);
        }
        closed_nodes
    }

    /// 预览按默认 [`OverlayEscapeFilter::TransientOnly`] 按下 `Escape` 时将被关闭的最顶层浮层节点键。
    #[must_use]
    pub fn top_escape_dismissible_layer(&self) -> Option<u64> {
        if let Some(entry) = self
            .hub
            .peek_escape_target(OverlayEscapeFilter::TransientOnly)
        {
            return Some(entry.id);
        }
        // 兼容直接经 `stack_mut().push(...)` 写入但未同步注册至 `hub` 的调用路径；
        // 已在 `hub` 中显式注册为 `escape_dismissible == false` 的条目绝不越权命中。
        self.stack
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.kind.escape_closes() && !self.hub.contains(entry.node))
            .map(|entry| entry.node)
    }

    /// 判断顶层是否存在可按 `Escape` 关闭的浮层，且当前聚焦节点不在该顶层浮层子树内。
    ///
    /// 返回 `true` 表示运行时应在焦点链冒泡之前直接由 `OverlayManager` 拦截并退栈，
    /// 避免底层输入框或非浮层控件抢先消费 `Escape` 导致上方菜单/浮层无法关闭。
    #[must_use]
    pub fn has_escape_dismissible_above_focus(
        &self,
        focused: Option<u64>,
        is_descendant_fn: impl FnOnce(u64, u64) -> bool,
    ) -> bool {
        let Some(top_layer) = self.top_escape_dismissible_layer() else {
            return false;
        };
        let Some(focused_key) = focused else {
            return true;
        };
        if focused_key == top_layer {
            return false;
        }
        !is_descendant_fn(focused_key, top_layer)
    }

    /// 处理 `Escape` 键：按默认 [`OverlayEscapeFilter::TransientOnly`] 过滤，
    /// 跳过常驻浮层（`Persistent`），关闭最顶层临时弹层并恢复焦点。
    pub fn handle_escape(&mut self, focus: &mut FocusManager) -> Option<u64> {
        self.handle_escape_with_filter(OverlayEscapeFilter::TransientOnly, focus)
    }

    /// 按指定 [`OverlayEscapeFilter`] 确定性关闭最顶层匹配的浮层（不依赖焦点链）。
    ///
    /// 若不存在匹配浮层（例如仅存在 `Persistent` 常驻浮层或栈为空），返回 `None` 以便 `Esc` 透传。
    pub fn handle_escape_with_filter(
        &mut self,
        filter: OverlayEscapeFilter,
        focus: &mut FocusManager,
    ) -> Option<u64> {
        if let Some(entry) = self.hub.dismiss_top_on_escape(filter) {
            let closed = entry.id;
            let closed_stack = self.stack.close(closed);
            self.dismissed.insert(closed);
            if closed_stack {
                self.restore_and_sync(closed, focus);
            }
            return Some(closed);
        }
        // 兼容直接经 `stack_mut().push(...)` 写入但未同步注册至 `hub` 的调用路径；
        // 已在 `hub` 中显式注册为 `escape_dismissible == false` 的条目绝不越权关闭。
        if filter == OverlayEscapeFilter::TransientOnly {
            if let Some(closed) = self
                .stack
                .entries()
                .iter()
                .rev()
                .find(|entry| entry.kind.escape_closes() && !self.hub.contains(entry.node))
                .map(|entry| entry.node)
            {
                let _ = self.stack.close(closed);
                self.dismissed.insert(closed);
                self.restore_and_sync(closed, focus);
                return Some(closed);
            }
        }
        None
    }

    /// 清理锚点已不存在的覆盖层、标记为已关闭并更新焦点陷阱，返回所有被裁剪的浮层节点键。
    pub fn prune_anchors(
        &mut self,
        valid: impl FnMut(u64) -> bool,
        focus: &mut FocusManager,
    ) -> Vec<u64> {
        let before_nodes: Vec<u64> = self.stack.entries().iter().map(|e| e.node).collect();
        let removed = self.stack.prune_anchors(valid);
        let mut pruned = Vec::with_capacity(removed);
        if removed > 0 {
            for node in before_nodes {
                if !self.stack.contains(node) {
                    self.hub.unregister(node);
                    self.newly_declared.remove(&node);
                    // 标记为已关闭，防止应用尚未收到 `OverlayDismissed` 回执前因锚点短暂重现引发振荡。
                    self.dismissed.insert(node);
                    pruned.push(node);
                }
            }
            self.return_focus
                .retain(|(node, _)| self.stack.contains(*node));
            self.sync_focus_trap(focus);
        }
        pruned
    }

    /// 将 [`FocusManager`] 焦点陷阱与 [`OverlayStack`] 中最顶层模态同步。
    pub fn sync_focus_trap(&self, focus: &mut FocusManager) {
        if let Some(scope) = self.stack.focus_scope() {
            focus.set_trap(scope.iter().copied());
        } else {
            focus.clear_trap();
        }
    }

    /// 查询指定浮层节点是否已被用户交互（点击外部 / `Esc` / 显式关闭）关闭。
    #[must_use]
    pub fn is_dismissed(&self, node: u64) -> bool {
        self.dismissed.contains(&node)
    }

    /// 清除指定浮层节点的已关闭标记，允许其再次被声明式打开。
    pub fn clear_dismissed(&mut self, node: u64) {
        self.dismissed.remove(&node);
    }

    /// 批量关闭当前栈中全部可轻关闭临时浮层（供失焦或跨窗单会话互斥使用），返回已关闭节点键列表。
    pub fn dismiss_all_light_dismiss(
        &mut self,
        focus: &mut FocusManager,
        restore_focus: bool,
    ) -> Vec<u64> {
        let targets: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .rev()
            .filter(|entry| entry.kind.light_dismiss())
            .map(|entry| entry.node)
            .collect();
        let mut closed = Vec::with_capacity(targets.len());
        for node in targets {
            let removed_stack = self.stack.close(node);
            let removed_hub = self.hub.unregister(node);
            if removed_stack || removed_hub {
                self.dismissed.insert(node);
                if removed_stack {
                    if restore_focus {
                        self.restore_and_sync(node, focus);
                    } else {
                        self.return_focus.retain(|(n, _)| *n != node);
                        self.sync_focus_trap(focus);
                    }
                }
                closed.push(node);
            }
        }
        closed
    }

    /// 在单帧视图声明结束后同步声明式浮层状态，返回因锚点消失而被裁剪的浮层节点键列表：
    /// 1. 清理本帧不再声明的浮层的已关闭标记，便于下次重新打开；
    /// 2. 移除本帧不再声明的过期声明式浮层并同步焦点陷阱；
    /// 3. 裁剪锚点已不在本帧活跃节点集合中的浮层，标记为已关闭并返回其节点键以供派发
    ///    `OverlayDismissed` 回执；若锚点为控件生成的子热区键（例如标签页或树节点），
    ///    会先经 `hit_owners` 折算为其宿主控件键，再校验宿主键是否存活于 `seen_keys`。
    pub fn sync_declared_overlays(
        &mut self,
        declared: &FxHashSet<u64>,
        seen_keys: &FxHashSet<u64>,
        hit_owners: &FxHashMap<u64, u64>,
        focus: &mut FocusManager,
    ) -> Vec<u64> {
        self.dismissed.retain(|node| declared.contains(node));
        let stale_declared: Vec<u64> = self
            .declarative
            .iter()
            .copied()
            .filter(|node| !declared.contains(node))
            .collect();
        let mut removed_stale = false;
        for node in stale_declared {
            self.declarative.remove(&node);
            self.newly_declared.remove(&node);
            let closed_stack = self.stack.close(node);
            let closed_hub = self.hub.unregister(node);
            if closed_stack || closed_hub {
                removed_stale = true;
                self.return_focus.retain(|(n, _)| *n != node);
            }
        }
        if removed_stale {
            self.sync_focus_trap(focus);
        }
        let anchor_alive = |anchor: u64| {
            seen_keys.contains(&anchor)
                || hit_owners
                    .get(&anchor)
                    .is_some_and(|owner| seen_keys.contains(owner))
        };
        for entry in self.stack.entries() {
            if entry.kind != OverlayKind::Popover || !self.newly_declared.contains(&entry.node) {
                continue;
            }
            let Some(anchor) = entry.lifecycle_anchor else {
                continue;
            };
            if !anchor_alive(anchor) {
                tracing::warn!(
                    node = entry.node,
                    anchor,
                    "popover declared with unmounted anchor key; pruned on initial frame"
                );
            }
        }
        self.newly_declared.clear();
        self.prune_anchors(anchor_alive, focus)
    }

    /// 更新已入栈浮层条目的窗口空间边界矩形（供单帧自适应落位阶段回写）。
    pub fn set_entry_bounds(&mut self, node: u64, bounds: Rect) -> bool {
        self.stack.set_bounds(node, bounds)
    }

    /// 取出本帧因互斥组（`exclusive_group`）新条目入栈而被自动关闭的旧浮层节点键列表，
    /// 供运行时统一派发 `AppEvent::OverlayDismissed`。
    pub fn take_group_dismissed(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.pending_group_dismissed)
    }

    /// 关闭同互斥组内除 `incoming_node` 外的全部既有浮层条目，并记录待派发关闭回执。
    fn dismiss_exclusive_group_peers(
        &mut self,
        group: OverlayGroupId,
        incoming_node: u64,
        focus: &mut FocusManager,
    ) {
        let peers: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .filter(|e| e.node != incoming_node && e.exclusive_group == Some(group))
            .map(|e| e.node)
            .collect();
        for peer in peers {
            let closed_stack = self.stack.close(peer);
            let closed_hub = self.hub.unregister(peer);
            self.newly_declared.remove(&peer);
            self.dismissed.insert(peer);
            self.return_focus.retain(|(n, _)| *n != peer);
            if (closed_stack || closed_hub) && !self.pending_group_dismissed.contains(&peer) {
                self.pending_group_dismissed.push(peer);
            }
        }
        self.sync_focus_trap(focus);
    }

    fn restore_and_sync(&mut self, closed: u64, focus: &mut FocusManager) {
        self.sync_focus_trap(focus);
        if let Some(pos) = self.return_focus.iter().rposition(|(n, _)| *n == closed) {
            let (_, prev) = self.return_focus.remove(pos);
            if let Some(target) = prev {
                if focus.is_trapped(target) {
                    focus.focus(target, FocusCause::Programmatic);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_math::Rect;

    #[test]
    fn sync_declared_overlays_resolves_sub_hit_anchor_via_hit_owners() {
        const HOST_TABS_KEY: u64 = 1000;
        const SUB_HIT_TAB_KEY: u64 = 1000 ^ 0x5441_4201;
        const MENU_KEY: u64 = 2000;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        manager.open(
            OverlayEntry::menu(
                MENU_KEY,
                SUB_HIT_TAB_KEY,
                Rect::new(20.0, 40.0, 180.0, 120.0),
            ),
            &mut focus,
        );

        let mut declared = FxHashSet::default();
        declared.insert(MENU_KEY);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(HOST_TABS_KEY);
        let mut hit_owners = FxHashMap::default();
        hit_owners.insert(SUB_HIT_TAB_KEY, HOST_TABS_KEY);

        // 子热区键未直接出现在 seen_keys，但宿主键存活时不得被裁剪。
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(MENU_KEY));

        // 当宿主控件从本帧移除后，对应浮层应被正常裁剪并标记为已关闭。
        seen_keys.remove(&HOST_TABS_KEY);
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert_eq!(pruned, vec![MENU_KEY]);
        assert!(!manager.stack().contains(MENU_KEY));
        assert!(!manager.hub().contains(MENU_KEY));
        assert!(manager.is_dismissed(MENU_KEY));
    }

    #[test]
    fn repeated_open_updates_existing_node_without_growing_stack() {
        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        for frame in 0..60u32 {
            let bounds = Rect::new(20.0 + frame as f32, 40.0, 380.0, 300.0);
            let _ = manager.open(OverlayEntry::modal(77, bounds, Vec::new()), &mut focus);
        }
        assert_eq!(manager.stack().entries().len(), 1);
        assert_eq!(manager.hub().len(), 1);
        assert_eq!(
            manager.stack().entries()[0].bounds,
            Rect::new(79.0, 40.0, 380.0, 300.0)
        );
    }

    #[test]
    fn overlay_hub_escape_is_focus_independent_and_passes_through_persistent_panels() {
        let mut manager = OverlayManager::new();
        // 故意保持 FocusManager 无任何焦点，验证退栈完全不依赖焦点链。
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        assert_eq!(focus.focused(), None);

        const INFO_PANEL: u64 = 101;
        const PREVIEW_OVERLAY: u64 = 102;
        const POPUP_MENU: u64 = 103;
        const INSPECTOR_HUD: u64 = 104;

        manager.register_hub_overlay(INFO_PANEL, OverlayLayerKind::Persistent);
        manager.register_hub_overlay(PREVIEW_OVERLAY, OverlayLayerKind::Transient);
        manager.register_hub_overlay(POPUP_MENU, OverlayLayerKind::ContextMenu);
        manager.register_hub_overlay(INSPECTOR_HUD, OverlayLayerKind::Persistent);

        // 第一次 Esc 跳过栈顶 Persistent(INSPECTOR_HUD)，精准关闭 ContextMenu(POPUP_MENU)。
        assert_eq!(manager.handle_escape(&mut focus), Some(POPUP_MENU));
        assert!(manager.is_dismissed(POPUP_MENU));
        assert!(manager.hub().contains(INSPECTOR_HUD));

        // 第二次 Esc 关闭下层 Transient(PREVIEW_OVERLAY)。
        assert_eq!(manager.handle_escape(&mut focus), Some(PREVIEW_OVERLAY));
        assert!(manager.is_dismissed(PREVIEW_OVERLAY));

        // 仅剩 Persistent 常驻浮层时，Esc 返回 None 实现透传，且两个常驻面板保持打开。
        assert_eq!(manager.handle_escape(&mut focus), None);
        assert!(manager.hub().contains(INFO_PANEL));
        assert!(manager.hub().contains(INSPECTOR_HUD));
    }

    struct WarnCounter {
        count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl tracing::Subscriber for WarnCounter {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() == tracing::Level::WARN
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.count
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    #[test]
    fn sync_declared_overlays_warns_when_newly_declared_popover_has_unmounted_anchor() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        const POPOVER_KEY: u64 = 3001;
        const UNMOUNTED_ANCHOR: u64 = 9999;

        let warn_count = Arc::new(AtomicUsize::new(0));
        let subscriber = WarnCounter {
            count: Arc::clone(&warn_count),
        };

        tracing::subscriber::with_default(subscriber, || {
            let mut manager = OverlayManager::new();
            let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let seen_keys = FxHashSet::default();
            let hit_owners = FxHashMap::default();

            // 首帧：新声明的 Popover 锚点未挂载，被裁剪、标记已关闭且仅输出一次告警。
            manager.open_declared(
                OverlayEntry::popover(POPOVER_KEY, UNMOUNTED_ANCHOR, bounds),
                &mut focus,
            );
            let pruned =
                manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
            assert_eq!(pruned, vec![POPOVER_KEY]);
            assert_eq!(warn_count.load(Ordering::Relaxed), 1);
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));

            // 后续帧：应用尚未停止声明时，open_declared 被 dismissed 拦截，既不复活也不刷屏告警。
            manager.open_declared(
                OverlayEntry::popover(POPOVER_KEY, UNMOUNTED_ANCHOR, bounds),
                &mut focus,
            );
            let pruned_again =
                manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
            assert!(pruned_again.is_empty());
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));
            assert_eq!(warn_count.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn sync_declared_overlays_does_not_warn_when_existing_popover_owner_disappears() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        const POPOVER_KEY: u64 = 3002;
        const ANCHOR_KEY: u64 = 4002;

        let warn_count = Arc::new(AtomicUsize::new(0));
        let subscriber = WarnCounter {
            count: Arc::clone(&warn_count),
        };

        tracing::subscriber::with_default(subscriber, || {
            let mut manager = OverlayManager::new();
            let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let mut seen_keys = FxHashSet::default();
            seen_keys.insert(ANCHOR_KEY);
            let hit_owners = FxHashMap::default();

            // 首帧：锚点已挂载，Popover 保持打开且零告警。
            manager.open_declared(
                OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
                &mut focus,
            );
            let pruned =
                manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
            assert!(pruned.is_empty());
            assert_eq!(warn_count.load(Ordering::Relaxed), 0);
            assert!(manager.stack().contains(POPOVER_KEY));

            // 次帧：锚点卸载，既有 Popover 被干净裁剪并标记已关闭，不触发首帧告警。
            seen_keys.remove(&ANCHOR_KEY);
            manager.open_declared(
                OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
                &mut focus,
            );
            let pruned =
                manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
            assert_eq!(pruned, vec![POPOVER_KEY]);
            assert_eq!(warn_count.load(Ordering::Relaxed), 0);
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));
        });
    }

    #[test]
    fn sync_declared_overlays_marks_anchor_pruned_overlay_dismissed_and_blocks_oscillation() {
        const POPOVER_KEY: u64 = 3003;
        const ANCHOR_KEY: u64 = 4003;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        let bounds = Rect::new(24.0, 32.0, 180.0, 120.0);

        let mut declared = FxHashSet::default();
        declared.insert(POPOVER_KEY);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(ANCHOR_KEY);
        let hit_owners = FxHashMap::default();

        // 1. 首帧：锚点存在，浮层正常打开。
        manager.open_declared(
            OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
            &mut focus,
        );
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(POPOVER_KEY));
        assert!(!manager.is_dismissed(POPOVER_KEY));

        // 2. 次帧：锚点消失，sync_declared_overlays 返回被裁键并置 dismissed。
        seen_keys.remove(&ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
            &mut focus,
        );
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert_eq!(pruned, vec![POPOVER_KEY]);
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(!manager.hub().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        // 3. 第三帧：即使锚点短暂恢复，只要应用尚未停止声明，浮层不得静默复活。
        seen_keys.insert(ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
            &mut focus,
        );
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert!(pruned.is_empty());
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        // 4. 第四帧：应用响应 OverlayDismissed 停止声明后，dismissed 标记自动清除。
        declared.remove(&POPOVER_KEY);
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert!(pruned.is_empty());
        assert!(!manager.is_dismissed(POPOVER_KEY));

        // 5. 第五帧：应用重新声明且锚点存在，浮层可正常再次打开。
        declared.insert(POPOVER_KEY);
        manager.open_declared(
            OverlayEntry::popover(POPOVER_KEY, ANCHOR_KEY, bounds),
            &mut focus,
        );
        let pruned = manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(POPOVER_KEY));
        assert!(!manager.is_dismissed(POPOVER_KEY));
    }

    #[test]
    fn has_escape_dismissible_above_focus_distinguishes_inside_and_outside_focus() {
        const MODAL_KEY: u64 = 5001;
        const MODAL_INPUT: u64 = 5002;
        const BG_INPUT: u64 = 5003;
        const MENU_KEY: u64 = 5004;
        const HUD_KEY: u64 = 5005;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());

        // 空栈或仅含常驻浮层时返回 false。
        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        manager.register_hub_overlay(HUD_KEY, OverlayLayerKind::Persistent);
        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(None, |_, _| false));

        // 模态弹窗在栈顶：无焦点或焦点在背景输入时应优先阶段 1 退栈；焦点在模态内部时走阶段 2。
        manager.open(
            OverlayEntry::modal(
                MODAL_KEY,
                Rect::new(40.0, 40.0, 320.0, 220.0),
                vec![MODAL_INPUT],
            ),
            &mut focus,
        );
        assert_eq!(manager.top_escape_dismissible_layer(), Some(MODAL_KEY));
        assert!(manager.has_escape_dismissible_above_focus(None, |_, _| false));
        assert!(manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        assert!(
            !manager.has_escape_dismissible_above_focus(Some(MODAL_INPUT), |focused, top| focused
                == MODAL_INPUT
                && top == MODAL_KEY)
        );

        // 模态之上再打开右键菜单：即使焦点在模态内部输入框，也不在顶层菜单子树内 -> 返回 true。
        manager.register_hub_overlay(MENU_KEY, OverlayLayerKind::ContextMenu);
        assert_eq!(manager.top_escape_dismissible_layer(), Some(MENU_KEY));
        assert!(
            manager.has_escape_dismissible_above_focus(Some(MODAL_INPUT), |focused, top| focused
                == MODAL_INPUT
                && top == MODAL_KEY)
        );
    }

    #[test]
    fn exclusive_group_auto_dismisses_previous_peer_and_records_event() {
        const GROUP_RIGHT: OverlayGroupId = OverlayGroupId::new(1);
        const GROUP_LEFT: OverlayGroupId = OverlayGroupId::new(2);
        const OVERLAY_A: u64 = 5001;
        const OVERLAY_B: u64 = 5002;
        const OVERLAY_C: u64 = 5003;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());

        // 打开同组 A 与不同组 C。
        manager.open(
            OverlayEntry::popover(OVERLAY_A, 100, Rect::new(10.0, 10.0, 200.0, 150.0))
                .with_exclusive_group(GROUP_RIGHT),
            &mut focus,
        );
        manager.open(
            OverlayEntry::popover(OVERLAY_C, 101, Rect::new(300.0, 10.0, 200.0, 150.0))
                .with_exclusive_group(GROUP_LEFT),
            &mut focus,
        );
        assert!(manager.stack().contains(OVERLAY_A));
        assert!(manager.stack().contains(OVERLAY_C));
        assert!(manager.take_group_dismissed().is_empty());

        // 同组 B 入栈：应自动关闭 A 并记入待派发列表，但不影响不同组 C。
        manager.open(
            OverlayEntry::popover(OVERLAY_B, 102, Rect::new(20.0, 20.0, 200.0, 150.0))
                .with_exclusive_group(GROUP_RIGHT),
            &mut focus,
        );
        assert!(!manager.stack().contains(OVERLAY_A));
        assert!(manager.is_dismissed(OVERLAY_A));
        assert!(manager.stack().contains(OVERLAY_B));
        assert!(manager.stack().contains(OVERLAY_C));
        assert_eq!(manager.take_group_dismissed(), vec![OVERLAY_A]);
        assert!(manager.take_group_dismissed().is_empty());
    }
}
