//! 子树级声明式记忆化缓存（`ViewBuilder::memo`）。
//!
//! 当某棵子树的逻辑世代号 `generation`、环境上下文指纹（[`MemoContextStamp`]）与
//! 交互状态指纹（[`MemoInteractionStamp`]）均未变化时，跳过用户 `build` 闭包，
//! 直接复用已对账的 `UiWorld` 节点并重放 `seen_keys`、`declared_children`、
//! `PendingWidget`、`WidgetStateStore` 保活键及可克隆侧表，将稳态重建开销降至 O(1) 边界检查。

#![forbid(unsafe_op_in_unsafe_fn)]

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{SemanticIntent, SemanticRegion};
use unbound_input::ScopeId;
use unbound_theme::ThemeKind;
use unbound_world::NodeId;

use crate::i18n::{LayoutDirection, Locale};
use crate::key_scope::KeyScope;
use crate::state_store::WidgetStateStore;
use crate::{PendingWidget, ViewContext};

/// 子树记忆化缓存统计指标（用于单元测试与 DevTools 诊断）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoStats {
    /// 累计缓存命中次数。
    pub hits: u64,
    /// 累计缓存未命中次数（包含因非纯副作用回退而触发的重建）。
    pub misses: u64,
    /// 累计因非纯副作用或重复键冲突而放弃缓存的次数。
    pub bails: u64,
    /// 累计帧末因未再被访问而淘汰的条目数。
    pub evictions: u64,
    /// 最近一帧内的命中次数。
    pub hits_last_frame: u32,
    /// 最近一帧内的未命中次数。
    pub misses_last_frame: u32,
    /// 最近一帧内的回退次数。
    pub bails_last_frame: u32,
    /// 当前驻留在缓存中的条目总数。
    pub cached_entries: usize,
}

/// 影响子树构建结果的环境上下文指纹。
///
/// 任一字段变化都会令既有缓存条目失效并触发子树重建；`ViewContext::force` 单独在命中前拦截，
/// 不参与静态相等比对，以免首帧 `force = true` 写入的条目在次帧 `force = false` 误判失配。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MemoContextStamp {
    /// 当前父布局节点。
    pub parent: NodeId,
    /// 当前布局嵌套深度。
    pub depth: u16,
    /// 当前绘制基准 Z 偏移。
    pub z_base: u16,
    /// 当前分层键作用域。
    pub key_scope: KeyScope,
    /// 是否处于工具提示浮层作用域。
    pub in_tooltip_overlay: bool,
    /// 当前激活主题。
    pub theme: ThemeKind,
    /// 主题过渡剩余时长位模式（`f32::to_bits`）。
    pub theme_transition_remaining_bits: u32,
    /// 当前激活语言区域。
    pub locale: Locale,
    /// 当前阅读布局方向（LTR / RTL）。
    pub direction: LayoutDirection,
    /// 当前生效日期时间格式指纹（ADR-0130，设置或系统 `"intl"` 热刷新时自动触发缓存失效）。
    pub date_time_format_fingerprint: u64,
    /// 当前有效缩放因子位模式（`f32::to_bits`）。
    pub effective_scale_bits: u32,
    /// 当前全局字体缩放因子位模式（`f32::to_bits`）。
    pub font_scale_bits: u32,
    /// 窗口是否处于激活聚焦状态。
    pub window_focused: bool,
    /// 窗口是否处于最大化状态。
    pub window_maximized: bool,
    /// 窗口是否处于系统真全屏状态。
    pub window_fullscreen: bool,
    /// 系统原生后景材质是否激活。
    pub backdrop_active: bool,
    /// 全局拖拽状态单调递增世代号（起拖、载荷更新、探盘回填、悬停变化、结束与取消均自动失效缓存）。
    pub drag_generation: u64,
}

impl MemoContextStamp {
    /// 从当前构建器位置与 [`ViewContext`] 采样环境指纹。
    #[must_use]
    pub fn capture(
        parent: NodeId,
        depth: u16,
        z_base: u16,
        key_scope: KeyScope,
        in_tooltip_overlay: bool,
        ctx: &ViewContext,
    ) -> Self {
        Self {
            parent,
            depth,
            z_base,
            key_scope,
            in_tooltip_overlay,
            theme: ctx.theme,
            theme_transition_remaining_bits: ctx.theme_transition_remaining_secs.to_bits(),
            locale: ctx.locale,
            direction: ctx.direction,
            date_time_format_fingerprint: ctx.date_time_format_fingerprint,
            effective_scale_bits: ctx.effective_scale.to_bits(),
            font_scale_bits: ctx.font_scale.to_bits(),
            window_focused: ctx.window_focused,
            window_maximized: ctx.window_maximized,
            window_fullscreen: ctx.window_fullscreen,
            backdrop_active: ctx.backdrop_active,
            drag_generation: ctx.drag_generation,
        }
    }
}

