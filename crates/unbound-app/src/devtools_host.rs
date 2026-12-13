//! 内置 UI DevTools 宿主集成（[`AppRuntime`] 的 DevTools / Inspector 面板与独立窗口路由）。
//!
//! 将停靠/独立 DevTools 面板的生命周期、视口切分、热区命中、指针/滚轮/键盘/文本输入拦截、
//! 右键上下文菜单动作、独立窗口帧发射与按键转译收敛为独立子模块，减轻 `lib.rs` 体积并支持
//! 纯 CPU 单元测试覆盖。

use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{CursorKind, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_widgets::ControlState;

use crate::performance::TelemetryConsumer;
use rustc_hash::FxHashSet;
use unbound_input::FocusId;

use crate::{
    A11yAction, A11yActions, AppKey, AppRuntime, Application, DevToolsUndockedFrame, DirtyFlags,
    FocusCause, Inspector, Modifiers, ROOT, Role,
};

/// DevTools 面板焦点作用域与 4 个搜索/过滤输入框的稳定焦点标识。
pub(crate) const DEVTOOLS_FOCUS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0001);
pub(crate) const DEVTOOLS_PANEL_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0001);
pub(crate) const DEVTOOLS_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0002);
pub(crate) const DEVTOOLS_STYLE_FILTER_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0003);
pub(crate) const DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0004);
pub(crate) const DEVTOOLS_VRAM_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0005);

/// 将 DevTools 面板焦点作用域及其 4 个文本输入子节点写入指定 [`unbound_input::FocusTree`]。
pub(crate) fn populate_devtools_focus_tree(tree: &mut unbound_input::FocusTree) {
    tree.begin_scope(
        unbound_input::FocusScope::new(DEVTOOLS_FOCUS_SCOPE_ID)
            .with_self_focusable(true)
            .with_landmark(true),
    );
    for id in [
        DEVTOOLS_SEARCH_FOCUS_ID,
        DEVTOOLS_STYLE_FILTER_FOCUS_ID,
        DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID,
        DEVTOOLS_VRAM_SEARCH_FOCUS_ID,
    ] {
        tree.push_node(
            unbound_input::FocusNode::new(id)
                .with_text_input(unbound_input::TextInputMode::active(true)),
        );
    }
    tree.end_scope();
}

impl<A: Application> AppRuntime<A> {
    /// 停靠模式下将 DevTools 面板作为宿主窗 `FocusScope` 注册进 `SceneCollector::focus_tree()`。
    pub(crate) fn register_docked_devtools_focus_scope(&mut self) {
        if self.inspector.enabled() && self.inspector.devtools().dock.is_docked() {
            populate_devtools_focus_tree(self.collector.focus_tree_mut());
            self.sync_devtools_focus_mirrors();
        }
    }

    /// 独立 DevTools 窗口当前是否允许启用平台 IME。
    #[must_use]
    pub fn is_devtools_undocked_ime_allowed(&self) -> bool {
        self.devtools_undocked_focus.window_active()
            && self
                .devtools_undocked_focus
                .is_ime_allowed(&self.devtools_undocked_focus_tree)
    }

    /// 同步独立 DevTools 窗口的激活态（保留逻辑焦点，绝不 `blur()`）。
    pub fn set_devtools_undocked_window_focused(&mut self, focused: bool) {
        let _ = self.devtools_undocked_focus.set_window_active(focused);
        if !focused {
            self.devtools_undocked_modifiers = Modifiers::default();
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 返回当前 DevTools（停靠或独立窗）在 `FocusManager` 中登记的聚焦节点。
    #[must_use]
    pub(crate) fn devtools_focus_target(&self) -> Option<unbound_input::FocusId> {
        if !self.inspector.enabled() {
            return None;
        }
        let focused = if self.inspector.devtools().dock.is_docked() {
            self.focus.focused()
        } else {
            self.devtools_undocked_focus.focused()
        };
        focused.filter(|id| {
            matches!(
                *id,
                DEVTOOLS_PANEL_FOCUS_ID
                    | DEVTOOLS_SEARCH_FOCUS_ID
                    | DEVTOOLS_STYLE_FILTER_FOCUS_ID
                    | DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
                    | DEVTOOLS_VRAM_SEARCH_FOCUS_ID
            )
        })
    }

    /// 判断 DevTools 面板或任一子输入框当前是否持有焦点。
    #[must_use]
    pub(crate) fn devtools_panel_has_focus(&self) -> bool {
        self.devtools_focus_target().is_some()
    }

    /// 判断 DevTools 的任一搜索/过滤文本框当前是否聚焦。
    #[must_use]
    pub(crate) fn is_devtools_text_input_focused(&self) -> bool {
        matches!(
            self.devtools_focus_target(),
            Some(
                DEVTOOLS_SEARCH_FOCUS_ID
                    | DEVTOOLS_STYLE_FILTER_FOCUS_ID
                    | DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
                    | DEVTOOLS_VRAM_SEARCH_FOCUS_ID
            )
        )
    }

    /// 通过 `FocusManager` 统一更新 DevTools 焦点，并单向镜像到 `DevToolsState` 渲染字段。
    pub(crate) fn set_devtools_focus(
        &mut self,
        target: Option<unbound_input::FocusId>,
        cause: FocusCause,
    ) {
        let docked = self.inspector.devtools().dock.is_docked();
        if docked {
            match target {
                Some(id) => {
                    if self.collector.focus_tree().is_focusable(id) {
                        let _ = self.focus.request_focus_in_tree(
                            self.collector.focus_tree(),
                            id,
                            cause,
                        );
                    } else {
                        // 目标节点尚未写入当前帧 `FocusTree`（例如首次开启停靠面板）：
                        // 仅登记 `PendingFocus`，交由下一帧 `register_docked_devtools_focus_scope()` 后的
                        // `reconcile_focus_tree()` 统一兑现，避免在旧树上提前丢弃挂起焦点。
                        self.focus.request_focus(id, cause);
                    }
                }
                None => {
                    if self.devtools_panel_has_focus() {
                        let _ = self.focus.blur();
                    }
                }
            }
            self.sync_focus_context();
        } else {
            if self.devtools_undocked_focus_tree.node_count() == 0 {
                self.devtools_undocked_focus_tree.clear();
                populate_devtools_focus_tree(&mut self.devtools_undocked_focus_tree);
            }
            match target {
                Some(id) => {
                    let _ = self.devtools_undocked_focus.request_focus_in_tree(
                        &self.devtools_undocked_focus_tree,
                        id,
                        cause,
                    );
                }
                None => {
                    let _ = self.devtools_undocked_focus.blur();
                }
            }
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 将 `FocusManager` 中的单一焦点真相源单向同步至 `DevToolsState` 渲染字段（仅用于面板绘制）。
    pub(crate) fn sync_devtools_focus_mirrors(&mut self) {
        let target = self.devtools_focus_target();
        let dt = self.inspector.devtools_mut();
        dt.panel_has_focus = target.is_some();
        dt.search_focused = target == Some(DEVTOOLS_SEARCH_FOCUS_ID);
        dt.style_filter_focused = target == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID);
        dt.console_search_focused = target == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID);
        dt.vram.search_focused = target == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID);
    }
}

impl<A: Application> AppRuntime<A> {
    /// DevTools 检查器状态。
    #[must_use]
    pub const fn inspector(&self) -> &Inspector {
        &self.inspector
    }

    /// 可变访问检查器，供外壳侧接线使用（例如菜单项）。
    pub fn inspector_mut(&mut self) -> &mut Inspector {
        self.mark(DirtyFlags::PAINT);
        &mut self.inspector
    }

    /// 返回当前生效的 UI DevTools 内置策略。
    #[must_use]
    pub const fn devtools_policy(&self) -> unbound_devtools::DevToolsPolicy {
        self.devtools_policy
    }

