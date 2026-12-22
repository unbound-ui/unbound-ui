//! 运行时覆盖层栈与焦点陷阱管理器。
//!
//! 封装统一 [`OverlayStack`]，协调 [`FocusManager`]
//! 作用域焦点陷阱（`Modal` / `LightDismiss`）、`ReturnFocusEntry` 全路径焦点恢复栈、
//! 点击外部级联轻关闭、按 [`OverlayEscapeFilter`] 过滤的 `Escape` 逐层退栈。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::LayerTier;
use unbound_input::{
    DefaultActionPolicy, EscapePolicy, FocusCause, FocusChanged, FocusManager, FocusTrapLevel,
    FocusTree, ScopeId,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::overlay::{
    OverlayEntry, OverlayEscapeFilter, OverlayEscapeOutcome, OverlayGroupId, OverlayKind,
    OverlayLayerKind, OverlayStack,
};

/// 顶层浮层键盘会话类型（ADR-0109 Step 2.5）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayKeyboardSessionKind {
    /// 菜单 / 上下文菜单（保持 `auto_focus_on_open = false`，由 Step 2.5 顶层槽驱动）。
    Menu,
    /// 下拉选择框弹层（保持焦点在触发器，展开态截获导航/确认/关闭键）。
    Select,
    /// 可搜索组合框弹层（保持焦点在文本框，仅截获导航/确认/关闭键，放行字符与编辑键）。
    Combobox,
    /// 模态对话框（放行至 Step 3 聚焦节点冒泡，未消费 `Enter` 时落入 `DefaultActionPolicy`）。
    ModalDialog,
    /// 气泡框（放行至 Step 3，未消费时按 `Esc` 退栈）。
    Popover,
}

impl OverlayKeyboardSessionKind {
    /// 从 [`OverlayKind`] 推导默认键盘会话类型（`Tooltip` / `WindowOverlay` 不登记键盘会话）。
    #[must_use]
    pub const fn from_overlay_kind(kind: OverlayKind) -> Option<Self> {
        match kind {
            OverlayKind::Menu => Some(Self::Menu),
            OverlayKind::Modal => Some(Self::ModalDialog),
            OverlayKind::Popover => Some(Self::Popover),
            OverlayKind::FloatingChrome
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::Toast
            | OverlayKind::WindowOverlay => None,
        }
    }
}

/// 挂载在浮层条目上的运行时键盘会话元数据。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OverlayKeyboardSession {
    /// 浮层条目节点键。
    pub overlay_node: u64,
    /// 浮层键盘会话类型。
    pub kind: OverlayKeyboardSessionKind,
    /// 宿主控件节点键（如触发器、文本框或菜单拥有者键）。
    pub host_node: u64,
    /// 弹窗安全默认动作策略。
    pub default_action: DefaultActionPolicy,
    /// 浮层 `Escape` 键处理策略。
    pub escape_policy: EscapePolicy,
    /// 首次入栈时的帧号（用于首帧惯性抑制，防止呼出弹窗当帧残留 `Enter` 误确认）。
    pub opened_frame_id: u64,
}

/// [`OverlayManager`] 处理 `Escape` 键的强类型裁决结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayEscapeResult {
    /// 栈中无匹配可关闭浮层且未被强模态吞没，允许 `Esc` 向后透传。
    PassThrough,
    /// 顶层可关闭临时浮层已被退栈（携带关闭的节点键）。
    Dismissed(u64),
    /// 栈顶存在 [`EscapePolicy::StrongModal`] 强模态，吞没 `Esc` 且严禁向下穿透（携带强模态节点键）。
    SwallowedByStrongModal(u64),
}

/// 参与 [`OverlayManager::dismiss_outside_targets`] 统一外部点击轻退判定的托管弹层描述符。
#[derive(Clone, Copy, Debug)]
pub struct ManagedPopupDismissTarget<'a> {
    /// 宿主控件节点键（同时用于清理键盘会话与派发 `OverlayDismissed`）。
    pub owner_key: u64,
    /// 该托管弹层在 [`OverlayStack`] 中登记的全部关联浮层键。
    pub own_overlay_keys: &'a [u64],
    /// 视为弹层内部（命中时不触发外部轻退）的宿主坐标矩形集合。
    pub hit_rects: &'a [Rect],
    /// 是否被更高 Z 档位的非 Toast 浮层遮挡。
    pub occluded: bool,
}

/// [`OverlayManager::dismiss_outside_targets`] 的统一轻退裁决结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagedPopupDismissOutcome {
    /// 是否有至少一个未遮挡弹层命中了按下坐标。
    pub any_hit: bool,
    /// 本次被轻退关闭的宿主控件键集合。
    pub dismissed_owners: Vec<u64>,
    /// 本次从 [`OverlayStack`] 注销的全部关联浮层键集合。
    pub dismissed_overlay_keys: Vec<u64>,
}

/// 协调已打开的覆盖层、确定性 [`OverlayStack`] 退栈表、作用域焦点陷阱与全路径焦点恢复栈。
#[derive(Debug, Default)]
pub struct OverlayManager {
    stack: OverlayStack,
    /// 记录已登记陷阱与恢复栈的浮层节点键到其声明式 [`ScopeId`] 的映射。
    overlay_scopes: FxHashMap<u64, ScopeId>,
    /// 逐层浮层键盘会话与默认动作/强模态策略表。
    sessions: FxHashMap<u64, OverlayKeyboardSession>,
    /// 当前运行时帧号（由主循环同步，用于记录浮层首次入栈帧以执行首帧惯性抑制）。
    current_frame_id: u64,
    dismissed: FxHashSet<u64>,
    declarative: FxHashSet<u64>,
    newly_declared: FxHashSet<u64>,
    pending_group_dismissed: Vec<u64>,
    /// 累计因锚点未挂载而被裁剪的浮层次数（用于诊断与测试断言）。
    unmounted_anchor_prune_count: usize,
    /// 同一指针按下手势内被轻关闭的浮层及锚点消费令牌（防同手势 `Click` 二次重开，ADR-0147）。
    dismissed_on_same_pointer_down: unbound_widgets::layer_contract::DismissedOnSamePointerDown,
}

impl OverlayManager {
    /// 创建空的覆盖层管理器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回累计因锚点未挂载而被裁剪的浮层次数。
    #[inline]
    #[must_use]
    pub const fn unmounted_anchor_prune_count(&self) -> usize {
        self.unmounted_anchor_prune_count
    }

    /// 读取指定浮层条目的 `blur_on_dismiss` 配置（条目已缺失时默认返回 `true`）。
    #[inline]
    #[must_use]
    fn entry_blur_on_dismiss(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .find(|e| e.node == node)
            .is_none_or(|e| e.blur_on_dismiss)
    }

    /// 借用底层的统一 [`OverlayStack`]。
    #[must_use]
    pub fn stack(&self) -> &OverlayStack {
        &self.stack
    }

    /// 可变借用底层的统一 [`OverlayStack`]。
    pub fn stack_mut(&mut self) -> &mut OverlayStack {
        &mut self.stack
    }

    /// 向统一 [`OverlayStack`] 注册一个不依赖焦点链的分层浮层条目，返回其注册序号。
    pub fn register_layer_overlay(&mut self, id: u64, kind: OverlayLayerKind) -> u64 {
        self.register_layer_overlay_with_escape(
            id,
            kind,
            self.escape_priority(id, kind),
            kind.consumes_escape(),
        )
    }

    /// 向统一 [`OverlayStack`] 注册带显式优先级与 `Esc` 消费开关的浮层条目，返回其注册序号。
    pub fn register_layer_overlay_with_escape(
        &mut self,
        id: u64,
        kind: OverlayLayerKind,
        priority: i32,
        escape_dismissible: bool,
    ) -> u64 {
        self.dismissed.remove(&id);
        let escape_policy = if matches!(kind, OverlayLayerKind::Modal) && !escape_dismissible {
            EscapePolicy::StrongModal
        } else {
            EscapePolicy::Dismiss
        };
        self.stack
            .register_layer(id, kind, priority, escape_dismissible, escape_policy)
    }

    /// 同步当前运行时帧号（用于记录新打开浮层的 `opened_frame_id`）。
    pub fn set_frame_id(&mut self, frame_id: u64) {
        self.current_frame_id = frame_id;
    }

    /// 返回当前已同步的运行时帧号。
    #[must_use]
    pub const fn current_frame_id(&self) -> u64 {
        self.current_frame_id
    }

    /// 登记或原地更新指定浮层的键盘会话元数据（若同节点已登记则保留原始 `opened_frame_id`）。
    pub fn register_keyboard_session(&mut self, mut session: OverlayKeyboardSession) {
        if let Some(existing) = self.sessions.get(&session.overlay_node) {
            session.opened_frame_id = existing.opened_frame_id;
        }
        self.sessions.insert(session.overlay_node, session);
    }