/// 子树记忆化的交互状态指纹。
///
/// 通过 O(1) 哈希成员查询判断当前悬停、按下、焦点或托管工具提示锚点是否落入子树键集。
/// 只要录制时或当前帧存在任意活跃交互命中该子树，即按缓存未命中处理以确保自定义闭包中
/// 基于 `is_hovered` / `is_focused` 的分支 100% 实时准确；其余未交互子树保持 O(1) 命中。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoInteractionStamp {
    /// 命中子树内的当前悬停节点键（含同层祖先悬停冒泡）。
    pub hovered: Option<u64>,
    /// 命中子树内的当前按下节点键。
    pub pressed: Option<u64>,
    /// 命中子树内的当前焦点节点键。
    pub focused: Option<u64>,
    /// 命中子树内焦点时的焦点环可见状态。
    pub focus_visible: bool,
    /// 命中子树内的当前激活托管工具提示锚点键。
    pub active_tooltip_anchor: Option<u64>,
}

impl MemoInteractionStamp {
    /// 以 O(1) 查询当前交互键是否落入 `subtree_key_set`。
    #[must_use]
    pub fn capture(
        ctx: &ViewContext,
        active_managed_tooltip_anchor: Option<u64>,
        subtree_key_set: &FxHashSet<u64>,
    ) -> Self {
        let hovered = ctx
            .hovered
            .filter(|k| subtree_key_set.contains(k))
            .or_else(|| {
                ctx.hovered_ancestors()
                    .iter()
                    .copied()
                    .find(|k| subtree_key_set.contains(k))
            });
        let pressed = ctx
            .pressed
            .filter(|k| subtree_key_set.contains(k))
            .or_else(|| {
                ctx.pressed_ancestors()
                    .iter()
                    .copied()
                    .find(|k| subtree_key_set.contains(k))
            });
        let focused = ctx.focused.filter(|k| subtree_key_set.contains(k));
        let focus_visible = focused.is_some() && ctx.focus_visible;
        let active_tooltip_anchor =
            active_managed_tooltip_anchor.filter(|k| subtree_key_set.contains(k));
        Self {
            hovered,
            pressed,
            focused,
            focus_visible,
            active_tooltip_anchor,
        }
    }

    /// 该交互指纹是否包含任意活跃交互目标。
    #[must_use]
    pub const fn has_active_interaction(&self) -> bool {
        self.hovered.is_some()
            || self.pressed.is_some()
            || self.focused.is_some()
            || self.active_tooltip_anchor.is_some()
    }
}

/// 单个 `ViewBuilder::memo` 边界对应的缓存快照。
#[derive(Clone, Debug)]
pub struct MemoEntry {
    /// 调用方传入的逻辑世代号。
    pub generation: u64,
    /// 录制时的环境上下文指纹。
    pub context_stamp: MemoContextStamp,
    /// 录制时的交互状态指纹。
    pub interaction_stamp: MemoInteractionStamp,
    /// 该条目是否可安全复用（若检测到非纯副作用则为 `false`）。
    pub cacheable: bool,
    /// 本记忆化块直接挂接到 `parent` 下的根级子节点列表（用于 ADR-0066 `declared_children` 重放）。
    pub root_nodes: Vec<NodeId>,
    /// 本记忆化子树内所有有效节点键（用于 `seen_keys` 回填以防消失节点回收误删）。
    pub subtree_keys: Vec<u64>,
    /// 与 `subtree_keys` 等价的哈希集合（用于 O(1) 交互归属判定）。
    pub subtree_key_set: FxHashSet<u64>,
    /// 录制期间产出的 `PendingWidget` 切片。
    pub pending_widgets: Vec<PendingWidget>,
    /// 录制期间在 [`WidgetStateStore`] 中触及的状态键（命中时调用 `retain_key` 保活）。
    pub retained_state_keys: Vec<u64>,
    /// 录制期间声明的语义标注意图增量。
    pub semantic_intents: Vec<(u64, SemanticIntent)>,
    /// 录制期间上报的逻辑语义子区增量。
    pub semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
    /// 录制期间绑定的局部快捷键上下文增量。
    pub scope_shortcut_contexts: Vec<(ScopeId, String)>,
    /// 录制期间登记的托管工具提示锚点增量。
    pub managed_tooltip_anchors: Vec<(u64, u64)>,
    /// 录制期间登记的标题栏插槽护盾键增量。
    pub title_bar_slot_shields: Vec<u64>,
    /// 嵌套在本记忆化块内部的直接或间接子 `memo` 键（外层命中时同步刷新其存活帧号）。
    pub child_memo_keys: Vec<u64>,
    /// 最近一次被访问（命中或重建）的帧序号，用于帧末淘汰。
    pub last_seen_frame: u64,
}