    /// 设置 UI DevTools 内置策略；切为 [`unbound_devtools::DevToolsPolicy::Disabled`] 时自动关闭面板。
    pub fn set_devtools_policy(&mut self, policy: unbound_devtools::DevToolsPolicy) {
        self.devtools_policy = policy;
        self.ctx.devtools_policy = policy;
        if policy.is_disabled() && self.inspector.enabled() {
            self.inspector.set_enabled(false);
            self.ctx.devtools_open = false;
            self.sync_devtools_perf_consumer();
            self.sync_devtools_content_viewport();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
    }

    /// 按当前 DevTools 开关与顶层面板同步 `TelemetryConsumer::DevToolsPerf` 消费者与控制台订阅守卫。
    pub(super) fn sync_devtools_perf_consumer(&mut self) {
        let active = self.inspector.enabled()
            && self.inspector.devtools().active_panel
                == unbound_devtools::DevToolsPanel::Performance;
        self.performance
            .set_consumer_active(TelemetryConsumer::DevToolsPerf, active);
        self.sync_devtools_console_subscriber();
    }

    /// 同步 `ConsoleLogStore` 订阅守卫生命周期：DevTools 打开时持有守卫，关闭时立即释放恢复零唤醒。
    pub(crate) fn sync_devtools_console_subscriber(&mut self) {
        if self.inspector.enabled() {
            let store = crate::console_capture::ConsoleLogStore::global();
            if self.console_subscription.is_none() {
                self.console_subscription = Some(store.subscribe());
            }
            if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console {
                self.inspector.devtools_mut().console_last_seen_seq = store.latest_seq();
            }
        } else {
            self.console_subscription = None;
        }
    }

    /// 检查控制台日志仓库是否有新日志到达：
    /// - 停靠且 DevTools 开启时仅标记 `mark_devtools_paint()`（零宿主布局/重建，ADR-0080）；
    /// - 返回 `true` 表示有新日志（供独立 DevTools 窗口仅标脏自身，宿主零渲染）。
    pub fn poll_console_updates(&mut self) -> bool {
        if !self.inspector.enabled() {
            return false;
        }
        let store = crate::console_capture::ConsoleLogStore::global();
        let rev = store.revision();
        if rev == self.last_observed_console_revision {
            return false;
        }
        self.last_observed_console_revision = rev;
        if self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console {
            self.inspector.devtools_mut().console_last_seen_seq = store.latest_seq();
        }
        if self.inspector.devtools().dock != unbound_devtools::DevToolsDockSide::Undocked {
            let _ = self.mark_devtools_paint();
        }
        true
    }

    /// 切换检查器 / UI DevTools 面板；返回新状态。若当前策略为 `Disabled`，保持关闭。
    pub fn toggle_inspector(&mut self) -> bool {
        if self.devtools_policy.is_disabled() {
            if self.inspector.enabled() {
                self.inspector.set_enabled(false);
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            }
            self.ctx.devtools_open = false;
            return false;
        }
        let enabled = self.inspector.toggle();
        self.ctx.devtools_open = enabled;
        self.sync_devtools_perf_consumer();
        self.sync_devtools_content_viewport();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        enabled
    }

    /// 切换 UI DevTools 面板（[`Self::toggle_inspector`] 的语义别名）。
    pub fn toggle_devtools(&mut self) -> bool {
        self.toggle_inspector()
    }

    /// 切换 DevTools Pick Element 拾取模式；若 DevTools 未开启则先开启并进入拾取态。
    pub fn toggle_devtools_pick(&mut self) -> bool {
        if self.devtools_policy.is_disabled() {
            return false;
        }
        let was_open = self.inspector.enabled();
        if !was_open {
            self.inspector.set_enabled(true);
            self.inspector.devtools_mut().pick_mode = true;
        } else {
            let pick = &mut self.inspector.devtools_mut().pick_mode;
            *pick = !*pick;
        }
        self.ctx.devtools_open = self.inspector.enabled();
        if !was_open {
            self.sync_devtools_content_viewport();
            self.dirty |= DirtyFlags::LAYOUT;
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        self.inspector.devtools().pick_mode
    }

    /// 开启 UI DevTools 并立即检查逻辑坐标 `pos` 处的页面元素（展开祖先链并锁定选中）。
    ///
    /// 若当前策略为 [`unbound_devtools::DevToolsPolicy::Disabled`]，返回 `None` 且不开启面板。
    pub fn inspect_at(&mut self, pos: Vec2) -> Option<u64> {
        if self.devtools_policy.is_disabled() {
            return None;
        }
        let was_open = self.inspector.enabled();
        self.inspector.set_enabled(true);
        self.inspector.devtools_mut().active_panel = unbound_devtools::DevToolsPanel::Elements;
        self.ctx.devtools_open = true;
        self.sync_devtools_perf_consumer();
        let host_pos = self.to_host_pointer(pos);
        self.inspector
            .update(&self.world, self.router.regions(), host_pos);
        let picked = if self.exploded_view.is_active() {
            self.pick_exploded_inspector_node(pos, true).map(|(k, _)| k)
        } else {
            self.inspector
                .pick_page_node_key(&self.world, self.router.regions(), pos)
        };
        let viewport = self.full_viewport;
        if let Some(target_key) = picked {
            self.inspector.select_node_and_expand(target_key, viewport);
        } else {
            self.inspector.devtools_mut().pick_mode = false;
        }
        if !was_open {
            self.sync_devtools_content_viewport();
            self.dirty |= DirtyFlags::LAYOUT;
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        picked
    }

    /// 只读访问 UI DevTools 状态机。
    #[must_use]
    pub const fn devtools_state(&self) -> &unbound_devtools::DevToolsState {
        self.inspector.devtools()
    }

    /// 可变访问 UI DevTools 状态机。
    pub fn devtools_state_mut(&mut self) -> &mut unbound_devtools::DevToolsState {
        self.mark(DirtyFlags::PAINT);
        &mut *self.inspector.devtools_mut()
    }

    /// 导出当前 UI DevTools 的可持久化布局与诊断叠层快照。
    #[must_use]
    pub fn devtools_layout_snapshot(&self) -> unbound_devtools::DevToolsLayoutSnapshot {
        self.inspector.devtools().layout_snapshot()
    }

    /// 应用持久化 UI DevTools 布局与诊断叠层快照（在当前完整视口尺寸下安全钳制并触发重排）。
    pub fn apply_devtools_layout_snapshot(
        &mut self,
        snapshot: &unbound_devtools::DevToolsLayoutSnapshot,
    ) {
        let full_vp = self.full_viewport;
        self.inspector
            .devtools_mut()
            .apply_layout_snapshot(snapshot, full_vp);
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
        self.sync_devtools_content_viewport();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
    }

    /// 返回当前帧宿主应用的内容视口矩形（顶层视口切分结果）。
    #[must_use]
    pub fn devtools_content_viewport(&self) -> Rect {
        if self.inspector.is_open() && self.inspector.devtools().dock.is_docked() {
            self.inspector
                .devtools()
                .content_viewport(self.full_viewport)
        } else {
            Rect::new(0.0, 0.0, self.full_viewport.x, self.full_viewport.y)
        }
    }

    /// 将完整窗口逻辑指针坐标转换为宿主应用内容视口内的局部坐标（左侧停靠时减去面板宽度）。
    #[must_use]
    pub(super) fn to_host_pointer(&self, window_pos: Vec2) -> Vec2 {
        let origin = self.devtools_content_viewport().origin;
        window_pos - origin
    }

    /// 同步顶层视口切分结果至 `self.ctx.viewport`；若内容视口变化则返回 `true` 并标记重排。
    pub(super) fn sync_devtools_content_viewport(&mut self) -> bool {
        let content_vp = self.devtools_content_viewport();
        self.ctx.viewport = content_vp.size;
        let changed = (content_vp.origin - self.last_devtools_content_viewport.origin).length()
            > 0.01
            || (content_vp.size - self.last_devtools_content_viewport.size).length() > 0.01;
        if changed {
            self.last_devtools_content_viewport = content_vp;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        changed
    }

    /// 返回当前节点在叠加 DevTools 强制伪状态覆写后的有效 [`ControlState`]。
    #[must_use]
    pub fn effective_control_state(
        &self,
        key: u64,
        disabled: bool,
        selected: bool,
    ) -> ControlState {
        let forced = if self.inspector.enabled() {
            self.inspector.devtools().forced_state_for(key)
        } else {
            unbound_devtools::ForcedPseudoStates::default()
        };
        let eff_disabled = disabled || forced.disabled;
        let phase = if eff_disabled {
            unbound_widgets::PointerPhase::Idle
        } else if forced.active || self.ctx.pressed == Some(key) {
            unbound_widgets::PointerPhase::Pressed
        } else if forced.hover || self.ctx.is_hovered(key) {
            unbound_widgets::PointerPhase::Hovered
        } else {
            unbound_widgets::PointerPhase::Idle
        };
        let focus_state = self.ctx.focus_visual(key);
        ControlState {
            phase,
            focused: forced.focus || focus_state.focused,
            focus_visible: forced.focus || focus_state.show_focus_ring,
            disabled: eff_disabled,
            selected,
        }
    }

    /// 返回当前 DevTools 是否处于 `Undocked` 独立窗口模式并需要宿主维持独立原生窗口。
    #[must_use]
    pub fn devtools_wants_undocked_window(&self) -> bool {
        self.inspector.enabled()
            && self.inspector.devtools().dock == unbound_devtools::DevToolsDockSide::Undocked
    }

    /// 取出独立 DevTools 窗口发起的目标窗口切换请求（供多窗协调器平滑迁移绑定）。
    pub fn take_devtools_target_switch_request(&mut self) -> Option<u64> {
        self.devtools_pending_target_switch.take()
    }

    /// 同步多窗口宿主的可检查目标窗口列表与当前活跃目标窗口 ID。
    pub fn set_devtools_target_windows(
        &mut self,
        windows: Vec<unbound_devtools::DevToolsTargetWindow>,
        active_id: u64,
    ) {
        let dt = self.inspector.devtools_mut();
        let changed = dt.target_windows != windows || dt.selected_target_window != Some(active_id);
        if changed {
            dt.target_windows = windows;
            dt.selected_target_window = Some(active_id);
            if self.inspector.enabled() {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
    }

    /// 历史兼容方法：顶层视口切分实施后停靠面板始终从 `y = 0.0` 全高切分，本方法仅做兼容记录。
    pub fn set_devtools_top_inset(&mut self, inset: f32) {
        let clamped = if inset.is_finite() {
            inset.max(0.0)
        } else {
            0.0
        };
        self.devtools_top_inset_override = Some(clamped);
        self.inspector.devtools_mut().top_inset = clamped;
    }

    /// 标记 DevTools 覆盖层需要重绘（仅标 `PAINT` 并强制重建帧末叠加层，不触发应用重排）。
    pub(super) fn mark_devtools_paint(&mut self) -> DirtyFlags {
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        DirtyFlags::PAINT
    }

    /// 计算当前完整窗口视口下的 DevTools 面板确定性布局矩形。
    pub(super) fn devtools_layout(&self) -> unbound_devtools::DevToolsPanelLayout {
        unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport)
    }

    /// 检查 `pos` 处顶层命中热区是否归属 DevTools 调试层或高位保留键命名空间。
    pub(super) fn devtools_hit_at(&self, pos: Vec2) -> Option<(u64, CursorKind)> {
        self.router.pick(pos).and_then(|region| {
            if region.layer == unbound_input::DEBUG_LAYER
                || unbound_devtools::is_devtools_key(region.node)
            {
                Some((region.node, region.cursor.unwrap_or(CursorKind::Default)))
            } else {
                None
            }
        })
    }

    /// 处理 DevTools 拖拽缩放、分隔条拖拽、面板内树行悬停反向高亮与 Pick 模式页面悬停拾取。
    ///
    /// 返回 `Some(flags)` 表示事件已被 DevTools 消费并应立即短路，绝不传递给底层应用。
    pub(super) fn handle_devtools_pointer_move(&mut self, pos: Vec2) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }
        let docked = self.inspector.devtools().dock.is_docked();

        // 1. 正在拖拽面板外边缘调整抽屉宽度（Right/Left）或高度（Bottom）。
        if docked && self.inspector.devtools().resizing {
            if let Some((origin, start_size)) = self.inspector.resize_drag_origin() {
                let delta = pos - origin;
                let viewport = self.full_viewport;
                let dock = self.inspector.devtools().dock;
                let next_size = match dock {
                    unbound_devtools::DevToolsDockSide::Right => start_size - delta.x,
                    unbound_devtools::DevToolsDockSide::Left => start_size + delta.x,
                    unbound_devtools::DevToolsDockSide::Bottom => start_size - delta.y,
                    unbound_devtools::DevToolsDockSide::Undocked => start_size,
                };
                let dt = self.inspector.devtools_mut();
                dt.panel_size = next_size;
                dt.panel_size = dt.clamped_panel_size(viewport);
                self.ctx.cursor = match dock {
                    unbound_devtools::DevToolsDockSide::Right
                    | unbound_devtools::DevToolsDockSide::Left => CursorKind::ResizeEastWest,
                    unbound_devtools::DevToolsDockSide::Bottom => CursorKind::ResizeNorthSouth,
                    unbound_devtools::DevToolsDockSide::Undocked => CursorKind::Default,
                };
                let _ = self.sync_devtools_content_viewport();
                return Some(self.mark_devtools_paint() | DirtyFlags::LAYOUT);
            }
        }

        // 2. 正在拖拽树区与详情区之间的分隔条调整 `split_ratio`（钳制在 0.2..=0.8）。
        if docked {
            if let Some((origin, start_ratio)) = self.inspector.splitter_drag_origin() {
                let layout = self.devtools_layout();
                let dock = self.inspector.devtools().dock;
                let next_ratio = if dock.is_horizontal_split() {
                    let avail_w = (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                    start_ratio + (pos.x - origin.x) / avail_w
                } else {
                    let avail_h = (layout.tree_rect.size.y
                        + layout.tab_bar_rect.size.y
                        + layout.detail_rect.size.y)
                        .max(1.0);
                    start_ratio + (pos.y - origin.y) / avail_h
                };
                self.inspector.devtools_mut().set_split_ratio(next_ratio);
                self.ctx.cursor = if dock.is_horizontal_split() {
                    CursorKind::ResizeEastWest
                } else {
                    CursorKind::ResizeNorthSouth
                };
                return Some(self.mark_devtools_paint());
            }
        }

        // 2.2 正在拖拽 DevTools 原生滚动条滑块（6 个可滚动区统一内核）。
        if docked && self.inspector.is_dragging_scrollbar() {
            let changed = self.update_devtools_scrollbar_drag(pos);
            self.ctx.cursor = CursorKind::Default;
            return Some(if changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        // 2.5 正在拖选 DevTools 文本跨度：实时更新选区焦点索引并保持 I-beam 光标。
        if docked
            && self
                .inspector
                .devtools()
                .text_selection
                .is_some_and(|sel| sel.dragging)
        {
            let changed = self.update_devtools_text_selection_drag(pos.x);
            self.ctx.cursor = CursorKind::Text;
            return Some(if changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        // 2.6 DevTools 独立右键菜单打开期间：更新悬停条目高亮并严格消费移动事件。
        if docked && self.inspector.devtools().context_menu.open {
            let hit_devtools = self.devtools_hit_at(pos);
            let next_hover = hit_devtools.and_then(|(key, _)| {
                let unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx) =
                    unbound_devtools::decode_devtools_key(key)?
                else {
                    return None;
                };
                self.inspector
                    .devtools()
                    .context_menu
                    .items
                    .get(idx)
                    .filter(|item| item.enabled)
                    .map(|_| idx)
            });
            let hover_changed = self.inspector.devtools().context_menu.hovered_index != next_hover;
            if hover_changed {
                self.inspector.devtools_mut().context_menu.hovered_index = next_hover;
            }
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.cursor = if next_hover.is_some() {
                CursorKind::Pointer
            } else {
                CursorKind::Default
            };
            return Some(if hover_changed {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        if docked {
            if let Some(last_pos) = self.vram_pan_last_pos {
                let delta = pos - last_pos;
                self.vram_pan_last_pos = Some(pos);
                let viewport = self.full_viewport;
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramPreviewPanDelta(delta),
                    viewport,
                );
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = CursorKind::Move;
                return Some(self.mark_devtools_paint());
            }

            let layout = self.devtools_layout();
            let hit_devtools = self.devtools_hit_at(pos);
            let in_panel = hit_devtools.is_some() || layout.panel_rect.contains_point(pos);

            // 3. 指针位于 DevTools 面板内：零自拾取、消费移动防穿透、树行悬停反向高亮画布。
            if in_panel {
                let pick_cleared = self.inspector.clear_pick();
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = hit_devtools.map_or(CursorKind::Default, |(_, cursor)| cursor);

                let next_tree_hover = hit_devtools.and_then(|(key, _)| {
                    let unbound_devtools::DevToolsHitTarget::TreeRow(node_idx) =
                        unbound_devtools::decode_devtools_key(key)?
                    else {
                        return None;
                    };
                    self.inspector
                        .last_snapshot()
                        .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key))
                });
                let next_hover_key = hit_devtools.map(|(key, _)| key);
                let ctrl_hover_changed = self.inspector.devtools().hovered_key != next_hover_key;
                if ctrl_hover_changed {
                    self.inspector.devtools_mut().hovered_key = next_hover_key;
                }
                let hover_changed = self.inspector.devtools().hovered_tree_key != next_tree_hover;
                if hover_changed {
                    let viewport = self.full_viewport;
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::HoverNode(next_tree_hover),
                        viewport,
                    );
                }
                let vram_hover_changed = self.update_vram_hover_from_hit(next_hover_key);
                return Some(
                    if hover_changed || ctrl_hover_changed || pick_cleared || vram_hover_changed {
                        self.mark_devtools_paint()
                    } else {
                        DirtyFlags::NONE
                    },
                );
            }
        }

        // 4. 指针离开面板区域（或处于独立窗口模式）：清空树行与通用控件悬停高亮；若处于 Pick 模式则执行页面拾取并短路。
        let tree_hover_cleared = docked && self.inspector.devtools().hovered_tree_key.is_some();
        if tree_hover_cleared {
            self.inspector.devtools_mut().hovered_tree_key = None;
        }
        let ctrl_hover_cleared = docked && self.inspector.devtools().hovered_key.is_some();
        if ctrl_hover_cleared {
            self.inspector.devtools_mut().hovered_key = None;
        }
        let any_hover_cleared = tree_hover_cleared || ctrl_hover_cleared;
        if self.inspector.devtools().pick_mode {
            let host_pos = self.to_host_pointer(pos);
            let pick_changed =
                self.inspector
                    .update_for_page_pick(&self.world, self.router.regions(), host_pos);
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.cursor = CursorKind::Crosshair;
            return Some(if pick_changed || any_hover_cleared {
                self.mark_devtools_paint()
            } else {
                DirtyFlags::NONE
            });
        }

        if any_hover_cleared {
            self.force_rebuild = true;
        }
        None
    }

    /// 推进 DevTools 文本跨度拖选焦点位置，返回选区是否变化。
    fn update_devtools_text_selection_drag(&mut self, pointer_x: f32) -> bool {
        update_text_selection_drag_state(self.inspector.devtools_mut(), pointer_x)
    }

    /// 根据指针命中的 DevTools 节点更新 VRAM 悬停子项与悬停分类状态。
    fn update_vram_hover_from_hit(&mut self, hit: Option<u64>) -> bool {
        if self.inspector.devtools().active_panel != unbound_devtools::DevToolsPanel::Vram {
            return false;
        }
        let target = hit.and_then(unbound_devtools::decode_devtools_key);
        let next_sub = match target {
            Some(unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(idx)) => Some(idx),
            _ => None,
        };
        let next_cat = match target {
            Some(unbound_devtools::DevToolsHitTarget::VramStackedBarSegment(cat)) => Some(cat),
            _ => None,
        };
        let mut changed = false;
        let viewport = self.full_viewport;
        if self.inspector.devtools().vram.hovered_sub_item != next_sub {
            self.inspector.devtools_mut().apply_action(
                unbound_devtools::DevToolsAction::VramHoverSubItem(next_sub),
                viewport,
            );
            changed = true;
        }
        if self.inspector.devtools().vram.hovered_category != next_cat {
            self.inspector.devtools_mut().apply_action(
                unbound_devtools::DevToolsAction::VramHoverCategory(next_cat),
                viewport,
            );
            changed = true;
        }
        changed
    }

    /// 选中单通道 R8 纹理资源时自动切换预览通道至 `ImageChannelMask::Red`（拒绝误判 `R8G8B8A8_UNORM`）。
    fn maybe_auto_switch_r8_channel(&mut self, resource_id: u64) {
        let is_r8 = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == resource_id))
            .is_some_and(|res| {
                res.kind == unbound_gpu::vram_inventory::VramResourceKind::GlyphAtlasPage
                    || unbound_gpu::vram_format_is_single_channel_r8(&res.format)
            });
        if is_r8 {
            self.inspector.devtools_mut().vram.channel = unbound_devtools::VramChannelFilter::Red;
        }
    }

    /// 复制当前 VRAM 检查器显存账本摘要（Markdown / JSON）至系统剪贴板。
    pub fn copy_vram_summary(&mut self, format: unbound_devtools::VramExportFormat) {
        let Some(inv) = self.inspector.vram_inventory() else {
            return;
        };
        let dt = self.inspector.devtools();
        let strings = unbound_devtools::DevToolsStrings::for_locale(dt.locale);
        let text = match format {
            unbound_devtools::VramExportFormat::Markdown => {
                unbound_devtools::format_vram_summary_markdown(inv, &dt.vram, strings)
            }
            unbound_devtools::VramExportFormat::Json => {
                unbound_devtools::format_vram_summary_json(inv, &dt.vram, strings)
            }
        };
        if !text.is_empty() {
            self.ctx.clipboard_set(&text);
            self.inspector.devtools_mut().trigger_copy_feedback();
        }
    }

    /// 复制当前 VRAM 选中资源或子项属性摘要至系统剪贴板。
    fn copy_vram_selected_props_summary(&mut self) {
        let Some(inv) = self.inspector.vram_inventory() else {
            return;
        };
        let dt = self.inspector.devtools();
        let strings = unbound_devtools::DevToolsStrings::for_locale(dt.locale);
        let sub_items = match dt.vram.selection {
            Some(unbound_devtools::VramSelection::Resource(id))
            | Some(unbound_devtools::VramSelection::SubItem {
                resource_id: id, ..
            }) => self.inspector.vram_sub_items_for(id),
            _ => None,
        };
        let text =
            unbound_devtools::format_vram_selected_props_summary(inv, sub_items, dt, strings);
        if !text.is_empty() {
            self.ctx.clipboard_set(&text);
            self.inspector.devtools_mut().trigger_copy_feedback();
        }
    }

    /// 返回当前 VRAM 选中资源的 ID（若选中了资源或其子项）。
    fn selected_vram_resource_id(&self) -> Option<u64> {
        match self.inspector.devtools().vram.selection {
            Some(unbound_devtools::VramSelection::Resource(id))
            | Some(unbound_devtools::VramSelection::SubItem {
                resource_id: id, ..
            }) => Some(id),
            _ => None,
        }
    }

    /// 执行一条 DevTools 交互动作，处理全部新增状态与副作用并返回脏标记。
    pub fn dispatch_devtools_action(
        &mut self,
        action: unbound_devtools::DevToolsAction,
        viewport: Vec2,
    ) -> DirtyFlags {
        self.handle_devtools_action(action, viewport)
    }

    fn handle_devtools_action(
        &mut self,
        action: unbound_devtools::DevToolsAction,
        viewport: Vec2,
    ) -> DirtyFlags {
        let mut needs_layout = false;
        match action {
            unbound_devtools::DevToolsAction::Close => {
                self.set_devtools_focus(None, FocusCause::Programmatic);
                self.inspector.close();
                self.ctx.devtools_open = false;
                self.sync_devtools_perf_consumer();
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::FocusSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::FocusStyleFilter(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_STYLE_FILTER_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::FocusConsoleSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::VramFocusSearch(focused) => {
                self.set_devtools_focus(
                    Some(if focused {
                        DEVTOOLS_VRAM_SEARCH_FOCUS_ID
                    } else {
                        DEVTOOLS_PANEL_FOCUS_ID
                    }),
                    FocusCause::Programmatic,
                );
            }
            unbound_devtools::DevToolsAction::SetDockSide(side) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SetDockSide(side),
                    viewport,
                );
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::ToggleDock => {
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::ToggleDock, viewport);
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::SelectTargetWindow(win_id) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectTargetWindow(win_id),
                    viewport,
                );
                self.devtools_pending_target_switch = Some(win_id);
            }
            unbound_devtools::DevToolsAction::SearchNext => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::SearchPrev => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::ClearSearch => {
                self.inspector.devtools_mut().clear_search();
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    self.inspector.devtools_mut().sync_search_matches(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::SetSearchQuery(query) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SetSearchQuery(query),
                    viewport,
                );
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    self.inspector.devtools_mut().sync_search_matches(&snapshot);
                }
            }
            unbound_devtools::DevToolsAction::ClearEvents => {
                self.inspector.clear_events();
            }
            unbound_devtools::DevToolsAction::JumpToEventTarget(node_key) => {
                self.inspector.select_node_and_expand(node_key, viewport);
            }
            unbound_devtools::DevToolsAction::JumpToViolation(node_key) => {
                self.inspector.select_node_and_expand(node_key, viewport);
            }
            unbound_devtools::DevToolsAction::CopySourceLoc => {
                if let Some(loc) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.selected.as_ref())
                    .map(|detail| detail.source_loc.clone())
                    .filter(|loc| !loc.is_empty())
                {
                    self.ctx.clipboard_set(&loc);
                    let dt = self.inspector.devtools_mut();
                    dt.last_copied_source = Some(loc);
                    dt.trigger_copy_feedback();
                }
            }
            unbound_devtools::DevToolsAction::CopySummary => {
                if let Some(summary) = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.selected.as_ref())
                    .map(unbound_devtools::format_diagnostic_summary)
                {
                    self.ctx.clipboard_set(&summary);
                    let dt = self.inspector.devtools_mut();
                    dt.last_copied_summary = Some(summary);
                    dt.trigger_copy_feedback();
                }
            }
            unbound_devtools::DevToolsAction::ResizeDelta(delta) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::ResizeDelta(delta),
                    viewport,
                );
                needs_layout = true;
            }
            unbound_devtools::DevToolsAction::SelectPanel(panel) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectPanel(panel),
                    viewport,
                );
                self.sync_devtools_perf_consumer();
                if panel == unbound_devtools::DevToolsPanel::Performance
                    && self.performance.latest_tlsf_topology().is_none()
                {
                    self.performance.request_tlsf_topology();
                } else if panel == unbound_devtools::DevToolsPanel::Vram {
                    self.inspector.request_vram_refresh();
                }
            }
            unbound_devtools::DevToolsAction::OpenVramInspector { focus_category } => {
                self.inspector.set_enabled(true);
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::OpenVramInspector { focus_category },
                    viewport,
                );
                self.inspector.request_vram_refresh();
                self.sync_devtools_perf_consumer();
            }
            unbound_devtools::DevToolsAction::VramRefreshSnapshot => {
                self.inspector.request_vram_refresh();
            }
            unbound_devtools::DevToolsAction::VramCopySummary(format) => {
                self.copy_vram_summary(format);
            }
            unbound_devtools::DevToolsAction::VramCopySelectedPropsSummary => {
                self.copy_vram_selected_props_summary();
            }
            unbound_devtools::DevToolsAction::VramExportPng(resource_id) => {
                self.queue_vram_png_export(resource_id);
            }
            unbound_devtools::DevToolsAction::VramSelectResource(resource_id) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramSelectResource(resource_id),
                    viewport,
                );
                self.maybe_auto_switch_r8_channel(resource_id);
            }
            unbound_devtools::DevToolsAction::VramSelectSubItem {
                resource_id,
                sub_item_index,
                scroll_into_view,
            } => {
                let prev_res = match self.inspector.devtools().vram.selection {
                    Some(unbound_devtools::VramSelection::Resource(id))
                    | Some(unbound_devtools::VramSelection::SubItem {
                        resource_id: id, ..
                    }) => Some(id),
                    _ => None,
                };
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::VramSelectSubItem {
                        resource_id,
                        sub_item_index,
                        scroll_into_view,
                    },
                    viewport,
                );
                if prev_res != Some(resource_id) {
                    self.maybe_auto_switch_r8_channel(resource_id);
                }
            }
            unbound_devtools::DevToolsAction::SelectPerfSubView(view) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::SelectPerfSubView(view),
                    viewport,
                );
                if view == unbound_devtools::PerformanceSubView::MemoryVram
                    && self.performance.latest_tlsf_topology().is_none()
                {
                    self.performance.request_tlsf_topology();
                }
            }
            unbound_devtools::DevToolsAction::TogglePerfRecording => {
                let now_ms = self.now_ms() as f64;
                if self.performance.is_recording() {
                    let _ = self.performance.stop_recording(now_ms);
                } else {
                    self.performance.start_recording(None, now_ms);
                }
            }
            unbound_devtools::DevToolsAction::TriggerFrameCapture => {
                self.performance.request_frame_capture();
            }
            unbound_devtools::DevToolsAction::RefreshTlsfTopology => {
                self.performance.request_tlsf_topology();
            }
            unbound_devtools::DevToolsAction::JumpToElementByKey(node_key) => {
                self.inspector.devtools_mut().apply_action(
                    unbound_devtools::DevToolsAction::JumpToElementByKey(node_key),
                    viewport,
                );
                self.inspector.select_node_and_expand(node_key, viewport);
                self.sync_devtools_perf_consumer();
            }
            unbound_devtools::DevToolsAction::ClearConsole => {
                crate::console_capture::ConsoleLogStore::global().clear();
                self.inspector
                    .devtools_mut()
                    .apply_action(unbound_devtools::DevToolsAction::ClearConsole, viewport);
            }
            unbound_devtools::DevToolsAction::CopyConsoleSelection => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let dt = self.inspector.devtools();
                if let Some((lo, hi)) = dt.console_selected_seq_range() {
                    let query_lower = dt.console_search_query_lower();
                    let lines: Vec<String> = entries
                        .iter()
                        .filter(|e| {
                            e.seq >= lo
                                && e.seq <= hi
                                && dt.console_matches_entry_with_query(
                                    e.as_ref(),
                                    query_lower.as_deref(),
                                )
                        })
                        .map(|e| dt.format_console_entry_plain(e.as_ref()))
                        .collect();
                    if !lines.is_empty() {
                        self.ctx.clipboard_set(&lines.join("\n"));
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                }
            }
            unbound_devtools::DevToolsAction::CopyConsoleAll => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let dt = self.inspector.devtools();
                let query_lower = dt.console_search_query_lower();
                let lines: Vec<String> = entries
                    .iter()
                    .filter(|e| {
                        dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref())
                    })
                    .map(|e| dt.format_console_entry_plain(e.as_ref()))
                    .collect();
                if !lines.is_empty() {
                    self.ctx.clipboard_set(&lines.join("\n"));
                    self.inspector.devtools_mut().trigger_copy_feedback();
                }
            }
            other => {
                self.inspector.devtools_mut().apply_action(other, viewport);
            }
        }
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
        if needs_layout && self.sync_devtools_content_viewport() {
            return self.mark_devtools_paint() | DirtyFlags::LAYOUT;
        }
        self.mark_devtools_paint()
    }

    /// 统一分发面板内左键命中的 [`unbound_devtools::DevToolsHitTarget`]（停靠与独立窗口复用）。
    fn dispatch_devtools_panel_left_click(
        &mut self,
        target: Option<unbound_devtools::DevToolsHitTarget>,
        pos: Vec2,
        viewport: Vec2,
    ) -> bool {
        let mut changed = false;

        // 若停靠菜单或目标窗口菜单打开，且点击落于菜单外部，则先关闭下拉菜单。
        if self.inspector.devtools().dock_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::DockToggleButton
                        | unbound_devtools::DevToolsHitTarget::DockMenu
                        | unbound_devtools::DevToolsHitTarget::DockMenuOption(_)
                )
            )
        {
            self.inspector.devtools_mut().dock_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().target_menu_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::TargetWindowButton
                        | unbound_devtools::DevToolsHitTarget::TargetWindowMenu
                        | unbound_devtools::DevToolsHitTarget::TargetWindowItem(_)
                )
            )
        {
            self.inspector.devtools_mut().target_menu_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.category_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramCategoryDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramCategoryOption(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.category_dropdown_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.sort_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramSortDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramSortColumnHeader(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.sort_dropdown_open = false;
            changed = true;
        }
        if self.inspector.devtools().vram.channel_dropdown_open
            && !matches!(
                target,
                Some(
                    unbound_devtools::DevToolsHitTarget::VramChannelDropdownButton
                        | unbound_devtools::DevToolsHitTarget::VramChannelButton(_)
                )
            )
        {
            self.inspector.devtools_mut().vram.channel_dropdown_open = false;
            changed = true;
        }
        if self.devtools_focus_target() == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID)
            && !matches!(
                target,
                Some(unbound_devtools::DevToolsHitTarget::VramSearchBox)
            )
        {
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Pointer);
            changed = true;
        }

        // 点击面板内非搜索框区域时自动退出搜索聚焦。
        if !matches!(target, Some(unbound_devtools::DevToolsHitTarget::SearchBox))
            && self.devtools_focus_target() == Some(DEVTOOLS_SEARCH_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusSearch(false),
                viewport,
            );
            changed = true;
        }

        // 点击面板内非样式过滤框区域时自动退出样式过滤聚焦。
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::StyleFilterBox)
        ) && self.devtools_focus_target() == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusStyleFilter(false),
                viewport,
            );
            changed = true;
        }
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchBox)
        ) && self.devtools_focus_target() == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID)
        {
            let _ = self.handle_devtools_action(
                unbound_devtools::DevToolsAction::FocusConsoleSearch(false),
                viewport,
            );
            changed = true;
        }

        // 点击面板内非可选中文本跨度时清空既有文本选区。
        if !matches!(
            target,
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(_))
        ) && self.inspector.devtools().text_selection.is_some()
        {
            self.inspector.devtools_mut().clear_text_selection();
            changed = true;
        }

        match target {
            Some(unbound_devtools::DevToolsHitTarget::PickButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::TogglePick, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::DockToggleButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleDockMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::DockMenuOption(side)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetDockSide(side),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::TargetWindowButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleTargetMenu,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::TargetWindowItem(idx)) => {
                let target_id = self
                    .inspector
                    .devtools()
                    .target_windows
                    .get(idx)
                    .map(|w| w.id);
                if let Some(win_id) = target_id {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectTargetWindow(win_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleBoxModelButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleBoxModel,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleViolationsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleViolations,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleLayoutBoundsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleLayoutBounds,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ToggleHitRegionsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleHitRegions,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CloseButton) => {
                let _ =
                    self.handle_devtools_action(unbound_devtools::DevToolsAction::Close, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchPrevButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::SearchPrev, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchNextButton) => {
                let _ = self
                    .handle_devtools_action(unbound_devtools::DevToolsAction::SearchNext, viewport);
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::SearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ResizeHandle) => {
                if self.inspector.devtools().dock.is_docked() {
                    let start_size = self.inspector.devtools().clamped_panel_size(viewport);
                    self.inspector.devtools_mut().resizing = true;
                    self.inspector
                        .set_resize_drag_origin(Some((pos, start_size)));
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::SplitterHandle) => {
                let start_ratio = self.inspector.devtools().split_ratio;
                self.inspector
                    .set_splitter_drag_origin(Some((pos, start_ratio)));
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::Tab(tab)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectTab(tab),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::StyleFilterBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusStyleFilter(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ForceStateToggleButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleForceStateBar,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ForcedPseudoStateCheckbox(kind)) => {
                if let Some(sel_key) = self.inspector.devtools().selected_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleForcedPseudoState(sel_key, kind),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ClearOverridesButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearAllOverrides,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventsPauseButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleEventsPaused,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventsClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearEvents,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventFilterChip(filter)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetEventFilter(filter),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventRow(idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleEventExpanded(idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::EventJumpTargetButton(idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.event_trace.get(idx))
                    .map(|entry| entry.target_key)
                    .filter(|&k| k != 0);
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::JumpToEventTarget(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::CopySourceButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopySourceLoc,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CopySummaryButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopySummary,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::BreadcrumbNode(node_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key));
                if let Some(node_key) = node_key {
                    self.inspector.select_node_and_expand(node_key, viewport);
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::TreeToggle(node_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key));
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::ToggleExpand(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::TreeRow(node_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key));
                if let Some(node_key) = node_key {
                    let now_ms = self.now_ms();
                    let is_double =
                        self.exploded_last_tree_click
                            .is_some_and(|(prev_key, prev_ms)| {
                                prev_key == node_key && now_ms.saturating_sub(prev_ms) <= 350
                            });
                    self.exploded_last_tree_click = Some((node_key, now_ms));
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectNode(node_key),
                        viewport,
                    );
                    if is_double && self.exploded_view.is_active() {
                        let _ = self.focus_exploded_node(node_key);
                    }
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ViolationRow(index)) => {
                if self.inspector.jump_to_violation_and_expand(index, viewport) {
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(span_id)) => {
                let now_ms = self.now_ms();
                let dt = self.inspector.devtools_mut();
                if let Some(span) = dt.selectable_spans.iter().find(|s| s.id == span_id) {
                    let idx = span.hit_char_index(pos.x);
                    let char_count = span.char_count();
                    let is_double = dt.last_span_click.is_some_and(|rec| {
                        rec.span_id == span_id && now_ms.saturating_sub(rec.time_ms) <= 350
                    });
                    if is_double {
                        dt.text_selection = Some(unbound_devtools::DevToolsTextSelection {
                            span_id,
                            anchor: 0,
                            focus: char_count,
                            dragging: false,
                        });
                        dt.last_span_click = None;
                    } else {
                        dt.text_selection = Some(unbound_devtools::DevToolsTextSelection {
                            span_id,
                            anchor: idx,
                            focus: idx,
                            dragging: true,
                        });
                        dt.last_span_click = Some(unbound_devtools::DevToolsSpanClickRecord {
                            span_id,
                            time_ms: now_ms,
                        });
                    }
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::PanelTab(panel)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectPanel(panel),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfSubViewTab(view)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectPerfSubView(view),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfRecordButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TogglePerfRecording,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfCaptureFrameButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::TriggerFrameCapture,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::PerfRefreshTlsfButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::RefreshTlsfTopology,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePassRow(pass_idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectCapturedPass(pass_idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePrimitiveRow(prim_idx)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SelectCapturedPrimitive(prim_idx),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::CapturePrimitiveJumpButton(prim_idx)) => {
                let node_key = self
                    .inspector
                    .last_snapshot()
                    .and_then(|snap| snap.frame_capture.as_ref())
                    .and_then(|fc| fc.primitives.iter().find(|p| p.index == prim_idx))
                    .and_then(|p| p.node_key);
                if let Some(node_key) = node_key {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::JumpToElementByKey(node_key),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearConsole,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleFollowTailButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleFollowTail,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleWrapButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleWrap,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleTimestampsButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleTimestamps,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::FocusConsoleSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearConsoleSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleCopyAllButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopyConsoleAll,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleLevelChip(level)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ToggleConsoleLevel(level),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleSourceChip(filter)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::SetConsoleSourceFilter(filter),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::ConsoleRow(filtered_idx)) => {
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let target_seq = {
                    let dt = self.inspector.devtools();
                    let query_lower = dt.console_search_query_lower();
                    entries
                        .iter()
                        .filter(|e| {
                            dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref())
                        })
                        .nth(filtered_idx)
                        .map(|e| e.seq)
                };
                if let Some(seq) = target_seq {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::SelectConsoleLine {
                            seq,
                            extend: self.devtools_undocked_modifiers.shift
                                || self.ctx.modifiers.shift,
                        },
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(
                unbound_devtools::DevToolsHitTarget::Panel
                | unbound_devtools::DevToolsHitTarget::DockMenu
                | unbound_devtools::DevToolsHitTarget::TargetWindowMenu
                | unbound_devtools::DevToolsHitTarget::ContextMenu
                | unbound_devtools::DevToolsHitTarget::ContextMenuItem(_),
            )
            | None => {}
            Some(unbound_devtools::DevToolsHitTarget::PerfOpenVramInspectorButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::OpenVramInspector {
                        focus_category: None,
                    },
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramStackedBarSegment(cat)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCategoryFilter(cat),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramDeltaInfoIcon) => {}
            Some(unbound_devtools::DevToolsHitTarget::VramViewModeButton(mode)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetViewMode(mode),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSearchBox) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramFocusSearch(true),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSearchClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramClearSearch,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCategoryDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryClearButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetCategoryFilter(None),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCategoryOption(cat)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetCategoryFilter(cat),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSortDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleSortDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSortColumnHeader(by)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramClickSortColumn(by),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRefreshButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramRefreshSnapshot,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramFreezeButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleFreeze,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCopySummaryButton(fmt)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramCopySummary(fmt),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRow(idx)) => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let rows = unbound_devtools::resolve_vram_visible_rows(
                        &snapshot,
                        self.inspector.devtools(),
                    );
                    match rows.get(idx).copied() {
                        Some(unbound_devtools::VramVisibleRowKind::Category(cat)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramSelectCategory(cat),
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::Resource(res_id)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramSelectResource(res_id),
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::SubItem {
                            resource_id,
                            sub_item_index,
                        }) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramSelectSubItem {
                                    resource_id,
                                    sub_item_index,
                                    scroll_into_view: false,
                                },
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::UncapPage(res_id)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramUncapPageSubItems(res_id),
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::EmptyCategory) | None => {}
                    }
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramRowToggle(idx)) => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let rows = unbound_devtools::resolve_vram_visible_rows(
                        &snapshot,
                        self.inspector.devtools(),
                    );
                    match rows.get(idx).copied() {
                        Some(unbound_devtools::VramVisibleRowKind::Category(cat)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramToggleCategoryExpand(cat),
                                viewport,
                            );
                            changed = true;
                        }
                        Some(unbound_devtools::VramVisibleRowKind::Resource(res_id)) => {
                            let _ = self.handle_devtools_action(
                                unbound_devtools::DevToolsAction::VramTogglePageExpand(res_id),
                                viewport,
                            );
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewFitButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramPreviewResetFit,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewOneToOneButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramPreviewSetOneToOne,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramChannelButton(ch)) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramSetChannelFilter(ch),
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramChannelDropdownButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleChannelDropdown,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramCheckerboardToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleCheckerboard,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramOverlayBoundsToggle) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramToggleOverlayBounds,
                    viewport,
                );
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramExportPngButton) => {
                if let Some(res_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramExportPng(res_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewCanvas) => {
                let now_ms = self.now_ms();
                let is_double = self
                    .vram_last_canvas_click_ms
                    .is_some_and(|prev| now_ms.saturating_sub(prev) <= 350);
                if is_double {
                    self.vram_last_canvas_click_ms = None;
                    self.vram_pan_last_pos = None;
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramPreviewResetFit,
                        viewport,
                    );
                } else {
                    self.vram_last_canvas_click_ms = Some(now_ms);
                    self.vram_pan_last_pos = Some(pos);
                }
                changed = true;
            }
            Some(unbound_devtools::DevToolsHitTarget::VramSubItemOverlay(sub_idx)) => {
                if let Some(resource_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramSelectSubItem {
                            resource_id,
                            sub_item_index: sub_idx,
                            scroll_into_view: true,
                        },
                        viewport,
                    );
                    self.vram_pan_last_pos = Some(pos);
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPreviewResolveButton) => {
                if let Some(res_id) = self.selected_vram_resource_id() {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramExportPng(res_id),
                        viewport,
                    );
                    changed = true;
                } else if let Some(res_id) = self.inspector.vram_inventory().and_then(|inv| {
                    inv.resources
                        .iter()
                        .find(|r| r.category == unbound_gpu::VramCategory::CustomViewport)
                        .map(|r| r.id)
                }) {
                    let _ = self.handle_devtools_action(
                        unbound_devtools::DevToolsAction::VramSelectResource(res_id),
                        viewport,
                    );
                    changed = true;
                }
            }
            Some(unbound_devtools::DevToolsHitTarget::VramPropsCopySummaryButton) => {
                let _ = self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::VramCopySelectedPropsSummary,
                    viewport,
                );
                changed = true;
            }
        }

        changed
    }

    /// 处理 DevTools 面板热区点击路由与 Pick 模式页面拾取点击拦截（含配对 `pointer_up` 吞噬）。
    ///
    /// 返回 `Some(flags)` 表示点击已被 DevTools 消费并应立即短路，绝不传递给底层应用或 `OverlayManager`。
    pub(super) fn handle_devtools_pointer_down(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }

        let viewport = self.full_viewport;
        let docked = self.inspector.devtools().dock.is_docked();
        let layout = self.devtools_layout();
        let hit_devtools = if docked {
            self.devtools_hit_at(pos)
        } else {
            None
        };
        let target = hit_devtools.and_then(|(key, _)| unbound_devtools::decode_devtools_key(key));

        // 0. DevTools 独立右键菜单打开期间优先拦截：点击菜单项执行动作并关闭；点击外部关闭并消费事件。
        if docked && self.inspector.devtools().context_menu.open {
            self.ctx.pointer = self.to_host_pointer(pos);
            self.inspector.set_panel_swallow_next_up(Some(button));
            match button {
                PointerButton::Left => match target {
                    Some(unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx)) => {
                        let maybe_action = self
                            .inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(idx)
                            .and_then(|item| item.enabled.then_some(item.action));
                        if let Some(action) = maybe_action {
                            self.execute_devtools_context_action(action);
                            self.inspector.devtools_mut().close_context_menu();
                            return Some(self.mark_devtools_paint());
                        }
                        return Some(DirtyFlags::NONE);
                    }
                    Some(unbound_devtools::DevToolsHitTarget::ContextMenu) => {
                        return Some(DirtyFlags::NONE);
                    }
                    _ => {
                        self.inspector.devtools_mut().close_context_menu();
                        return Some(self.mark_devtools_paint());
                    }
                },
                PointerButton::Right => {
                    self.inspector.devtools_mut().close_context_menu();
                    if !layout.panel_rect.contains_point(pos) {
                        return Some(self.mark_devtools_paint());
                    }
                    // 若在面板内继续右键点击新目标，直接落入下方右键分发逻辑重新弹出菜单。
                }
                _ => {
                    self.inspector.devtools_mut().close_context_menu();
                    return Some(self.mark_devtools_paint());
                }
            }
        }

        let in_panel = docked && (hit_devtools.is_some() || layout.panel_rect.contains_point(pos));

        if in_panel {
            self.ctx.pointer = self.to_host_pointer(pos);
            self.inspector.set_panel_swallow_next_up(Some(button));
            if !self.devtools_panel_has_focus() {
                self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Pointer);
            }

            // 面板内右键点击：完全由 DevTools 独立托管，绝不写入宿主 active_context_menus 或触发 Inspect Element。
            if button == PointerButton::Right {
                return Some(self.handle_devtools_panel_right_click(target, pos, viewport));
            }

            if button != PointerButton::Left {
                return Some(DirtyFlags::NONE);
            }
            if let Some((hit_key, _)) = hit_devtools
                && self.try_handle_devtools_scrollbar_down(hit_key, pos)
            {
                return Some(self.mark_devtools_paint());
            }

            let changed = self.dispatch_devtools_panel_left_click(target, pos, viewport);
            return Some(if changed {
                let mut flags = self.mark_devtools_paint();
                if self.dirty.contains(DirtyFlags::LAYOUT) {
                    flags |= DirtyFlags::LAYOUT;
                }
                flags
            } else {
                DirtyFlags::NONE
            });
        }

        // 指针在页面区域且处于 Pick 模式：锁定拾取节点、展开祖先、退出 Pick 并吞噬配对 `pointer_up`。
        if self.inspector.devtools().pick_mode {
            let host_pos = self.to_host_pointer(pos);
            self.ctx.pointer = host_pos;
            if button == PointerButton::Left {
                self.inspector
                    .update(&self.world, self.router.regions(), host_pos);
                let picked = if self.exploded_view.is_active() {
                    self.pick_exploded_inspector_node(pos, true).map(|(k, _)| k)
                } else {
                    self.inspector
                        .pick_page_node_key(&self.world, self.router.regions(), pos)
                };
                if let Some(target_key) = picked {
                    self.inspector.select_node_and_expand(target_key, viewport);
                } else {
                    self.inspector.devtools_mut().pick_mode = false;
                }
            } else {
                self.inspector.devtools_mut().pick_mode = false;
            }
            self.inspector.set_pick_swallow_next_up(Some(button));
            return Some(self.mark_devtools_paint());
        }

        // 非 Pick 模式点击页面区域时，退出 DevTools 面板焦点并失焦输入框，放行点击给底层应用。
        if docked {
            let mut need_repaint = self.is_devtools_text_input_focused();
            if self.devtools_panel_has_focus() {
                self.set_devtools_focus(None, FocusCause::Pointer);
            }
            if self.inspector.devtools().dock_menu_open
                || self.inspector.devtools().target_menu_open
            {
                self.inspector.devtools_mut().dock_menu_open = false;
                self.inspector.devtools_mut().target_menu_open = false;
                need_repaint = true;
            }
            if need_repaint {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        None
    }

    /// 面板内右键点击弹出 DevTools 独立上下文菜单（停靠与独立窗口共享）。
    fn handle_devtools_panel_right_click(
        &mut self,
        target: Option<unbound_devtools::DevToolsHitTarget>,
        pos: Vec2,
        viewport: Vec2,
    ) -> DirtyFlags {
        match target {
            Some(
                unbound_devtools::DevToolsHitTarget::TreeRow(node_idx)
                | unbound_devtools::DevToolsHitTarget::TreeToggle(node_idx),
            ) => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    if let Some(node) = snapshot.nodes.get(node_idx) {
                        let node_key = node.key;
                        self.inspector.devtools_mut().apply_action(
                            unbound_devtools::DevToolsAction::SelectNode(node_key),
                            viewport,
                        );
                        let has_source_loc =
                            snapshot.selected.as_ref().is_some_and(|d| {
                                d.key == node_key && !d.source_loc.trim().is_empty()
                            }) || self
                                .inspector
                                .node_source_loc(&self.world, node_key)
                                .is_some();
                        self.inspector
                            .devtools_mut()
                            .open_tree_context_menu_with_source(
                                &snapshot,
                                node_idx,
                                pos,
                                has_source_loc,
                            );
                        return self.mark_devtools_paint();
                    }
                }
                DirtyFlags::NONE
            }
            Some(unbound_devtools::DevToolsHitTarget::SelectableSpan(span_id)) => {
                self.inspector
                    .devtools_mut()
                    .open_detail_context_menu(span_id, pos);
                self.mark_devtools_paint()
            }
            _ => DirtyFlags::NONE,
        }
    }

    /// 执行 DevTools 独立右键菜单语义动作（写入剪贴板、子树展开/折叠、选中父节点、隐显覆写、切盒模型或填过滤词）。
    fn execute_devtools_context_action(&mut self, action: unbound_devtools::DevToolsContextAction) {
        let viewport = self.full_viewport;
        let target = self.inspector.devtools().context_menu.target;
        match target {
            Some(unbound_devtools::DevToolsContextTarget::TreeNode { node_idx }) => {
                let Some(snapshot) = self.inspector.last_snapshot().cloned() else {
                    return;
                };
                let Some(node) = snapshot.nodes.get(node_idx) else {
                    return;
                };
                match action {
                    unbound_devtools::DevToolsContextAction::CopyDisplayName => {
                        let text = node
                            .display_name
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                if !node.label.trim().is_empty() {
                                    node.label.clone()
                                } else {
                                    node.tag.clone()
                                }
                            });
                        self.ctx.clipboard_set(&text);
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::CopySemanticId => {
                        if let Some(sem) =
                            node.semantic_id.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            self.ctx.clipboard_set(sem);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyTreePath => {
                        if !node.tree_path.trim().is_empty() {
                            self.ctx.clipboard_set(&node.tree_path);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyNodeKey => {
                        let text = format!("{:#x}", node.key);
                        self.ctx.clipboard_set(&text);
                        self.inspector.devtools_mut().trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::CopySourceLocation => {
                        let loc = snapshot
                            .selected
                            .as_ref()
                            .filter(|d| d.key == node.key && !d.source_loc.trim().is_empty())
                            .map(|d| d.source_loc.clone())
                            .or_else(|| self.inspector.node_source_loc(&self.world, node.key));
                        if let Some(loc) = loc {
                            self.ctx.clipboard_set(&loc);
                            let dt = self.inspector.devtools_mut();
                            dt.last_copied_source = Some(loc);
                            dt.trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyNodeSummary => {
                        let summary = snapshot
                            .selected
                            .as_ref()
                            .filter(|d| d.key == node.key)
                            .map(unbound_devtools::format_diagnostic_summary)
                            .unwrap_or_else(|| {
                                format!("{}#{:#x} ({})", node.tag, node.key, node.tree_path)
                            });
                        self.ctx.clipboard_set(&summary);
                        let dt = self.inspector.devtools_mut();
                        dt.last_copied_summary = Some(summary);
                        dt.trigger_copy_feedback();
                    }
                    unbound_devtools::DevToolsContextAction::ExpandRecursively => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .expand_recursively(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::CollapseChildren => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .collapse_children(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::SelectParent => {
                        let _ = self
                            .inspector
                            .devtools_mut()
                            .select_parent(&snapshot, node_idx);
                    }
                    unbound_devtools::DevToolsContextAction::ToggleHideElement => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::ToggleHideNode(node.key),
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::ToggleBoxModel => {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::ToggleBoxModel,
                            viewport,
                        );
                    }
                    unbound_devtools::DevToolsContextAction::FilterByTag
                        if !node.tag.trim().is_empty() =>
                    {
                        let _ = self.handle_devtools_action(
                            unbound_devtools::DevToolsAction::SetSearchQuery(node.tag.clone()),
                            viewport,
                        );
                    }
                    _ => {}
                }
            }
            Some(unbound_devtools::DevToolsContextTarget::DetailSpan { span_id }) => {
                let maybe_span = self
                    .inspector
                    .devtools()
                    .selectable_spans
                    .iter()
                    .find(|s| s.id == span_id)
                    .cloned();
                match action {
                    unbound_devtools::DevToolsContextAction::CopySelection => {
                        if let Some(text) = self.inspector.devtools().selected_text() {
                            self.ctx.clipboard_set(&text);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyValue => {
                        if let Some(span) = maybe_span {
                            let text = span.value_text.unwrap_or(span.text);
                            if !text.is_empty() {
                                self.ctx.clipboard_set(&text);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyProperty => {
                        if let Some(span) = maybe_span {
                            if let Some(key_lbl) = span.key_label {
                                let val = span.value_text.unwrap_or(span.text);
                                let text = format!("{key_lbl}: {val}");
                                self.ctx.clipboard_set(&text);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    unbound_devtools::DevToolsContextAction::CopyTabSummary => {
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            let summary = self.inspector.devtools().format_tab_summary(&snapshot);
                            if !summary.is_empty() {
                                self.ctx.clipboard_set(&summary);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                            }
                        }
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }

    /// 处理 DevTools 配对 `pointer_up` 吞噬与拖拽结束。
    ///
    /// 注意：先检查 `pick_swallow_next_up` 与 `panel_swallow_next_up`（不依赖 `enabled()`），
    /// 确保点击关闭按钮后松手也不会穿透触发下方应用按钮。
    pub(super) fn handle_devtools_pointer_up(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        let host_pos = self.to_host_pointer(pos);
        if self.inspector.take_pick_swallow_next_up(button) {
            self.ctx.pointer = host_pos;
            return Some(DirtyFlags::NONE);
        }
        if button == PointerButton::Left && self.vram_pan_last_pos.take().is_some() {
            self.ctx.pointer = host_pos;
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.enabled()
            && button == PointerButton::Left
            && (self.inspector.devtools().resizing
                || self.inspector.is_dragging_splitter()
                || self.inspector.is_dragging_scrollbar())
        {
            self.ctx.pointer = host_pos;
            self.inspector.cancel_drags();
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.enabled()
            && button == PointerButton::Left
            && self
                .inspector
                .devtools()
                .text_selection
                .is_some_and(|sel| sel.dragging)
        {
            self.ctx.pointer = host_pos;
            if let Some(sel) = self.inspector.devtools_mut().text_selection.as_mut() {
                sel.dragging = false;
            }
            let _ = self.inspector.take_panel_swallow_next_up(button);
            return Some(self.mark_devtools_paint());
        }
        if self.inspector.take_panel_swallow_next_up(button) {
            self.ctx.pointer = host_pos;
            return Some(DirtyFlags::NONE);
        }
        None
    }

    /// 处理 DevTools 面板内的滚轮滚动（树区与详情区独立滚动并严格消费，零穿透）。
    pub(super) fn handle_devtools_wheel(&mut self, pos: Vec2, delta: Vec2) -> Option<DirtyFlags> {
        if !self.inspector.enabled() || !self.inspector.devtools().dock.is_docked() {
            return None;
        }
        let layout = self.devtools_layout();
        self.apply_devtools_wheel_with_layout(pos, delta, layout)
    }

    /// 基于指定面板布局与缓存 `scroll_areas` 执行统一 6 区滚轮滚动（停靠与独立窗口复用）。
    fn apply_devtools_wheel_with_layout(
        &mut self,
        pos: Vec2,
        delta: Vec2,
        layout: unbound_devtools::DevToolsPanelLayout,
    ) -> Option<DirtyFlags> {
        let tree_content_height = self.inspector.last_tree_content_height();
        let detail_content_height = self.inspector.last_detail_content_height();
        let scroll_areas = self.inspector.last_scroll_areas().to_vec();
        if !apply_devtools_wheel_to_state_with_areas(
            self.inspector.devtools_mut(),
            pos,
            delta,
            layout,
            tree_content_height,
            detail_content_height,
            &scroll_areas,
        ) {
            return None;
        }
        Some(self.mark_devtools_paint())
    }

    /// 处理 DevTools 6 个可滚动区域的原生滚动条滑块按下或轨道翻页点击（停靠与独立窗口复用）。
    fn try_handle_devtools_scrollbar_down(&mut self, raw_key: u64, pos: Vec2) -> bool {
        let Some((owner_key, axis, is_thumb)) =
            unbound_devtools::decode_devtools_scrollbar_key(raw_key)
        else {
            return false;
        };
        if axis != unbound_widgets::scroll::ScrollbarAxis::Vertical {
            return false;
        }
        let Some(area) = self
            .inspector
            .last_scroll_areas()
            .iter()
            .find(|a| a.id == owner_key)
            .cloned()
        else {
            return false;
        };
        let desc = area.to_scroll_view_desc();
        let max_scroll = desc.max_offset().y;
        if max_scroll <= 0.0 {
            return true;
        }
        let cur_y = devtools_scroll_offset_y(self.inspector.devtools(), owner_key, max_scroll)
            .unwrap_or(0.0);
        let thumb = desc.thumb_rect(Vec2::new(0.0, cur_y), false);
        if is_thumb {
            let grab_offset = (pos.y - thumb.origin.y).clamp(0.0, thumb.height());
            self.inspector
                .set_scrollbar_drag(Some(crate::inspector::DevToolsScrollbarDrag {
                    owner_key,
                    area,
                    grab_offset,
                    thumb_len: thumb.height(),
                }));
            return true;
        }
        let page = (area.viewport.size.y * 0.9).max(24.0);
        let step_y = if pos.y < thumb.origin.y {
            -page
        } else if pos.y > thumb.max().y {
            page
        } else {
            0.0
        };
        if step_y != 0.0 {
            let next_y = (cur_y + step_y).clamp(0.0, max_scroll);
            let _ = set_devtools_scroll_offset_y(
                self.inspector.devtools_mut(),
                owner_key,
                next_y,
                max_scroll,
                Some(step_y),
            );
        }
        true
    }

    /// 推进正在拖拽的 DevTools 原生滚动条滑块位置（停靠与独立窗口复用）。
    fn update_devtools_scrollbar_drag(&mut self, pos: Vec2) -> bool {
        let Some(drag) = self.inspector.scrollbar_drag().cloned() else {
            return false;
        };
        let desc = drag.area.to_scroll_view_desc();
        let track = desc.track_rect(false);
        let travel = (track.height() - drag.thumb_len).max(0.0);
        let max_scroll = desc.max_offset().y;
        let next_y = if travel > 0.0 && max_scroll > 0.0 {
            let thumb_top = (pos.y - drag.grab_offset - track.origin.y).clamp(0.0, travel);
            (thumb_top / travel * max_scroll).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        set_devtools_scroll_offset_y(
            self.inspector.devtools_mut(),
            drag.owner_key,
            next_y,
            max_scroll,
            None,
        )
    }

    /// 处理 DevTools 右键/下拉菜单关闭、搜索框与样式过滤框独立键盘焦点隔离、树键盘导航、`H` 键隐藏、`Ctrl+F`/`Ctrl+C`/`Ctrl+V` 与分层 `Escape` 退栈。
    pub(super) fn handle_devtools_key(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }
        // 优先拦截 Escape 关闭 DevTools 独立右键菜单或停靠/目标下拉菜单，绝不泄漏给底层应用。
        if pressed && key == AppKey::Escape {
            if self.inspector.devtools().context_menu.open {
                self.inspector.devtools_mut().close_context_menu();
                return Some(self.mark_devtools_paint());
            }
            if self.inspector.devtools().dock_menu_open
                || self.inspector.devtools().target_menu_open
            {
                self.inspector.devtools_mut().dock_menu_open = false;
                self.inspector.devtools_mut().target_menu_open = false;
                return Some(self.mark_devtools_paint());
            }
        }

        let is_primary_mod = (modifiers.ctrl || modifiers.meta) && !modifiers.alt;

        // 1. 搜索输入框聚焦态：支持退格、Enter/Shift+Enter 匹配跳转、Ctrl+V 粘贴与 Escape 失焦。
        if self.devtools_focus_target() == Some(DEVTOOLS_SEARCH_FOCUS_ID) {
            if !pressed {
                return Some(DirtyFlags::NONE);
            }
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'v'))
            {
                if let Some(clip) = self.ctx.clipboard_get() {
                    let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !filtered.is_empty() {
                        let dt = self.inspector.devtools_mut();
                        dt.search_query.push_str(&filtered);
                        dt.tree_scroll.set_offset_unclamped(Vec2::ZERO);
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            self.inspector.devtools_mut().sync_search_matches(&snapshot);
                        }
                        return Some(self.mark_devtools_paint());
                    }
                }
                return Some(DirtyFlags::NONE);
            }
            match key {
                AppKey::Backspace => {
                    let popped = self.inspector.devtools_mut().search_query.pop().is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .tree_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            self.inspector.devtools_mut().sync_search_matches(&snapshot);
                        }
                        return Some(self.mark_devtools_paint());
                    }
                    return Some(DirtyFlags::NONE);
                }
                AppKey::Enter => {
                    let has_query = !self.inspector.devtools().search_query.trim().is_empty();
                    if has_query {
                        if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                            if modifiers.shift {
                                let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                            } else {
                                let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                            }
                        }
                        return Some(self.mark_devtools_paint());
                    }
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    return Some(self.mark_devtools_paint());
                }
                AppKey::Escape => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    return Some(self.mark_devtools_paint());
                }
                _ => {
                    // 搜索框聚焦期间消费所有非全局热键的按键，严防泄漏给主应用快捷键或输入框。
                    return Some(DirtyFlags::NONE);
                }
            }
        }

        // 1.5 VRAM 页签搜索框聚焦态：支持退格、Ctrl+V 粘贴、Enter/Escape 失焦。
        if self.devtools_focus_target() == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID) {
            if !pressed {
                return Some(DirtyFlags::NONE);
            }
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'v'))
            {
                if let Some(clip) = self.ctx.clipboard_get() {
                    let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !filtered.is_empty() {
                        let dt = self.inspector.devtools_mut();
                        dt.vram.search_query.push_str(&filtered);
                        dt.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                }
                return Some(DirtyFlags::NONE);
            }
            match key {
                AppKey::Backspace => {
                    let popped = self
                        .inspector
                        .devtools_mut()
                        .vram
                        .search_query
                        .pop()
                        .is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .vram
                            .list_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                    return Some(DirtyFlags::NONE);
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    return Some(self.mark_devtools_paint());
                }
                _ => {
                    return Some(DirtyFlags::NONE);
                }
            }
        }

        // 2. Styles 页签样式过滤框聚焦态：支持退格、Ctrl+V 粘贴、Enter/Escape 失焦。
        if self.devtools_focus_target() == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID) {
            if !pressed {
                return Some(DirtyFlags::NONE);
            }
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'v'))
            {
                if let Some(clip) = self.ctx.clipboard_get() {
                    let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !filtered.is_empty() {
                        let dt = self.inspector.devtools_mut();
                        dt.style_filter.push_str(&filtered);
                        dt.detail_scroll.set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                }
                return Some(DirtyFlags::NONE);
            }
            match key {
                AppKey::Backspace => {
                    let popped = self.inspector.devtools_mut().style_filter.pop().is_some();
                    if popped {
                        self.inspector
                            .devtools_mut()
                            .detail_scroll
                            .set_offset_unclamped(Vec2::ZERO);
                        return Some(self.mark_devtools_paint());
                    }
                    return Some(DirtyFlags::NONE);
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    return Some(self.mark_devtools_paint());
                }
                _ => {
                    return Some(DirtyFlags::NONE);
                }
            }
        }

        // 2b. Console 搜索过滤框聚焦态：支持退格、Ctrl+V 粘贴、Enter/Escape 失焦并消费其余按键。
        if self.devtools_focus_target() == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID) {
            if !pressed {
                return Some(DirtyFlags::NONE);
            }
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'v'))
            {
                if let Some(clip) = self.ctx.clipboard_get() {
                    let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                    if !filtered.is_empty() {
                        let dt = self.inspector.devtools_mut();
                        dt.console_search_query.push_str(&filtered);
                        return Some(self.mark_devtools_paint());
                    }
                }
                return Some(DirtyFlags::NONE);
            }
            match key {
                AppKey::Backspace => {
                    if self
                        .inspector
                        .devtools_mut()
                        .console_search_query
                        .pop()
                        .is_some()
                    {
                        return Some(self.mark_devtools_paint());
                    }
                    return Some(DirtyFlags::NONE);
                }
                AppKey::Escape | AppKey::Enter => {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
                    return Some(self.mark_devtools_paint());
                }
                _ => {
                    return Some(DirtyFlags::NONE);
                }
            }
        }

        // 3. Ctrl+F / Cmd+F（面板聚焦时）：按当前激活面板聚焦对应搜索框。
        if pressed
            && is_primary_mod
            && !modifiers.shift
            && self.devtools_panel_has_focus()
            && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'f'))
        {
            let viewport = self.full_viewport;
            let action = match self.inspector.devtools().active_panel {
                unbound_devtools::DevToolsPanel::Console => {
                    unbound_devtools::DevToolsAction::FocusConsoleSearch(true)
                }
                unbound_devtools::DevToolsPanel::Vram => {
                    unbound_devtools::DevToolsAction::VramFocusSearch(true)
                }
                _ => unbound_devtools::DevToolsAction::FocusSearch(true),
            };
            return Some(self.handle_devtools_action(action, viewport));
        }

        // 3b. Ctrl+L / Cmd+L（Console 面板聚焦时）：清空控制台日志。
        if pressed
            && is_primary_mod
            && !modifiers.shift
            && self.devtools_panel_has_focus()
            && self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console
            && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'l'))
        {
            let viewport = self.full_viewport;
            return Some(
                self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::ClearConsole,
                    viewport,
                ),
            );
        }

        // 4. Ctrl+C / Cmd+C：优先复制 DevTools 面板内非空文本选区，否则若面板聚焦则复制当前选中树节点摘要。
        let is_copy = pressed
            && is_primary_mod
            && !modifiers.shift
            && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'c'));
        if is_copy {
            if let Some(selected_text) = self.inspector.devtools().selected_text() {
                self.ctx.clipboard_set(&selected_text);
                self.inspector.devtools_mut().trigger_copy_feedback();
                return Some(self.mark_devtools_paint());
            }
            if self.devtools_panel_has_focus()
                && self.inspector.devtools().active_panel
                    == unbound_devtools::DevToolsPanel::Console
            {
                let viewport = self.full_viewport;
                return Some(self.handle_devtools_action(
                    unbound_devtools::DevToolsAction::CopyConsoleSelection,
                    viewport,
                ));
            }
            if self.devtools_panel_has_focus() {
                let node_text = self.inspector.last_snapshot().and_then(|snap| {
                    snap.selected
                        .as_ref()
                        .map(unbound_devtools::format_diagnostic_summary)
                        .or_else(|| {
                            let sel_key = self.inspector.devtools().selected_key?;
                            snap.nodes.iter().find(|n| n.key == sel_key).map(|n| {
                                n.display_name
                                    .clone()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| {
                                        if !n.label.trim().is_empty() {
                                            n.label.clone()
                                        } else {
                                            n.tag.clone()
                                        }
                                    })
                            })
                        })
                });
                if let Some(text) = node_text {
                    self.ctx.clipboard_set(&text);
                    self.inspector.devtools_mut().trigger_copy_feedback();
                    return Some(self.mark_devtools_paint());
                }
            }
        }

        // 4b. Console 面板键盘滚动与行导航（Up/Down/PageUp/PageDown/Home/End）。
        let no_ctrl_alt_meta = !modifiers.ctrl && !modifiers.alt && !modifiers.meta;
        if pressed
            && self.devtools_panel_has_focus()
            && no_ctrl_alt_meta
            && self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console
        {
            let step = match key {
                AppKey::Up => Some(-unbound_devtools::CONSOLE_ROW_HEIGHT),
                AppKey::Down => Some(unbound_devtools::CONSOLE_ROW_HEIGHT),
                AppKey::PageUp => Some(-unbound_devtools::CONSOLE_ROW_HEIGHT * 12.0),
                AppKey::PageDown => Some(unbound_devtools::CONSOLE_ROW_HEIGHT * 12.0),
                AppKey::Home => Some(-1_000_000.0),
                AppKey::End => Some(1_000_000.0),
                _ => None,
            };
            if let Some(dy) = step {
                let layout = unbound_devtools::compute_panel_layout(
                    self.inspector.devtools(),
                    self.full_viewport,
                );
                let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
                let content_h = unbound_devtools::compute_console_content_height(
                    &entries,
                    self.inspector.devtools(),
                    layout.detail_rect.size.x,
                );
                let max_scroll = (content_h - layout.detail_rect.size.y).max(0.0);
                let dt = self.inspector.devtools_mut();
                if key == AppKey::End {
                    dt.console_follow_tail = true;
                    dt.console_scroll
                        .set_offset_unclamped(Vec2::new(0.0, max_scroll));
                } else {
                    if matches!(key, AppKey::Up | AppKey::PageUp | AppKey::Home) {
                        dt.console_follow_tail = false;
                    }
                    let base_y = if dt.console_follow_tail {
                        max_scroll
                    } else {
                        dt.console_scroll.offset().y
                    };
                    let next_y = (base_y + dy).clamp(0.0, max_scroll);
                    dt.console_scroll
                        .set_offset_unclamped(Vec2::new(0.0, next_y));
                    if (max_scroll - next_y) <= 4.0 && dy > 0.0 {
                        dt.console_follow_tail = true;
                    }
                }
                return Some(self.mark_devtools_paint());
            }
        }

        // 5. 面板聚焦下的 Elements 树键盘导航（方向键）、`H` 键隐藏选中节点与 `Enter`/`Shift+Enter` 搜索跳转。
        if pressed && self.devtools_panel_has_focus() && no_ctrl_alt_meta {
            match key {
                AppKey::Up if !modifiers.shift => {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        let _ = self.inspector.devtools_mut().navigate_tree_up(&snapshot);
                        return Some(self.mark_devtools_paint());
                    }
                }
                AppKey::Down if !modifiers.shift => {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        let _ = self.inspector.devtools_mut().navigate_tree_down(&snapshot);
                        return Some(self.mark_devtools_paint());
                    }
                }
                AppKey::Left if !modifiers.shift => {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        let _ = self.inspector.devtools_mut().navigate_tree_left(&snapshot);
                        return Some(self.mark_devtools_paint());
                    }
                }
                AppKey::Right if !modifiers.shift => {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        let _ = self.inspector.devtools_mut().navigate_tree_right(&snapshot);
                        return Some(self.mark_devtools_paint());
                    }
                }
                AppKey::Character(c) if c.eq_ignore_ascii_case(&'h') => {
                    if self.inspector.devtools_mut().toggle_hide_selected() {
                        return Some(self.mark_devtools_paint());
                    }
                }
                AppKey::Enter if !self.inspector.devtools().search_query.trim().is_empty() => {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        if modifiers.shift {
                            let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                        } else {
                            let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                        }
                        return Some(self.mark_devtools_paint());
                    }
                }
                _ => {}
            }
        }

        // 6. 非输入框聚焦下的分层 Escape 退栈：Pick 模式 -> 拖拽态 -> 放行给应用自身（绝不误关 DevTools）。
        if pressed && key == AppKey::Escape {
            if self.inspector.devtools().pick_mode {
                self.inspector.devtools_mut().pick_mode = false;
                let _ = self.inspector.clear_pick();
                return Some(self.mark_devtools_paint());
            }
            if self.inspector.devtools().resizing || self.inspector.is_dragging_splitter() {
                self.inspector.cancel_drags();
                return Some(self.mark_devtools_paint());
            }
        }
        None
    }

    /// 处理 DevTools 搜索框与样式过滤框聚焦期间的文本输入隔离（严防泄漏给主应用 `FocusManager` 或输入框）。
    pub(super) fn handle_devtools_text(&mut self, text: &str) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }
        let focus_target = self.devtools_focus_target();
        let search_focused = focus_target == Some(DEVTOOLS_SEARCH_FOCUS_ID);
        let style_focused = focus_target == Some(DEVTOOLS_STYLE_FILTER_FOCUS_ID);
        let console_focused = focus_target == Some(DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID);
        let vram_search_focused = focus_target == Some(DEVTOOLS_VRAM_SEARCH_FOCUS_ID);
        if !search_focused && !style_focused && !console_focused && !vram_search_focused {
            return None;
        }
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return Some(DirtyFlags::NONE);
        }
        if search_focused {
            let dt = self.inspector.devtools_mut();
            dt.search_query.push_str(&filtered);
            dt.tree_scroll.set_offset_unclamped(Vec2::ZERO);
            if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                self.inspector.devtools_mut().sync_search_matches(&snapshot);
            }
        } else if vram_search_focused {
            let dt = self.inspector.devtools_mut();
            dt.vram.search_query.push_str(&filtered);
            dt.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
        } else if style_focused {
            let dt = self.inspector.devtools_mut();
            dt.style_filter.push_str(&filtered);
            dt.detail_scroll.set_offset_unclamped(Vec2::ZERO);
        } else {
            let dt = self.inspector.devtools_mut();
            dt.console_search_query.push_str(&filtered);
        }
        Some(self.mark_devtools_paint())
    }

    /// 在独立 DevTools 窗口中以全窗 `devtools_viewport` 发射面板完整渲染数据包，
    /// 并将面板交互热区注册至独立的 `devtools_undocked_router`。
    pub fn render_undocked_devtools_frame(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
    ) -> DevToolsUndockedFrame {
        let mut icon_atlas = unbound_icons::IconAtlas::new();
        self.render_undocked_devtools_frame_with_icons(
            devtools_viewport,
            scale,
            text_engine,
            glyph_cache,
            &mut icon_atlas,
        )
    }

    /// 在独立 DevTools 窗口中以指定逻辑视口与专属 [`unbound_icons::IconAtlas`] 发射完整渲染帧数据包。
    pub fn render_undocked_devtools_frame_with_icons(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
        icon_atlas: &mut unbound_icons::IconAtlas,
    ) -> DevToolsUndockedFrame {
        if !self.inspector.enabled() {
            self.devtools_undocked_router.set_regions(Vec::new());
            return DevToolsUndockedFrame::default();
        }
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let mut snapshot = self.inspector.last_snapshot().cloned().unwrap_or_default();
        snapshot.viewport = devtools_viewport;
        let console_store = crate::console_capture::ConsoleLogStore::global();
        let console_active =
            self.inspector.devtools().active_panel == unbound_devtools::DevToolsPanel::Console;
        if console_active {
            self.inspector.devtools_mut().console_last_seen_seq = console_store.latest_seq();
            snapshot.console_entries = console_store.snapshot_entries();
        }
        snapshot.console_stats =
            console_store.stats(self.inspector.devtools().console_last_seen_seq);

        self.inspector
            .devtools_mut()
            .sync_default_roots(&snapshot.nodes);
        self.inspector.devtools_mut().sync_search_matches(&snapshot);

        self.devtools_undocked_focus_tree.clear();
        populate_devtools_focus_tree(&mut self.devtools_undocked_focus_tree);
        let _ = self
            .devtools_undocked_focus
            .reconcile(&self.devtools_undocked_focus_tree);
        self.sync_devtools_focus_mirrors();
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: text_engine,
            cache: glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale: safe_scale,
            caret_blink_visible: true,
        };
        let mut panel_out = unbound_devtools::emit_devtools_panel_with_text_ctx(
            &snapshot,
            self.inspector.devtools(),
            &mut text_ctx,
        );
        crate::resolve_widget_output_icons(
            &mut panel_out.output,
            icon_atlas,
            &mut text_ctx,
            safe_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        let mut primitives = Vec::with_capacity(panel_out.output.primitives.len());
        let mut payloads = Vec::with_capacity(panel_out.output.payloads.len());
        let mut clips = Vec::new();
        let mut undocked_regions = Vec::new();
        let merged = merge_devtools_panel_output(
            panel_out,
            &mut primitives,
            &mut payloads,
            &mut clips,
            &mut undocked_regions,
        );
        self.sync_undocked_devtools_semantics(&undocked_regions);
        self.devtools_undocked_router.set_regions(undocked_regions);

        self.inspector.set_last_frame_state(
            snapshot,
            merged.layout,
            merged.tree_content_height,
            merged.detail_content_height,
        );
        self.inspector.set_last_scroll_areas(merged.scroll_areas);
        self.inspector.sync_emitted_panel_state(
            merged.selectable_spans,
            merged.context_menu_rect,
            merged.context_menu_item_rects,
        );
        self.inspector.devtools_mut().decay_copy_feedback_on_frame();

        let mut atlas_uploads: Vec<AtlasUpload> = glyph_cache
            .take_updates()
            .into_iter()
            .map(|update| {
                let kind = match update.target {
                    unbound_text::AtlasTarget::Coverage => unbound_gpu::atlas::AtlasKind::R8,
                    unbound_text::AtlasTarget::Color => unbound_gpu::atlas::AtlasKind::Rgba8,
                };
                AtlasUpload {
                    kind,
                    layer: update.layer,
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data,
                }
            })
            .collect();
        for upload in icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                unbound_icons::IconAtlasFormat::R8 => unbound_gpu::atlas::AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            atlas_uploads.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }
        DevToolsUndockedFrame {
            primitives,
            payloads,
            clips,
            atlas_uploads,
            vram_preview_binding: merged.vram_preview_binding,
            vram_preview_primitive_index: merged.vram_preview_primitive_index,
        }
    }

    /// 在独立 DevTools 窗口中以全窗 `devtools_viewport` 发射面板图元并将面板热区注册至独立路由器。
    /// 将独立 DevTools 窗口当前帧的交互热区与焦点态增量同步至 `devtools_undocked_semantics`。
    fn sync_undocked_devtools_semantics(&mut self, regions: &[unbound_input::HitRegion]) {
        self.devtools_undocked_semantics.begin_frame(ROOT);
        if self.devtools_undocked_semantics.get(ROOT).is_none() {
            self.devtools_undocked_semantics.upsert(
                ROOT,
                unbound_a11y::A11yNode::new(Role::Window, String::new(), Rect::ZERO),
            );
        }
        let mut children = Vec::new();
        let mut seen = FxHashSet::default();
        for region in regions {
            let key = region.node;
            if key == 0 || key == ROOT || !seen.insert(key) {
                continue;
            }
            let Some(decoded) = unbound_devtools::decode_devtools_key(key) else {
                continue;
            };
            let mut base_actions = A11yActions::single(A11yAction::Focus);
            base_actions.insert(A11yAction::Click);
            let (role, label, focusable, actions) = match decoded {
                unbound_devtools::DevToolsHitTarget::SearchBox
                | unbound_devtools::DevToolsHitTarget::StyleFilterBox => {
                    let mut text_actions = base_actions;
                    text_actions.insert(A11yAction::SetValue);
                    (Role::TextInput, format!("{decoded:?}"), true, text_actions)
                }
                unbound_devtools::DevToolsHitTarget::Tab(_) => {
                    (Role::Tab, format!("{decoded:?}"), true, base_actions)
                }
                unbound_devtools::DevToolsHitTarget::Panel => (
                    Role::GenericContainer,
                    "DevTools Panel".to_owned(),
                    false,
                    A11yActions::NONE,
                ),
                _ => (Role::Button, format!("{decoded:?}"), true, base_actions),
            };
            let mut node = unbound_a11y::A11yNode::new(role, label, region.bounds);
            node.focusable = focusable;
            node.actions = actions;
            self.devtools_undocked_semantics.upsert(key, node);
            children.push(key);
        }
        self.devtools_undocked_semantics
            .set_children(ROOT, &children);
        let focused = self.devtools_undocked_focus.focused().map(FocusId::raw);
        let active = self.devtools_undocked_focus.window_active();
        self.devtools_undocked_semantics.sync_focus(focused, active);
        self.devtools_undocked_semantics.end_frame();
    }

    /// 取出独立 DevTools 窗口待推送给平台无障碍栈的增量 `TreeUpdate`（出口按 DPI 缩放并回填根标题）。
    pub fn take_devtools_accessibility_update(
        &mut self,
        scale_factor: f32,
        window_title: &str,
        logical_size: (f32, f32),
    ) -> Option<accesskit::TreeUpdate> {
        let root = self.devtools_undocked_semantics.root();
        self.devtools_undocked_semantics.get(root)?;
        self.devtools_undocked_semantics.take_accessibility_update(
            scale_factor,
            window_title,
            logical_size,
        )
    }

    /// 处理平台路由至独立 DevTools 窗口的入站无障碍动作（焦点严守 `devtools_undocked_focus` 单一真相源）。
    pub fn handle_undocked_devtools_a11y_action(
        &mut self,
        target: u64,
        action: A11yAction,
        _value: Option<String>,
    ) -> bool {
        match action {
            A11yAction::Focus => {
                let fid = FocusId::new(target);
                let changed = if self.devtools_undocked_focus_tree.is_focusable(fid) {
                    self.devtools_undocked_focus
                        .request_focus_in_tree(
                            &self.devtools_undocked_focus_tree,
                            fid,
                            FocusCause::Programmatic,
                        )
                        .is_some()
                } else {
                    self.devtools_undocked_focus
                        .request_focus(fid, FocusCause::Programmatic);
                    true
                };
                if changed {
                    self.sync_devtools_focus_mirrors();
                }
                changed
            }
            A11yAction::Blur => {
                let changed = self.devtools_undocked_focus.blur().is_some();
                if changed {
                    self.sync_devtools_focus_mirrors();
                }
                changed
            }
            A11yAction::Click => {
                let Some(bounds) = self
                    .devtools_undocked_semantics
                    .get(target)
                    .map(|n| n.bounds)
                else {
                    return false;
                };
                let center = Vec2::new(
                    bounds.origin.x + bounds.size.x * 0.5,
                    bounds.origin.y + bounds.size.y * 0.5,
                );
                let dt_viewport = self
                    .inspector
                    .last_snapshot()
                    .map_or(Vec2::new(640.0, 480.0), |s| s.viewport);
                let moved = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::CursorMoved {
                        x: f64::from(center.x),
                        y: f64::from(center.y),
                    },
                    dt_viewport,
                );
                let pressed = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::MouseInput {
                        button: unbound_platform::MouseButton::Left,
                        state: unbound_platform::ButtonState::Pressed,
                    },
                    dt_viewport,
                );
                let released = self.handle_undocked_devtools_window_event(
                    &unbound_platform::PlatformEvent::MouseInput {
                        button: unbound_platform::MouseButton::Left,
                        state: unbound_platform::ButtonState::Released,
                    },
                    dt_viewport,
                );
                moved || pressed || released
            }
            _ => false,
        }
    }

    pub fn render_undocked_devtools_primitives(
        &mut self,
        devtools_viewport: Vec2,
        scale: f32,
        text_engine: &mut TextEngine,
        glyph_cache: &mut GlyphCache,
    ) -> Vec<GpuPrimitiveInstance> {
        self.render_undocked_devtools_frame(devtools_viewport, scale, text_engine, glyph_cache)
            .primitives
    }

    /// 将发往独立 DevTools 原生窗口的 [`unbound_platform::PlatformEvent`] 路由给内部检查器。
    ///
    /// 调用方须确保 `CursorMoved` 坐标已转换为独立 DevTools 窗口内的逻辑像素坐标；
    /// 返回 `true` 表示事件触发了 DevTools 状态变化并需要重绘独立窗口或宿主高亮层。
    pub fn handle_undocked_devtools_window_event(
        &mut self,
        event: &unbound_platform::PlatformEvent,
        devtools_viewport: Vec2,
    ) -> bool {
        if !self.inspector.enabled() {
            return false;
        }
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), devtools_viewport);
        match event {
            unbound_platform::PlatformEvent::CloseRequested => {
                self.inspector.close();
                self.ctx.devtools_open = false;
                self.sync_devtools_perf_consumer();
                self.sync_devtools_content_viewport();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                true
            }
            unbound_platform::PlatformEvent::CursorMoved { x, y } => {
                let pos = Vec2::new(*x as f32, *y as f32);
                self.devtools_undocked_pointer = pos;
                self.devtools_undocked_router.set_last_position(pos);

                if let Some((origin, start_ratio)) = self.inspector.splitter_drag_origin() {
                    let avail_w = (layout.tree_rect.size.x + layout.detail_rect.size.x).max(1.0);
                    let next_ratio = start_ratio + (pos.x - origin.x) / avail_w;
                    self.inspector.devtools_mut().set_split_ratio(next_ratio);
                    return true;
                }
                if self.inspector.is_dragging_scrollbar() {
                    return self.update_devtools_scrollbar_drag(pos);
                }
                if let Some(last_pos) = self.vram_pan_last_pos {
                    let delta = pos - last_pos;
                    self.vram_pan_last_pos = Some(pos);
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::VramPreviewPanDelta(delta),
                        devtools_viewport,
                    );
                    return true;
                }
                if self
                    .inspector
                    .devtools()
                    .text_selection
                    .is_some_and(|sel| sel.dragging)
                {
                    return self.update_devtools_text_selection_drag(pos.x);
                }
                let hit = self.devtools_undocked_router.pick(pos).map(|r| r.node);
                if self.inspector.devtools().context_menu.open {
                    let next_hover = hit.and_then(|key| {
                        let unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx) =
                            unbound_devtools::decode_devtools_key(key)?
                        else {
                            return None;
                        };
                        self.inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(idx)
                            .filter(|item| item.enabled)
                            .map(|_| idx)
                    });
                    let changed =
                        self.inspector.devtools().context_menu.hovered_index != next_hover;
                    if changed {
                        self.inspector.devtools_mut().context_menu.hovered_index = next_hover;
                    }
                    return changed;
                }
                let ctrl_hover_changed = self.inspector.devtools().hovered_key != hit;
                if ctrl_hover_changed {
                    self.inspector.devtools_mut().hovered_key = hit;
                }
                let next_tree_hover = hit.and_then(|key| {
                    let unbound_devtools::DevToolsHitTarget::TreeRow(node_idx) =
                        unbound_devtools::decode_devtools_key(key)?
                    else {
                        return None;
                    };
                    self.inspector
                        .last_snapshot()
                        .and_then(|snap| snap.nodes.get(node_idx).map(|n| n.key))
                });
                let changed = self.inspector.devtools().hovered_tree_key != next_tree_hover;
                if changed {
                    self.inspector.devtools_mut().apply_action(
                        unbound_devtools::DevToolsAction::HoverNode(next_tree_hover),
                        devtools_viewport,
                    );
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                let vram_hover_changed = self.update_vram_hover_from_hit(hit);
                changed || ctrl_hover_changed || vram_hover_changed
            }
            unbound_platform::PlatformEvent::MouseInput { state, button } => {
                let ptr_btn = match button {
                    unbound_platform::MouseButton::Left => PointerButton::Left,
                    unbound_platform::MouseButton::Right => PointerButton::Right,
                    unbound_platform::MouseButton::Middle => PointerButton::Middle,
                    unbound_platform::MouseButton::Back => PointerButton::Back,
                    unbound_platform::MouseButton::Forward => PointerButton::Forward,
                    unbound_platform::MouseButton::Other(_) => return false,
                };
                let pos = self.devtools_undocked_pointer;
                if *state == unbound_platform::ButtonState::Released {
                    if ptr_btn == PointerButton::Left && self.vram_pan_last_pos.take().is_some() {
                        return true;
                    }
                    if ptr_btn == PointerButton::Left
                        && (self.inspector.devtools().resizing
                            || self.inspector.is_dragging_splitter()
                            || self.inspector.is_dragging_scrollbar())
                    {
                        self.inspector.cancel_drags();
                        return true;
                    }
                    if ptr_btn == PointerButton::Left
                        && self
                            .inspector
                            .devtools()
                            .text_selection
                            .is_some_and(|sel| sel.dragging)
                    {
                        if let Some(sel) = self.inspector.devtools_mut().text_selection.as_mut() {
                            sel.dragging = false;
                        }
                        return true;
                    }
                    return false;
                }

                if !self.devtools_panel_has_focus() {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Pointer);
                }
                let raw_hit_key = self.devtools_undocked_router.pick(pos).map(|r| r.node);
                let target = raw_hit_key.and_then(unbound_devtools::decode_devtools_key);

                if self.inspector.devtools().context_menu.open {
                    match ptr_btn {
                        PointerButton::Left => match target {
                            Some(unbound_devtools::DevToolsHitTarget::ContextMenuItem(idx)) => {
                                let maybe_action = self
                                    .inspector
                                    .devtools()
                                    .context_menu
                                    .items
                                    .get(idx)
                                    .and_then(|item| item.enabled.then_some(item.action));
                                if let Some(action) = maybe_action {
                                    self.execute_devtools_context_action(action);
                                    self.inspector.devtools_mut().close_context_menu();
                                    return true;
                                }
                                return false;
                            }
                            Some(unbound_devtools::DevToolsHitTarget::ContextMenu) => return false,
                            _ => {
                                self.inspector.devtools_mut().close_context_menu();
                                return true;
                            }
                        },
                        PointerButton::Right => {
                            self.inspector.devtools_mut().close_context_menu();
                        }
                        _ => {
                            self.inspector.devtools_mut().close_context_menu();
                            return true;
                        }
                    }
                }

                if ptr_btn == PointerButton::Right {
                    return self.handle_devtools_panel_right_click(target, pos, devtools_viewport)
                        != DirtyFlags::NONE;
                }
                if ptr_btn != PointerButton::Left {
                    return false;
                }
                if let Some(hit_key) = raw_hit_key
                    && self.try_handle_devtools_scrollbar_down(hit_key, pos)
                {
                    return true;
                }
                self.dispatch_devtools_panel_left_click(target, pos, devtools_viewport)
            }
            unbound_platform::PlatformEvent::MouseWheel { delta_x, delta_y } => {
                let pos = self.devtools_undocked_pointer;
                let delta = Vec2::new(*delta_x as f32, *delta_y as f32);
                self.apply_devtools_wheel_with_layout(pos, delta, layout)
                    .is_some()
            }
            unbound_platform::PlatformEvent::ModifiersChanged(mods) => {
                self.devtools_undocked_modifiers = Modifiers {
                    shift: mods.shift,
                    ctrl: mods.control,
                    alt: mods.alt,
                    meta: mods.meta,
                };
                false
            }
            unbound_platform::PlatformEvent::KeyInput { state, key, .. } => {
                if !self.devtools_panel_has_focus() {
                    self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Pointer);
                }
                let pressed = *state == unbound_platform::ButtonState::Pressed;
                let mods = self.devtools_undocked_modifiers;
                let app_key = translate_platform_key_for_devtools(key);
                if pressed {
                    let no_mods = !mods.ctrl && !mods.shift && !mods.alt && !mods.meta;
                    if no_mods && matches!(app_key, AppKey::F(12)) {
                        self.inspector.close();
                        self.ctx.devtools_open = false;
                        self.sync_devtools_content_viewport();
                        self.force_rebuild = true;
                        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return true;
                    }
                }
                if let Some(flags) = self.handle_devtools_key(app_key, pressed, mods)
                    && flags != DirtyFlags::NONE
                {
                    return true;
                }
                if pressed
                    && !mods.ctrl
                    && !mods.alt
                    && !mods.meta
                    && let unbound_platform::PlatformKey::Character(text) = key
                    && let Some(flags) = self.handle_devtools_text(text)
                {
                    return flags != DirtyFlags::NONE;
                }
                false
            }
            unbound_platform::PlatformEvent::Ime(unbound_platform::ImeEvent::Commit(text)) => self
                .handle_devtools_text(text)
                .is_some_and(|flags| flags != DirtyFlags::NONE),
            unbound_platform::PlatformEvent::Focused(false) => {
                let dt = self.inspector.devtools_mut();
                let hover_cleared = dt.hovered_key.take().is_some();
                let tree_cleared = dt.hovered_tree_key.take().is_some();
                if tree_cleared {
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                hover_cleared || tree_cleared
            }
            unbound_platform::PlatformEvent::CaptureLost => {
                self.vram_pan_last_pos = None;
                self.inspector.cancel_drags();
                let dt = self.inspector.devtools_mut();
                dt.hovered_key = None;
                if let Some(sel) = dt.text_selection.as_mut() {
                    sel.dragging = false;
                }
                true
            }
            _ => false,
        }
    }

    /// 消费 `AppContext` 侧排队的 UI DevTools 策略覆写与动作请求，并同步只读镜像字段。
    pub(super) fn sync_devtools_context_overrides(&mut self) {
        if let Some(policy) = self.ctx.pending_devtools_policy.take() {
            self.set_devtools_policy(policy);
        }
        if self.ctx.pending_devtools_toggle {
            self.ctx.pending_devtools_toggle = false;
            let _ = self.toggle_devtools();
        }
        if self.ctx.pending_devtools_pick {
            self.ctx.pending_devtools_pick = false;
            let _ = self.toggle_devtools_pick();
        }
        if let Some(pos) = self.ctx.pending_devtools_inspect_at.take() {
            let _ = self.inspect_at(pos);
        }
        if let Some(snapshot) = self.ctx.pending_devtools_layout_snapshot.take() {
            self.apply_devtools_layout_snapshot(&snapshot);
        }
        self.ctx.devtools_open = self.inspector.enabled();
        self.ctx.devtools_policy = self.devtools_policy;
        self.ctx.devtools_layout_snapshot = self.inspector.devtools().layout_snapshot();
    }
}

