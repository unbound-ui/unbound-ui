//! 键盘分发、声明式激活会话、复合子键路由、Step 3.5 让渡契约与单向意图桥接（ADR-0108）。
//!
//! 本模块从 `crates/unbound-app/src/lib.rs` 中物理抽离键盘输入核心运行时链路，
//! 将纯决策逻辑拆分至三个无状态子模块以支持高覆盖率无头单测：
//! - [`activation`]：声明式 `ActivationPolicy` 仲裁、逐窗 `PressedKeySession` 与幽灵空格抑制；
//! - [`key_capture`]：Step 3.5 `KeyCapturePolicy` 沿祖先 `FocusScope` 链由内向外让渡；
//! - [`routing`]：复合子键透明路由 `(host_key, active_sub_key)`、双模 `RovingActivation`
//!   与 `WidgetIntent` 绑定目标解析。

pub mod activation;
pub mod bring_into_view;
pub mod key_capture;
pub mod overlay_session;
pub mod routing;
#[cfg(test)]
mod session_tests;

use std::any::Any;

use unbound_input::{
    ActivationPolicy, F6Result, FocusId, InputChord, InputRoutingStage, ShortcutInputEvent,
};
use unbound_math::Vec2;
use unbound_widgets::{ContextMenuKeyAction, ContextMenuState, WidgetIntent};

pub use activation::{
    ActivationDecision, ActivationKey, PressedKeySession, evaluate_activation_key,
    should_suppress_space_text,
};
pub use bring_into_view::{
    BringIntoViewRequest, FOCUS_VISUAL_MARGIN, NestedScrollLayer, SCROLL_PAGE_VIEWPORT_RATIO,
    ScrollPageAction, classify_scroll_page_key, compute_minimal_scroll_delta,
    compute_nested_bring_into_view_deltas,
};
pub use key_capture::{
    KeyCaptureMatch, KeyCaptureTarget, matches_key_capture_policy, resolve_step35_key_capture,
};
pub use overlay_session::{
    DefaultActionDecision, DefaultActionEvalInput, evaluate_modal_default_action,
    map_app_key_to_context_key, should_combobox_session_intercept, should_select_session_intercept,
};
pub use routing::{
    IntentHostKind, MountedWidgetRoute, RovingFollowDecision, evaluate_roving_follow_focus,
    is_path_picker_browse_activation_key, resolve_intent_click_target,
    resolve_mounted_widget_route,
};

use crate::input_arbiter::InputArbiter;
use crate::{
    AppEvent, AppKey, AppRuntime, Application, BubbleTrace, DirtyFlags, ImeUpdate, Modifiers,
    Propagation, WidgetValue,
};
use unbound_input::ScopeId;

impl<A: Application> AppRuntime<A> {
    /// 查询当前窗口活跃的键盘按压激活会话（逐窗隔离）。
    #[must_use]
    pub const fn pressed_key_session(&self) -> Option<PressedKeySession> {
        self.pressed_key_session
    }

    /// 写入当前窗口的 `PressedKeySession`（供无头键盘测试构造按压会话场景）。
    pub(crate) fn set_pressed_key_session(&mut self, session: Option<PressedKeySession>) {
        self.pressed_key_session = session;
        self.ctx.pressed = self.effective_pressed_node();
    }

    /// 返回当前应对渲染/控件暴露的按压节点键（指针按压优先，其次键盘 `PressedKeySession`）。
    #[must_use]
    pub(crate) fn effective_pressed_node(&self) -> Option<u64> {
        self.router
            .pointer()
            .pressed()
            .or_else(|| self.pressed_key_session.map(|session| session.node))
    }

    /// 原子清零当前窗口的 `PressedKeySession`，并在视觉按压态变化时请求重绘。
    pub(crate) fn clear_pressed_key_session(&mut self) -> bool {
        if self.pressed_key_session.take().is_some() {
            self.ctx.pressed = self.effective_pressed_node();
            self.force_rebuild = true;
            true
        } else {
            false
        }
    }

    /// 监测模态焦点陷阱栈变更；新模态入栈时原子清零残留的 `PressedKeySession`。
    pub(crate) fn sync_modal_stack_press_guard(&mut self) -> bool {
        let current_modal = self.focus.active_modal_scope();
        let modal_pushed = current_modal.is_some() && current_modal != self.last_active_modal_scope;
        self.last_active_modal_scope = current_modal;
        if modal_pushed {
            if self.enter_key_held {
                self.enter_key_suppressed_until_release = true;
            }
            self.clear_pressed_key_session()
        } else {
            false
        }
    }

    /// 判断当前聚焦节点是否为多行文本输入控件（`TextArea` / `CodeEditor` / `TextInputMode::MultiLine`）。
    fn is_focused_multiline_text_input(&self, focused_key: Option<u64>) -> bool {
        let Some(key) = focused_key else {
            return false;
        };
        if self
            .collector
            .semantics
            .get(key)
            .is_some_and(|node| node.role == accesskit::Role::MultilineTextInput)
        {
            return true;
        }
        let Some(route) = self.resolve_mounted_widget_route(key) else {
            return false;
        };
        self.mounted_widgets
            .get(&route.host_key)
            .is_some_and(|(_, widget)| {
                let any = widget.as_any();
                any.is::<unbound_widgets::TextAreaDesc>()
                    || any.is::<unbound_widgets::CodeEditorDesc>()
            })
    }