/// 记忆化捕获栈帧：记录当前激活的 `memo` 键与确定性匿名节点序号。
#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoStackFrame {
    /// 当前作用域生效的记忆化键。
    pub memo_key: u64,
    /// 用于将 `key == 0` 临时节点提升为确定性持久键的局部递增序号。
    pub local_seq: u64,
}

/// 嵌套捕获共享的增量日志缓冲（仅在 `memo_depth > 0` 时写入，归零后清空并保留容量）。
#[derive(Default, Debug)]
struct MemoCaptureLog {
    seen_keys: Vec<u64>,
    child_memo_keys: Vec<u64>,
    semantic_intents: Vec<(u64, SemanticIntent)>,
    scope_shortcut_contexts: Vec<(ScopeId, String)>,
    managed_tooltip_anchors: Vec<(u64, u64)>,
    title_bar_slot_shields: Vec<u64>,
}

impl MemoCaptureLog {
    fn clear(&mut self) {
        self.seen_keys.clear();
        self.child_memo_keys.clear();
        self.semantic_intents.clear();
        self.scope_shortcut_contexts.clear();
        self.managed_tooltip_anchors.clear();
        self.title_bar_slot_shields.clear();
    }

    fn truncate(&mut self, mark: MemoCaptureMark) {
        self.seen_keys.truncate(mark.seen_keys_len);
        self.child_memo_keys.truncate(mark.child_memo_keys_len);
        self.semantic_intents.truncate(mark.semantic_intents_len);
        self.scope_shortcut_contexts
            .truncate(mark.scope_shortcut_contexts_len);
        self.managed_tooltip_anchors
            .truncate(mark.managed_tooltip_anchors_len);
        self.title_bar_slot_shields
            .truncate(mark.title_bar_slot_shields_len);
    }
}

/// 单次 `memo` 捕获开始时的增量日志偏移快照。
#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoCaptureMark {
    seen_keys_len: usize,
    child_memo_keys_len: usize,
    semantic_intents_len: usize,
    scope_shortcut_contexts_len: usize,
    managed_tooltip_anchors_len: usize,
    title_bar_slot_shields_len: usize,
}

/// 供 `ViewBuilder::with_error_boundary` 在 panic 回滚时恢复捕获栈的快照。
#[derive(Copy, Clone, Debug)]
pub(crate) struct MemoUnwindState {
    stack_len: usize,
    capture_mark: MemoCaptureMark,
}

/// 命中重放所需的运行时可变引用打包结构（避免过长参数列表与借用冲突）。
pub(crate) struct MemoReplayTargets<'a> {
    pub parent: NodeId,
    pub seen_keys: &'a mut FxHashSet<u64>,
    pub declared_children: &'a mut FxHashMap<NodeId, Vec<NodeId>>,
    pub pending: &'a mut Vec<PendingWidget>,
    pub widget_state: &'a mut WidgetStateStore,
    pub semantic_intents: &'a mut FxHashMap<u64, SemanticIntent>,
    pub semantic_regions: &'a mut Vec<(Option<NodeId>, SemanticRegion)>,
    pub scope_shortcut_contexts: &'a mut FxHashMap<ScopeId, String>,
    pub managed_tooltip_anchors: &'a mut FxHashMap<u64, u64>,
    pub title_bar_slot_shields: &'a mut FxHashSet<u64>,
}

/// 完成一次纯净 `memo` 捕获时提交的元数据与载荷。
pub(crate) struct MemoCaptureCommit {
    pub effective_memo_key: u64,
    pub generation: u64,
    pub context_stamp: MemoContextStamp,
    pub root_nodes: Vec<NodeId>,
    pub pending_widgets: Vec<PendingWidget>,
    pub retained_state_keys: Vec<u64>,
    pub semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
}