/// 推进 [`unbound_devtools::DevToolsState`] 内当前文本选区的拖选焦点位置，返回选区是否变化。
fn update_text_selection_drag_state(
    devtools: &mut unbound_devtools::DevToolsState,
    pointer_x: f32,
) -> bool {
    let Some(mut sel) = devtools.text_selection else {
        return false;
    };
    let Some(span) = devtools
        .selectable_spans
        .iter()
        .find(|s| s.id == sel.span_id)
    else {
        return false;
    };
    let next_focus = span.hit_char_index(pointer_x);
    if next_focus == sel.focus {
        return false;
    }
    sel.focus = next_focus;
    devtools.text_selection = Some(sel);
    if sel.focus != sel.anchor {
        devtools.last_span_click = None;
    }
    true
}

/// 停靠与独立窗口合流 [`unbound_devtools::DevToolsPanelOutput`] 后提取的元数据与滚动区真源。
pub(crate) struct MergedDevToolsPanel {
    pub(crate) vram_preview_primitive_index: Option<usize>,
    pub(crate) vram_preview_binding: Option<unbound_devtools::VramPreviewBinding>,
    pub(crate) layout: unbound_devtools::DevToolsPanelLayout,
    pub(crate) tree_content_height: f32,
    pub(crate) detail_content_height: f32,
    pub(crate) selectable_spans: Vec<unbound_devtools::DevToolsSelectableSpan>,
    pub(crate) context_menu_rect: Rect,
    pub(crate) context_menu_item_rects: Vec<Rect>,
    pub(crate) scroll_areas: Vec<unbound_widgets::scroll::ScrollableArea>,
}