    /// 冒泡末位兜底评估顶层模态的 `DefaultActionPolicy`（带首帧惯性抑制、连发抑制与残余按压抑制）。
    fn try_trigger_modal_default_action(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
        enter_residual_suppressed: bool,
        focused_key: Option<u64>,
        focus_policy: ActivationPolicy,
    ) -> Option<DirtyFlags> {
        let session = self.overlays.top_modal_session()?;
        let decision = evaluate_modal_default_action(DefaultActionEvalInput {
            policy: session.default_action,
            opened_frame_id: session.opened_frame_id,
            current_frame_id: self.frame_count,
            key,
            pressed,
            modifiers,
            is_repeat: self.ctx.is_key_repeat(),
            enter_suppressed_until_release: enter_residual_suppressed,
            ime_preedit_active: self.ctx.ime_preedit_active,
            focused_activation_policy: focus_policy,
            focused_is_multiline_text: self.is_focused_multiline_text_input(focused_key),
        });
        let target_key = match decision {
            DefaultActionDecision::Trigger(target_key) => target_key,
            DefaultActionDecision::ConsumeSuppressed => return Some(DirtyFlags::NONE),
            DefaultActionDecision::Ignore => return None,
        };
        if self
            .collector
            .semantics
            .get(target_key)
            .is_some_and(|node| node.disabled)
        {
            return None;
        }
        let mut dirty = self.synthesize_keyboard_click(target_key);
        if self.dismiss_managed_tooltip(true) {
            dirty = dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        Some(dirty)
    }

    /// Step 2.5：顶层上下文菜单键盘会话分发（完整支持上下/Home/End/左右子菜单/Typeahead/Enter/Space/Esc）。
    fn try_dispatch_step25_context_menu(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        // `Escape` 交由 Step 4 `OverlayManager` 统一按 ADR-0061 契约关闭全部菜单层级并同步清理受管 Tooltip；
        // 逐级收起子菜单由 `Left` 方向键经 `handle_keyboard_session` 完成。
        if !pressed || key == AppKey::Escape || self.active_context_menus.is_empty() {
            return None;
        }
        let ctx_key = map_app_key_to_context_key(key, modifiers)?;
        let (owner_key, session_token, root_panel_key, desc, open_path, initial_hl, levels) = {
            let menu = self.active_context_menus.last()?;
            let hl = menu.levels.first().and_then(|lvl| lvl.highlighted);
            let levels_panels: Vec<(Vec<usize>, u64)> = menu
                .levels
                .iter()
                .map(|lvl| (lvl.path.clone(), lvl.panel_key))
                .collect();
            (
                menu.owner_key,
                menu.session_token,
                menu.root_panel_key,
                menu.desc.clone(),
                menu.open_submenu_path.clone(),
                hl,
                levels_panels,
            )
        };
        let rt_state = self
            .context_menu_runtime_states
            .entry(owner_key)
            .or_insert_with(|| {
                let mut st = ContextMenuState::new();
                st.open = true;
                st.session_token = session_token;
                st.menu.open_path = open_path.clone();
                st.menu.highlighted = initial_hl;
                st
            });
        if rt_state.session_token != session_token || !rt_state.open {
            rt_state.open = true;
            rt_state.session_token = session_token;
            rt_state.menu.open_path = open_path;
            rt_state.menu.highlighted = initial_hl;
        }
        let action = rt_state.handle_keyboard_session(&desc, ctx_key);
        let next_open_path = rt_state.menu.open_path.clone();
        let next_hl = rt_state.menu.highlighted;

        let resolve_panel_key = |path: &[usize]| -> u64 {
            levels
                .iter()
                .find(|(p, _)| p.as_slice() == path)
                .map_or(root_panel_key, |(_, pk)| *pk)
        };

        match action {
            ContextMenuKeyAction::Moved(hl) => {
                if let Some(idx) = hl {
                    let panel_key = resolve_panel_key(&next_open_path);
                    let item_node = unbound_widgets::menu_item_node(panel_key, idx);
                    self.focus
                        .set_active_descendant(FocusId::new(owner_key), FocusId::new(item_node));
                }
                self.sync_focus_context();
                self.force_rebuild = true;
                Some(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            ContextMenuKeyAction::SubmenuOpened {
                open_path,
                highlighted,
            }
            | ContextMenuKeyAction::SubmenuClosed {
                open_path,
                highlighted,
            } => {
                if open_path.is_empty() {
                    self.context_menu_submenu_paths.remove(&owner_key);
                } else {
                    self.context_menu_submenu_paths
                        .insert(owner_key, open_path.clone());
                }
                if let Some(idx) = highlighted.or(next_hl) {
                    let panel_key = resolve_panel_key(&open_path);
                    let item_node = unbound_widgets::menu_item_node(panel_key, idx);
                    self.focus
                        .set_active_descendant(FocusId::new(owner_key), FocusId::new(item_node));
                }
                self.sync_focus_context();
                self.force_rebuild = true;
                Some(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            ContextMenuKeyAction::Activated {
                open_path,
                item_index,
            } => {
                let panel_key = resolve_panel_key(&open_path);
                let item_node = unbound_widgets::menu_item_node(panel_key, item_index);
                self.focus.clear_active_descendant();
                let mut dirty = self.synthesize_keyboard_click(item_node);
                let _ =
                    self.overlays
                        .close(owner_key, &mut self.focus, self.collector.focus_tree());
                dirty = self.finalize_escape_dismissed_overlay(owner_key, dirty);
                self.force_rebuild = true;
                Some(dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT))
            }
            ContextMenuKeyAction::Dismissed => {
                self.focus.clear_active_descendant();
                let _ =
                    self.overlays
                        .close(owner_key, &mut self.focus, self.collector.focus_tree());
                let dirty = self.finalize_escape_dismissed_overlay(owner_key, DirtyFlags::NONE);
                self.force_rebuild = true;
                Some(dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT))
            }
            ContextMenuKeyAction::Ignored => None,
        }
    }

    /// Step 2.5：顶层展开态 `Select` 弹层键盘会话分发（截获导航/确认/关闭并同步 `ActiveDescendant`）。
    fn try_dispatch_step25_select_popup(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if !pressed || !should_select_session_intercept(key, modifiers) {
            return None;
        }
        // 仅允许当前顶层模态（若存在）子树内的展开态 `Select` 抢占键盘会话，并按 `(popup_z, idx)` 择优，
        // 避免底层 `Flyout` 内的 `Select` 越权截获 `Escape` 导致上层 `Modal` 无法退栈。
        let top_modal = self.overlays.top_modal_node();
        let popup = self
            .active_select_popups
            .iter()
            .enumerate()
            .filter(|(_, popup)| {
                top_modal.is_none_or(|modal_key| {
                    let popup_key = crate::select_popup_key(popup.select_key);
                    popup.owner_key == Some(modal_key)
                        || self.is_key_in_overlay_subtree(popup.select_key, modal_key)
                        || self.is_key_in_overlay_subtree(popup_key, modal_key)
                })
            })
            .max_by_key(|(idx, popup)| (popup.popup_z, *idx))
            .map(|(_, popup)| popup.clone())?;
        let select_key = popup.select_key;
        let (rect, widget) = self.mounted_widgets.get(&select_key).cloned()?;
        let chord = key.chord(modifiers);
        let input_chord = InputChord::from(chord);
        let shortcut_event = if self.ctx.is_key_repeat() {
            ShortcutInputEvent::Repeat {
                chord: input_chord,
                position: self.ctx.pointer,
                now: self.time,
            }
        } else {
            ShortcutInputEvent::Press {
                chord: input_chord,
                position: self.ctx.pointer,
                now: self.time,
            }
        };
        let ctx_refs = [
            unbound_input::commands::builtin_contexts::MODAL,
            unbound_input::commands::builtin_contexts::DROPDOWN,
            unbound_input::commands::builtin_contexts::LIST,
        ];
        let matches = self.shortcut_engine.process(shortcut_event, &ctx_refs);
        let reduce_ctx = unbound_widgets::WidgetReduceCtx {
            host_key: select_key,
            is_key_repeat: self.ctx.is_key_repeat(),
            active_sub_key: None,
            now_ms: (self.time.max(0.0) * 1000.0).round() as u64,
            modifiers: self.current_pointer_modifiers(),
        };
        let (prev_selected, outcome, still_open, highlighted) = {
            let mut store = self.widget_state.borrow_mut();
            let prev_selected = store
                .get::<unbound_widgets::SelectState>(select_key)
                .and_then(|s| s.selected);
            let mut outcome = unbound_widgets::WidgetReduceOutcome::ignored();
            for m in matches {
                let w_evt = unbound_widgets::WidgetInputEvent::Command {
                    id: m.action,
                    phase: m.phase,
                };
                let candidate =
                    widget.reduce_erased(select_key, rect, &w_evt, &reduce_ctx, &mut store);
                if candidate.is_consumed() {
                    outcome = candidate;
                    break;
                }
            }
            if !outcome.is_consumed() {
                let w_evt = unbound_widgets::WidgetInputEvent::KeyDown(chord);
                outcome = widget.reduce_erased(select_key, rect, &w_evt, &reduce_ctx, &mut store);
            }
            let st = store.get::<unbound_widgets::SelectState>(select_key);
            (
                prev_selected,
                outcome,
                st.is_some_and(|s| s.open),
                st.and_then(|s| s.highlighted),
            )
        };
        if !outcome.is_consumed() {
            return None;
        }
        let mut dirty = DirtyFlags::ALL;
        if still_open {
            if let Some(idx) = highlighted {
                let opt_key = popup
                    .option_keys
                    .get(idx)
                    .copied()
                    .unwrap_or_else(|| crate::select_option_key(select_key, idx));
                self.focus
                    .set_active_descendant(FocusId::new(select_key), FocusId::new(opt_key));
            }
        } else {
            self.focus.clear_active_descendant();
            let popup_key = crate::select_popup_key(select_key);
            let _ = self
                .overlays
                .close(popup_key, &mut self.focus, self.collector.focus_tree());
            dirty = self.finalize_escape_dismissed_overlay(popup_key, dirty);
        }
        if let Some(intent) = outcome.intent {
            if let unbound_widgets::WidgetIntent::SelectIndex(idx) = intent {
                self.pending_select_commits.insert(
                    select_key,
                    crate::PendingSelectCommit {
                        prev_idx: prev_selected,
                        committed_idx: idx,
                    },
                );
            }
            dirty = dirty.merge(self.dispatch_widget_intent(select_key, None, intent));
        } else {
            let _ = self.sync_form_binding(select_key);
        }
        self.sync_focus_context();
        self.force_rebuild = true;
        Some(dirty)
    }

    /// Step 2.5：展开态 `Combobox` 键盘会话分发（仅截获导航与确认键，放行字符与编辑键给输入框）。
    fn try_dispatch_step25_combobox(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if !pressed || !should_combobox_session_intercept(key, modifiers) {
            return None;
        }
        let focused_key = self.ctx.focused_raw()?;
        let route = self.resolve_mounted_widget_route(focused_key)?;
        let (rect, widget) = self.mounted_widgets.get(&route.host_key).cloned()?;
        if !widget.as_any().is::<unbound_widgets::ComboboxDesc>() {
            return None;
        }
        let is_open = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::ComboboxState>(route.host_key)
            .is_some_and(unbound_widgets::ComboboxState::is_open);
        if !is_open {
            return None;
        }
        let chord = key.chord(modifiers);
        let input_chord = InputChord::from(chord);
        let shortcut_event = if self.ctx.is_key_repeat() {
            ShortcutInputEvent::Repeat {
                chord: input_chord,
                position: self.ctx.pointer,
                now: self.time,
            }
        } else {
            ShortcutInputEvent::Press {
                chord: input_chord,
                position: self.ctx.pointer,
                now: self.time,
            }
        };
        let ctx_refs = [
            unbound_input::commands::builtin_contexts::MODAL,
            unbound_input::commands::builtin_contexts::DROPDOWN,
            unbound_input::commands::builtin_contexts::LIST,
        ];
        let matches = self.shortcut_engine.process(shortcut_event, &ctx_refs);
        let reduce_ctx = route.to_reduce_ctx_with_modifiers(
            self.ctx.is_key_repeat(),
            self.current_pointer_modifiers(),
        );
        let (outcome, still_open, highlighted) = {
            let mut store = self.widget_state.borrow_mut();
            let mut outcome = unbound_widgets::WidgetReduceOutcome::ignored();
            for m in matches {
                let w_evt = unbound_widgets::WidgetInputEvent::Command {
                    id: m.action,
                    phase: m.phase,
                };
                let candidate =
                    widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                if candidate.is_consumed() {
                    outcome = candidate;
                    break;
                }
            }
            if !outcome.is_consumed() {
                let w_evt = unbound_widgets::WidgetInputEvent::KeyDown(chord);
                outcome =
                    widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
            }
            let st = store.get::<unbound_widgets::ComboboxState>(route.host_key);
            (
                outcome,
                st.is_some_and(unbound_widgets::ComboboxState::is_open),
                st.and_then(unbound_widgets::ComboboxState::highlighted),
            )
        };
        if !outcome.is_consumed() {
            return None;
        }
        let mut dirty = DirtyFlags::ALL;
        if still_open {
            if let Some(idx) = highlighted {
                let opt_key = crate::select_option_key(route.host_key, idx);
                self.focus
                    .set_active_descendant(FocusId::new(route.host_key), FocusId::new(opt_key));
            }
        } else {
            self.focus.clear_active_descendant();
        }
        if let Some(intent) = outcome.intent {
            dirty = dirty.merge(self.dispatch_widget_intent(
                route.host_key,
                route.active_sub_key,
                intent,
            ));
        } else {
            let _ = self.sync_form_binding(route.host_key);
        }
        self.sync_focus_context();
        self.force_rebuild = true;
        Some(dirty)
    }

    /// 将命中的主热区键、子热区键或子焦点键解析为 `(host_key, active_sub_key)` 透明路由。
    pub(crate) fn resolve_mounted_widget_route(&self, key: u64) -> Option<MountedWidgetRoute> {
        resolve_mounted_widget_route(
            key,
            |candidate| self.mounted_widgets.contains_key(&candidate),
            |candidate| self.hit_owners.get(&candidate).copied(),
        )
    }

    /// 识别已挂载宿主控件的类型提示，用于将 `WidgetIntent::SelectIndex` 映射至对应子键。
    fn intent_host_kind(&self, host_key: u64) -> IntentHostKind {
        let Some((_, widget)) = self.mounted_widgets.get(&host_key) else {
            return IntentHostKind::Generic;
        };
        let any = widget.as_any();
        if any.is::<unbound_widgets::SelectDesc>() {
            IntentHostKind::Select
        } else if any.is::<unbound_widgets::SegmentedDesc>() {
            IntentHostKind::Segmented
        } else if any.is::<unbound_widgets::TabsDesc>() {
            IntentHostKind::Tabs
        } else {
            IntentHostKind::Generic
        }
    }

    /// 以目标节点中心（无矩形时回退当前指针坐标）合成一次标准 `AppEvent::Click` 冒泡。
    pub(crate) fn synthesize_keyboard_click(&mut self, target_key: u64) -> DirtyFlags {
        if let Some(perf_dirty) = self.handle_perf_monitor_control_action(target_key) {
            return perf_dirty;
        }
        if let Some(exploded_dirty) = self.handle_exploded_hud_control_key_action(target_key) {
            return exploded_dirty;
        }
        let pos = self.widget_rect(target_key).map_or(self.ctx.pointer, |r| {
            Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5)
        });
        let (click_dirty, _) =
            self.dispatch_bubbling_inner("Click", target_key, |ancestor| AppEvent::Click {
                node: ancestor,
                pos,
                count: 1,
            });
        click_dirty
    }

    /// 将 `UiWidget::reduce` 或 `RovingActivation::FollowFocus` 产出的 `WidgetIntent`
    /// 统一桥接至 `form_bindings`（`bind_*`）与现有 `bind_action` / `select_action` /
    /// `segmented_action` / `AppEvent::Click` 链路。
    pub(crate) fn dispatch_widget_intent(
        &mut self,
        host_key: u64,
        active_sub_key: Option<u64>,
        intent: WidgetIntent,
    ) -> DirtyFlags {
        let mut dirty = DirtyFlags::NONE;
        let host_kind = self.intent_host_kind(host_key);
        let click_target =
            resolve_intent_click_target(host_key, active_sub_key, host_kind, &intent);

        match intent {
            WidgetIntent::Activate { .. } => {
                dirty = dirty.merge(self.synthesize_keyboard_click(click_target));
            }
            WidgetIntent::SelectIndex(idx) => {
                if self.form_bindings.apply(
                    host_key,
                    &mut self.state as &mut dyn Any,
                    &WidgetValue::Index(idx),
                ) {
                    self.force_rebuild = true;
                    dirty = dirty.merge(DirtyFlags::ALL);
                }
                dirty = dirty.merge(self.synthesize_keyboard_click(click_target));
            }
            WidgetIntent::Toggle(checked) | WidgetIntent::Expanded(checked) => {
                if self.form_bindings.apply(
                    host_key,
                    &mut self.state as &mut dyn Any,
                    &WidgetValue::Bool(checked),
                ) {
                    self.force_rebuild = true;
                    dirty = dirty.merge(DirtyFlags::ALL);
                } else {
                    dirty = dirty.merge(self.synthesize_keyboard_click(click_target));
                }
            }
            WidgetIntent::ValueChanged(val) => {
                {
                    let mut store = self.widget_state.borrow_mut();
                    let _ = self
                        .form_bindings
                        .apply_slider_action(host_key, val, &mut store);
                }
                if self.form_bindings.apply(
                    host_key,
                    &mut self.state as &mut dyn Any,
                    &WidgetValue::Float(val),
                ) {
                    self.force_rebuild = true;
                    dirty = dirty.merge(DirtyFlags::ALL);
                } else {
                    dirty = dirty.merge(self.synthesize_keyboard_click(click_target));
                }
            }
            WidgetIntent::ClipboardCopy(text) => {
                self.ctx.clipboard_set(&text);
                if self.sync_form_binding(host_key) {
                    self.force_rebuild = true;
                    dirty = dirty.merge(DirtyFlags::ALL);
                } else {
                    dirty = dirty.merge(DirtyFlags::PAINT);
                }
            }
        }
        dirty
    }

    /// 响应宿主级内置调试与视口命令（DevTools、性能监测浮层、爆炸视图，ADR-0119）。
    pub(crate) fn try_dispatch_host_command(
        &mut self,
        command_id: &unbound_input::CommandId,
        phase: unbound_input::TriggerPhase,
    ) -> Option<DirtyFlags> {
        if phase != unbound_input::TriggerPhase::Press {
            return None;
        }
        match command_id.as_str() {
            unbound_input::builtin_commands::DEVTOOLS_TOGGLE => {
                if self.host_capabilities.devtools && self.devtools_policy.allows_hotkeys() {
                    self.toggle_inspector();
                    return Some(DirtyFlags::PAINT);
                }
                None
            }
            unbound_input::builtin_commands::DEVTOOLS_PICK_NODE => {
                if self.host_capabilities.devtools && self.devtools_policy.allows_hotkeys() {
                    if self.host_capabilities.is_bare_surface() {
                        let _ = self.toggle_inspect_intercept_mode();
                    } else {
                        self.toggle_devtools_pick();
                    }
                    return Some(DirtyFlags::PAINT);
                }
                None
            }
            unbound_input::builtin_commands::PERF_MONITOR_TOGGLE => {
                if self.host_capabilities.perf_overlay
                    && self.performance.toggle_overlay_if_enabled()
                {
                    self.ctx.perf_monitor_visible = self.performance.is_overlay_visible();
                    if !self.performance.is_overlay_visible()
                        && self
                            .focus
                            .focused()
                            .is_some_and(crate::performance::is_perf_monitor_focus_id)
                    {
                        let _ = self
                            .restore_perf_monitor_return_focus(unbound_input::FocusCause::Keyboard);
                    }
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                    return Some(DirtyFlags::PAINT);
                }
                None
            }
            unbound_input::builtin_commands::EXPLODED_VIEW_TOGGLE => {
                if self.host_capabilities.devtools && !self.devtools_policy.is_disabled() {
                    self.toggle_exploded_view();
                    return Some(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                None
            }
            unbound_input::builtin_commands::EXPLODED_VIEW_RESET_CAMERA => {
                if self.exploded_view.is_active() {
                    return Some(self.reset_exploded_camera());
                }
                None
            }
            _ => None,
        }
    }

    /// 将单条命中的语义命令优先路由至目标（或聚焦）已挂载 `UiWidget` 的 `reduce`（ADR-0119）。
    ///
    /// 若目标控件消费了命令，同步应用 `WidgetIntent` / `form_bindings` 并返回 `Some(dirty)`；
    /// 否则返回 `None`，由调用方回落 Step 3 原始 `KeyDown` 与 Step 5 应用级 `AppEvent::Command`。
    pub(crate) fn try_dispatch_command_to_mounted_widget(
        &mut self,
        target_key: u64,
        command_id: &unbound_input::CommandId,
        phase: unbound_input::TriggerPhase,
    ) -> Option<DirtyFlags> {
        let route = self.resolve_mounted_widget_route(target_key)?;
        let (rect, widget) = self.mounted_widgets.get(&route.host_key).cloned()?;
        let w_evt = if command_id.as_str() == unbound_input::builtin_commands::TEXT_PASTE
            && phase == unbound_input::TriggerPhase::Press
        {
            if let Some(clip) = self.ctx.clipboard_get()
                && !clip.is_empty()
            {
                let paste_text = if self.path_picker_inputs.contains_key(&route.host_key) {
                    unbound_widgets::normalize_path_input(&clip)
                } else {
                    clip
                };
                if !paste_text.is_empty() {
                    unbound_widgets::WidgetInputEvent::Paste(paste_text)
                } else {
                    unbound_widgets::WidgetInputEvent::Command {
                        id: command_id.clone(),
                        phase,
                    }
                }
            } else {
                unbound_widgets::WidgetInputEvent::Command {
                    id: command_id.clone(),
                    phase,
                }
            }
        } else {
            unbound_widgets::WidgetInputEvent::Command {
                id: command_id.clone(),
                phase,
            }
        };
        let reduce_ctx = route.to_reduce_ctx_with_modifiers(
            self.ctx.is_key_repeat(),
            self.current_pointer_modifiers(),
        );
        let outcome = {
            let mut store = self.widget_state.borrow_mut();
            widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store)
        };
        if !outcome.is_consumed() {
            return None;
        }
        let mut dirty = DirtyFlags::ALL;
        dirty = dirty.merge(self.drain_panel_stack_header_action(route.host_key));
        if let Some(intent) = outcome.intent {
            dirty = dirty.merge(self.dispatch_widget_intent(
                route.host_key,
                route.active_sub_key,
                intent,
            ));
        } else {
            let _ = self.sync_form_binding(route.host_key);
        }
        self.force_rebuild = true;
        Some(dirty)
    }

    /// 键盘分发核心管线：严格按 Step 1 → Step 2 → Step 2.5 → Step 2.8（Widget Command）→ Step 3 → Step 3.5 → Step 4 → Step 5 → Step 6 全序仲裁。
    pub(crate) fn key_inner_with_consumed(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> (DirtyFlags, bool) {
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        let mut flags = DirtyFlags::NONE;
        if self.sync_modal_stack_press_guard() {
            flags = flags.merge(DirtyFlags::PAINT);
        }
        let enter_residual_suppressed = self.enter_key_suppressed_until_release;
        if key == AppKey::Enter {
            if pressed {
                self.enter_key_held = true;
            } else {
                self.enter_key_held = false;
                self.enter_key_suppressed_until_release = false;
            }
        }
        let prev_focus = self
            .ctx
            .focused_raw()
            .filter(|&k| self.ctx.focus_visual(k).show_focus_ring);
        self.sync_performance_commands_from_ctx();
        let no_mods = !modifiers.ctrl && !modifiers.shift && !modifiers.alt && !modifiers.meta;

        // ── 统一十级全序路由管线计划（由单一快照函数与 InputRoutingPipeline::plan 生成）──
        let text_input_active = self.ctx.is_text_input_active();
        let hotkey_recording = self.ctx.focused_raw().is_some_and(|fk| {
            self.widget_state
                .borrow()
                .get::<unbound_widgets::HotkeyInputState>(fk)
                .is_some_and(|st| st.recording)
        });
        let exploded_escape_eligible = self.exploded_view.is_active()
            && !self.ctx.ime_preedit_active
            && self.pressed_key_session.is_none()
            && self.overlays.stack().is_empty()
            && self.builtin_text_context_menu.is_none()
            && self.active_context_menus.is_empty()
            && self.active_native_popups.is_empty()
            && !(self.inspector.enabled()
                && self.inspector.devtools().dock.is_docked()
                && self.devtools_panel_has_focus());
        let engine_transient_active = hotkey_recording
            || (pressed
                && key == AppKey::Escape
                && (self.is_inspect_intercept_active()
                    || exploded_escape_eligible
                    || self.external_drag_hover_active
                    || self.managed_external_drag_hud.is_some()
                    || self.pending_path_picker_drop.is_some()
                    || self.auto_scroll.is_some()
                    || self.drag_arbitrator.is_active()
                    || self.drag_guard.is_dragging()));
        let use_passthrough_shortcuts = self.is_keyboard_input_passthrough_active();
        let shortcuts_active = if use_passthrough_shortcuts {
            !self.passthrough_shortcut_engine.bindings().is_empty()
        } else {
            !self.shortcut_engine.bindings().is_empty()
        };
        let scope_capture_hit = if pressed {
            resolve_step35_key_capture(
                self.collector.focus_tree(),
                self.ctx.focused_id(),
                self.focus.active_modal_scope(),
                key,
                modifiers,
                text_input_active,
                self.ctx.ime_preedit_active,
            )
        } else {
            None
        };
        let routing_snapshot = crate::input_arbiter::build_key_routing_snapshot(
            engine_transient_active,
            self.focus.active_modal_scope().is_some(),
            self.overlays.top_modal_node().is_some(),
            self.ctx.ime_preedit_active,
            self.overlays.has_blocking_overlay(),
            self.overlays.top_escape_dismissible_layer().is_some(),
            text_input_active,
            self.ctx.focused_raw().is_some(),
            scope_capture_hit.is_some(),
            shortcuts_active,
            key,
            modifiers,
        );
        let routing_plan = InputArbiter::plan_key(&routing_snapshot, key, modifiers);

        // ── 第 1 级（EngineTransient）：瞬态交互安全逃生与快捷键录制 ──
        if routing_plan.allows_stage(InputRoutingStage::EngineTransient)
            && pressed
            && key == AppKey::Escape
            && self.is_inspect_intercept_active()
        {
            let _ = self.set_inspect_intercept_enabled(false);
            return (DirtyFlags::PAINT, true);
        }
        if routing_plan.allows_stage(InputRoutingStage::EngineTransient)
            && let Some(exploded_flags) = self.handle_exploded_escape(key, pressed)
        {
            return (exploded_flags, true);
        }
        if pressed
            && key == AppKey::Escape
            && (self.external_drag_hover_active
                || self.managed_external_drag_hud.is_some()
                || self.pending_path_picker_drop.is_some())
        {
            flags = flags.merge(self.cancel_external_drag_session());
            self.mark(flags);
            return (flags, true);
        }
        if pressed && key == AppKey::Escape && self.auto_scroll.is_some() {
            self.exit_auto_scroll();
            return (DirtyFlags::PAINT, true);
        }
        if pressed
            && key == AppKey::Escape
            && (self.drag_arbitrator.is_active() || self.drag_guard.is_dragging())
        {
            let _ = self
                .drag_guard
                .cancel_with_arbitrator(&mut self.drag_arbitrator);
            self.ctx.active_drag_kind = self.drag_arbitrator.active();
            flags = flags.merge(self.cancel_pointer());
            flags = flags.merge(DirtyFlags::PAINT);
            self.mark(flags);
            return (flags, true);
        }
        if routing_plan.allows_stage(InputRoutingStage::EngineTransient) && hotkey_recording {
            if let Some(focused_key) = self.ctx.focused_raw() {
                self.ctx.event_target = Some(focused_key);
                let outcome = self.dispatch_outcome(AppEvent::Key {
                    key,
                    pressed,
                    modifiers,
                });
                self.ctx.event_target = None;
                flags = flags.merge(outcome.dirty);
                self.mark(flags);
                return (flags, true);
            }
        }

        // ── 第 3 级（ImeCapture）：IME 组合态保护（preedit 非空时独占 Esc/Enter/方向键/字符键）──
        if routing_plan.allows_stage(InputRoutingStage::ImeCapture)
            && self.ctx.ime_preedit_active
            && InputArbiter::is_ime_exclusive_key(key, modifiers)
        {
            if pressed && key == AppKey::Escape {
                let ime_flags = self.ime(ImeUpdate {
                    cancelled: true,
                    ..ImeUpdate::default()
                });
                flags = flags.merge(ime_flags);
                self.mark(flags);
                return (flags, true);
            }
            let focused_in_devtools = self
                .ctx
                .focused_id()
                .is_some_and(unbound_devtools::is_devtools_focus_id);
            if !focused_in_devtools && let Some(focused_key) = self.ctx.focused_raw() {
                self.ctx.event_target = Some(focused_key);
                let outcome = self.dispatch_outcome(AppEvent::Key {
                    key,
                    pressed,
                    modifiers,
                });
                self.ctx.event_target = None;
                flags = flags.merge(outcome.dirty);
            }
            self.mark(flags);
            return (flags, true);
        }

        // 若存在活跃键盘按压会话，按下 `Escape` 立即原子取消按压态并消费本次按键，杜绝松手误触发。
        if pressed && key == AppKey::Escape && self.clear_pressed_key_session() {
            flags = flags.merge(DirtyFlags::PAINT);
            self.mark(flags);
            return (flags, true);
        }

        // ── 第 4 级（OverlaySession / ModalTrap）：顶层浮层键盘会话（ContextMenu / Select / Combobox）──
        let plan_allows_overlay_or_modal = routing_plan
            .allows_stage(InputRoutingStage::OverlaySession)
            || routing_plan.allows_stage(InputRoutingStage::ModalTrap);
        // 上下文菜单嵌入式滑块行优先处理左右方向键步进。
        if plan_allows_overlay_or_modal && pressed && matches!(key, AppKey::Left | AppKey::Right) {
            let direction = if key == AppKey::Right { 1 } else { -1 };
            if let Some(slider_dirty) = self.try_step_focused_context_menu_slider(direction) {
                flags = flags.merge(slider_dirty);
                self.mark(flags);
                return (flags, true);
            }
        }
        if let Some(menu_dirty) = self.try_dispatch_step25_context_menu(key, pressed, modifiers) {
            flags = flags.merge(menu_dirty);
            self.mark(flags);
            return (flags, true);
        }
        if let Some(select_dirty) = self.try_dispatch_step25_select_popup(key, pressed, modifiers) {
            flags = flags.merge(select_dirty);
            self.mark(flags);
            return (flags, true);
        }
        if let Some(combo_dirty) = self.try_dispatch_step25_combobox(key, pressed, modifiers) {
            flags = flags.merge(combo_dirty);
            self.mark(flags);
            return (flags, true);
        }
        if let Some((exploded_ov_dirty, consumed)) =
            self.handle_exploded_hud_overlay_key(key, pressed, modifiers)
        {
            flags = flags.merge(exploded_ov_dirty);
            self.mark(flags);
            return (flags, consumed);
        }

        // 浮层与聚焦控件的 Escape 三段降级（含 EscapePolicy::StrongModal 零穿透硬屏障）：
        if pressed && key == AppKey::Escape {
            if self.cancel_active_panel_stack_drag() {
                self.force_rebuild = true;
                let dirty = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                self.mark(dirty);
                return (dirty, true);
            }
            let escape_peek = self
                .overlays
                .peek_escape_outcome(unbound_widgets::OverlayEscapeFilter::All);
            if escape_peek != crate::overlay_manager::OverlayEscapeResult::PassThrough {
                let focused_raw = self.ctx.focused_raw();
                let focused_is_managed_select = focused_raw.is_some_and(|k| {
                    self.widget_state
                        .borrow()
                        .get::<unbound_widgets::SelectState>(k)
                        .is_some()
                });
                let overlay_preempts_text_input = match escape_peek {
                    crate::overlay_manager::OverlayEscapeResult::Dismissed(_) => {
                        self.overlays.has_escape_preempting_overlay_above_focus(
                            focused_raw,
                            |focused, top_overlay| {
                                self.is_node_descendant_of_overlay(focused, top_overlay)
                            },
                        )
                    }
                    crate::overlay_manager::OverlayEscapeResult::SwallowedByStrongModal(
                        modal_key,
                    ) => !focused_raw
                        .is_some_and(|fk| self.is_node_descendant_of_overlay(fk, modal_key)),
                    crate::overlay_manager::OverlayEscapeResult::PassThrough => false,
                };
                // 若顶层可退栈浮层是直接锚定在当前聚焦输入控件上的附着型 Popover，
                // 须遵循三段降级：先由非空输入控件（如 SearchBox）消费首次 Escape 清空文本，
                // 未消费时再回落由顶层浮层退栈关闭；其余外部浮层与强模态仍优先拦截。
                let focused_is_attached_popover_anchor = match (escape_peek, focused_raw) {
                    (
                        crate::overlay_manager::OverlayEscapeResult::Dismissed(top_overlay),
                        Some(fk),
                    ) => {
                        let host_key = self
                            .resolve_mounted_widget_route(fk)
                            .map(|route| route.host_key);
                        self.overlays.stack().entries().iter().any(|entry| {
                            entry.node == top_overlay
                                && entry.kind == unbound_widgets::OverlayKind::Popover
                                && (entry.lifecycle_anchor == Some(fk)
                                    || entry.geometry_anchor == Some(fk)
                                    || host_key.is_some_and(|hk| {
                                        entry.lifecycle_anchor == Some(hk)
                                            || entry.geometry_anchor == Some(hk)
                                    }))
                        })
                    }
                    _ => false,
                };
                // 若焦点位于 `AddressBar`（受控或非受控）且顶层可退栈浮层正是该地址栏自身的下拉/快捷气泡，
                // 则优先交给 `AddressBar` 执行两段式 `Esc`（第 1 下关闭下拉并保留编辑态与文本，第 2 下退出编辑态），
                // 避免 `OverlayManager` 抢先短路造成失同步；强模态与外部无关浮层优先级不受影响。
                let focused_address_bar_host = focused_raw.and_then(|fk| {
                    let route = self.resolve_mounted_widget_route(fk)?;
                    let is_active_bar = self
                        .widget_state
                        .borrow()
                        .get::<unbound_widgets::AddressBarState>(route.host_key)
                        .is_some_and(|st| {
                            st.editing || st.dropdown_open || st.is_breadcrumb_dropdown_open()
                        });
                    is_active_bar.then_some(route.host_key)
                });
                let focused_is_own_address_bar_overlay =
                    match (escape_peek, focused_address_bar_host) {
                        (
                            crate::overlay_manager::OverlayEscapeResult::Dismissed(top_overlay),
                            Some(bar_key),
                        ) => {
                            let bdd_key =
                                unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(
                                    bar_key,
                                );
                            let dd_key = unbound_widgets::address_bar_dropdown_overlay_key(bar_key);
                            let dd_pop =
                                unbound_widgets::input_dropdown_shortcut_popover_key(bar_key);
                            let bdd_pop =
                                unbound_widgets::input_dropdown_shortcut_popover_key(bdd_key);
                            top_overlay == dd_key
                                || top_overlay == bdd_key
                                || top_overlay == dd_pop
                                || top_overlay == bdd_pop
                        }
                        _ => false,
                    };
                let focused_is_own_path_picker_overlay = match (escape_peek, focused_raw) {
                    (
                        crate::overlay_manager::OverlayEscapeResult::Dismissed(top_overlay),
                        Some(fk),
                    ) => self.path_picker_inputs.get(&fk).is_some_and(|&root_key| {
                        unbound_widgets::PathPickerDesc::dropdown_overlay_key(root_key)
                            == top_overlay
                    }),
                    _ => false,
                };
                if focused_is_own_path_picker_overlay
                    && let Some(fk) = focused_raw
                    && self.try_handle_path_picker_completion_key(fk, key, modifiers)
                {
                    flags = flags.merge(DirtyFlags::ALL);
                    self.mark(flags);
                    return (flags, true);
                }
                if (!overlay_preempts_text_input
                    || focused_is_attached_popover_anchor
                    || focused_is_own_address_bar_overlay)
                    && (self.ctx.is_text_input_active() || focused_is_own_address_bar_overlay)
                    && let Some(focused_key) = focused_raw
                    && let Some(route) = self.resolve_mounted_widget_route(focused_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let chord = key.chord(modifiers);
                    let w_evt = unbound_widgets::WidgetInputEvent::KeyDown(chord);
                    let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                        self.ctx.is_key_repeat(),
                        self.current_pointer_modifiers(),
                    );
                    let mut store = self.widget_state.borrow_mut();
                    let prev_bar_ov = store
                        .get::<unbound_widgets::AddressBarState>(route.host_key)
                        .map(|st| (st.dropdown_open, st.is_breadcrumb_dropdown_open()));
                    let outcome =
                        widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                    let next_bar_ov = store
                        .get::<unbound_widgets::AddressBarState>(route.host_key)
                        .map(|st| (st.dropdown_open, st.is_breadcrumb_dropdown_open()));
                    drop(store);
                    if outcome.is_consumed() {
                        // 若 `AddressBar` 自行消费 `Esc` 并关闭了自身下拉，立即同步退栈 `OverlayManager` 登记。
                        if let (Some((was_dd, was_bdd)), Some((now_dd, now_bdd))) =
                            (prev_bar_ov, next_bar_ov)
                        {
                            let bar_key = route.host_key;
                            let mut closed_any = false;
                            if was_dd && !now_dd {
                                let dd_key =
                                    unbound_widgets::address_bar_dropdown_overlay_key(bar_key);
                                let _ = self.overlays.close(
                                    dd_key,
                                    &mut self.focus,
                                    self.collector.focus_tree(),
                                );
                                self.registered_address_bar_overlays.remove(&dd_key);
                                self.address_bar_hover_popovers.remove(&bar_key);
                                closed_any = true;
                            }
                            if was_bdd && !now_bdd {
                                let bdd_key =
                                    unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(
                                        bar_key,
                                    );
                                let _ = self.overlays.close(
                                    bdd_key,
                                    &mut self.focus,
                                    self.collector.focus_tree(),
                                );
                                self.registered_address_bar_overlays.remove(&bdd_key);
                                self.address_bar_hover_popovers.remove(&bar_key);
                                closed_any = true;
                            }
                            if closed_any {
                                self.sync_overlay_context();
                            }
                        }
                        if let Some(intent) = outcome.intent {
                            let intent_dirty = self.dispatch_widget_intent(
                                route.host_key,
                                route.active_sub_key,
                                intent,
                            );
                            flags = flags.merge(intent_dirty);
                        } else {
                            let _ = self.sync_form_binding(route.host_key);
                        }
                        self.force_rebuild = true;
                        flags = flags.merge(DirtyFlags::ALL);
                        self.mark(flags);
                        return (flags, true);
                    }
                }
                match escape_peek {
                    crate::overlay_manager::OverlayEscapeResult::SwallowedByStrongModal(
                        modal_key,
                    ) => {
                        let focused_inside = focused_raw
                            .is_some_and(|fk| self.is_node_descendant_of_overlay(fk, modal_key));
                        if !focused_inside {
                            self.mark(flags);
                            return (flags, true);
                        }
                    }
                    crate::overlay_manager::OverlayEscapeResult::Dismissed(_) => {
                        // 若上方非模态 Popover 让权给聚焦输入控件后仍未被消费，则在此直接关闭顶层浮层，
                        // 防止未消费的 Escape 继续穿透到 app.reduce。
                        let overlay_above_focus = self.overlays.has_escape_dismissible_above_focus(
                            focused_raw,
                            |focused, top_overlay| {
                                self.is_node_descendant_of_overlay(focused, top_overlay)
                            },
                        );
                        // 顶层为非模态浮层（如叠于 Modal 之上的 Popover）且未由聚焦文本控件消费时，
                        // 直接按 OverlaySession 契约退栈，避免落入下层 ModalTrap 的 FocusedControl 冒泡泄漏至 app.reduce。
                        let top_is_non_modal_overlay = self
                            .overlays
                            .top_escape_dismissible_kind()
                            .is_some_and(|(_, kind)| {
                                kind != unbound_widgets::OverlayLayerKind::Modal
                            });
                        if overlay_above_focus
                            || focused_is_managed_select
                            || top_is_non_modal_overlay
                        {
                            match self
                                .overlays
                                .handle_escape_outcome(&mut self.focus, self.collector.focus_tree())
                            {
                                crate::overlay_manager::OverlayEscapeResult::Dismissed(node) => {
                                    flags = self.finalize_escape_dismissed_overlay(node, flags);
                                    self.mark(flags);
                                    return (flags, true);
                                }
                                crate::overlay_manager::OverlayEscapeResult::SwallowedByStrongModal(
                                    _,
                                ) => {
                                    self.mark(flags);
                                    return (flags, true);
                                }
                                crate::overlay_manager::OverlayEscapeResult::PassThrough => {}
                            }
                        }
                    }
                    crate::overlay_manager::OverlayEscapeResult::PassThrough => {}
                }
            }
        }

        // ── 停靠态 DevTools Step 2.5–5 窗口无关 InputArbiter 统一驱动（严格位于宿主 Step 2 IME 与 Step 2.5 强模态之后）──
        if let Some((devtools_flags, consumed)) = self.dispatch_devtools_key_via_arbiter(
            crate::devtools_input_host::DevToolsSurfaceMode::Docked,
            key,
            pressed,
            modifiers,
        ) {
            return (devtools_flags, consumed);
        }

        // ── 第 2.8 级：受 L0 文本/IME/安全逃生护栏保护的 Widget Command 优先分派（ADR-0119）──
        let text_input_active = self.ctx.is_text_input_active();
        let text_edit_protected =
            text_input_active && InputArbiter::is_text_edit_protected_key(key, modifiers);
        let occludes_workspace = self.window_content_overlay.blocks_workspace_key();
        let focused_in_active_overlay = self.ctx.focused_id().is_some_and(|fid| {
            self.window_content_overlay.active().is_some_and(|ov| {
                self.collector
                    .focus_tree()
                    .is_within_scope(fid, ScopeId::from_raw(ov.key))
            }) || self.overlays.stack().entries().iter().any(|entry| {
                entry
                    .focus_scope
                    .is_some_and(|sid| self.collector.focus_tree().is_within_scope(fid, sid))
                    || self.is_node_descendant_of_overlay(fid.raw(), entry.node)
            })
        });
        let focused_in_exploded_hud = self
            .ctx
            .focused_id()
            .is_some_and(unbound_devtools::is_exploded_hud_focus_id);
        let focused_in_devtools = self
            .ctx
            .focused_id()
            .is_some_and(unbound_devtools::is_devtools_focus_id);
        let active_step3_focus = self.ctx.focused_raw().filter(|_| {
            !focused_in_exploded_hud
                && !focused_in_devtools
                && (!occludes_workspace || focused_in_active_overlay)
        });

        let mut step28_shortcut_evaluated = false;
        let mut step28_active_stack: Option<unbound_input::ShortcutContextStack> = None;
        let mut step28_unconsumed_matches: Vec<
            unbound_input::ShortcutMatch<unbound_input::CommandId>,
        > = Vec::new();

        if routing_plan.allows_stage(InputRoutingStage::WidgetCommand)
            && let Some(focused_key) = active_step3_focus
            && shortcuts_active
            && !InputArbiter::is_l0_widget_command_blocked(
                text_input_active,
                self.ctx.ime_preedit_active,
                key,
                modifiers,
            )
        {
            let active_stack = self.collect_active_shortcut_context_stack();
            let ctx_refs = active_stack.context_names();
            let input_chord = InputChord::from(key.chord(modifiers));
            let shortcut_event = if pressed {
                if self.ctx.is_key_repeat() {
                    ShortcutInputEvent::Repeat {
                        chord: input_chord,
                        position: self.ctx.pointer,
                        now: self.time,
                    }
                } else {
                    ShortcutInputEvent::Press {
                        chord: input_chord,
                        position: self.ctx.pointer,
                        now: self.time,
                    }
                }
            } else {
                ShortcutInputEvent::Release {
                    chord: input_chord,
                    position: self.ctx.pointer,
                    now: self.time,
                }
            };
            let matches = if use_passthrough_shortcuts {
                self.passthrough_shortcut_engine
                    .process(shortcut_event, &ctx_refs)
            } else {
                self.shortcut_engine.process(shortcut_event, &ctx_refs)
            };
            step28_shortcut_evaluated = true;

            if !matches.is_empty() {
                let mut any_consumed = false;
                for m in matches {
                    let context_target =
                        active_stack.resolve_target_for_context(m.context.as_deref());
                    let widget_dirty = match context_target {
                        Some(target_key) if target_key != focused_key => self
                            .try_dispatch_command_to_mounted_widget(target_key, &m.action, m.phase)
                            .or_else(|| {
                                self.try_dispatch_command_to_mounted_widget(
                                    focused_key,
                                    &m.action,
                                    m.phase,
                                )
                            }),
                        _ => self.try_dispatch_command_to_mounted_widget(
                            focused_key,
                            &m.action,
                            m.phase,
                        ),
                    };
                    if let Some(dirty) = widget_dirty {
                        flags = flags.merge(dirty);
                        any_consumed = true;
                    } else {
                        step28_unconsumed_matches.push(m);
                    }
                }
                if any_consumed && step28_unconsumed_matches.is_empty() {
                    if pressed && self.dismiss_managed_tooltip(true) {
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    self.mark(flags);
                    return (flags, true);
                }
            }
            step28_active_stack = Some(active_stack);
        }

        // ── 第 6 级（FocusedControl）：文本编辑保护与聚焦节点冒泡（聚焦节点 → 祖先链，支持 Propagation::Stop）──
        let mut stopped = false;
        let mut dispatched_to_app = false;
        let mut visited_in_step3: Vec<u64> = Vec::new();
        if routing_plan.allows_stage(InputRoutingStage::FocusedControl)
            && let Some(focused_key) = active_step3_focus
        {
            dispatched_to_app = true;
            let path = self.ancestors_of(focused_key);
            let mut trace = BubbleTrace::new("Key", self.inspector.enabled());
            for node in path {
                visited_in_step3.push(node);
                trace.visit(node);
                self.ctx.event_target = Some(node);
                let outcome = self.dispatch_outcome(AppEvent::Key {
                    key,
                    pressed,
                    modifiers,
                });
                flags = flags.merge(outcome.dirty);
                if outcome.propagation == Propagation::Stop {
                    stopped = true;
                    trace.stop(node);
                    break;
                }
            }
            self.ctx.event_target = None;
            trace.finish(&mut self.inspector);
        }

        if stopped {
            if pressed && self.dismiss_managed_tooltip(true) {
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            self.mark(flags);
            return (flags, true);
        }

        // ── 第 7 级（ScopeCapture）：祖先 FocusScope 链由内向外检查 KeyCapturePolicy 作用域让渡契约 ──
        if pressed
            && routing_plan.allows_stage(InputRoutingStage::ScopeCapture)
            && let Some(capture_target) = scope_capture_hit
        {
            let scope_key = capture_target.scope_id.raw();
            if !visited_in_step3.contains(&scope_key) {
                self.ctx.event_target = Some(scope_key);
                let outcome = self.dispatch_outcome(AppEvent::Key {
                    key,
                    pressed,
                    modifiers,
                });
                self.ctx.event_target = None;
                flags = flags.merge(outcome.dirty);
            }
            if self.dismiss_managed_tooltip(true) {
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            self.mark(flags);
            return (flags, true);
        }

        // 模态安全默认动作兜底（单行 TextInput 按 Enter 且 Step 3 未消费时，绝不越权抢占多行 TextArea/IME）。
        if pressed && key == AppKey::Enter && text_edit_protected {
            let focused_key = self
                .ctx
                .focused_raw()
                .filter(|_| !occludes_workspace || focused_in_active_overlay);
            let focus_policy = focused_key
                .and_then(|k| self.collector.focus_tree().node(FocusId::new(k)))
                .map_or(ActivationPolicy::None, |node| node.activation);
            if let Some(default_dirty) = self.try_trigger_modal_default_action(
                key,
                pressed,
                modifiers,
                enter_residual_suppressed,
                focused_key,
                focus_policy,
            ) {
                flags = flags.merge(default_dirty);
                self.mark(flags);
                return (flags, true);
            }
        }

        // 文本编辑保护键（裸字符 / Shift+字符 / 编辑导航键）在文本输入激活态下不再继续落入 L4/L5 快捷键；
        // 但返回 `consumed = false`，确保原生窗口层（如 `window_host_core`）继续向运行时补发 `AppEvent::Text`。
        if pressed && text_edit_protected {
            if !dispatched_to_app && !occludes_workspace && !focused_in_devtools {
                let outcome = self.dispatch_outcome(AppEvent::Key {
                    key,
                    pressed,
                    modifiers,
                });
                flags = flags.merge(outcome.dirty);
            }
            if self.dismiss_managed_tooltip(true) {
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            self.mark(flags);
            return (flags, false);
        }

        // ── 第 8 级（NavOrRoving）：L1 框架托管导航、浮层 Esc 与声明式 ActivationPolicy 激活 ──
        let plan_allows_nav = routing_plan.allows_stage(InputRoutingStage::NavOrRoving);
        if pressed {
            // 4a. 严格三段降级 Esc：顶层强模态硬吞没 / 可关闭浮层退栈 → Scale OSD；无浮层时绝不擅自 blur()。
            if key == AppKey::Escape {
                match self
                    .overlays
                    .handle_escape_outcome(&mut self.focus, self.collector.focus_tree())
                {
                    crate::overlay_manager::OverlayEscapeResult::Dismissed(node) => {
                        flags = self.finalize_escape_dismissed_overlay(node, flags);
                        self.mark(flags);
                        return (flags, true);
                    }
                    crate::overlay_manager::OverlayEscapeResult::SwallowedByStrongModal(_) => {
                        self.mark(flags);
                        return (flags, true);
                    }
                    crate::overlay_manager::OverlayEscapeResult::PassThrough => {}
                }
                if self.performance.managed_overlay
                    && self.performance.is_overlay_visible()
                    && !self.performance.click_through
                    && self
                        .focus
                        .focused()
                        .is_some_and(crate::performance::is_perf_monitor_focus_id)
                {
                    let _ =
                        self.restore_perf_monitor_return_focus(unbound_input::FocusCause::Keyboard);
                    flags = flags.merge(DirtyFlags::PAINT);
                    self.mark(flags);
                    return (flags, true);
                }
                if self.ctx.is_scale_osd_visible() {
                    self.ctx.dismiss_scale_osd();
                    self.force_rebuild = true;
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    self.mark(flags);
                    return (flags, true);
                }
            }

            // 4b. Tab / Shift+Tab（严格要求 !ctrl && !alt && !meta）强制消费短路；
            // 在裸表面或局部输入直通域无 UI 焦点且无模态时透传给宿主。
            if (plan_allows_nav || plan_allows_overlay_or_modal)
                && !self.effective_bare_surface_tab_passthrough()
                && let Some(focus_key) = InputArbiter::framework_tab_key(key, modifiers)
            {
                let changed = self
                    .focus
                    .handle_key(self.collector.focus_tree(), focus_key);
                if let Some(ref fc) = changed {
                    self.record_perf_monitor_return_focus(fc.from, fc.to);
                    if fc
                        .from
                        .is_some_and(crate::performance::is_perf_monitor_focus_id)
                        || fc
                            .to
                            .is_some_and(crate::performance::is_perf_monitor_focus_id)
                        || fc
                            .from
                            .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                        || fc
                            .to
                            .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                    {
                        self.force_rebuild = true;
                    }
                    if let Some(next_fid) = fc.to {
                        self.request_bring_into_view(next_fid.raw());
                    }
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                self.sync_focus_context();
                if let Some(fc) = changed {
                    flags = flags.merge(self.emit_focus_changed(fc));
                }
                if self.update_managed_tooltip_focus() {
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                self.mark(flags);
                return (flags, true);
            }

            // 4c. F6 / Shift+F6 区域循环（模态强隔离 + 非模态 Landmark 自适应；裸表面或局部直通域默认放行）。
            if (plan_allows_nav || plan_allows_overlay_or_modal)
                && self.effective_landmark_f6_enabled()
                && let Some(backwards) = InputArbiter::framework_f6_backwards(key, modifiers)
            {
                match self.focus.handle_f6(self.collector.focus_tree(), backwards) {
                    F6Result::Moved(fc) => {
                        self.record_perf_monitor_return_focus(fc.from, fc.to);
                        if fc
                            .from
                            .is_some_and(crate::performance::is_perf_monitor_focus_id)
                            || fc
                                .to
                                .is_some_and(crate::performance::is_perf_monitor_focus_id)
                            || fc
                                .from
                                .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                            || fc
                                .to
                                .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                        {
                            self.force_rebuild = true;
                        }
                        if let Some(next_fid) = fc.to {
                            self.request_bring_into_view(next_fid.raw());
                        }
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                        self.sync_focus_context();
                        flags = flags.merge(self.emit_focus_changed(fc));
                        if self.update_managed_tooltip_focus() {
                            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                        }
                        self.mark(flags);
                        return (flags, true);
                    }
                    F6Result::Consumed => {
                        self.mark(flags);
                        return (flags, true);
                    }
                    F6Result::PassThrough => {
                        // 当宿主未显式声明独立 Landmark 且 F9 性能浮层在 `!click_through` 下作为唯一地标存在时，
                        // 支持 `F6` / `Shift+F6` 在宿主区域与 F9 性能浮层地标之间双向切入与切出。
                        if self.performance.managed_overlay
                            && self.performance.is_overlay_visible()
                            && !self.performance.click_through
                            && self.focus.active_modal_scope().is_none()
                            && let Some(perf_first) = self
                                .collector
                                .focus_tree()
                                .first_focusable_in_scope(crate::PERF_MONITOR_FOCUS_SCOPE_ID)
                        {
                            let prev_focus = self.focus.focused();
                            let in_perf = prev_focus
                                .is_some_and(crate::performance::is_perf_monitor_focus_id);
                            let next_target = if in_perf {
                                self.perf_monitor_return_focus
                                    .take()
                                    .filter(|&id| {
                                        !crate::performance::is_perf_monitor_focus_id(id)
                                            && self.collector.focus_tree().is_focusable(id)
                                    })
                                    .or_else(|| {
                                        self.collector
                                            .focus_tree()
                                            .first_focusable_in_scope(ScopeId::ROOT)
                                            .filter(|&id| {
                                                !crate::performance::is_perf_monitor_focus_id(id)
                                            })
                                    })
                            } else {
                                Some(perf_first)
                            };
                            if let Some(target) = next_target {
                                self.record_perf_monitor_return_focus(prev_focus, Some(target));
                                let changed = self.focus.request_focus_in_tree(
                                    self.collector.focus_tree(),
                                    target,
                                    unbound_input::FocusCause::Keyboard,
                                );
                                self.force_rebuild = true;
                                self.sync_focus_context();
                                if let Some(fc) = changed {
                                    flags = flags.merge(self.emit_focus_changed(fc));
                                }
                                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                                self.mark(flags);
                                return (flags, true);
                            }
                        }
                        // 当 3D 爆炸视图 HUD 作为唯一非模态地标存在时，支持 `F6` / `Shift+F6` 在宿主与爆炸 HUD 地标间切入切出。
                        if self.exploded_view.is_active()
                            && self.focus.active_modal_scope().is_none()
                            && let Some(hud_first) =
                                self.collector.focus_tree().first_focusable_in_scope(
                                    unbound_devtools::EXPLODED_HUD_FOCUS_SCOPE_ID,
                                )
                        {
                            let in_hud = self
                                .focus
                                .focused()
                                .is_some_and(unbound_devtools::is_exploded_hud_focus_id);
                            let next_target = if in_hud {
                                self.collector
                                    .focus_tree()
                                    .first_focusable_in_scope(ScopeId::ROOT)
                                    .filter(|&id| !unbound_devtools::is_exploded_hud_focus_id(id))
                            } else {
                                Some(hud_first)
                            };
                            if let Some(target) = next_target {
                                let changed = self.focus.request_focus_in_tree(
                                    self.collector.focus_tree(),
                                    target,
                                    unbound_input::FocusCause::Keyboard,
                                );
                                self.force_rebuild = true;
                                self.sync_focus_context();
                                if let Some(fc) = changed {
                                    flags = flags.merge(self.emit_focus_changed(fc));
                                }
                                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                                self.mark(flags);
                                return (flags, true);
                            }
                        }
                    }
                }
            }

            // 4d. Shift+F10 / ContextMenu 键盘触发上下文菜单事件（与鼠标右键共享回退 helper）。
            if (plan_allows_nav || routing_plan.allows_stage(InputRoutingStage::ShortcutScope))
                && InputArbiter::is_context_menu_key(key, modifiers)
            {
                if let Some(focused_key) = self.ctx.focused_raw() {
                    let pos = self.widget_rect(focused_key).map_or(self.ctx.pointer, |r| {
                        Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5)
                    });
                    let overlays_before = self.overlays.stack().len();
                    let (menu_dirty, stopped_at) =
                        self.dispatch_bubbling_inner("ContextMenu", focused_key, |ancestor| {
                            AppEvent::ContextMenu {
                                node: ancestor,
                                pos,
                            }
                        });
                    flags = flags.merge(menu_dirty);
                    if stopped_at.is_none()
                        && self.overlays.stack().len() == overlays_before
                        && self.try_open_builtin_text_context_menu(focused_key, pos)
                    {
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    self.mark(flags);
                    return (flags, true);
                }
            }

            // 4e. RovingPolicy 方向键 / Home / End 组内漫游（区分 FollowFocus 与 ManualActivate）。
            if (plan_allows_nav || plan_allows_overlay_or_modal)
                && let Some(rk) = InputArbiter::framework_roving_key(key, modifiers)
            {
                if let Some(changed) = self.focus.handle_roving(self.collector.focus_tree(), rk) {
                    let follow_decision = evaluate_roving_follow_focus(
                        self.collector.focus_tree(),
                        self.focus.active_modal_scope(),
                        &changed,
                    );
                    if changed
                        .from
                        .is_some_and(crate::performance::is_perf_monitor_focus_id)
                        || changed
                            .to
                            .is_some_and(crate::performance::is_perf_monitor_focus_id)
                        || changed
                            .from
                            .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                        || changed
                            .to
                            .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                    {
                        self.force_rebuild = true;
                    }
                    if let Some(next_fid) = changed.to {
                        self.request_bring_into_view(next_fid.raw());
                    }
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    self.sync_focus_context();
                    flags = flags.merge(self.emit_focus_changed(changed));
                    if let Some(follow) = follow_decision {
                        let follow_dirty = if let Some(route) =
                            self.resolve_mounted_widget_route(follow.target_key)
                            && let Some(idx) = follow.item_index
                        {
                            self.dispatch_widget_intent(
                                route.host_key,
                                route.active_sub_key,
                                WidgetIntent::SelectIndex(idx),
                            )
                        } else {
                            self.dispatch_widget_intent(
                                follow.target_key,
                                None,
                                WidgetIntent::Activate { sub_key: None },
                            )
                        };
                        flags = flags.merge(follow_dirty);
                    }
                    if self.update_managed_tooltip_focus() {
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    self.mark(flags);
                    return (flags, true);
                }

                // 4e.5 opt-in XYFocus 方向键 2D 空间导航（严格位于 Step 3、Step 3.5 CAPTURE_ARROWS 与 Step 4e RovingPolicy 之后）。
                let xy_enabled = self.focus.focused().is_some_and(|fid| {
                    self.collector
                        .focus_tree()
                        .nearest_directional_scope(fid, self.focus.active_modal_scope())
                        .is_some()
                });
                if xy_enabled {
                    let node_rects = self.collector.focusable_node_rects();
                    if let Some(changed) =
                        self.focus
                            .handle_xy_focus(self.collector.focus_tree(), rk, &node_rects)
                    {
                        if let Some(next_fid) = changed.to {
                            self.request_bring_into_view(next_fid.raw());
                        }
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                        self.sync_focus_context();
                        flags = flags.merge(self.emit_focus_changed(changed));
                        if self.update_managed_tooltip_focus() {
                            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                        }
                        self.mark(flags);
                        return (flags, true);
                    }
                }
            }
        }

        // 4f. 声明式 ActivationPolicy + 逐窗 PressedKeySession（覆盖 KeyDown 与 KeyUp）。
        let active_focused_key = self
            .ctx
            .focused_raw()
            .filter(|_| !occludes_workspace || focused_in_active_overlay);
        // 模态入栈首帧或残留 Enter 惯性抑制期间，若焦点位于顶层模态内，
        // 阻断首帧/残留 Enter 触发按钮或容器激活，直接消费并短路返回。
        if pressed
            && key == AppKey::Enter
            && let Some(session) = self.overlays.top_modal_session()
            && (self.frame_count <= session.opened_frame_id || enter_residual_suppressed)
            && active_focused_key
                .is_some_and(|fk| self.is_node_descendant_of_overlay(fk, session.overlay_node))
        {
            self.mark(flags);
            return (flags, true);
        }
        let focus_policy = active_focused_key
            .and_then(|k| self.collector.focus_tree().node(FocusId::new(k)))
            .map_or(ActivationPolicy::None, |node| node.activation);
        match evaluate_activation_key(
            focus_policy,
            active_focused_key,
            key,
            pressed,
            modifiers,
            self.ctx.is_key_repeat(),
            self.pressed_key_session,
        ) {
            ActivationDecision::StartPressedSession(session) => {
                self.pressed_key_session = Some(session);
                self.ctx.pressed = self.effective_pressed_node();
                self.force_rebuild = true;
                flags = flags.merge(DirtyFlags::PAINT);
                if self.dismiss_managed_tooltip(true) {
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                self.mark(flags);
                return (flags, true);
            }
            ActivationDecision::TriggerClick {
                node,
                clear_session,
            } => {
                if clear_session && self.clear_pressed_key_session() {
                    flags = flags.merge(DirtyFlags::PAINT);
                }
                let click_dirty = self.synthesize_keyboard_click(node);
                flags = flags.merge(click_dirty);
                if pressed && self.dismiss_managed_tooltip(true) {
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                self.mark(flags);
                return (flags, true);
            }
            ActivationDecision::ConsumeOnly => {
                self.mark(flags);
                return (flags, true);
            }
            ActivationDecision::CancelSession => {
                if self.clear_pressed_key_session() {
                    flags = flags.merge(DirtyFlags::PAINT);
                }
                self.mark(flags);
                return (flags, true);
            }
            ActivationDecision::Ignore => {}
        }

        // 兼容通过 `container_dyn` + `NodeFlags::FOCUSABLE` 注册且未声明显式策略的可聚焦交互容器。
        if pressed
            && no_mods
            && !text_input_active
            && !self.ctx.is_key_repeat()
            && focus_policy == ActivationPolicy::None
            && matches!(key, AppKey::Enter | AppKey::Space)
            && let Some(focused_key) =
                active_focused_key.filter(|k| self.focusable_containers.contains(k))
        {
            let click_dirty = self.synthesize_keyboard_click(focused_key);
            flags = flags.merge(click_dirty);
            if self.dismiss_managed_tooltip(true) {
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            self.mark(flags);
            return (flags, true);
        }

        // 4f+. 3D 爆炸视口与双胶囊 HUD 作用域专属键盘交互（`[`/`]`/`S`/裸 `R`/视角预设/相机键鼠操控）。
        if let Some(exploded_key_dirty) = self.handle_exploded_viewport_key(key, pressed, modifiers)
        {
            flags = flags.merge(exploded_key_dirty);
            self.mark(flags);
            return (flags, true);
        }

        // 4g. 模态安全默认动作冒泡末位兜底（不抢占已激活的 Button/Link/focusable_container）。
        if pressed
            && key == AppKey::Enter
            && let Some(default_dirty) = self.try_trigger_modal_default_action(
                key,
                pressed,
                modifiers,
                enter_residual_suppressed,
                active_focused_key,
                focus_policy,
            )
        {
            flags = flags.merge(default_dirty);
            self.mark(flags);
            return (flags, true);
        }

        // 4h. 最近可滚祖先 `ScrollableArea` 的键盘翻页（`PageUp`/`PageDown` = 0.85 * viewport、`Home`/`End`）。
        if pressed
            && !text_input_active
            && (plan_allows_nav || plan_allows_overlay_or_modal)
            && let Some(page_action) = classify_scroll_page_key(key, modifiers)
            && let Some(scroll_dirty) = self.try_scroll_nearest_ancestor(page_action)
        {
            flags = flags.merge(scroll_dirty);
            self.mark(flags);
            return (flags, true);
        }

        if pressed {
            // ── 第 9 级（ShortcutScope）：作用域局部快捷键（沿 FocusScope 祖先链由内向外）→ 全局快捷键 ──
            if step28_shortcut_evaluated {
                if !step28_unconsumed_matches.is_empty() {
                    let active_stack = step28_active_stack
                        .unwrap_or_else(|| self.collect_active_shortcut_context_stack());
                    let (cmd_dirty, cmd_handled) = self.dispatch_shortcut_matches_with_stack(
                        step28_unconsumed_matches,
                        &active_stack,
                    );
                    flags = cmd_dirty.merge(flags);
                    if cmd_handled {
                        self.mark(flags);
                        return (flags, true);
                    }
                }
            } else {
                let legacy_chord = key.chord(modifiers);
                let input_chord = InputChord::from(legacy_chord);
                let shortcut_blocked_by_plan = !routing_plan
                    .allows_stage(InputRoutingStage::ShortcutScope)
                    || (routing_plan.primary == InputRoutingStage::FocusedControl
                        && routing_plan.blocks_text_fallback);
                if shortcuts_active && !self.ctx.ime_preedit_active && !shortcut_blocked_by_plan {
                    let active_stack = self.collect_active_shortcut_context_stack();
                    let ctx_refs = active_stack.context_names();
                    let shortcut_evt = if self.ctx.is_key_repeat() {
                        ShortcutInputEvent::Repeat {
                            chord: input_chord,
                            position: self.ctx.pointer,
                            now: self.time,
                        }
                    } else {
                        ShortcutInputEvent::Press {
                            chord: input_chord,
                            position: self.ctx.pointer,
                            now: self.time,
                        }
                    };
                    let matches = if use_passthrough_shortcuts {
                        self.passthrough_shortcut_engine
                            .process(shortcut_evt, &ctx_refs)
                    } else {
                        self.shortcut_engine.process(shortcut_evt, &ctx_refs)
                    };
                    if !matches.is_empty() {
                        let (cmd_dirty, cmd_handled) =
                            self.dispatch_shortcut_matches_with_stack(matches, &active_stack);
                        flags = cmd_dirty.merge(flags);
                        if cmd_handled {
                            self.mark(flags);
                            return (flags, true);
                        }
                    }
                }
            }
        } else if step28_shortcut_evaluated {
            if !step28_unconsumed_matches.is_empty() {
                let active_stack = step28_active_stack
                    .unwrap_or_else(|| self.collect_active_shortcut_context_stack());
                let (cmd_dirty, _) = self
                    .dispatch_shortcut_matches_with_stack(step28_unconsumed_matches, &active_stack);
                flags = cmd_dirty.merge(flags);
            }
        } else if shortcuts_active && !self.ctx.ime_preedit_active {
            let input_chord = InputChord::from(key.chord(modifiers));
            let active_stack = self.collect_active_shortcut_context_stack();
            let ctx_refs = active_stack.context_names();
            let release_evt = ShortcutInputEvent::Release {
                chord: input_chord,
                position: self.ctx.pointer,
                now: self.time,
            };
            let matches = if use_passthrough_shortcuts {
                self.passthrough_shortcut_engine
                    .process(release_evt, &ctx_refs)
            } else {
                self.shortcut_engine.process(release_evt, &ctx_refs)
            };
            if !matches.is_empty() {
                let (cmd_dirty, _) =
                    self.dispatch_shortcut_matches_with_stack(matches, &active_stack);
                flags = cmd_dirty.merge(flags);
            }
        }

        // ── 第 10 级（AppFallback）：无焦点兜底广播（仅在未被模态、覆盖层或硬阻断阶段拦截且前序未消费时执行）──
        // 当焦点位于停靠态 DevTools 内部时，未消费按键严禁泄漏至宿主应用。
        let blocked_by_modal = self.overlays.is_modal_active();
        let block_unfocused_key = self.window_content_overlay.blocks_unfocused_keys();
        let hard_blocked_by_plan = !routing_plan.allows_stage(InputRoutingStage::AppFallback);
        if !dispatched_to_app
            && !blocked_by_modal
            && !focused_in_devtools
            && !hard_blocked_by_plan
            && (!block_unfocused_key || focused_in_active_overlay)
        {
            let outcome = self.dispatch_outcome(AppEvent::Key {
                key,
                pressed,
                modifiers,
            });
            flags = outcome.dirty.merge(flags);
            if outcome.propagation == Propagation::Stop {
                stopped = true;
            }
        }
        if pressed {
            let next_focus = self
                .ctx
                .focused_raw()
                .filter(|&k| self.ctx.focus_visual(k).show_focus_ring);
            if next_focus != prev_focus {
                if self.update_managed_tooltip_focus() {
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            } else if self.dismiss_managed_tooltip(true) {
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        self.mark(flags);
        (flags, stopped)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use unbound_input::{
        ActivationPolicy, FocusId, FocusNode, FocusScope, FocusTrapLevel, KeyCapturePolicy,
        PointerButton, RovingActivation, RovingOrientation, RovingPolicy, ScopeId, TextInputMode,
    };
    use unbound_math::{Rect, Vec2};
    use unbound_widgets::{
        ControlState, FocusEmit, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetOutput,
        WidgetReduceCtx, WidgetReduceOutcome,
    };

    use crate::{
        AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, ImeUpdate,
        Modifiers, ViewBuilder,
    };

    /// 通用声明式激活测试控件：可自定义 `ActivationPolicy`、是否消费按键以及语义意图。
    #[derive(Clone, Debug)]
    struct PolicyFixtureWidget {
        policy: ActivationPolicy,
        consume_enter: bool,
        text_input: TextInputMode,
    }

    impl UiWidget for PolicyFixtureWidget {
        type State = ();

        const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
            unbound_widgets::ergonomics::FocusContract::LeafAction {
                activation: unbound_input::ActivationPolicy::Button,
            };

        fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
            Vec2::new(120.0, 32.0)
        }

        fn reduce(
            &self,
            _state: &mut Self::State,
            _rect: Rect,
            event: &WidgetInputEvent,
            _ctx: &WidgetReduceCtx,
        ) -> WidgetReduceOutcome {
            if self.consume_enter
                && matches!(
                    event,
                    WidgetInputEvent::KeyDown(chord) if chord.key == unbound_input::KeyName::Named("Enter")
                )
            {
                return WidgetReduceOutcome::consumed();
            }
            WidgetReduceOutcome::ignored()
        }

        fn emit_laid_out(
            &self,
            node: u64,
            rect: Rect,
            _control: ControlState,
            _state: &Self::State,
            _text_ctx: &mut TextCtx<'_>,
        ) -> WidgetOutput {
            let mut out = WidgetOutput {
                hit: Some(unbound_input::HitRegion::ui(node, 0, rect)),
                ..Default::default()
            };
            out.focus_emits.push(FocusEmit::Node(
                FocusNode::new(FocusId::new(node))
                    .with_activation(self.policy)
                    .with_text_input(self.text_input),
            ));
            out
        }
    }

    #[test]
    fn runtime_activation_policy_pressed_session_isolation_and_atomic_resets() {
        const BTN_KEY: u64 = 91_001;
        const TOGGLE_KEY: u64 = 91_002;
        const LINK_KEY: u64 = 91_003;
        const CUSTOM_KEY: u64 = 91_004;
        const CONSUMING_BTN: u64 = 91_005;
        const MODAL_SCOPE: u64 = 91_090;

        #[derive(Default)]
        struct ActivationAppState {
            clicks: Vec<u64>,
            texts: Vec<String>,
        }

        struct ActivationApp;

        impl Application for ActivationApp {
            type State = ActivationAppState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                Self::State::default()
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Click { node, .. } => {
                        state.clicks.push(node);
                        EventOutcome::stopping(DirtyFlags::PAINT)
                    }
                    AppEvent::Text { text } => {
                        state.texts.push(text);
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
                view.column(91_000, |col| {
                    col.add(
                        BTN_KEY,
                        PolicyFixtureWidget {
                            policy: ActivationPolicy::Button,
                            consume_enter: false,
                            text_input: TextInputMode::None,
                        },
                    );
                    col.add(
                        TOGGLE_KEY,
                        PolicyFixtureWidget {
                            policy: ActivationPolicy::Toggle,
                            consume_enter: false,
                            text_input: TextInputMode::None,
                        },
                    );
                    col.add(
                        LINK_KEY,
                        PolicyFixtureWidget {
                            policy: ActivationPolicy::Link,
                            consume_enter: false,
                            text_input: TextInputMode::None,
                        },
                    );
                    col.add(
                        CUSTOM_KEY,
                        PolicyFixtureWidget {
                            policy: ActivationPolicy::Custom,
                            consume_enter: false,
                            text_input: TextInputMode::None,
                        },
                    );
                    col.add(
                        CONSUMING_BTN,
                        PolicyFixtureWidget {
                            policy: ActivationPolicy::Button,
                            consume_enter: true,
                            text_input: TextInputMode::None,
                        },
                    );
                    col.focus_scope(FocusScope::new(ScopeId::from_raw(MODAL_SCOPE)), |scope| {
                        scope.add(
                            91_091,
                            PolicyFixtureWidget {
                                policy: ActivationPolicy::Button,
                                consume_enter: false,
                                text_input: TextInputMode::None,
                            },
                        );
                    });
                });
            }
        }

        let bare = Modifiers::default();
        let mut rt_a = AppRuntime::new(ActivationApp, Vec2::new(640.0, 480.0));
        let mut rt_b = AppRuntime::new(ActivationApp, Vec2::new(640.0, 480.0));
        let _ = rt_a.frame(0.0);
        let _ = rt_b.frame(0.0);

        // 1. Button: Enter KeyDown 单次激活 + repeat 过滤 + Space 按压态 + 幽灵空格抑制 + KeyUp 唯一 Click。
        rt_a.focus_node(Some(BTN_KEY));
        let (_, consumed_enter) = rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
        assert!(consumed_enter);
        assert_eq!(rt_a.state().clicks, vec![BTN_KEY]);
        let (_, consumed_repeat) = rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, true);
        assert!(consumed_repeat);
        assert_eq!(rt_a.state().clicks, vec![BTN_KEY]);

        let (_, consumed_space_down) =
            rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(consumed_space_down);
        assert!(rt_a.pressed_key_session().is_some());
        assert_eq!(rt_a.context().pressed, Some(BTN_KEY));
        assert_eq!(rt_b.pressed_key_session(), None);
        assert_eq!(rt_a.state().clicks, vec![BTN_KEY]);

        // Space 按压期间抑制紧随的 `AppEvent::Text(" ")`。
        let _ = rt_a.text(" ");
        assert!(rt_a.state().texts.is_empty());

        // 松手后合成唯一 Click 并清空按压会话。
        let (_, consumed_space_up) =
            rt_a.key_with_repeat_consumed(AppKey::Space, false, bare, false);
        assert!(consumed_space_up);
        assert!(rt_a.pressed_key_session().is_none());
        assert_eq!(rt_a.context().pressed, None);
        assert_eq!(rt_a.state().clicks, vec![BTN_KEY, BTN_KEY]);

        // 2. 原子清零测试：set_window_focused(false)、Esc、焦点变更、模态入栈与 PointerDown。
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(rt_a.pressed_key_session().is_some());
        let _ = rt_a.set_window_focused(false);
        assert!(rt_a.pressed_key_session().is_none());
        let _ = rt_a.set_window_focused(true);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, false, bare, false);
        assert_eq!(rt_a.state().clicks.len(), 2);

        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(rt_a.pressed_key_session().is_some());
        let (_, esc_consumed) = rt_a.key_with_repeat_consumed(AppKey::Escape, true, bare, false);
        assert!(esc_consumed);
        assert!(rt_a.pressed_key_session().is_none());

        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Tab, true, bare, false);
        assert!(rt_a.pressed_key_session().is_none());

        rt_a.focus_node(Some(BTN_KEY));
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(rt_a.pressed_key_session().is_some());
        rt_a.focus
            .push_trap(ScopeId::from_raw(MODAL_SCOPE), FocusTrapLevel::Modal);
        let _ = rt_a.sync_modal_stack_press_guard();
        assert!(rt_a.pressed_key_session().is_none());
        rt_a.focus.pop_trap(ScopeId::from_raw(MODAL_SCOPE));
        let _ = rt_a.sync_modal_stack_press_guard();

        rt_a.focus_node(Some(BTN_KEY));
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(rt_a.pressed_key_session().is_some());
        let _ = rt_a.pointer_down(Vec2::new(500.0, 400.0), PointerButton::Left);
        assert!(rt_a.pressed_key_session().is_none());

        // 3. Toggle / Link / Custom / Step 3 防双触发。
        rt_a.focus_node(Some(TOGGLE_KEY));
        let (_, enter_on_toggle) = rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
        assert!(!enter_on_toggle);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, false, bare, false);
        assert_eq!(rt_a.state().clicks.last(), Some(&TOGGLE_KEY));

        rt_a.focus_node(Some(LINK_KEY));
        let (_, space_on_link) = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(!space_on_link);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
        assert_eq!(rt_a.state().clicks.last(), Some(&LINK_KEY));

        let clicks_before_custom = rt_a.state().clicks.len();
        rt_a.focus_node(Some(CUSTOM_KEY));
        let _ = rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        let _ = rt_a.key_with_repeat_consumed(AppKey::Space, false, bare, false);
        assert_eq!(rt_a.state().clicks.len(), clicks_before_custom);

        // Step 3 控件已消费 Enter 时，框架绝不二次合成 Click。
        rt_a.focus_node(Some(CONSUMING_BTN));
        let (_, consumed_by_widget) =
            rt_a.key_with_repeat_consumed(AppKey::Enter, true, bare, false);
        assert!(consumed_by_widget);
        assert_eq!(rt_a.state().clicks.len(), clicks_before_custom);
    }

    #[test]
    fn runtime_composite_sub_key_routes_key_keyup_text_ime_wheel_and_bridges_intent() {
        const HOST_KEY: u64 = 92_000;
        const SUB_A: u64 = 92_001;
        const SUB_B: u64 = 92_002;

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum RecordedEvent {
            KeyDown {
                host: u64,
                sub: Option<u64>,
                repeat: bool,
            },
            KeyUp {
                host: u64,
                sub: Option<u64>,
            },
            Text {
                host: u64,
                sub: Option<u64>,
                text: String,
            },
            Ime {
                host: u64,
                sub: Option<u64>,
                commit: String,
            },
            Wheel {
                host: u64,
                sub: Option<u64>,
            },
        }

        #[derive(Clone, Debug)]
        struct CompositeRecorderWidget {
            log: Arc<Mutex<Vec<RecordedEvent>>>,
        }

        impl UiWidget for CompositeRecorderWidget {
            type State = ();

            const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
                unbound_widgets::ergonomics::FocusContract::CompositeCustom {
                    reason: "custom composite recorder test fixture",
                };

            fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
                Vec2::new(240.0, 40.0)
            }

            fn reduce(
                &self,
                _state: &mut Self::State,
                _rect: Rect,
                event: &WidgetInputEvent,
                ctx: &WidgetReduceCtx,
            ) -> WidgetReduceOutcome {
                if let Ok(mut guard) = self.log.lock() {
                    match event {
                        WidgetInputEvent::KeyDown(chord) => {
                            guard.push(RecordedEvent::KeyDown {
                                host: ctx.host_key,
                                sub: ctx.active_sub_key,
                                repeat: ctx.is_key_repeat,
                            });
                            if chord.key == unbound_input::KeyName::Named("Enter") {
                                return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                    sub_key: ctx.active_sub_key,
                                });
                            }
                            return WidgetReduceOutcome::consumed();
                        }
                        WidgetInputEvent::KeyUp(_) => {
                            guard.push(RecordedEvent::KeyUp {
                                host: ctx.host_key,
                                sub: ctx.active_sub_key,
                            });
                            return WidgetReduceOutcome::consumed();
                        }
                        WidgetInputEvent::TextInput(text) => {
                            guard.push(RecordedEvent::Text {
                                host: ctx.host_key,
                                sub: ctx.active_sub_key,
                                text: text.clone(),
                            });
                            return WidgetReduceOutcome::consumed();
                        }
                        WidgetInputEvent::ImeCommit(commit) => {
                            guard.push(RecordedEvent::Ime {
                                host: ctx.host_key,
                                sub: ctx.active_sub_key,
                                commit: commit.clone(),
                            });
                            return WidgetReduceOutcome::consumed();
                        }
                        WidgetInputEvent::Wheel { .. } => {
                            guard.push(RecordedEvent::Wheel {
                                host: ctx.host_key,
                                sub: ctx.active_sub_key,
                            });
                            return WidgetReduceOutcome::consumed();
                        }
                        _ => {}
                    }
                }
                WidgetReduceOutcome::ignored()
            }

            fn emit_laid_out(
                &self,
                node: u64,
                rect: Rect,
                _control: ControlState,
                _state: &Self::State,
                _text_ctx: &mut TextCtx<'_>,
            ) -> WidgetOutput {
                let mut out = WidgetOutput {
                    hit: Some(unbound_input::HitRegion::ui(node, 0, rect)),
                    ..Default::default()
                };
                out.sub_hits.push(unbound_input::HitRegion::ui(
                    SUB_A,
                    1,
                    Rect::new(rect.origin.x, rect.origin.y, 100.0, rect.size.y),
                ));
                out.focus_emits
                    .push(FocusEmit::Node(FocusNode::new(FocusId::new(SUB_A))));
                out.focus_emits
                    .push(FocusEmit::Node(FocusNode::new(FocusId::new(SUB_B))));
                out
            }
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum DemoAction {
            SubActivated(u64),
        }

        struct CompositeApp {
            log: Arc<Mutex<Vec<RecordedEvent>>>,
        }

        impl Application for CompositeApp {
            type State = Vec<DemoAction>;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                Vec::new()
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { .. })
                    && let Some(action) = event.action::<DemoAction>(ctx)
                {
                    state.push(action);
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
                view.column(92_999, |col| {
                    col.add(
                        HOST_KEY,
                        CompositeRecorderWidget {
                            log: Arc::clone(&self.log),
                        },
                    );
                    col.bind_action(SUB_A, DemoAction::SubActivated(SUB_A));
                });
            }
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        let mut rt = AppRuntime::new(
            CompositeApp {
                log: Arc::clone(&log),
            },
            Vec2::new(640.0, 480.0),
        );
        let _ = rt.frame(0.0);
        rt.focus_node(Some(SUB_A));

        let bare = Modifiers::default();
        let _ = rt.key_with_repeat_consumed(AppKey::Enter, true, bare, true);
        let _ = rt.key_with_repeat_consumed(AppKey::Enter, false, bare, false);
        let _ = rt.text("x");
        let _ = rt.ime(ImeUpdate {
            commit: Some("ok".to_owned()),
            ..ImeUpdate::default()
        });
        let _ = rt.dispatch_outcome(AppEvent::Wheel {
            pos: Vec2::new(20.0, 20.0),
            delta: Vec2::new(0.0, 12.0),
            target: Some(SUB_A),
        });

        let recorded = log.lock().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(
            recorded,
            vec![
                RecordedEvent::KeyDown {
                    host: HOST_KEY,
                    sub: Some(SUB_A),
                    repeat: true,
                },
                RecordedEvent::KeyUp {
                    host: HOST_KEY,
                    sub: Some(SUB_A),
                },
                RecordedEvent::Text {
                    host: HOST_KEY,
                    sub: Some(SUB_A),
                    text: "x".to_owned(),
                },
                RecordedEvent::Ime {
                    host: HOST_KEY,
                    sub: Some(SUB_A),
                    commit: "ok".to_owned(),
                },
                RecordedEvent::Wheel {
                    host: HOST_KEY,
                    sub: Some(SUB_A),
                },
            ]
        );
        assert_eq!(rt.state(), &vec![DemoAction::SubActivated(SUB_A)]);
    }

    #[test]
    fn runtime_step35_key_capture_and_dual_mode_roving_activation() {
        const CAPTURE_SCOPE: u64 = 93_100;
        const CAPTURE_ITEM: u64 = 93_101;
        const TEXT_ITEM: u64 = 93_102;
        const FOLLOW_SCOPE: u64 = 93_200;
        const FOLLOW_A: u64 = 93_201;
        const FOLLOW_B: u64 = 93_202;
        const MANUAL_SCOPE: u64 = 93_300;
        const MANUAL_A: u64 = 93_301;
        const MANUAL_B: u64 = 93_302;

        #[derive(Default)]
        struct CaptureRovingState {
            captured_targets: Vec<(Option<u64>, AppKey)>,
            clicks: Vec<u64>,
        }

        struct CaptureRovingApp;

        impl Application for CaptureRovingApp {
            type State = CaptureRovingState;

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                Self::State::default()
            }

            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                match event {
                    AppEvent::Key {
                        key, pressed: true, ..
                    } if ctx.event_target == Some(CAPTURE_SCOPE) => {
                        state.captured_targets.push((ctx.event_target, key));
                        EventOutcome::new(DirtyFlags::PAINT)
                    }
                    AppEvent::Click { node, .. } => {
                        state.clicks.push(node);
                        EventOutcome::stopping(DirtyFlags::PAINT)
                    }
                    _ => EventOutcome::new(DirtyFlags::NONE),
                }
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
                view.column(93_000, |col| {
                    col.focus_scope(
                        FocusScope::new(ScopeId::from_raw(CAPTURE_SCOPE)).with_key_capture(
                            KeyCapturePolicy::CAPTURE_TAB
                                | KeyCapturePolicy::CAPTURE_SPACE
                                | KeyCapturePolicy::TYPE_TO_FILTER,
                        ),
                        |scope| {
                            scope.add(
                                CAPTURE_ITEM,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::Button,
                                    consume_enter: false,
                                    text_input: TextInputMode::None,
                                },
                            );
                            scope.add(
                                TEXT_ITEM,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::None,
                                    consume_enter: false,
                                    text_input: TextInputMode::active(true),
                                },
                            );
                        },
                    );
                    col.focus_scope(
                        FocusScope::new(ScopeId::from_raw(FOLLOW_SCOPE)).with_roving(
                            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                                .with_activation(RovingActivation::FollowFocus),
                        ),
                        |scope| {
                            scope.add(
                                FOLLOW_A,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::Custom,
                                    consume_enter: false,
                                    text_input: TextInputMode::None,
                                },
                            );
                            scope.add(
                                FOLLOW_B,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::Custom,
                                    consume_enter: false,
                                    text_input: TextInputMode::None,
                                },
                            );
                        },
                    );
                    col.focus_scope(
                        FocusScope::new(ScopeId::from_raw(MANUAL_SCOPE)).with_roving(
                            RovingPolicy::linear(RovingOrientation::Horizontal, true)
                                .with_activation(RovingActivation::ManualActivate),
                        ),
                        |scope| {
                            scope.add(
                                MANUAL_A,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::Button,
                                    consume_enter: false,
                                    text_input: TextInputMode::None,
                                },
                            );
                            scope.add(
                                MANUAL_B,
                                PolicyFixtureWidget {
                                    policy: ActivationPolicy::Button,
                                    consume_enter: false,
                                    text_input: TextInputMode::None,
                                },
                            );
                        },
                    );
                });
            }
        }

        let bare = Modifiers::default();
        let mut rt = AppRuntime::new(CaptureRovingApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        // Step 3.5: CAPTURE_TAB 抑制焦点迁移，CAPTURE_SPACE 抑制按钮按压激活，TYPE_TO_FILTER 捕获裸字符。
        rt.focus_node(Some(CAPTURE_ITEM));
        let (_, tab_consumed) = rt.key_with_repeat_consumed(AppKey::Tab, true, bare, false);
        assert!(tab_consumed);
        assert_eq!(rt.context().focused_raw(), Some(CAPTURE_ITEM));

        let (_, space_consumed) = rt.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert!(space_consumed);
        assert!(rt.pressed_key_session().is_none());

        let (_, char_consumed) =
            rt.key_with_repeat_consumed(AppKey::Character('q'), true, bare, false);
        assert!(char_consumed);
        assert_eq!(
            rt.state().captured_targets,
            vec![
                (Some(CAPTURE_SCOPE), AppKey::Tab),
                (Some(CAPTURE_SCOPE), AppKey::Space),
                (Some(CAPTURE_SCOPE), AppKey::Character('q')),
            ]
        );

        // 聚焦文本输入态时 TYPE_TO_FILTER 零误触，返回 consumed = false 放行 Text 输入。
        rt.focus_node(Some(TEXT_ITEM));
        let (_, text_char_consumed) =
            rt.key_with_repeat_consumed(AppKey::Character('z'), true, bare, false);
        assert!(!text_char_consumed);
        assert_eq!(rt.state().captured_targets.len(), 3);

        // FollowFocus 漫游移焦后同帧触发目标激活点击。
        rt.focus_node(Some(FOLLOW_A));
        let (_, follow_moved) = rt.key_with_repeat_consumed(AppKey::Right, true, bare, false);
        assert!(follow_moved);
        assert_eq!(rt.context().focused_raw(), Some(FOLLOW_B));
        assert_eq!(rt.state().clicks, vec![FOLLOW_B]);

        // ManualActivate 仅移焦，不合成 Click。
        rt.focus_node(Some(MANUAL_A));
        let (_, manual_moved) = rt.key_with_repeat_consumed(AppKey::Right, true, bare, false);
        assert!(manual_moved);
        assert_eq!(rt.context().focused_raw(), Some(MANUAL_B));
        assert_eq!(rt.state().clicks, vec![FOLLOW_B]);

        // 验证键盘按压态同步暴露至 AppContext::pressed 供绘制/控件呈现 PointerPhase::Pressed。
        let _ = rt.key_with_repeat_consumed(AppKey::Space, true, bare, false);
        assert_eq!(rt.context().pressed, Some(MANUAL_B));
        let _ = rt.frame(0.016);
        assert_eq!(rt.context().pressed, Some(MANUAL_B));
    }

    #[test]
    fn emit_focus_changed_dedupes_same_focus_and_does_not_force_layout() {
        use unbound_input::{FocusCause, FocusChanged};

        #[derive(Default)]
        struct FocusLogApp {
            events: Vec<FocusChanged>,
        }

        impl Application for FocusLogApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.focus_scope(
                    FocusScope::new(ScopeId::from_raw(10)).with_landmark(true),
                    |ui| {
                        let _ = ui.button(
                            101,
                            unbound_widgets::button::ButtonDesc::new(
                                Rect::new(0.0, 0.0, 80.0, 28.0),
                                "A",
                            ),
                        );
                    },
                );
                ui.focus_scope(
                    FocusScope::new(ScopeId::from_raw(20)).with_landmark(true),
                    |ui| {
                        let _ = ui.button(
                            201,
                            unbound_widgets::button::ButtonDesc::new(
                                Rect::new(0.0, 0.0, 80.0, 28.0),
                                "B",
                            ),
                        );
                    },
                );
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::FocusChanged(fc) = event {
                    self.events.push(fc);
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        let mut rt = AppRuntime::new(FocusLogApp::default(), Vec2::new(400.0, 200.0));
        let _ = rt.frame(0.016);

        // 1. from == to 不发射且不返回任何脏标记。
        let same = FocusChanged {
            from: Some(FocusId::new(101)),
            to: Some(FocusId::new(101)),
            cause: FocusCause::Programmatic,
            left_scopes: Default::default(),
            entered_scopes: Default::default(),
        };
        assert_eq!(rt.emit_focus_changed(same), DirtyFlags::NONE);
        assert!(rt.app.events.is_empty());

        // 2. from != to 发射且仅透传宿主返回的 PAINT（不强制附加 LAYOUT）。
        let diff = FocusChanged {
            from: Some(FocusId::new(101)),
            to: Some(FocusId::new(201)),
            cause: FocusCause::Keyboard,
            left_scopes: Default::default(),
            entered_scopes: Default::default(),
        };
        let dirty = rt.emit_focus_changed(diff);
        assert_eq!(dirty, DirtyFlags::PAINT);
        assert!(!dirty.contains(DirtyFlags::LAYOUT));
        assert_eq!(rt.app.events.len(), 1);
        rt.app.events.clear();

        // 3. 公开程序化聚焦入口 focus_node 触发 FocusChanged，重复聚焦同一节点不重复发射。
        rt.focus_node(Some(101));
        assert_eq!(rt.app.events.len(), 1);
        assert_eq!(rt.app.events[0].from, None);
        assert_eq!(rt.app.events[0].to, Some(FocusId::new(101)));
        assert_eq!(rt.app.events[0].cause, FocusCause::Programmatic);
        assert_eq!(
            rt.app.events[0].entered_scopes.as_slice(),
            &[ScopeId::ROOT, ScopeId::from_raw(10)]
        );
        rt.focus_node(Some(101));
        assert_eq!(rt.app.events.len(), 1);

        // 4. 真实 F6 按键切换地标触发 FocusChanged（含 left_scopes / entered_scopes）。
        let bare = crate::Modifiers::default();
        let (_, f6_consumed) = rt.key_with_repeat_consumed(AppKey::F(6), true, bare, false);
        assert!(f6_consumed);
        assert_eq!(rt.app.events.len(), 2);
        assert_eq!(rt.app.events[1].from, Some(FocusId::new(101)));
        assert_eq!(rt.app.events[1].to, Some(FocusId::new(201)));
        assert_eq!(rt.app.events[1].cause, FocusCause::Keyboard);
        assert_eq!(
            rt.app.events[1].left_scopes.as_slice(),
            &[ScopeId::from_raw(10)]
        );
        assert_eq!(
            rt.app.events[1].entered_scopes.as_slice(),
            &[ScopeId::from_raw(20)]
        );

        // 5. 真实 PointerDown { target: None } 空白点击失焦触发 FocusChanged。
        let _ = rt.dispatch(AppEvent::PointerDown {
            pos: Vec2::new(390.0, 190.0),
            target: None,
            button: PointerButton::Left,
            click_count: 1,
        });
        assert_eq!(rt.app.events.len(), 3);
        assert_eq!(rt.app.events[2].from, Some(FocusId::new(201)));
        assert_eq!(rt.app.events[2].to, None);
        assert_eq!(
            rt.app.events[2].left_scopes.as_slice(),
            &[ScopeId::from_raw(20), ScopeId::ROOT]
        );
    }
}