    /// 按浮层节点键查询已登记的键盘会话元数据。
    #[must_use]
    pub fn keyboard_session(&self, node: u64) -> Option<&OverlayKeyboardSession> {
        self.sessions.get(&node)
    }

    /// 返回当前浮层栈顶活跃的键盘会话（按 `(priority, order)` 最高条目匹配）。
    #[must_use]
    pub fn top_keyboard_session(&self) -> Option<&OverlayKeyboardSession> {
        let top_id = self
            .stack
            .entries()
            .iter()
            .filter(|entry| self.sessions.contains_key(&entry.node))
            .max_by_key(|entry| {
                (
                    self.stack.layer_priority(entry.node).unwrap_or(0),
                    self.stack.order_of(entry.node).unwrap_or(0),
                )
            })
            .map(|entry| entry.node);
        if let Some(id) = top_id {
            return self.sessions.get(&id);
        }
        self.stack
            .entries()
            .iter()
            .rev()
            .find_map(|entry| self.sessions.get(&entry.node))
    }

    /// 返回当前浮层栈顶活跃模态浮层的节点键（无活动模态时返回 `None`）。
    #[must_use]
    pub fn top_modal_node(&self) -> Option<u64> {
        self.stack
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.kind == OverlayKind::Modal)
            .map(|entry| entry.node)
    }

    /// 返回当前浮层栈顶活跃模态浮层对应的键盘会话（含 `DefaultActionPolicy` 与 `opened_frame_id`）。
    #[must_use]
    pub fn top_modal_session(&self) -> Option<&OverlayKeyboardSession> {
        let modal_node = self.top_modal_node()?;
        self.sessions.get(&modal_node)
    }

    /// 从统一 [`OverlayStack`] 注销指定浮层并移除其键盘会话。
    pub fn unregister_layer_overlay(&mut self, id: u64) -> bool {
        self.sessions.remove(&id);
        self.stack.close(id)
    }

    /// 当前是否存在模态覆盖层正在捕获焦点并锁定背景滚动。
    #[must_use]
    pub fn is_modal_active(&self) -> bool {
        self.stack.focus_scope().is_some()
    }

    /// 当前栈中是否存在阻断型或轻关闭型浮层（`Modal` / `Popover` / `Menu`）。
    ///
    /// 常驻/半常驻非阻断悬浮面（`FloatingChrome` / `WindowOverlay`）与 `Tooltip` / `Toast` 不计入阻断态。
    #[must_use]
    pub fn has_blocking_overlay(&self) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| !entry.kind.is_non_blocking())
    }

    /// 当前窗口是否应自动抑制并立即收起 [`OverlayKind::HoverPreview`]（任意活跃 `Menu` / `Popover` / `Modal` 打开即抑制，ADR-0147）。
    #[inline]
    #[must_use]
    pub fn should_suppress_hover_preview(&self) -> bool {
        self.has_blocking_overlay()
    }

    /// 计算当前浮层栈中最高活跃模态的权威屏障深度（供输入分发与 `file_drop` 等控件共享单一真值）。
    #[must_use]
    pub fn top_modal_barrier_z(
        &self,
        effective_z: impl Fn(&[OverlayEntry], usize) -> u16,
    ) -> Option<unbound_abi::PackedZ> {
        let entries = self.stack.entries();
        entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == OverlayKind::Modal)
            .map(|(idx, _)| effective_z(entries, idx))
            .max()
            .map(unbound_abi::PackedZ)
    }

    /// 记录同一 `PointerDown` 手势内被轻关闭的浮层或锚点键，拦截同手势后续 `Click` 二次重开。
    #[inline]
    pub fn record_dismissed_gesture(&mut self, node: u64) {
        self.dismissed_on_same_pointer_down.record(node);
    }

    /// 判断目标节点是否因同一指针手势内刚被轻关闭而应拦截本次 `Click`。
    #[inline]
    #[must_use]
    pub fn is_click_blocked_by_dismiss(&self, node: u64) -> bool {
        self.dismissed_on_same_pointer_down.is_blocked(node)
    }

    /// 在新手势开始、指针取消或窗口失焦边界清空同手势防重开令牌。
    #[inline]
    pub fn clear_dismissed_gesture(&mut self) {
        self.dismissed_on_same_pointer_down.clear();
    }

    /// 当前栈中是否存在非阻断常驻悬浮面（`FloatingChrome` 或 `WindowOverlay`）。
    #[must_use]
    pub fn has_non_blocking_floating_chrome(&self) -> bool {
        self.stack.entries().iter().any(|entry| {
            matches!(
                entry.kind,
                OverlayKind::FloatingChrome | OverlayKind::WindowOverlay
            )
        })
    }

    /// 判断指定浮层节点是否已注册为非阻断悬浮层（`FloatingChrome` / `WindowOverlay` / `Tooltip` / `Toast`）。
    #[must_use]
    pub fn is_non_blocking_overlay(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| entry.node == node && entry.kind.is_non_blocking())
    }

    /// 当前栈中是否存在会阻断底层常规滚轮的浮层（`Modal` / `Popover` / `Menu`）。
    #[must_use]
    pub fn has_wheel_blocking_overlay(&self) -> bool {
        self.stack
            .entries()
            .iter()
            .any(|entry| entry.kind.blocks_sibling_wheel())
    }

    /// 判断指定锚点（宿主控件或浮层内控件）的托管 Tooltip 是否被当前浮层栈中的阻断型浮层抑制。
    ///
    /// 非阻断悬浮面（`FloatingChrome` / `WindowOverlay` / `Tooltip` / `Toast`）绝不抑制宿主窗口
    /// 或浮岛内部控件的托管 Tooltip；阻断型浮层（`Modal` / `Popover` / `Menu`）仅抑制其子树外部锚点。
    #[must_use]
    pub fn has_tooltip_blocking_overlay(
        &self,
        anchor: Option<u64>,
        is_in_subtree: impl Fn(u64, u64) -> bool,
    ) -> bool {
        for entry in self.stack.entries() {
            if !entry.kind.blocks_tooltips() {
                continue;
            }
            if anchor.is_some_and(|a| is_in_subtree(a, entry.node)) {
                continue;
            }
            return true;
        }
        false
    }

    /// 返回指定浮层条目对应的焦点陷阱级别与作用域。
    ///
    /// - `Modal`：强制安装 [`FocusTrapLevel::Modal`]；
    /// - `Menu` / `Popover`：登记 [`FocusTrapLevel::LightDismiss`]；
    /// - `Tooltip` / `WindowOverlay`：不设陷阱、不抢焦、不压入恢复栈。
    fn trap_spec_for(entry: &OverlayEntry) -> Option<(ScopeId, FocusTrapLevel)> {
        match entry.kind {
            OverlayKind::Modal => Some((
                entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(entry.node)),
                FocusTrapLevel::Modal,
            )),
            OverlayKind::Menu | OverlayKind::Popover => Some((
                entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(entry.node)),
                FocusTrapLevel::LightDismiss,
            )),
            OverlayKind::FloatingChrome
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::WindowOverlay
            | OverlayKind::Toast => None,
        }
    }

    /// 声明式打开覆盖层（由 `ViewBuilder::overlay_layer` 调用），并标记为声明式托管。
    ///
    /// 当后续帧不再声明该浮层时，`sync_declared_overlays` 会自动将其从统一浮层栈中移除，
    /// 并统一触发焦点恢复栈还原。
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

    /// 根据 `OverlayEntry` 同步登记浮层键盘会话（首次打开记录 `current_frame_id`）。
    fn sync_session_from_entry(&mut self, entry: &OverlayEntry, escape_policy: EscapePolicy) {
        let Some(kind) = OverlayKeyboardSessionKind::from_overlay_kind(entry.kind) else {
            return;
        };
        let host_node = entry
            .geometry_anchor
            .or(entry.lifecycle_anchor)
            .unwrap_or(entry.node);
        self.register_keyboard_session(OverlayKeyboardSession {
            overlay_node: entry.node,
            kind,
            host_node,
            default_action: entry.default_action,
            escape_policy,
            opened_frame_id: self.current_frame_id,
        });
    }

    /// 声明式打开覆盖层并显式控制 `Esc` 关闭开关（用于标准弹窗与模态框）。
    pub fn open_declared_with_escape(
        &mut self,
        mut entry: OverlayEntry,
        escape_dismissible: bool,
        focus: &mut FocusManager,
    ) -> u64 {
        let effective_policy = if !escape_dismissible && entry.kind == OverlayKind::Modal {
            EscapePolicy::StrongModal
        } else {
            entry.escape_policy
        };
        entry.escape_policy = effective_policy;
        self.open_declared_with_escape_policy(entry, escape_dismissible, effective_policy, focus)
    }

    /// 声明式打开覆盖层并显式指定 [`EscapePolicy`] 与 `Esc` 关闭开关。
    pub fn open_declared_with_escape_policy(
        &mut self,
        mut entry: OverlayEntry,
        escape_dismissible: bool,
        escape_policy: EscapePolicy,
        focus: &mut FocusManager,
    ) -> u64 {
        let node = entry.node;
        // 已被关闭（含锚点裁剪）的声明式浮层在应用停止声明前不得静默复活。
        if self.dismissed.contains(&node) {
            return node;
        }
        entry.escape_policy = escape_policy;
        let layer_kind = if entry.kind == OverlayKind::WindowOverlay && escape_dismissible {
            OverlayLayerKind::Transient
        } else {
            OverlayLayerKind::from(entry.kind)
        };
        let is_first_declared = self.declarative.insert(node);
        let already_open = self.stack.contains(node);
        if is_first_declared && !already_open {
            self.newly_declared.insert(node);
        }
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        self.register_focus_trap_on_open(&entry, already_open, focus);
        self.sync_session_from_entry(&entry, escape_policy);
        let key = self.stack.push(entry);
        let priority = self.escape_priority(node, layer_kind);
        self.stack.set_layer_meta(
            node,
            layer_kind,
            priority,
            escape_dismissible,
            escape_policy,
        );
        key
    }

    /// 计算浮层在统一 [`OverlayStack`] 中的默认 `Escape` 优先级：
    /// - `Modal` 按栈内模态代际映射到 `LayerTier::MODAL_STACK_BASE` 分带；
    /// - 位于既有 `Modal` 之上的 `ContextMenu` / `Popup` / `Transient` 抬升至该模态的 `OwnedPopup` 分带；
    /// - 位于 `Modal` 下方或无模态时的非模态浮层保持 `0`（不越权抢占上层模态）。
    fn escape_priority(&self, node: u64, kind: OverlayLayerKind) -> i32 {
        let modal_idx_before = self
            .stack
            .entries()
            .iter()
            .take_while(|entry| entry.node != node)
            .filter(|entry| entry.kind == OverlayKind::Modal)
            .count();
        match kind {
            OverlayLayerKind::Modal => {
                let z = LayerTier::MODAL_STACK_BASE.saturating_add(
                    u16::try_from(modal_idx_before)
                        .unwrap_or(u16::MAX)
                        .saturating_mul(LayerTier::MODAL_STACK_STRIDE),
                );
                i32::from(z.min(LayerTier::MODAL_STACK_MAX))
            }
            OverlayLayerKind::ContextMenu
            | OverlayLayerKind::Popup
            | OverlayLayerKind::Transient
                if modal_idx_before > 0 =>
            {
                let host_modal_idx = modal_idx_before - 1;
                let modal_z = LayerTier::MODAL_STACK_BASE.saturating_add(
                    u16::try_from(host_modal_idx)
                        .unwrap_or(u16::MAX)
                        .saturating_mul(LayerTier::MODAL_STACK_STRIDE),
                );
                let z = modal_z
                    .saturating_add(LayerTier::MODAL_OWNED_POPUP_OFFSET)
                    .min(LayerTier::MODAL_STACK_MAX);
                i32::from(z)
            }
            _ => 0,
        }
    }

    /// 打开覆盖层，按浮层类型登记作用域陷阱与 `ReturnFocusEntry` 恢复栈。
    ///
    /// 若同 `entry.node` 已存在于浮层栈中，则原地更新该条目而非重复压栈，
    /// 确保 `stack.entries().len()` 与恢复栈严格有界。
    pub fn open(&mut self, entry: OverlayEntry, focus: &mut FocusManager) -> u64 {
        let node = entry.node;
        let layer_kind = OverlayLayerKind::from(entry.kind);
        let escape_policy = entry.escape_policy;
        let escape_dismissible =
            layer_kind.consumes_escape() && !matches!(escape_policy, EscapePolicy::StrongModal);
        self.dismissed.remove(&node);
        if let Some(group) = entry.exclusive_group {
            self.dismiss_exclusive_group_peers(group, node, focus);
        }
        let already_open = self.stack.contains(node);
        self.register_focus_trap_on_open(&entry, already_open, focus);
        self.sync_session_from_entry(&entry, escape_policy);
        let key = self.stack.push(entry);
        let priority = self.escape_priority(node, layer_kind);
        self.stack.set_layer_meta(
            node,
            layer_kind,
            priority,
            escape_dismissible,
            escape_policy,
        );
        key
    }

    /// 按 `node` 关闭指定覆盖层，释放作用域陷阱并统一触发恢复栈还原。
    pub fn close(&mut self, node: u64, focus: &mut FocusManager, tree: &FocusTree) -> bool {
        let blur_on_dismiss = self.entry_blur_on_dismiss(node);
        if !self.stack.close(node) {
            return false;
        }
        self.newly_declared.remove(&node);
        self.sessions.remove(&node);
        self.dismissed.insert(node);
        let _ = self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
        true
    }

    /// 处理 `point` 处的主指针按下事件，若点击落在最顶层可轻关闭覆盖层之外则将其关闭并恢复焦点。
    ///
    /// 指针点击关闭路径一律按 `inherit_visible: false` 恢复焦点，避免残留键盘焦点框。
    pub fn handle_pointer_down(
        &mut self,
        point: Vec2,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Option<u64> {
        let blur_map: FxHashMap<u64, bool> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.blur_on_dismiss))
            .collect();
        let closed = self.stack.close_outside(point)?;
        let blur_on_dismiss = blur_map.get(&closed).copied().unwrap_or(true);
        self.sessions.remove(&closed);
        self.dismissed.insert(closed);
        let _ = self.restore_and_sync_with_cause(closed, focus, tree, !blur_on_dismiss, true);
        Some(closed)
    }

    /// 处理 `point` 处的主指针按下事件，自栈顶向下多层级联关闭所有未命中的可轻关闭覆盖层。
    ///
    /// `skip_restore` 为 `true` 时（例如透传点击即将显式聚焦到下层目标控件），仅出栈陷阱与恢复记录，
    /// 不覆盖新的目标焦点。
    pub fn handle_pointer_down_cascade(
        &mut self,
        point: Vec2,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
    ) -> Vec<u64> {
        let blur_map: FxHashMap<u64, bool> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.blur_on_dismiss))
            .collect();
        let closed_nodes = self.stack.close_outside_cascade(point);
        let last_idx = closed_nodes.len().saturating_sub(1);
        for (idx, &closed) in closed_nodes.iter().enumerate() {
            let blur_on_dismiss = blur_map.get(&closed).copied().unwrap_or(true);
            self.sessions.remove(&closed);
            self.dismissed.insert(closed);
            // 级联关闭多层时仅在最外层（最后弹出层）执行焦点恢复，避免中间已被卸载的子浮层反复写焦。
            let skip_this = skip_restore || !blur_on_dismiss || idx < last_idx;
            let _ = self.restore_and_sync_with_cause(closed, focus, tree, skip_this, true);
        }
        closed_nodes
    }

    /// 对托管弹层（如 `Select` 下拉、`AddressBar`、`SearchBox` 等）执行统一的外部点击轻退判定与 [`OverlayStack`] 注销。
    ///
    /// - `all_or_nothing == true`（`Select` 等强吸收弹层整批模式）时：跳过被更高 Z 档位浮层遮挡的条目（不轻退下层弹层、不吞没上层模态点击），只要任意未遮挡条目命中 `point` 即整体保留，否则关闭全部未遮挡条目；
    /// - `all_or_nothing == false`（`AddressBar` / `SearchBox` 等逐条目模式）时：已标记 `occluded` 的条目按 ADR-0150 计为未命中并随外部点击轻退，仅保留未遮挡且命中的条目。
    pub fn dismiss_outside_targets(
        &mut self,
        point: Vec2,
        targets: &[ManagedPopupDismissTarget<'_>],
        all_or_nothing: bool,
    ) -> ManagedPopupDismissOutcome {
        let mut any_hit = false;
        let mut miss_targets: Vec<&ManagedPopupDismissTarget<'_>> = Vec::new();
        for target in targets {
            if all_or_nothing && target.occluded {
                continue;
            }
            let hit = !target.occluded
                && target
                    .hit_rects
                    .iter()
                    .any(|r| !r.is_empty() && r.contains_point(point));
            if hit {
                any_hit = true;
            } else {
                miss_targets.push(target);
            }
        }
        if all_or_nothing && any_hit {
            return ManagedPopupDismissOutcome {
                any_hit: true,
                dismissed_owners: Vec::new(),
                dismissed_overlay_keys: Vec::new(),
            };
        }
        let mut dismissed_owners = Vec::with_capacity(miss_targets.len());
        let mut dismissed_overlay_keys = Vec::new();
        for target in miss_targets {
            for &overlay_key in target.own_overlay_keys {
                self.unregister_layer_overlay(overlay_key);
                dismissed_overlay_keys.push(overlay_key);
            }
            self.sessions.remove(&target.owner_key);
            dismissed_owners.push(target.owner_key);
        }
        ManagedPopupDismissOutcome {
            any_hit,
            dismissed_owners,
            dismissed_overlay_keys,
        }
    }

    /// 预览按指定 [`OverlayEscapeFilter`] 按下 `Escape` 时的确定性裁决结果（不修改栈状态）。
    ///
    /// 当栈顶有效模态为 [`EscapePolicy::StrongModal`] 时，立即终止向下扫描并返回
    /// [`OverlayEscapeResult::SwallowedByStrongModal`]，彻底阻断 `Esc` 穿透底层浮层。
    #[must_use]
    pub fn peek_escape_outcome(&self, filter: OverlayEscapeFilter) -> OverlayEscapeResult {
        match self.stack.peek_escape_outcome(filter) {
            OverlayEscapeOutcome::SwallowedByStrongModal(modal_id) => {
                OverlayEscapeResult::SwallowedByStrongModal(modal_id)
            }
            OverlayEscapeOutcome::Dismiss { id, .. } => OverlayEscapeResult::Dismissed(id),
            OverlayEscapeOutcome::PassThrough => OverlayEscapeResult::PassThrough,
        }
    }

    /// 判断当前栈顶是否存在 [`EscapePolicy::StrongModal`] 强模态吞没 `Escape`。
    #[must_use]
    pub fn is_escape_swallowed_by_strong_modal(&self) -> bool {
        matches!(
            self.peek_escape_outcome(OverlayEscapeFilter::TransientOnly),
            OverlayEscapeResult::SwallowedByStrongModal(_)
        )
    }

    /// 预览按默认 [`OverlayEscapeFilter::TransientOnly`] 按下 `Escape` 时将被关闭的最顶层浮层节点键。
    ///
    /// 当栈顶存在 [`EscapePolicy::StrongModal`] 强模态时返回 `None`，严禁向下穿透命中底层浮层。
    #[must_use]
    pub fn top_escape_dismissible_layer(&self) -> Option<u64> {
        match self.peek_escape_outcome(OverlayEscapeFilter::TransientOnly) {
            OverlayEscapeResult::Dismissed(id) => Some(id),
            OverlayEscapeResult::SwallowedByStrongModal(_) | OverlayEscapeResult::PassThrough => {
                None
            }
        }
    }

    /// 判断给定节点在当前浮层栈中是否为非模态轻关闭 [`OverlayKind::Popover`]。
    ///
    /// 非模态 `Popover`（含输入框附着候选浮层）不抢占聚焦输入框的 `Escape` 阶段 2 语义
    /// （如清空 `SearchBox` 文本或退出 `AddressBar` 编辑态），仅在输入框未消费时于阶段 3 退栈。
    #[must_use]
    pub fn is_non_modal_popover(&self, node: u64) -> bool {
        self.stack
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.node == node)
            .is_some_and(|entry| entry.kind == OverlayKind::Popover)
    }

    /// 预览按默认 [`OverlayEscapeFilter::TransientOnly`] 按下 `Escape` 时将被关闭的最顶层浮层节点键与层级角色。
    ///
    /// 当栈顶存在 [`EscapePolicy::StrongModal`] 强模态时返回 `None`，严禁向下穿透命中底层浮层。
    #[must_use]
    pub fn top_escape_dismissible_kind(&self) -> Option<(u64, OverlayLayerKind)> {
        match self
            .stack
            .peek_escape_outcome(OverlayEscapeFilter::TransientOnly)
        {
            OverlayEscapeOutcome::Dismiss { id, kind, .. } => Some((id, kind)),
            OverlayEscapeOutcome::SwallowedByStrongModal(_) | OverlayEscapeOutcome::PassThrough => {
                None
            }
        }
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

    /// 判断顶层是否存在应抢占底层编辑态文本输入框 `Escape` 的浮层（`Modal` / `ContextMenu` / `Transient`），
    /// 且当前聚焦节点不在该顶层浮层子树内。
    ///
    /// 与 [`Self::has_escape_dismissible_above_focus`] 的边界差异：
    /// * `Modal` / `ContextMenu` / `Transient` 悬于背景工作区之上，必须优先于底层编辑态文本框退栈（#1865）；
    /// * 非模态轻关闭 `Popup`（`Popover` / 输入框附着下拉候选）保留「IME → 聚焦输入框清空/退出编辑 → 浮层退栈」
    ///   三段降级契约：若底层输入框消费 `Escape` 则保持浮层打开，未消费时再由外层直接退栈关闭。
    #[must_use]
    pub fn has_escape_preempting_overlay_above_focus(
        &self,
        focused: Option<u64>,
        is_descendant_fn: impl FnOnce(u64, u64) -> bool,
    ) -> bool {
        let Some((top_layer, kind)) = self.top_escape_dismissible_kind() else {
            return false;
        };
        if !matches!(
            kind,
            OverlayLayerKind::Modal | OverlayLayerKind::ContextMenu | OverlayLayerKind::Transient
        ) {
            return false;
        }
        let Some(focused_key) = focused else {
            return true;
        };
        if focused_key == top_layer {
            return false;
        }
        !is_descendant_fn(focused_key, top_layer)
    }

    /// 处理 `Escape` 键并返回强类型裁决结果（区分正常退栈、强模态吞没与透传）。
    pub fn handle_escape_outcome(
        &mut self,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> OverlayEscapeResult {
        self.handle_escape_outcome_with_filter(OverlayEscapeFilter::TransientOnly, focus, tree)
    }

    /// 按指定 [`OverlayEscapeFilter`] 处理 `Escape` 键并返回强类型裁决结果。
    pub fn handle_escape_outcome_with_filter(
        &mut self,
        filter: OverlayEscapeFilter,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> OverlayEscapeResult {
        match self.stack.dismiss_top_on_escape_outcome(filter) {
            OverlayEscapeOutcome::SwallowedByStrongModal(modal_id) => {
                OverlayEscapeResult::SwallowedByStrongModal(modal_id)
            }
            OverlayEscapeOutcome::Dismiss { id: closed, .. } => {
                self.sessions.remove(&closed);
                self.dismissed.insert(closed);
                let _ = self.restore_and_sync(closed, focus, tree, false);
                OverlayEscapeResult::Dismissed(closed)
            }
            OverlayEscapeOutcome::PassThrough => OverlayEscapeResult::PassThrough,
        }
    }

    /// 处理 `Escape` 键：按默认 [`OverlayEscapeFilter::TransientOnly`] 过滤，
    /// 跳过常驻浮层（`Persistent`），关闭最顶层临时弹层并恢复焦点；若栈顶为强模态则吞没返回 `None`。
    pub fn handle_escape(&mut self, focus: &mut FocusManager, tree: &FocusTree) -> Option<u64> {
        self.handle_escape_with_filter(OverlayEscapeFilter::TransientOnly, focus, tree)
    }

    /// 按指定 [`OverlayEscapeFilter`] 确定性关闭最顶层匹配的浮层（不依赖焦点链）。
    ///
    /// 若不存在匹配浮层或被 [`EscapePolicy::StrongModal`] 吞没，返回 `None`。
    pub fn handle_escape_with_filter(
        &mut self,
        filter: OverlayEscapeFilter,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Option<u64> {
        match self.handle_escape_outcome_with_filter(filter, focus, tree) {
            OverlayEscapeResult::Dismissed(closed) => Some(closed),
            OverlayEscapeResult::SwallowedByStrongModal(_) | OverlayEscapeResult::PassThrough => {
                None
            }
        }
    }

    /// 清理锚点已不存在的覆盖层、标记为已关闭并统一触发恢复栈还原，返回所有被裁剪的浮层节点键。
    pub fn prune_anchors(
        &mut self,
        valid: impl FnMut(u64) -> bool,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Vec<u64> {
        let before_entries: Vec<(u64, Option<u64>, bool)> = self
            .stack
            .entries()
            .iter()
            .map(|e| (e.node, e.lifecycle_anchor, e.blur_on_dismiss))
            .collect();
        let removed = self.stack.prune_anchors(valid);
        let mut pruned = Vec::with_capacity(removed);
        if removed > 0 {
            for (node, _anchor, blur_on_dismiss) in before_entries {
                if !self.stack.contains(node) {
                    self.sessions.remove(&node);
                    self.newly_declared.remove(&node);
                    // 标记为已关闭，防止应用尚未收到 `OverlayDismissed` 回执前因锚点短暂重现引发振荡。
                    self.dismissed.insert(node);
                    self.unmounted_anchor_prune_count =
                        self.unmounted_anchor_prune_count.saturating_add(1);
                    #[cfg(debug_assertions)]
                    eprintln!(
                        "unbound-app warning: overlay node={node} pruned due to unmounted anchor={_anchor:?}"
                    );
                    pruned.push((node, blur_on_dismiss));
                }
            }
            for &(node, blur_on_dismiss) in pruned.iter().rev() {
                let _ =
                    self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
            }
        }
        pruned.into_iter().map(|(node, _)| node).collect()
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

    /// 批量关闭当前栈中全部可轻关闭临时浮层（供 `WindowFocused(false)` 失活或跨窗互斥使用）。
    ///
    /// 当 `restore_focus == false` 时仅弹出陷阱与恢复栈，跳过焦点覆盖以保留窗口失活前的逻辑焦点。
    pub fn dismiss_all_light_dismiss(
        &mut self,
        focus: &mut FocusManager,
        tree: &FocusTree,
        restore_focus: bool,
    ) -> Vec<u64> {
        let targets: Vec<(u64, bool)> = self
            .stack
            .entries()
            .iter()
            .rev()
            .filter(|entry| entry.kind.light_dismiss())
            .map(|entry| (entry.node, entry.blur_on_dismiss))
            .collect();
        let mut closed = Vec::with_capacity(targets.len());
        let last_idx = targets.len().saturating_sub(1);
        for (idx, (node, blur_on_dismiss)) in targets.into_iter().enumerate() {
            if self.stack.close(node) {
                self.sessions.remove(&node);
                self.dismissed.insert(node);
                let skip_restore = !restore_focus || !blur_on_dismiss || idx < last_idx;
                let _ = self.restore_and_sync_with_cause(node, focus, tree, skip_restore, false);
                closed.push(node);
            }
        }
        if !restore_focus {
            let _ = focus.clear_light_dismiss_traps();
        }
        closed
    }

    /// 在单帧视图声明结束后同步声明式浮层状态，返回因锚点消失而被裁剪的浮层节点键列表：
    /// 1. 清理本帧不再声明的浮层的已关闭标记，便于下次重新打开；
    /// 2. 移除本帧不再声明的过期声明式浮层，并统一触发 `restore_return_focus` 经 `PendingFocus` 同帧兑现；
    /// 3. 裁剪锚点已不在本帧活跃节点集合中的浮层，统一触发恢复栈还原并标记为已关闭。
    pub fn sync_declared_overlays(
        &mut self,
        declared: &FxHashSet<u64>,
        seen_keys: &FxHashSet<u64>,
        hit_owners: &FxHashMap<u64, u64>,
        focus: &mut FocusManager,
        tree: &FocusTree,
    ) -> Vec<u64> {
        self.dismissed.retain(|node| declared.contains(node));
        let stale_declared: Vec<u64> = self
            .declarative
            .iter()
            .copied()
            .filter(|node| !declared.contains(node))
            .collect();
        for node in stale_declared {
            let blur_on_dismiss = self.entry_blur_on_dismiss(node);
            self.declarative.remove(&node);
            self.newly_declared.remove(&node);
            self.sessions.remove(&node);
            if self.stack.close(node) {
                let _ =
                    self.restore_and_sync_with_cause(node, focus, tree, !blur_on_dismiss, false);
            }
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
                #[cfg(debug_assertions)]
                eprintln!(
                    "unbound-app warning: popover node={} declared with unmounted anchor={}; pruned on initial frame",
                    entry.node, anchor
                );
            }
        }
        self.newly_declared.clear();
        let clipped_nodes: Vec<u64> = self
            .stack
            .entries()
            .iter()
            .filter(|entry| entry.anchor_clipped && entry.kind.light_dismiss())
            .map(|entry| entry.node)
            .collect();
        let mut pruned = self.prune_anchors(anchor_alive, focus, tree);
        for node in clipped_nodes {
            if self.close(node, focus, tree) && !pruned.contains(&node) {
                pruned.push(node);
            }
        }
        pruned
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
        let empty_tree = FocusTree::default();
        for peer in peers {
            let closed_stack = self.stack.close(peer);
            self.newly_declared.remove(&peer);
            self.sessions.remove(&peer);
            self.dismissed.insert(peer);
            if let Some(scope) = self.overlay_scopes.remove(&peer) {
                let _ = focus.pop_trap(scope);
                let _ = focus.restore_return_focus(&empty_tree, scope, true);
            }
            if closed_stack && !self.pending_group_dismissed.contains(&peer) {
                self.pending_group_dismissed.push(peer);
            }
        }
    }

    /// 打开浮层时向 [`FocusManager`] 登记作用域陷阱与恢复栈条目。
    fn register_focus_trap_on_open(
        &mut self,
        entry: &OverlayEntry,
        already_open: bool,
        focus: &mut FocusManager,
    ) {
        let Some((scope, level)) = Self::trap_spec_for(entry) else {
            return;
        };
        if !already_open {
            self.overlay_scopes.insert(entry.node, scope);
            focus.push_return_focus_for(scope);
            focus.push_trap(scope, level);
        } else if let Some(&prev_scope) = self.overlay_scopes.get(&entry.node) {
            if prev_scope != scope {
                let _ = focus.pop_trap(prev_scope);
                self.overlay_scopes.insert(entry.node, scope);
                focus.push_trap(scope, level);
            }
        }
    }

    /// 统一在浮层关闭时释放陷阱并执行 `restore_return_focus`（同帧立即或经 `PendingFocus` 兑现）。
    fn restore_and_sync(
        &mut self,
        closed: u64,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
    ) -> Option<FocusChanged> {
        self.restore_and_sync_with_cause(closed, focus, tree, skip_restore, false)
    }

    /// 统一在浮层关闭时释放陷阱并执行焦点恢复；当 `pointer_dismiss == true` 时强制以
    /// `FocusCause::Restoration { inherit_visible: false }` 恢复，确保鼠标关闭浮层绝不残留焦点框。
    fn restore_and_sync_with_cause(
        &mut self,
        closed: u64,
        focus: &mut FocusManager,
        tree: &FocusTree,
        skip_restore: bool,
        pointer_dismiss: bool,
    ) -> Option<FocusChanged> {
        let scope = self.overlay_scopes.remove(&closed)?;
        let _ = focus.pop_trap(scope);
        if !skip_restore {
            if let Some(entry) = focus
                .return_focus_stack()
                .iter()
                .rev()
                .find(|e| e.overlay_scope == scope)
                .copied()
            {
                let inherit_visible = if pointer_dismiss {
                    false
                } else {
                    entry.prior_visual_active
                };
                if let Some(target) = entry.target {
                    if pointer_dismiss {
                        let _ = focus.restore_return_focus(tree, scope, true);
                        if tree.is_focusable(target) {
                            return focus.request_focus_in_tree(
                                tree,
                                target,
                                FocusCause::Restoration {
                                    inherit_visible: false,
                                },
                            );
                        }
                        focus.request_focus(
                            target,
                            FocusCause::Restoration {
                                inherit_visible: false,
                            },
                        );
                        return None;
                    }
                    if !tree.is_focusable(target) {
                        let _ = focus.restore_return_focus(tree, scope, true);
                        focus.request_focus(target, FocusCause::Restoration { inherit_visible });
                        return None;
                    }
                }
            }
        }
        let result = focus.restore_return_focus(tree, scope, skip_restore);
        // 当启用 `blur_on_dismiss` 且无有效回退目标时，若焦点仍滞留在已关闭浮层内则显式失焦，避免悬挂焦点。
        if !skip_restore
            && result.is_none()
            && focus
                .focused()
                .is_some_and(|id| id.raw() == closed || focus.is_focus_within(tree, scope))
        {
            return focus.blur();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_input::{FocusConfig, FocusId, FocusNode, FocusScope};
    use unbound_math::Rect;

    #[test]
    fn sync_declared_overlays_resolves_sub_hit_anchor_via_hit_owners() {
        const HOST_TABS_KEY: u64 = 1000;
        const SUB_HIT_TAB_KEY: u64 = 1000 ^ 0x5441_4201;
        const MENU_KEY: u64 = 2000;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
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
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(MENU_KEY));

        // 当宿主控件从本帧移除后，对应浮层应被正常裁剪并标记为已关闭。
        seen_keys.remove(&HOST_TABS_KEY);
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(pruned, vec![MENU_KEY]);
        assert!(!manager.stack().contains(MENU_KEY));
        assert!(manager.is_dismissed(MENU_KEY));
    }

    #[test]
    fn repeated_open_updates_existing_node_without_growing_stack() {
        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        for frame in 0..60u32 {
            let bounds = Rect::new(20.0 + frame as f32, 40.0, 380.0, 300.0);
            let _ = manager.open(
                OverlayEntry::modal(77, bounds, ScopeId::from_raw(77)),
                &mut focus,
            );
        }
        assert_eq!(manager.stack().entries().len(), 1);
        assert_eq!(manager.stack().len(), 1);
        assert_eq!(focus.trap_stack().len(), 1);
        assert_eq!(focus.return_focus_stack().len(), 1);
        assert_eq!(
            manager.stack().entries()[0].bounds,
            Rect::new(79.0, 40.0, 380.0, 300.0)
        );
    }

    #[test]
    fn declarative_unmount_and_anchor_prune_both_restore_return_focus() {
        const TRIGGER: u64 = 100;
        const POPOVER: u64 = 200;
        const POPOVER_BTN: u64 = 201;

        let mut tree = FocusTree::new();
        tree.push_node(FocusNode::new(FocusId::new(TRIGGER)));
        tree.begin_scope(FocusScope::new(ScopeId::from_raw(POPOVER)));
        tree.push_node(FocusNode::new(FocusId::new(POPOVER_BTN)));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(TRIGGER), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(TRIGGER)));

        let mut manager = OverlayManager::new();
        let mut declared = FxHashSet::default();
        declared.insert(POPOVER);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(TRIGGER);
        let hit_owners = FxHashMap::default();

        manager.open_declared(
            OverlayEntry::popover(
                POPOVER,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(TRIGGER),
                ),
                Rect::new(10.0, 10.0, 120.0, 80.0),
            ),
            &mut focus,
        );
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(POPOVER_BTN), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(POPOVER_BTN)));

        // 声明式卸载：不再声明 POPOVER 后，自动触发 restore_return_focus 归还焦点至 TRIGGER。
        declared.clear();
        let _ =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(focus.focused(), Some(FocusId::new(TRIGGER)));
        assert!(focus.focus_visual(FocusId::new(TRIGGER)).show_focus_ring);
    }

    #[test]
    fn overlay_stack_escape_is_focus_independent_and_passes_through_persistent_panels() {
        let mut manager = OverlayManager::new();
        // 故意保持 FocusManager 无任何焦点，验证退栈完全不依赖焦点链。
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        assert_eq!(focus.focused(), None);

        const INFO_PANEL: u64 = 101;
        const PREVIEW_OVERLAY: u64 = 102;
        const POPUP_MENU: u64 = 103;
        const INSPECTOR_HUD: u64 = 104;

        manager.register_layer_overlay(INFO_PANEL, OverlayLayerKind::Persistent);
        manager.register_layer_overlay(PREVIEW_OVERLAY, OverlayLayerKind::Transient);
        manager.register_layer_overlay(POPUP_MENU, OverlayLayerKind::ContextMenu);
        manager.register_layer_overlay(INSPECTOR_HUD, OverlayLayerKind::Persistent);

        // 第一次 Esc 跳过栈顶 Persistent(INSPECTOR_HUD)，精准关闭 ContextMenu(POPUP_MENU)。
        assert_eq!(manager.handle_escape(&mut focus, &tree), Some(POPUP_MENU));
        assert!(manager.is_dismissed(POPUP_MENU));
        assert!(manager.stack().contains(INSPECTOR_HUD));

        // 第二次 Esc 关闭下层 Transient(PREVIEW_OVERLAY)。
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(PREVIEW_OVERLAY)
        );
        assert!(manager.is_dismissed(PREVIEW_OVERLAY));

        // 仅剩 Persistent 常驻浮层时，Esc 返回 None 实现透传，且两个常驻面板保持打开。
        assert_eq!(manager.handle_escape(&mut focus, &tree), None);
        assert!(manager.stack().contains(INFO_PANEL));
        assert!(manager.stack().contains(INSPECTOR_HUD));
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
            let mut focus = FocusManager::new(FocusConfig::default());
            let tree = FocusTree::new();
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let seen_keys = FxHashSet::default();
            let hit_owners = FxHashMap::default();

            // 首帧：新声明的 Popover 锚点未挂载，被裁剪、标记已关闭且仅输出一次告警。
            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(UNMOUNTED_ANCHOR),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert_eq!(pruned, vec![POPOVER_KEY]);
            assert_eq!(warn_count.load(Ordering::Relaxed), 1);
            assert!(!manager.stack().contains(POPOVER_KEY));
            assert!(manager.is_dismissed(POPOVER_KEY));

            // 后续帧：应用尚未停止声明时，open_declared 被 dismissed 拦截，既不复活也不刷屏告警。
            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(UNMOUNTED_ANCHOR),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned_again = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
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
            let mut focus = FocusManager::new(FocusConfig::default());
            let tree = FocusTree::new();
            let bounds = Rect::new(16.0, 24.0, 200.0, 140.0);

            let mut declared = FxHashSet::default();
            declared.insert(POPOVER_KEY);
            let mut seen_keys = FxHashSet::default();
            seen_keys.insert(ANCHOR_KEY);
            let hit_owners = FxHashMap::default();

            // 首帧：锚点已挂载，Popover 保持打开且零告警。
            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
            assert!(pruned.is_empty());
            assert_eq!(warn_count.load(Ordering::Relaxed), 0);
            assert!(manager.stack().contains(POPOVER_KEY));

            // 次帧：锚点卸载，既有 Popover 被干净裁剪并标记已关闭，不触发首帧告警。
            seen_keys.remove(&ANCHOR_KEY);
            manager.open_declared(
                OverlayEntry::popover(
                    POPOVER_KEY,
                    unbound_widgets::overlay::OverlayAnchor::Mounted(
                        unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                    ),
                    bounds,
                ),
                &mut focus,
            );
            let pruned = manager.sync_declared_overlays(
                &declared,
                &seen_keys,
                &hit_owners,
                &mut focus,
                &tree,
            );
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
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        let bounds = Rect::new(24.0, 32.0, 180.0, 120.0);

        let mut declared = FxHashSet::default();
        declared.insert(POPOVER_KEY);
        let mut seen_keys = FxHashSet::default();
        seen_keys.insert(ANCHOR_KEY);
        let hit_owners = FxHashMap::default();

        // 1. 首帧：锚点存在，浮层正常打开。
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(manager.stack().contains(POPOVER_KEY));
        assert!(!manager.is_dismissed(POPOVER_KEY));

        // 2. 次帧：锚点消失，sync_declared_overlays 返回被裁键并置 dismissed。
        seen_keys.remove(&ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert_eq!(pruned, vec![POPOVER_KEY]);
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        // 3. 第三帧：即使锚点短暂恢复，只要应用尚未停止声明，浮层不得静默复活。
        seen_keys.insert(ANCHOR_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(!manager.stack().contains(POPOVER_KEY));
        assert!(manager.is_dismissed(POPOVER_KEY));

        // 4. 第四帧：应用响应 OverlayDismissed 停止声明后，dismissed 标记自动清除。
        declared.remove(&POPOVER_KEY);
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
        assert!(pruned.is_empty());
        assert!(!manager.is_dismissed(POPOVER_KEY));

        // 5. 第五帧：应用重新声明且锚点存在，浮层可正常再次打开。
        declared.insert(POPOVER_KEY);
        manager.open_declared(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_KEY),
                ),
                bounds,
            ),
            &mut focus,
        );
        let pruned =
            manager.sync_declared_overlays(&declared, &seen_keys, &hit_owners, &mut focus, &tree);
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
        let mut focus = FocusManager::new(FocusConfig::default());

        // 空栈或仅含常驻浮层时返回 false。
        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        manager.register_layer_overlay(HUD_KEY, OverlayLayerKind::Persistent);
        assert_eq!(manager.top_escape_dismissible_layer(), None);
        assert!(!manager.has_escape_dismissible_above_focus(None, |_, _| false));

        // 模态弹窗在栈顶：无焦点或焦点在背景输入时应优先阶段 1 退栈；焦点在模态内部时走阶段 2。
        manager.open(
            OverlayEntry::modal(
                MODAL_KEY,
                Rect::new(40.0, 40.0, 320.0, 220.0),
                ScopeId::from_raw(MODAL_KEY),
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
        manager.register_layer_overlay(MENU_KEY, OverlayLayerKind::ContextMenu);
        assert_eq!(manager.top_escape_dismissible_layer(), Some(MENU_KEY));
        assert!(
            manager.has_escape_dismissible_above_focus(Some(MODAL_INPUT), |focused, top| focused
                == MODAL_INPUT
                && top == MODAL_KEY)
        );
        assert!(
            manager.has_escape_preempting_overlay_above_focus(Some(MODAL_INPUT), |focused, top| {
                focused == MODAL_INPUT && top == MODAL_KEY
            }),
            "ContextMenu above focused input must preempt background text input Escape"
        );

        // 非模态轻关闭 Popover 位于栈顶时：仍可按 Esc 关闭，但不抢占底层编辑态输入框的三段降级。
        const POPOVER_KEY: u64 = 5006;
        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(BG_INPUT),
                ),
                Rect::new(40.0, 80.0, 220.0, 120.0),
            ),
            &mut focus,
        );
        assert_eq!(
            manager.top_escape_dismissible_kind(),
            Some((POPOVER_KEY, OverlayLayerKind::Popup))
        );
        assert!(manager.has_escape_dismissible_above_focus(Some(BG_INPUT), |_, _| false));
        assert!(
            !manager.has_escape_preempting_overlay_above_focus(Some(BG_INPUT), |_, _| false),
            "non-modal Popup must preserve focused text input 3-stage Escape downgrade"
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
            OverlayEntry::popover(
                OVERLAY_A,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(100),
                ),
                Rect::new(10.0, 10.0, 200.0, 150.0),
            )
            .with_exclusive_group(GROUP_RIGHT),
            &mut focus,
        );
        manager.open(
            OverlayEntry::popover(
                OVERLAY_C,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(101),
                ),
                Rect::new(300.0, 10.0, 200.0, 150.0),
            )
            .with_exclusive_group(GROUP_LEFT),
            &mut focus,
        );
        assert!(manager.stack().contains(OVERLAY_A));
        assert!(manager.stack().contains(OVERLAY_C));
        assert!(manager.take_group_dismissed().is_empty());

        // 同组 B 入栈：应自动关闭 A 并记入待派发列表，但不影响不同组 C。
        manager.open(
            OverlayEntry::popover(
                OVERLAY_B,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(102),
                ),
                Rect::new(20.0, 20.0, 200.0, 150.0),
            )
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

    #[test]
    fn non_blocking_floating_chrome_and_window_overlay_do_not_block_tooltips_focus_or_escape() {
        const HOST_BTN: u64 = 100;
        const ISLAND_KEY: u64 = 6001;
        const ISLAND_BTN: u64 = 6002;
        const WINDOW_OV_KEY: u64 = 6003;
        const POPOVER_KEY: u64 = 6004;
        const POPOVER_BTN: u64 = 6005;

        let mut manager = OverlayManager::new();
        let mut focus = FocusManager::new(unbound_input::FocusConfig::default());
        let tree = FocusTree::new();

        // 注册 FloatingChrome 与 WindowOverlay 两个非阻断悬浮面。
        manager.open(
            OverlayEntry::floating_chrome(ISLAND_KEY, Rect::new(20.0, 20.0, 240.0, 44.0)),
            &mut focus,
        );
        manager.open(
            OverlayEntry::window_overlay(WINDOW_OV_KEY, Rect::new(20.0, 80.0, 240.0, 44.0)),
            &mut focus,
        );

        assert!(manager.has_non_blocking_floating_chrome());
        assert!(manager.is_non_blocking_overlay(ISLAND_KEY));
        assert!(manager.is_non_blocking_overlay(WINDOW_OV_KEY));
        assert!(!manager.has_blocking_overlay());
        assert!(!manager.has_wheel_blocking_overlay());
        assert!(!manager.is_modal_active());
        assert!(manager.top_keyboard_session().is_none());

        // 宿主窗口与浮岛内部控件的托管 Tooltip 均不得被非阻断悬浮面抑制。
        let in_subtree = |anchor: u64, overlay: u64| {
            (anchor == ISLAND_BTN && overlay == ISLAND_KEY)
                || (anchor == POPOVER_BTN && overlay == POPOVER_KEY)
        };
        assert!(!manager.has_tooltip_blocking_overlay(Some(HOST_BTN), in_subtree));
        assert!(!manager.has_tooltip_blocking_overlay(Some(ISLAND_BTN), in_subtree));

        // 外部点击与 Escape 均不关闭非阻断悬浮面。
        assert_eq!(
            manager.handle_pointer_down(Vec2::new(500.0, 500.0), &mut focus, &tree),
            None
        );
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::PassThrough
        );
        assert!(manager.stack().contains(ISLAND_KEY));
        assert!(manager.stack().contains(WINDOW_OV_KEY));

        // 叠加 Popover 后：阻断态生效，抑制宿主按钮 Tooltip，但 Popover 子树内按钮仍允许 Tooltip。
        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(HOST_BTN),
                ),
                Rect::new(100.0, 100.0, 200.0, 160.0),
            ),
            &mut focus,
        );
        assert!(manager.has_blocking_overlay());
        assert!(manager.has_wheel_blocking_overlay());
        assert!(manager.has_tooltip_blocking_overlay(Some(HOST_BTN), in_subtree));
        assert!(manager.has_tooltip_blocking_overlay(Some(ISLAND_BTN), in_subtree));
        assert!(!manager.has_tooltip_blocking_overlay(Some(POPOVER_BTN), in_subtree));
    }

    #[test]
    fn stacked_light_dismiss_matrix_toast_non_focus_stealing_and_modal_barrier_inert() {
        const INPUT_KEY: u64 = 8001;
        const POPOVER_KEY: u64 = 8002;
        const SELECT_POPUP_KEY: u64 = 8003;
        const ADDRESS_BAR_DD_KEY: u64 = 8004;
        const SEARCH_BOX_DD_KEY: u64 = 8005;
        const TOAST_KEY: u64 = 8006;
        const MODAL_KEY: u64 = 8007;
        const STRONG_MODAL_KEY: u64 = 8008;

        let mut tree = FocusTree::new();
        tree.push_node(FocusNode::new(FocusId::new(INPUT_KEY)));
        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(INPUT_KEY), FocusCause::Keyboard);
        assert_eq!(focus.focused(), Some(FocusId::new(INPUT_KEY)));

        let mut manager = OverlayManager::new();

        // 1. 非模态下登记三组旁路弹层 + Toast（GlobalNotice）。
        manager.open(
            OverlayEntry::popover(
                POPOVER_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(INPUT_KEY),
                ),
                Rect::new(10.0, 40.0, 200.0, 100.0),
            ),
            &mut focus,
        );
        manager.register_layer_overlay_with_escape(
            SELECT_POPUP_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.register_layer_overlay_with_escape(
            ADDRESS_BAR_DD_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.register_layer_overlay_with_escape(
            SEARCH_BOX_DD_KEY,
            OverlayLayerKind::Popup,
            i32::from(LayerTier::TRANSIENT_POPUP_BASE),
            true,
        );
        manager.open(
            OverlayEntry::toast(TOAST_KEY, Rect::new(500.0, 20.0, 260.0, 64.0)),
            &mut focus,
        );

        // Toast 不抢焦、不阻断输入、不参与阻塞态。
        assert_eq!(focus.focused(), Some(FocusId::new(INPUT_KEY)));
        assert!(manager.is_non_blocking_overlay(TOAST_KEY));
        assert!(!manager.is_modal_active());

        // 非模态 Escape 跳过 Toast，按 (priority, order) 逆序依次关闭三组旁路弹层与 Popover。
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(SEARCH_BOX_DD_KEY)
        );
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(ADDRESS_BAR_DD_KEY)
        );
        assert_eq!(
            manager.handle_escape(&mut focus, &tree),
            Some(SELECT_POPUP_KEY)
        );
        assert_eq!(manager.handle_escape(&mut focus, &tree), Some(POPOVER_KEY));
        assert!(manager.stack().contains(TOAST_KEY));
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::PassThrough
        );

        // 2. ADR-0147 / ADR-0150：模态激活后，位于 ModalStack 之下的 GlobalNotice 自然受屏障阻断为 inert，
        // 仅位于屏障之上的 TopMost 保持交互豁免。
        const { assert!(LayerTier::GLOBAL_NOTICE_MAX < LayerTier::MODAL_STACK_BASE) };
        let notice_z = unbound_abi::pack_layer_z(
            LayerTier::GlobalNotice,
            0,
            unbound_abi::LocalSlot::NoticeHost,
            0,
        )
        .expect("notice z");
        let modal_z =
            unbound_abi::pack_layer_z(LayerTier::ModalStack, 0, unbound_abi::LocalSlot::Scrim, 0)
                .expect("modal z");
        let topmost_z =
            unbound_abi::pack_layer_z(LayerTier::TopMost, 0, unbound_abi::LocalSlot::Tooltip, 0)
                .expect("topmost z");
        assert!(unbound_widgets::layer_contract::is_node_inert_for_barrier(
            notice_z,
            Some(modal_z)
        ));
        assert!(!unbound_widgets::layer_contract::is_node_inert_for_barrier(
            topmost_z,
            Some(modal_z)
        ));

        // 3. 普通模态之上的强模态吞没 Escape，严禁向下穿透关闭普通模态。
        manager.open(
            OverlayEntry::modal(
                MODAL_KEY,
                Rect::new(100.0, 100.0, 320.0, 200.0),
                ScopeId::from_raw(MODAL_KEY),
            ),
            &mut focus,
        );
        manager.open_declared_with_escape(
            OverlayEntry::modal(
                STRONG_MODAL_KEY,
                Rect::new(140.0, 120.0, 240.0, 160.0),
                ScopeId::from_raw(STRONG_MODAL_KEY),
            ),
            false,
            &mut focus,
        );
        assert!(manager.is_modal_active());
        assert_eq!(
            manager.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::SwallowedByStrongModal(STRONG_MODAL_KEY)
        );
        assert!(manager.stack().contains(MODAL_KEY));
        assert!(manager.stack().contains(STRONG_MODAL_KEY));
    }

    #[test]
    fn dismiss_outside_targets_respects_occlusion_and_batch_mode() {
        const A_OWNER: u64 = 9001;
        const A_OVERLAY: u64 = 9002;
        const B_OWNER: u64 = 9003;
        const B_OVERLAY: u64 = 9004;
        const C_OWNER: u64 = 9005;
        const C_OVERLAY: u64 = 9006;

        let mut manager = OverlayManager::new();
        manager.register_layer_overlay(A_OVERLAY, OverlayLayerKind::Popup);
        manager.register_layer_overlay(B_OVERLAY, OverlayLayerKind::Popup);
        manager.register_layer_overlay(C_OVERLAY, OverlayLayerKind::Popup);

        let a_keys = [A_OVERLAY];
        let b_keys = [B_OVERLAY];
        let c_keys = [C_OVERLAY];
        let a_rects = [Rect::new(10.0, 10.0, 100.0, 40.0)];
        let b_rects = [Rect::new(200.0, 10.0, 100.0, 40.0)];
        let c_rects = [Rect::new(400.0, 10.0, 100.0, 40.0)];

        let targets = [
            ManagedPopupDismissTarget {
                owner_key: A_OWNER,
                own_overlay_keys: &a_keys,
                hit_rects: &a_rects,
                occluded: false,
            },
            ManagedPopupDismissTarget {
                owner_key: B_OWNER,
                own_overlay_keys: &b_keys,
                hit_rects: &b_rects,
                occluded: false,
            },
            ManagedPopupDismissTarget {
                owner_key: C_OWNER,
                own_overlay_keys: &c_keys,
                hit_rects: &c_rects,
                occluded: true,
            },
        ];

        // all_or_nothing 模式下被更高 Z 模态遮挡的 C 不参与轻退，避免吞没上层模态交互。
        let occluded_only =
            manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets[2..], true);
        assert!(!occluded_only.any_hit);
        assert!(occluded_only.dismissed_owners.is_empty());
        assert!(manager.stack().contains(C_OVERLAY));

        // all_or_nothing 命中 A 时整体保留，不注销任何条目。
        let keep_all = manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets, true);
        assert!(keep_all.any_hit);
        assert!(keep_all.dismissed_owners.is_empty());
        assert!(manager.stack().contains(A_OVERLAY));
        assert!(manager.stack().contains(B_OVERLAY));
        assert!(manager.stack().contains(C_OVERLAY));

        // 逐条目模式命中 A 时：保留 A，轻退并注销未命中的 B 与被更高 Z 档位浮层遮挡的 C（ADR-0150）。
        let partial = manager.dismiss_outside_targets(Vec2::new(20.0, 20.0), &targets, false);
        assert!(partial.any_hit);
        assert_eq!(partial.dismissed_owners, vec![B_OWNER, C_OWNER]);
        assert_eq!(partial.dismissed_overlay_keys, vec![B_OVERLAY, C_OVERLAY]);
        assert!(manager.stack().contains(A_OVERLAY));
        assert!(!manager.stack().contains(B_OVERLAY));
        assert!(!manager.stack().contains(C_OVERLAY));
    }

    #[test]
    fn blur_on_dismiss_blurs_child_without_return_target_and_tracks_unmounted_prune() {
        const POPOVER: u64 = 9001;
        const CHILD_INPUT: u64 = 9002;
        const ANCHOR: u64 = 9003;

        let mut tree = FocusTree::default();
        let scope = ScopeId::from_raw(POPOVER);
        tree.begin_scope(FocusScope::new(scope));
        tree.push_node(FocusNode::new(FocusId::new(CHILD_INPUT)).with_tab_index(0));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let mut manager = OverlayManager::new();

        // 打开浮层前无焦点，打开后聚焦浮层内子输入。
        let entry = unbound_widgets::overlay::OverlayEntry::popover(
            POPOVER,
            unbound_widgets::overlay::OverlayAnchor::Mounted(
                unbound_widgets::overlay::MountedKey::from_raw(ANCHOR),
            ),
            Rect::new(20.0, 20.0, 200.0, 120.0),
        );
        manager.open(entry, &mut focus);
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(CHILD_INPUT), FocusCause::Pointer);
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));

        // 未挂载锚点裁剪时应递增诊断计数并自动释放浮层内子输入焦点。
        let pruned = manager.prune_anchors(|_| false, &mut focus, &tree);
        assert_eq!(pruned, vec![POPOVER]);
        assert_eq!(manager.unmounted_anchor_prune_count(), 1);
        assert_eq!(focus.focused(), None);
    }

    #[test]
    fn blur_on_dismiss_false_skips_focus_blur_and_restoration_on_close() {
        const POPOVER: u64 = 9101;
        const CHILD_INPUT: u64 = 9102;
        const TRIGGER: u64 = 9103;

        let mut tree = FocusTree::default();
        tree.push_node(FocusNode::new(FocusId::new(TRIGGER)).with_tab_index(0));
        let scope = ScopeId::from_raw(POPOVER);
        tree.begin_scope(FocusScope::new(scope));
        tree.push_node(FocusNode::new(FocusId::new(CHILD_INPUT)).with_tab_index(0));
        tree.end_scope();

        let mut focus = FocusManager::new(FocusConfig::default());
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(TRIGGER), FocusCause::Pointer);
        let mut manager = OverlayManager::new();

        let entry = unbound_widgets::overlay::OverlayEntry::popover(
            POPOVER,
            unbound_widgets::overlay::OverlayAnchor::Mounted(
                unbound_widgets::overlay::MountedKey::from_raw(TRIGGER),
            ),
            Rect::new(20.0, 20.0, 200.0, 120.0),
        )
        .with_blur_on_dismiss(false);
        manager.open(entry, &mut focus);
        let _ = focus.request_focus_in_tree(&tree, FocusId::new(CHILD_INPUT), FocusCause::Pointer);
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));

        // 关闭 blur_on_dismiss == false 的浮层时不强行覆盖当前焦点。
        assert!(manager.close(POPOVER, &mut focus, &tree));
        assert_eq!(focus.focused(), Some(FocusId::new(CHILD_INPUT)));
    }

    #[test]
    fn hover_preview_suppression_modal_barrier_and_dismissed_gesture_contracts() {
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();
        let mut manager = OverlayManager::new();

        assert!(!manager.should_suppress_hover_preview());
        assert_eq!(manager.top_modal_barrier_z(|_, _| 42_000), None);

        // 非阻断浮层（HoverPreview / Toast / Tooltip）不触发悬停预览抑制。
        let hp = unbound_widgets::overlay::OverlayEntry::hover_preview(
            1001,
            900,
            Rect::new(0.0, 0.0, 120.0, 80.0),
        );
        manager.open(hp, &mut focus);
        assert!(!manager.should_suppress_hover_preview());

        // Menu / Popover / Modal 任一打开均立即抑制悬停预览。
        let menu = unbound_widgets::overlay::OverlayEntry::menu(
            1002,
            901,
            Rect::new(10.0, 10.0, 160.0, 120.0),
        );
        manager.open(menu, &mut focus);
        assert!(manager.should_suppress_hover_preview());
        assert!(manager.close(1002, &mut focus, &tree));
        assert!(!manager.should_suppress_hover_preview());

        // top_modal_barrier_z 按传入有效深度求解最高活跃模态。
        let modal_a = unbound_widgets::overlay::OverlayEntry::modal(
            2001,
            Rect::new(50.0, 50.0, 300.0, 200.0),
            ScopeId::new(FocusId::new(2001)),
        );
        let modal_b = unbound_widgets::overlay::OverlayEntry::modal(
            2002,
            Rect::new(60.0, 60.0, 300.0, 200.0),
            ScopeId::new(FocusId::new(2002)),
        );
        manager.open(modal_a, &mut focus);
        manager.open(modal_b, &mut focus);
        assert!(manager.should_suppress_hover_preview());
        let barrier = manager.top_modal_barrier_z(|entries, idx| {
            if entries[idx].node == 2002 {
                41_000
            } else {
                40_000
            }
        });
        assert_eq!(barrier, Some(unbound_abi::PackedZ(41_000)));

        // 同手势防重开令牌由 OverlayManager 托管记录、查询与清空。
        assert!(!manager.is_click_blocked_by_dismiss(901));
        manager.record_dismissed_gesture(901);
        assert!(manager.is_click_blocked_by_dismiss(901));
        manager.clear_dismissed_gesture();
        assert!(!manager.is_click_blocked_by_dismiss(901));
    }
}