/// 将 [`unbound_devtools::DevToolsPanelOutput`] 统一合流至目标图元/载荷/裁剪/热区列表（停靠与独立窗口共用）：
/// 1. 使用 `WidgetOutput::primitive_uses_payload` 重定位全部载荷索引（覆盖 `Glyph`/`GlyphColor`/`Image`/`CHECKERBOARD`/渐变等）；
/// 2. 完整合流 `clips` 与 `overlays`，保留图元已有局部裁剪并仅对未裁剪的树/详情区图元注入区域裁剪；
/// 3. 透传 `scroll_areas` 供统一 6 区滚轮与滚动条交互内核消费。
pub(crate) fn merge_devtools_panel_output(
    panel_out: unbound_devtools::DevToolsPanelOutput,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_payloads: &mut Vec<unbound_gpu::GpuPayload>,
    dst_clips: &mut Vec<GpuClipNode>,
    dst_regions: &mut Vec<unbound_input::HitRegion>,
) -> MergedDevToolsPanel {
    let prim_base = dst_primitives.len();
    let clip_base = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE.saturating_sub(1));
    dst_clips.extend(panel_out.output.clips);

    let tree_clip_idx =
        if panel_out.tree_clip_rect.size.x > 0.0 && panel_out.tree_clip_rect.size.y > 0.0 {
            let r = panel_out.tree_clip_rect;
            let idx = dst_clips.len() as u32;
            dst_clips.push(GpuClipNode::from_aabb([
                r.origin.x,
                r.origin.y,
                r.max().x,
                r.max().y,
            ]));
            idx
        } else {
            CLIP_NONE
        };
    let detail_clip_idx =
        if panel_out.detail_clip_rect.size.x > 0.0 && panel_out.detail_clip_rect.size.y > 0.0 {
            let r = panel_out.detail_clip_rect;
            let idx = dst_clips.len() as u32;
            dst_clips.push(GpuClipNode::from_aabb([
                r.origin.x,
                r.origin.y,
                r.max().x,
                r.max().y,
            ]));
            idx
        } else {
            CLIP_NONE
        };

    let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
    dst_payloads.extend(panel_out.output.payloads);

    for (idx, mut prim) in panel_out.output.primitives.into_iter().enumerate() {
        if payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim) {
            prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
        }
        if prim.clip_idx != CLIP_NONE {
            if clip_base != 0 {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
        } else if panel_out.tree_primitive_range.contains(&idx) {
            prim.clip_idx = tree_clip_idx;
        } else if panel_out.detail_primitive_range.contains(&idx) {
            prim.clip_idx = detail_clip_idx;
        }
        dst_primitives.push(prim);
    }

    if let Some(hit) = panel_out.output.hit {
        dst_regions.push(hit);
    }
    dst_regions.extend(panel_out.output.sub_hits);

    for ov in panel_out.output.overlays {
        let ov_payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
        dst_payloads.extend(ov.payloads);
        for mut prim in ov.primitives {
            if ov_payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
            {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(ov_payload_base);
            }
            if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
            dst_primitives.push(prim);
        }
        dst_regions.extend(ov.hits);
    }

    MergedDevToolsPanel {
        vram_preview_primitive_index: panel_out
            .vram_preview_primitive_index
            .map(|rel_idx| prim_base + rel_idx),
        vram_preview_binding: panel_out.vram_preview_binding,
        layout: panel_out.layout,
        tree_content_height: panel_out.tree_content_height,
        detail_content_height: panel_out.detail_content_height,
        selectable_spans: panel_out.selectable_spans,
        context_menu_rect: panel_out.context_menu_rect,
        context_menu_item_rects: panel_out.context_menu_item_rects,
        scroll_areas: panel_out.output.scroll_areas.into_vec(),
    }
}