/// 运行时持有的子树记忆化缓存表。
#[derive(Default, Debug)]
pub struct ViewMemoCache {
    entries: FxHashMap<u64, MemoEntry>,
    seen_this_pass: FxHashSet<u64>,
    stack: Vec<MemoStackFrame>,
    capture: MemoCaptureLog,
    current_frame: u64,
    stats: MemoStats,
}

impl ViewMemoCache {
    /// 创建空的记忆化缓存。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前缓存统计快照（包含实时 `cached_entries`）。
    #[must_use]
    pub fn stats(&self) -> MemoStats {
        let mut snapshot = self.stats;
        snapshot.cached_entries = self.entries.len();
        snapshot
    }

    /// 当前缓存中的条目数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 缓存是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 清空全部缓存条目与帧内临时状态（保留累计统计计数）。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.seen_this_pass.clear();
        self.stack.clear();
        self.capture.clear();
    }

    /// 开始新一帧的记忆化统计周期。
    pub(crate) fn begin_frame(&mut self, frame_index: u64) {
        self.current_frame = frame_index;
        self.stats.hits_last_frame = 0;
        self.stats.misses_last_frame = 0;
        self.stats.bails_last_frame = 0;
    }

    /// 开始单次收敛趟的视图构建（清空本趟已见键与捕获栈）。
    pub(crate) fn begin_pass(&mut self) {
        self.seen_this_pass.clear();
        self.stack.clear();
        self.capture.clear();
    }

    /// 当前是否处于至少一层 `memo` 捕获作用域内（`memo_depth > 0`）。
    #[must_use]
    #[inline]
    pub(crate) fn is_capturing(&self) -> bool {
        !self.stack.is_empty()
    }

    /// 访问栈顶捕获帧，用于为 `key == 0` 节点派生确定性局部键。
    #[inline]
    pub(crate) fn top_frame_mut(&mut self) -> Option<&mut MemoStackFrame> {
        self.stack.last_mut()
    }

    /// 同一构建趟内该 `memo` 键是否已被访问过。
    #[must_use]
    #[inline]
    pub(crate) fn seen_in_pass(&self, effective_memo_key: u64) -> bool {
        self.seen_this_pass.contains(&effective_memo_key)
    }

    /// 按键只读查询既有缓存条目。
    #[must_use]
    #[inline]
    pub(crate) fn get(&self, effective_memo_key: u64) -> Option<&MemoEntry> {
        self.entries.get(&effective_memo_key)
    }

    /// 记录捕获期间对账出的有效节点键（仅在 `memo_depth > 0` 时生效）。
    #[inline]
    pub(crate) fn record_seen_key(&mut self, key: u64) {
        if !self.stack.is_empty() {
            self.capture.seen_keys.push(key);
        }
    }

    /// 记录捕获期间声明的语义意图（仅在 `memo_depth > 0` 时生效）。
    #[inline]
    pub(crate) fn record_semantic_intent(&mut self, key: u64, intent: &SemanticIntent) {
        if !self.stack.is_empty() {
            self.capture.semantic_intents.push((key, intent.clone()));
        }
    }

    /// 记录捕获期间绑定的快捷键上下文（仅在 `memo_depth > 0` 时生效）。
    #[inline]
    pub(crate) fn record_scope_shortcut_context(&mut self, scope: ScopeId, context: &str) {
        if !self.stack.is_empty() {
            self.capture
                .scope_shortcut_contexts
                .push((scope, context.to_owned()));
        }
    }

    /// 记录捕获期间登记的托管工具提示锚点（仅在 `memo_depth > 0` 时生效）。
    #[inline]
    pub(crate) fn record_managed_tooltip_anchor(&mut self, anchor: u64, delay_ms: u64) {
        if !self.stack.is_empty() {
            self.capture
                .managed_tooltip_anchors
                .push((anchor, delay_ms));
        }
    }

    /// 记录捕获期间登记的标题栏插槽护盾键（仅在 `memo_depth > 0` 时生效）。
    #[inline]
    pub(crate) fn record_title_bar_slot_shield(&mut self, key: u64) {
        if !self.stack.is_empty() {
            self.capture.title_bar_slot_shields.push(key);
        }
    }

    /// 捕获当前展开栈状态，供 `with_error_boundary` 在 panic 回滚时恢复。
    #[must_use]
    pub(crate) fn capture_unwind_state(&self) -> MemoUnwindState {
        MemoUnwindState {
            stack_len: self.stack.len(),
            capture_mark: self.current_capture_mark(),
        }
    }

    /// 恢复 `with_error_boundary` 捕获的栈与日志状态。
    pub(crate) fn restore_unwind_state(&mut self, state: MemoUnwindState) {
        self.stack.truncate(state.stack_len);
        if self.stack.is_empty() {
            self.capture.clear();
        } else {
            self.capture.truncate(state.capture_mark);
        }
    }

    /// 压入新的 `memo` 捕获帧并返回当前增量日志起点。
    pub(crate) fn begin_capture(&mut self, effective_memo_key: u64) -> MemoCaptureMark {
        let mark = self.current_capture_mark();
        self.stack.push(MemoStackFrame {
            memo_key: effective_memo_key,
            local_seq: 0,
        });
        mark
    }

    /// 命中缓存后执行全量重放、统计计数与外层嵌套捕获传播。
    pub(crate) fn replay_hit(
        &mut self,
        effective_memo_key: u64,
        targets: &mut MemoReplayTargets<'_>,
    ) -> bool {
        let child_keys = {
            let Some(entry) = self.entries.get_mut(&effective_memo_key) else {
                return false;
            };
            entry.last_seen_frame = self.current_frame;
            self.seen_this_pass.insert(effective_memo_key);

            targets.seen_keys.extend(entry.subtree_keys.iter().copied());
            targets
                .declared_children
                .entry(targets.parent)
                .or_default()
                .extend(entry.root_nodes.iter().copied());
            targets
                .pending
                .extend(entry.pending_widgets.iter().cloned());
            for &state_key in &entry.retained_state_keys {
                targets.widget_state.retain_key(state_key);
            }
            for (k, intent) in &entry.semantic_intents {
                targets.semantic_intents.insert(*k, intent.clone());
            }
            targets
                .semantic_regions
                .extend(entry.semantic_regions.iter().cloned());
            for (scope, ctx_name) in &entry.scope_shortcut_contexts {
                targets
                    .scope_shortcut_contexts
                    .insert(*scope, ctx_name.clone());
            }
            for &(anchor, delay_ms) in &entry.managed_tooltip_anchors {
                targets.managed_tooltip_anchors.insert(anchor, delay_ms);
            }
            targets
                .title_bar_slot_shields
                .extend(entry.title_bar_slot_shields.iter().copied());

            if !self.stack.is_empty() {
                self.capture
                    .seen_keys
                    .extend(entry.subtree_keys.iter().copied());
                self.capture.child_memo_keys.push(effective_memo_key);
                self.capture
                    .child_memo_keys
                    .extend(entry.child_memo_keys.iter().copied());
                self.capture
                    .semantic_intents
                    .extend(entry.semantic_intents.iter().cloned());
                self.capture
                    .scope_shortcut_contexts
                    .extend(entry.scope_shortcut_contexts.iter().cloned());
                self.capture
                    .managed_tooltip_anchors
                    .extend(entry.managed_tooltip_anchors.iter().copied());
                self.capture
                    .title_bar_slot_shields
                    .extend(entry.title_bar_slot_shields.iter().copied());
            }

            if entry.child_memo_keys.is_empty() {
                Vec::new()
            } else {
                entry.child_memo_keys.clone()
            }
        };

        for child_key in child_keys {
            if let Some(child_entry) = self.entries.get_mut(&child_key) {
                child_entry.last_seen_frame = self.current_frame;
            }
        }

        self.stats.hits = self.stats.hits.saturating_add(1);
        self.stats.hits_last_frame = self.stats.hits_last_frame.saturating_add(1);
        true
    }

    /// 结束一次纯净捕获，写入新的 [`MemoEntry`] 并更新统计。
    pub(crate) fn finish_capture(
        &mut self,
        mark: MemoCaptureMark,
        commit: MemoCaptureCommit,
        ctx: &ViewContext,
        active_managed_tooltip_anchor: Option<u64>,
    ) {
        let _ = self.stack.pop();
        self.seen_this_pass.insert(commit.effective_memo_key);

        let mut subtree_keys = Vec::new();
        let mut subtree_key_set = FxHashSet::default();
        if mark.seen_keys_len < self.capture.seen_keys.len() {
            for &key in &self.capture.seen_keys[mark.seen_keys_len..] {
                if subtree_key_set.insert(key) {
                    subtree_keys.push(key);
                }
            }
        }

        let mut child_memo_keys = Vec::new();
        if mark.child_memo_keys_len < self.capture.child_memo_keys.len() {
            child_memo_keys
                .extend_from_slice(&self.capture.child_memo_keys[mark.child_memo_keys_len..]);
            child_memo_keys.sort_unstable();
            child_memo_keys.dedup();
        }

        let semantic_intents = if mark.semantic_intents_len < self.capture.semantic_intents.len() {
            self.capture.semantic_intents[mark.semantic_intents_len..].to_vec()
        } else {
            Vec::new()
        };

        let scope_shortcut_contexts =
            if mark.scope_shortcut_contexts_len < self.capture.scope_shortcut_contexts.len() {
                self.capture.scope_shortcut_contexts[mark.scope_shortcut_contexts_len..].to_vec()
            } else {
                Vec::new()
            };

        let managed_tooltip_anchors =
            if mark.managed_tooltip_anchors_len < self.capture.managed_tooltip_anchors.len() {
                self.capture.managed_tooltip_anchors[mark.managed_tooltip_anchors_len..].to_vec()
            } else {
                Vec::new()
            };

        let title_bar_slot_shields =
            if mark.title_bar_slot_shields_len < self.capture.title_bar_slot_shields.len() {
                let mut shields =
                    self.capture.title_bar_slot_shields[mark.title_bar_slot_shields_len..].to_vec();
                shields.sort_unstable();
                shields.dedup();
                shields
            } else {
                Vec::new()
            };

        let interaction_stamp =
            MemoInteractionStamp::capture(ctx, active_managed_tooltip_anchor, &subtree_key_set);

        let entry = MemoEntry {
            generation: commit.generation,
            context_stamp: commit.context_stamp,
            interaction_stamp,
            cacheable: true,
            root_nodes: commit.root_nodes,
            subtree_keys,
            subtree_key_set,
            pending_widgets: commit.pending_widgets,
            retained_state_keys: commit.retained_state_keys,
            semantic_intents,
            semantic_regions: commit.semantic_regions,
            scope_shortcut_contexts,
            managed_tooltip_anchors,
            title_bar_slot_shields,
            child_memo_keys,
            last_seen_frame: self.current_frame,
        };
        self.entries.insert(commit.effective_memo_key, entry);

        if self.stack.is_empty() {
            self.capture.clear();
        } else {
            self.capture.child_memo_keys.push(commit.effective_memo_key);
        }

        self.stats.misses = self.stats.misses.saturating_add(1);
        self.stats.misses_last_frame = self.stats.misses_last_frame.saturating_add(1);
    }

    /// 结束一次因非纯副作用或键冲突而放弃缓存的捕获。
    pub(crate) fn finish_bail(&mut self, effective_memo_key: u64, remove_existing_entry: bool) {
        let _ = self.stack.pop();
        if remove_existing_entry {
            self.entries.remove(&effective_memo_key);
            self.seen_this_pass.insert(effective_memo_key);
        }
        if self.stack.is_empty() {
            self.capture.clear();
        }
        self.stats.misses = self.stats.misses.saturating_add(1);
        self.stats.misses_last_frame = self.stats.misses_last_frame.saturating_add(1);
        self.stats.bails = self.stats.bails.saturating_add(1);
        self.stats.bails_last_frame = self.stats.bails_last_frame.saturating_add(1);
    }

    /// 帧末淘汰本帧未被访问到的过期缓存条目，返回淘汰数量。
    pub fn evict_unseen(&mut self, current_frame: u64) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, entry| entry.last_seen_frame == current_frame);
        let evicted = before.saturating_sub(self.entries.len());
        self.stats.evictions = self.stats.evictions.saturating_add(evicted as u64);
        evicted
    }

    fn current_capture_mark(&self) -> MemoCaptureMark {
        MemoCaptureMark {
            seen_keys_len: self.capture.seen_keys.len(),
            child_memo_keys_len: self.capture.child_memo_keys.len(),
            semantic_intents_len: self.capture.semantic_intents.len(),
            scope_shortcut_contexts_len: self.capture.scope_shortcut_contexts.len(),
            managed_tooltip_anchors_len: self.capture.managed_tooltip_anchors.len(),
            title_bar_slot_shields_len: self.capture.title_bar_slot_shields.len(),
        }
    }
}