/// 读取 DevTools 6 个可滚动区域中指定 `owner_key` 的当前纵向偏移。
fn devtools_scroll_offset_y(
    devtools: &unbound_devtools::DevToolsState,
    owner_key: u64,
    max_scroll: f32,
) -> Option<f32> {
    if owner_key == unbound_devtools::devtools_tree_scroll_key() {
        Some(devtools.tree_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_detail_scroll_key() {
        Some(devtools.detail_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_console_scroll_key() {
        Some(if devtools.console_follow_tail {
            max_scroll
        } else {
            devtools.console_scroll.offset().y.clamp(0.0, max_scroll)
        })
    } else if owner_key == unbound_devtools::devtools_perf_scroll_key() {
        let cur = if devtools.perf_scroll_y.is_finite() {
            devtools.perf_scroll_y
        } else {
            0.0
        };
        Some(cur.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_vram_list_scroll_key() {
        Some(devtools.vram.list_scroll.offset().y.clamp(0.0, max_scroll))
    } else if owner_key == unbound_devtools::devtools_vram_props_scroll_key() {
        Some(devtools.vram.props_scroll.offset().y.clamp(0.0, max_scroll))
    } else {
        None
    }
}

/// 写入 DevTools 6 个可滚动区域中指定 `owner_key` 的纵向偏移，并维护 Console 尾部跟随状态。
fn set_devtools_scroll_offset_y(
    devtools: &mut unbound_devtools::DevToolsState,
    owner_key: u64,
    next_y: f32,
    max_scroll: f32,
    step_y: Option<f32>,
) -> bool {
    let clamped = next_y.clamp(0.0, max_scroll);
    if owner_key == unbound_devtools::devtools_tree_scroll_key() {
        let changed = (devtools.tree_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .tree_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_detail_scroll_key() {
        let changed = (devtools.detail_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .detail_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_console_scroll_key() {
        let prev_follow = devtools.console_follow_tail;
        let prev_y = devtools.console_scroll.offset().y;
        devtools
            .console_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        if step_y.is_some_and(|s| s < 0.0) || (max_scroll - clamped) > 4.0 {
            devtools.console_follow_tail = false;
        } else if (max_scroll - clamped) <= 4.0 {
            devtools.console_follow_tail = true;
        }
        (prev_y - clamped).abs() > 1e-3 || prev_follow != devtools.console_follow_tail
    } else if owner_key == unbound_devtools::devtools_perf_scroll_key() {
        let changed = (devtools.perf_scroll_y - clamped).abs() > 1e-3;
        devtools.perf_scroll_y = clamped;
        changed
    } else if owner_key == unbound_devtools::devtools_vram_list_scroll_key() {
        let changed = (devtools.vram.list_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .vram
            .list_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else if owner_key == unbound_devtools::devtools_vram_props_scroll_key() {
        let changed = (devtools.vram.props_scroll.offset().y - clamped).abs() > 1e-3;
        devtools
            .vram
            .props_scroll
            .set_offset_unclamped(Vec2::new(0.0, clamped));
        changed
    } else {
        false
    }
}

/// 基于指定面板布局对 [`unbound_devtools::DevToolsState`] 的树区或详情区执行滚轮滚动；
/// 返回 `true` 表示指针落于面板内且事件已被消费。
#[cfg(test)]
fn apply_devtools_wheel_to_state(
    devtools: &mut unbound_devtools::DevToolsState,
    pos: Vec2,
    delta: Vec2,
    layout: unbound_devtools::DevToolsPanelLayout,
    tree_content_height: f32,
    detail_content_height: f32,
) -> bool {
    apply_devtools_wheel_to_state_with_areas(
        devtools,
        pos,
        delta,
        layout,
        tree_content_height,
        detail_content_height,
        &[],
    )
}

/// 基于最近一帧发射的统一 `scroll_areas`（为空时按布局真源回退）执行 6 区滚轮滚动；
/// 返回 `true` 表示指针落于面板内且事件已被消费。
fn apply_devtools_wheel_to_state_with_areas(
    devtools: &mut unbound_devtools::DevToolsState,
    pos: Vec2,
    delta: Vec2,
    layout: unbound_devtools::DevToolsPanelLayout,
    tree_content_height: f32,
    detail_content_height: f32,
    scroll_areas: &[unbound_widgets::scroll::ScrollableArea],
) -> bool {
    if !layout.panel_rect.contains_point(pos) {
        return false;
    }

    let step_y = -delta.y * 44.0;
    if !step_y.is_finite() {
        return true;
    }

    // 1. 优先消费最近一帧面板发射产出的统一 `scroll_areas` 真源（精准匹配 list_viewport / props_body_rect）。
    if let Some(area) = scroll_areas
        .iter()
        .rev()
        .find(|a| a.viewport.contains_point(pos))
    {
        let max_scroll = area.to_scroll_view_desc().max_offset().y;
        if let Some(cur_y) = devtools_scroll_offset_y(devtools, area.id, max_scroll) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                area.id,
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
            return true;
        }
    }

    // 2. VRAM 面板特殊区处理：表头/属性标题条内滚轮仍路由至对应列表/属性区，预览画布区执行缩放。
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Vram {
        let props_rect = unbound_devtools::vram_props_area_rect(&layout);
        let props_body = unbound_devtools::vram_props_body_rect(&layout);
        if layout.tree_rect.contains_point(pos) {
            let max_scroll = scroll_areas
                .iter()
                .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
                .map(|a| a.to_scroll_view_desc().max_offset().y)
                .unwrap_or_else(|| {
                    let header_h =
                        if devtools.vram.view_mode == unbound_devtools::VramViewMode::List {
                            22.0
                        } else {
                            0.0
                        };
                    let list_vp = Rect::new(
                        layout.tree_rect.origin.x,
                        layout.tree_rect.origin.y + header_h,
                        layout.tree_rect.size.x,
                        (layout.tree_rect.size.y - header_h).max(0.0),
                    );
                    devtools
                        .vram_list_scrollable_area(
                            unbound_devtools::devtools_vram_list_scroll_key(),
                            list_vp,
                            tree_content_height,
                        )
                        .to_scroll_view_desc()
                        .max_offset()
                        .y
                });
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_vram_list_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_vram_list_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        } else if props_rect.contains_point(pos) {
            let max_scroll = scroll_areas
                .iter()
                .find(|a| a.id == unbound_devtools::devtools_vram_props_scroll_key())
                .map(|a| a.to_scroll_view_desc().max_offset().y)
                .unwrap_or_else(|| {
                    devtools
                        .vram_props_scrollable_area(
                            unbound_devtools::devtools_vram_props_scroll_key(),
                            props_body,
                            detail_content_height,
                        )
                        .to_scroll_view_desc()
                        .max_offset()
                        .y
                });
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_vram_props_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_vram_props_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        } else if layout.detail_rect.contains_point(pos) {
            let preview_h = (layout.detail_rect.size.y - props_rect.size.y).max(1.0);
            let canvas_center = Vec2::new(
                layout.detail_rect.origin.x + layout.detail_rect.size.x * 0.5,
                layout.detail_rect.origin.y + preview_h * 0.5,
            );
            let cursor_rel = pos - canvas_center;
            let factor = if delta.y.is_finite() {
                1.15_f32.powf(delta.y.clamp(-4.0, 4.0))
            } else {
                1.0
            };
            devtools.apply_action(
                unbound_devtools::DevToolsAction::VramPreviewZoomAt { factor, cursor_rel },
                layout.panel_rect.size,
            );
        }
        return true;
    }

    // 3. 无 `scroll_areas` 缓存时的布局回退（如单元测试直接调用 `apply_devtools_wheel_to_state`）。
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Console {
        if layout.detail_rect.contains_point(pos) {
            let max_scroll = (detail_content_height - layout.detail_rect.size.y).max(0.0);
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_console_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_console_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        }
        return true;
    }
    if devtools.active_panel == unbound_devtools::DevToolsPanel::Performance {
        if layout.detail_rect.contains_point(pos) {
            let max_scroll = (detail_content_height - layout.detail_rect.size.y).max(0.0);
            if let Some(cur_y) = devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_perf_scroll_key(),
                max_scroll,
            ) {
                let _ = set_devtools_scroll_offset_y(
                    devtools,
                    unbound_devtools::devtools_perf_scroll_key(),
                    cur_y + step_y,
                    max_scroll,
                    Some(step_y),
                );
            }
        }
        return true;
    }
    if layout.tree_rect.contains_point(pos) {
        let max_scroll = devtools
            .tree_scrollable_area(
                unbound_devtools::devtools_tree_scroll_key(),
                layout.tree_rect,
                tree_content_height,
            )
            .to_scroll_view_desc()
            .max_offset()
            .y;
        if let Some(cur_y) = devtools_scroll_offset_y(
            devtools,
            unbound_devtools::devtools_tree_scroll_key(),
            max_scroll,
        ) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_tree_scroll_key(),
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
        }
    } else if layout.detail_rect.contains_point(pos) {
        let max_scroll = devtools
            .detail_scrollable_area(
                unbound_devtools::devtools_detail_scroll_key(),
                layout.detail_rect,
                detail_content_height,
            )
            .to_scroll_view_desc()
            .max_offset()
            .y;
        if let Some(cur_y) = devtools_scroll_offset_y(
            devtools,
            unbound_devtools::devtools_detail_scroll_key(),
            max_scroll,
        ) {
            let _ = set_devtools_scroll_offset_y(
                devtools,
                unbound_devtools::devtools_detail_scroll_key(),
                cur_y + step_y,
                max_scroll,
                Some(step_y),
            );
        }
    }
    true
}

/// 将平台层 [`unbound_platform::PlatformKey`] 转换为 DevTools 独立窗口使用的 [`AppKey`]。
fn translate_platform_key_for_devtools(key: &unbound_platform::PlatformKey) -> AppKey {
    match key {
        unbound_platform::PlatformKey::Named(name) => match name.as_str() {
            "Enter" => AppKey::Enter,
            "Tab" => AppKey::Tab,
            "Backspace" => AppKey::Backspace,
            "Delete" => AppKey::Delete,
            "Escape" => AppKey::Escape,
            "Space" | " " => AppKey::Space,
            "ArrowLeft" => AppKey::Left,
            "ArrowRight" => AppKey::Right,
            "ArrowUp" => AppKey::Up,
            "ArrowDown" => AppKey::Down,
            "Home" => AppKey::Home,
            "End" => AppKey::End,
            "PageUp" => AppKey::PageUp,
            "PageDown" => AppKey::PageDown,
            other => {
                if let Some(num) = other.strip_prefix('F').and_then(|s| s.parse::<u8>().ok()) {
                    AppKey::F(num)
                } else {
                    AppKey::Character('\0')
                }
            }
        },
        unbound_platform::PlatformKey::Character(text) => text
            .chars()
            .next()
            .map_or(AppKey::Character('\0'), AppKey::Character),
        unbound_platform::PlatformKey::Other(_) => AppKey::Character('\0'),
    }
}

#[cfg(test)]
mod tests {
    use unbound_devtools::{
        DevToolsSelectableSpan, DevToolsSpanClickRecord, DevToolsSpanSection, DevToolsState,
        DevToolsTextSelection, compute_panel_layout,
    };
    use unbound_math::{Rect, Vec2};
    use unbound_platform::PlatformKey;

    use unbound_gpu::{GpuClipNode, GpuPrimitiveInstance, ManagedExternalTextureDesc};

    use super::{
        apply_devtools_wheel_to_state, apply_devtools_wheel_to_state_with_areas,
        merge_devtools_panel_output, translate_platform_key_for_devtools,
        update_text_selection_drag_state,
    };
    use crate::AppKey;

    #[test]
    fn translate_platform_key_maps_named_navigation_and_function_keys() {
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Enter".to_owned())),
            AppKey::Enter
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Tab".to_owned())),
            AppKey::Tab
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Backspace".to_owned())),
            AppKey::Backspace
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Delete".to_owned())),
            AppKey::Delete
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Escape".to_owned())),
            AppKey::Escape
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Space".to_owned())),
            AppKey::Space
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named(" ".to_owned())),
            AppKey::Space
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowLeft".to_owned())),
            AppKey::Left
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowRight".to_owned())),
            AppKey::Right
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowUp".to_owned())),
            AppKey::Up
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("ArrowDown".to_owned())),
            AppKey::Down
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Home".to_owned())),
            AppKey::Home
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("End".to_owned())),
            AppKey::End
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("PageUp".to_owned())),
            AppKey::PageUp
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("PageDown".to_owned())),
            AppKey::PageDown
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F1".to_owned())),
            AppKey::F(1)
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F12".to_owned())),
            AppKey::F(12)
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("F999".to_owned())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Named("Unknown".to_owned())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character("a".to_owned())),
            AppKey::Character('a')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character("xy".to_owned())),
            AppKey::Character('x')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Character(String::new())),
            AppKey::Character('\0')
        );
        assert_eq!(
            translate_platform_key_for_devtools(&PlatformKey::Other(42)),
            AppKey::Character('\0')
        );
    }

    #[test]
    fn apply_devtools_wheel_isolates_outside_panel_tree_and_detail() {
        let mut state = DevToolsState::new();
        let layout = compute_panel_layout(&state, Vec2::new(1280.0, 800.0));

        // 面板外滚轮不消费、不改动任何滚动偏移。
        let consumed_outside = apply_devtools_wheel_to_state(
            &mut state,
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(!consumed_outside);
        assert!(state.tree_scroll.offset().y.abs() < 1e-6);
        assert!(state.detail_scroll.offset().y.abs() < 1e-6);

        // 树区内滚轮仅推进 tree_scroll，不影响 detail_scroll。
        let consumed_tree = apply_devtools_wheel_to_state(
            &mut state,
            layout.tree_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_tree);
        let tree_y = state.tree_scroll.offset().y;
        assert!(tree_y > 0.0);
        assert!(state.detail_scroll.offset().y.abs() < 1e-6);

        // 详情区内滚轮仅推进 detail_scroll，不改变 tree_scroll。
        let consumed_detail = apply_devtools_wheel_to_state(
            &mut state,
            layout.detail_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_detail);
        assert!((state.tree_scroll.offset().y - tree_y).abs() < 1e-6);
        let detail_y = state.detail_scroll.offset().y;
        assert!(detail_y > 0.0);

        // 面板内工具栏区域仍消费滚轮防止穿透宿主，但不改动两个滚动区。
        let consumed_toolbar = apply_devtools_wheel_to_state(
            &mut state,
            layout.toolbar_rect.center(),
            Vec2::new(0.0, -1.0),
            layout,
            2000.0,
            2000.0,
        );
        assert!(consumed_toolbar);
        assert!((state.tree_scroll.offset().y - tree_y).abs() < 1e-6);
        assert!((state.detail_scroll.offset().y - detail_y).abs() < 1e-6);
    }

    #[test]
    fn update_text_selection_drag_state_updates_focus_and_clears_click_record() {
        let mut state = DevToolsState::new();
        state.selectable_spans.push(DevToolsSelectableSpan {
            id: 7,
            rect: Rect::new(100.0, 20.0, 40.0, 16.0),
            text: "abcd".to_owned(),
            key_label: None,
            value_text: None,
            tab_section: DevToolsSpanSection::StylesProperty,
            char_xs: vec![0.0, 10.0, 20.0, 30.0, 40.0],
        });
        state.text_selection = Some(DevToolsTextSelection {
            span_id: 7,
            anchor: 1,
            focus: 1,
            dragging: true,
        });
        state.last_span_click = Some(DevToolsSpanClickRecord {
            span_id: 7,
            time_ms: 100,
        });

        // 焦点未变化时返回 false 且保留双击计时记录。
        assert!(!update_text_selection_drag_state(&mut state, 110.0));
        assert!(state.last_span_click.is_some());

        // 拖至第 3 个字符边界时推进 focus 并清空双击记录。
        assert!(update_text_selection_drag_state(&mut state, 130.0));
        assert_eq!(
            state.text_selection,
            Some(DevToolsTextSelection {
                span_id: 7,
                anchor: 1,
                focus: 3,
                dragging: true,
            })
        );
        assert!(state.last_span_click.is_none());
    }

    #[test]
    fn single_channel_r8_format_rejects_rgba8_and_accepts_r8() {
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8_UNORM"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8(
            "VK_FORMAT_R8_UNORM"
        ));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8_SRGB"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("r8_unorm"));
        assert!(unbound_gpu::vram_format_is_single_channel_r8("R8"));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "R8G8B8A8_UNORM"
        ));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "VK_FORMAT_R8G8B8A8_SRGB"
        ));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8("R8G8_UNORM"));
        assert!(!unbound_gpu::vram_format_is_single_channel_r8(
            "B8G8R8A8_UNORM"
        ));
    }

    #[test]
    fn merge_devtools_panel_output_relocates_image_payloads_clips_overlays_and_scroll_areas() {
        let mut out = unbound_widgets::WidgetOutput::default();
        // 插入一个 Image 图元与 1 条载荷，模拟显存预览/棋盘格载荷重定位。
        let mut img_prim = GpuPrimitiveInstance::default();
        img_prim.prim_type_and_flags =
            (img_prim.prim_type_and_flags & 0xFFFF_0000) | (unbound_gpu::PrimType::Image as u32);
        img_prim.extra_payload_idx = 0;
        img_prim.clip_idx = 0;
        out.primitives.push(img_prim);
        out.payloads.push(unbound_gpu::GpuPayload::default());
        out.clips
            .push(GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]));

        // 插入一个浮层（带自有 Image 图元与载荷）。
        let mut ov_prim = GpuPrimitiveInstance::default();
        ov_prim.prim_type_and_flags =
            (ov_prim.prim_type_and_flags & 0xFFFF_0000) | (unbound_gpu::PrimType::Image as u32);
        ov_prim.extra_payload_idx = 0;
        let mut ov = unbound_widgets::OverlaySurface::default();
        ov.primitives.push(ov_prim);
        ov.payloads.push(unbound_gpu::GpuPayload::default());
        out.overlays.push(ov);

        let area = unbound_widgets::scroll::ScrollableArea::vertical(
            unbound_devtools::devtools_vram_list_scroll_key(),
            Rect::new(0.0, 22.0, 300.0, 178.0),
            600.0,
            unbound_widgets::scroll::ScrollPersistence::Ephemeral,
        );
        out.scroll_areas.push(area.clone());

        let panel_out = unbound_devtools::DevToolsPanelOutput {
            output: out,
            layout: unbound_devtools::DevToolsPanelLayout::default(),
            tree_clip_rect: Rect::ZERO,
            detail_clip_rect: Rect::ZERO,
            tree_primitive_range: 0..0,
            detail_primitive_range: 0..0,
            tree_content_height: 600.0,
            detail_content_height: 0.0,
            selectable_spans: Vec::new(),
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
            vram_preview_binding: None,
            vram_preview_primitive_index: Some(0),
        };

        let mut dst_prims = vec![GpuPrimitiveInstance::default(); 2];
        let mut dst_payloads = vec![unbound_gpu::GpuPayload::default(); 5];
        let mut dst_clips = vec![GpuClipNode::from_aabb([0.0, 0.0, 10.0, 10.0]); 3];
        let mut dst_regions = Vec::new();

        let merged = merge_devtools_panel_output(
            panel_out,
            &mut dst_prims,
            &mut dst_payloads,
            &mut dst_clips,
            &mut dst_regions,
        );

        assert_eq!(merged.vram_preview_primitive_index, Some(2));
        assert_eq!(dst_prims.len(), 4);
        assert_eq!(dst_prims[2].extra_payload_idx, 5);
        assert_eq!(dst_prims[2].clip_idx, 3);
        assert_eq!(dst_prims[3].extra_payload_idx, 6);
        assert_eq!(merged.scroll_areas.len(), 1);
        assert_eq!(merged.scroll_areas[0].id, area.id);
        assert_eq!(
            merged.scroll_areas[0].persistence,
            unbound_widgets::scroll::ScrollPersistence::Ephemeral
        );
    }

    #[test]
    fn vram_list_wheel_uses_list_viewport_and_props_uses_body_rect() {
        let mut dt = unbound_devtools::DevToolsState::new();
        dt.open = true;
        dt.active_panel = unbound_devtools::DevToolsPanel::Vram;
        dt.vram.view_mode = unbound_devtools::VramViewMode::List;
        let layout = unbound_devtools::compute_panel_layout(&dt, Vec2::new(1200.0, 800.0));

        // 内容高度刚好超过减去 22px 表头后的 list_viewport 10px，但小于完整 tree_rect.size.y。
        let list_vp_h = (layout.tree_rect.size.y - 22.0).max(1.0);
        let list_area = dt.vram_list_scrollable_area(
            unbound_devtools::devtools_vram_list_scroll_key(),
            Rect::new(
                layout.tree_rect.origin.x,
                layout.tree_rect.origin.y + 22.0,
                layout.tree_rect.size.x,
                list_vp_h,
            ),
            list_vp_h + 10.0,
        );
        let props_body = unbound_devtools::vram_props_body_rect(&layout);
        let props_area = dt.vram_props_scrollable_area(
            unbound_devtools::devtools_vram_props_scroll_key(),
            props_body,
            props_body.size.y + 20.0,
        );
        let areas = vec![list_area, props_area];

        let list_pos = Vec2::new(
            layout.tree_rect.origin.x + 20.0,
            layout.tree_rect.origin.y + 40.0,
        );
        assert!(apply_devtools_wheel_to_state_with_areas(
            &mut dt,
            list_pos,
            Vec2::new(0.0, -1.0),
            layout,
            list_vp_h + 10.0,
            props_body.size.y + 20.0,
            &areas,
        ));
        assert!(
            (dt.vram.list_scroll.offset().y - 10.0).abs() < 1e-3,
            "vram list must scroll full 10px overflow past 22px header"
        );

        let props_pos = Vec2::new(props_body.origin.x + 20.0, props_body.origin.y + 16.0);
        assert!(apply_devtools_wheel_to_state_with_areas(
            &mut dt,
            props_pos,
            Vec2::new(0.0, -1.0),
            layout,
            list_vp_h + 10.0,
            props_body.size.y + 20.0,
            &areas,
        ));
        assert!(
            (dt.vram.props_scroll.offset().y - 20.0).abs() < 1e-3,
            "vram props must scroll full 20px overflow using body_rect"
        );
    }

    #[test]
    fn upload_external_texture_labeled_sets_debug_label() {
        let mut hub = crate::assets::AssetHub::new();
        let desc = ManagedExternalTextureDesc::new(2, 2, true);
        let handle = hub.upload_external_texture_labeled("Hero Banner", desc, vec![255; 16]);
        assert_eq!(hub.external_texture_label(handle), Some("Hero Banner"));
    }
}
