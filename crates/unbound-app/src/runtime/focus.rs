//! `AppRuntime` 的 `focus` 域实现（为后续并行工单 `[5/6]` 自动失焦与未消费事件路由预留正交边界）。

use crate::AppEvent;
use crate::AppRuntime;
use crate::Application;
use crate::DirtyFlags;
use crate::ImeUpdate;
use crate::Modifiers;
use crate::TooltipTriggerSource;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::SystemDateTimeFormat;
use crate::keyboard_dispatch;
use crate::performance::is_perf_monitor_focus_id;
use crate::scheduler::TimerToken;
use unbound_abi::NodeFlags;
use unbound_gpu::data::PrimType;
use unbound_input::{FocusCause, FocusChanged, FocusId, FocusManager};
use unbound_math::Rect;

impl<A: Application> AppRuntime<A> {
    /// 更新指定托盘实例的自定义菜单认领超时时间（毫秒）。
    pub fn set_custom_menu_timeout_ms(
        &self,
        id: unbound_platform::TrayId,
        timeout_ms: u64,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_custom_menu_timeout_ms(id, timeout_ms)
    }

    /// 记录焦点切入 `F9` 独立性能监测器浮层前的宿主焦点归还槽位。
    pub(crate) fn record_perf_monitor_return_focus(
        &mut self,
        from: Option<unbound_input::FocusId>,
        to: Option<unbound_input::FocusId>,
    ) {
        if to.is_some_and(is_perf_monitor_focus_id)
            && from.is_none_or(|id| !is_perf_monitor_focus_id(id))
        {
            self.perf_monitor_return_focus = from;
        }
    }

    /// 将焦点从 `F9` 独立性能监测器浮层归还至先前的宿主焦点（保持浮层可见状态不变）。
    pub(crate) fn restore_perf_monitor_return_focus(&mut self, cause: FocusCause) -> bool {
        let return_target = self.perf_monitor_return_focus.take();
        let changed = if let Some(prev) = return_target
            && !is_perf_monitor_focus_id(prev)
            && self.collector.focus_tree().is_focusable(prev)
            && self
                .focus
                .is_allowed_by_trap(self.collector.focus_tree(), prev)
        {
            self.focus
                .request_focus_in_tree(self.collector.focus_tree(), prev, cause)
        } else {
            self.focus.blur()
        };
        self.sync_focus_context();
        if let Some(fc) = changed {
            let _ = self.emit_focus_changed(fc);
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        true
    }

    /// 归约当前时钟下到期的所有定时器。
    pub fn poll_timers(&mut self) -> DirtyFlags {
        self.collect_timer_requests();
        let due = self.timers.due(self.now_ms());
        let mut flags = DirtyFlags::NONE;
        for event in due {
            if let AppEvent::Timer { token } = event {
                if self.handle_managed_tooltip_timer(token) {
                    flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    continue;
                }
            }
            flags = flags.merge(self.dispatch(event));
        }
        flags = flags.merge(self.poll_nested_hover_popovers());
        flags = flags.merge(self.poll_caret_blink());
        flags
    }

    fn handle_managed_tooltip_timer(&mut self, token: TimerToken) -> bool {
        if self.managed_tooltip.pending_timer != Some(token) {
            return false;
        }
        if !self.ctx.window_focused
            || self.has_tooltip_blocking_overlay()
            || self.is_pointer_tooltip_suppressed()
        {
            let now_ms = self.now_ms();
            let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            return true;
        }
        if self.managed_tooltip.on_timer(token) {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            return true;
        }
        false
    }

    pub(crate) fn update_managed_tooltip_focus(&mut self) -> bool {
        let raw_focus = self
            .ctx
            .focused_raw()
            .filter(|&k| self.ctx.focus_visual(k).show_focus_ring);
        let focus_anchor = self.resolve_tooltip_anchor(raw_focus);
        if focus_anchor != self.managed_tooltip.suppressed_focus_anchor {
            self.managed_tooltip.suppressed_focus_anchor = None;
        }
        if focus_anchor == self.managed_tooltip.last_focus_anchor {
            return false;
        }
        self.managed_tooltip.last_focus_anchor = focus_anchor;
        let now_ms = self.now_ms();
        match focus_anchor {
            Some(anchor)
                if self.ctx.window_focused
                    && !self.has_tooltip_blocking_overlay_for_anchor(Some(anchor))
                    && self.managed_tooltip.suppressed_focus_anchor != Some(anchor) =>
            {
                self.managed_tooltip.cancel_timer(&mut self.timers);
                let changed = !self.managed_tooltip.visible
                    || self.managed_tooltip.active_anchor != Some(anchor);
                self.managed_tooltip.active_anchor = Some(anchor);
                self.managed_tooltip.source = Some(TooltipTriggerSource::Keyboard);
                self.managed_tooltip.visible = true;
                if changed {
                    self.force_rebuild = true;
                    self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                changed
            }
            _ => {
                if self.managed_tooltip.source == Some(TooltipTriggerSource::Keyboard) {
                    let changed = self.managed_tooltip.hide(&mut self.timers, now_ms);
                    if changed {
                        self.force_rebuild = true;
                        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    changed
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn collect_timer_requests(&mut self) {
        let (requests, cancels) = self.ctx.take_timer_requests();
        let now = self.now_ms();
        for request in requests {
            self.timers.schedule(
                request.token,
                now,
                request.delay_ms,
                request.period_ms,
                request.event,
            );
        }
        for token in cancels {
            self.timers.cancel(token);
        }
    }

    /// 在本帧生成新模糊输出槽位后，将对应场景图元的采样槽位（及图集子区域的独立 UV）原地回填，
    /// 消除首帧未模糊闪现。
    pub(crate) fn backfill_blurred_texture_slots(&mut self) {
        for &(idx, blur_key, full_uv) in &self.last_blur_primitive_targets {
            if let Some(blurred_slot) = self.asset_hub.blurred_texture_slot_for_key(blur_key)
                && let Some(prim) = self.collector.primitives.get_mut(idx)
                && prim.prim_type() == PrimType::Image
            {
                prim.border_token_or_tex = blurred_slot;
                if let Some((p0, p1)) = full_uv
                    && let Some(payload) = self
                        .collector
                        .payloads
                        .get_mut(prim.extra_payload_idx as usize)
                {
                    payload.p0 = p0;
                    payload.p1 = p1;
                }
            }
        }
    }

    /// 在视频表面同帧换槽时，将已发射场景图元关联的模糊回填目标键从旧源槽位重定向至新源槽位，
    /// 避免 [`Self::backfill_blurred_texture_slots`] 查键断链或残留已销毁的旧模糊槽位引用。
    pub(crate) fn redirect_blur_primitive_targets_source(
        &mut self,
        old_source_slot: u32,
        new_source_slot: u32,
    ) {
        if old_source_slot == new_source_slot {
            return;
        }
        for &mut (_, ref mut blur_key, _) in &mut self.last_blur_primitive_targets {
            if blur_key.source_slot == old_source_slot {
                blur_key.source_slot = new_source_slot;
            }
        }
    }

    /// 获取焦点管理器，供外壳接入平台焦点事件。
    #[must_use]
    pub fn focus(&self) -> &FocusManager {
        &self.focus
    }

    /// 获取最近一帧采集的焦点树快照，供外壳与自动化门禁检查 `FocusScope` 拓扑。
    #[must_use]
    pub fn focus_tree(&self) -> &unbound_input::FocusTree {
        self.collector.focus_tree()
    }

    /// 不经过事件直接聚焦节点（或失焦）。
    ///
    /// host 将其用于窗口激活状态变更；测试用它复现运行时指针策略会解析出的焦点。
    ///
    pub fn focus_node(&mut self, node: Option<u64>) {
        self.pending_focus_request = None;
        let (changed, focus_event) = match node {
            Some(node) => {
                let fid = FocusId::new(node);
                if self.collector.focus_tree().is_focusable(fid) {
                    let fc = self.focus.request_focus_in_tree(
                        self.collector.focus_tree(),
                        fid,
                        FocusCause::Programmatic,
                    );
                    (fc.is_some(), fc)
                } else {
                    self.focus.request_focus(fid, FocusCause::Programmatic);
                    self.pending_focus_request = Some((node, FocusCause::Programmatic));
                    (true, None)
                }
            }
            None => {
                let fc = self.focus.blur();
                (fc.is_some(), fc)
            }
        };
        if changed {
            self.sync_focus_context();
            if let Some(fc) = focus_event {
                let _ = self.emit_focus_changed(fc);
            }
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
    }

    /// 处理 IME 更新。
    pub fn ime(&mut self, update: ImeUpdate) -> DirtyFlags {
        if let Some(flags) = self.handle_docked_devtools_ime(&update) {
            return flags;
        }
        self.ctx.ime_preedit_active = update.enabled && !update.preedit.is_empty();
        let blink_flags = self.reset_caret_blink_on_interaction();
        self.dispatch(AppEvent::Ime { update }).merge(blink_flags)
    }

    /// 更新用户日期与时间格式设置；仅当生效指纹变化时标记布局/文本/重绘脏标志并自动令 `memo` 失效。
    pub fn set_date_time_format_settings(
        &mut self,
        settings: DateTimeFormatSettings,
    ) -> DirtyFlags {
        if self.ctx.set_date_time_format_settings(settings) {
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    /// 显式注入操作系统日期时间格式快照；仅当生效指纹变化时标记脏标志并自动令 `memo` 失效。
    pub fn set_system_date_time_format(&mut self, snapshot: SystemDateTimeFormat) -> DirtyFlags {
        if self.ctx.set_system_date_time_format(snapshot) {
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    /// 配置延迟滚动恢复票据的默认超时时长（毫秒）。
    pub fn set_scroll_restore_timeout_ms(&mut self, timeout_ms: u64) {
        self.scroll_persistence.set_timeout_ms(timeout_ms);
    }

    /// 当前是否正处于 IME 组合预编辑态。
    #[must_use]
    pub const fn ime_preedit_active(&self) -> bool {
        self.ctx.ime_preedit_active()
    }

    /// 返回当前窗口与聚焦节点是否允许启用平台 IME（转发自 [`AppContext::is_ime_allowed`]）。
    #[must_use]
    pub const fn is_ime_allowed(&self) -> bool {
        self.ctx.is_ime_allowed()
    }

    /// 返回当前窗口运行时综合停靠准入状态（宿主能力允许、显式允许、无不透明覆盖层遮挡且非全屏）。
    #[must_use]
    pub fn runtime_accepts_dock_drop(&self) -> bool {
        self.host_capabilities.cross_window_docking
            && self.dock_drop_enabled()
            && !self.window_content_overlay().is_occluding_background()
            && !self.is_fullscreen()
    }

    /// 同步原生窗口激活聚焦状态，并在变化时向应用派发 [`AppEvent::WindowFocused`] 与触发重绘。
    pub fn set_window_focused(&mut self, focused: bool) -> DirtyFlags {
        if self.ctx.window_focused != focused {
            self.ctx.window_focused = focused;
            let _ = self.focus.set_window_active(focused);
            let now_ms = self.now_ms();
            self.caret_blink.on_window_focus_changed(focused, now_ms);
            let _ = self.ctx.on_scale_osd_window_focus_changed(focused);
            let mut extra_flags = DirtyFlags::NONE;
            if !focused {
                if self.clear_pressed_key_session() {
                    extra_flags = extra_flags.merge(DirtyFlags::PAINT);
                }
                self.current_modifiers = Modifiers::default();
                self.ctx.modifiers = Modifiers::default();
                self.shortcut_engine.clear_transient();
                self.passthrough_shortcut_engine.clear_transient();
                self.locked_pointer_target = None;
                self.shortcut_consumed_pointer_button = None;
                self.active_pointer_down_button = None;
                self.ctx.ime_preedit_active = false;
                let closed_overlays = self.overlays.dismiss_all_light_dismiss(
                    &mut self.focus,
                    self.collector.focus_tree(),
                    false,
                );
                if !closed_overlays.is_empty() {
                    for &node in &closed_overlays {
                        self.context_menu_submenu_paths.remove(&node);
                        self.context_menu_lazy_dispatched.remove(&node);
                        self.context_menu_hover_popovers.remove(&node);
                        self.context_menu_hover_sessions.remove(&node);
                    }
                    self.sync_overlay_context();
                    extra_flags = extra_flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    for node in closed_overlays {
                        extra_flags =
                            extra_flags.merge(self.dispatch(AppEvent::OverlayDismissed { node }));
                    }
                }
                extra_flags = extra_flags.merge(self.cancel_external_drag_session());
                if !self.outbound_drag_active {
                    extra_flags = extra_flags.merge(self.cancel_pointer());
                }
                if self
                    .icon_motions
                    .on_hard_suppress_all(self.ctx.motion_policy)
                {
                    extra_flags = extra_flags.merge(DirtyFlags::PAINT);
                }
            }
            self.sync_focus_context();
            let flags = self
                .dispatch(AppEvent::WindowFocused(focused))
                .merge(extra_flags)
                .merge(DirtyFlags::PAINT);
            self.force_rebuild = true;
            self.mark(flags);
            flags
        } else {
            if !focused {
                let cleared_press = self.clear_pressed_key_session();
                self.current_modifiers = Modifiers::default();
                self.ctx.modifiers = Modifiers::default();
                self.shortcut_engine.clear_transient();
                self.passthrough_shortcut_engine.clear_transient();
                self.locked_pointer_target = None;
                self.shortcut_consumed_pointer_button = None;
                self.active_pointer_down_button = None;
                self.ctx.ime_preedit_active = false;
                if !self.outbound_drag_active && self.has_active_pointer_interaction() {
                    return self.cancel_pointer();
                }
                if !self.outbound_drag_active {
                    self.pointer_gesture_absorption.reset();
                }
                let _ = self.cancel_external_drag_session();
                self.clear_edge_autoscroll();
                let _ = self.cancel_marquee_select();
                let _ = self.cancel_item_reorder();
                if cleared_press {
                    self.mark(DirtyFlags::PAINT);
                    return DirtyFlags::PAINT;
                }
            }
            DirtyFlags::NONE
        }
    }

    /// 计算运行时活节点经全部祖先 `SCROLL` / `CLIP` 视口与窗口视口逐级裁剪后的可见矩形。
    pub(crate) fn runtime_widget_clipped_rect(&self, effective_key: u64) -> Option<Rect> {
        let node_id = self.node_keys.get(&effective_key).copied()?;
        let node = self.world.get(node_id)?;
        let mut rect = node.world_rect;
        if !rect.width().is_finite()
            || !rect.height().is_finite()
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return None;
        }
        if !node.state.contains(unbound_world::NodeState::PORTAL) {
            let store = self.widget_state.borrow();
            let mut cur = node.parent;
            if cur != node_id {
                while let Some(anc) = self.world.get(cur) {
                    let is_scroll =
                        anc.desc.has(NodeFlags::SCROLL_X) || anc.desc.has(NodeFlags::SCROLL_Y);
                    if is_scroll
                        && anc.desc.key != 0
                        && let Some(st) = store.get::<unbound_widgets::ScrollState>(anc.desc.key)
                    {
                        rect.origin -= st.offset();
                    }
                    if is_scroll || anc.desc.has(NodeFlags::CLIP) {
                        rect = rect.intersect(&anc.world_rect);
                        if rect.is_empty() {
                            return None;
                        }
                    }
                    if anc.state.contains(unbound_world::NodeState::PORTAL) || anc.parent == cur {
                        break;
                    }
                    cur = anc.parent;
                }
            }
        }
        let vp_w = self.ctx.viewport.x;
        let vp_h = self.ctx.viewport.y;
        if vp_w.is_finite() && vp_h.is_finite() && vp_w > 0.0 && vp_h > 0.0 {
            rect = rect.intersect(&Rect::new(0.0, 0.0, vp_w, vp_h));
            if rect.is_empty() {
                return None;
            }
        }
        Some(rect)
    }

    /// `PathPicker` 输入框获得焦点时同步 `PathPickerCompletionState`：
    /// - 空值自动弹出历史下拉（若有历史）；
    /// - 有值默认全选文本且不自动弹出下拉。
    fn on_path_picker_focus_gained(&mut self, input_key: u64) {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return;
        };
        let Some(desc) = self.path_picker_descs.get(&root_key).cloned() else {
            return;
        };
        if desc.disabled {
            return;
        }
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let current_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(input_key)
            .map_or_else(|| desc.value.clone(), |st| st.text().to_owned());
        let suppress_select_all = self.last_programmatic_focus_key.take() == Some(input_key);
        {
            let mut store = self.widget_state.borrow_mut();
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            let select_all = comp.on_focus_gained(&desc, &current_text);
            if select_all
                && !suppress_select_all
                && let Some(edit) = store.get_mut::<unbound_widgets::TextEditState>(input_key)
            {
                edit.select_all();
            }
        }
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
    }

    /// `PathPicker` 输入框失去焦点时关闭补全/历史下拉。
    fn on_path_picker_focus_lost(&mut self, input_key: u64) {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return;
        };
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        {
            let mut store = self.widget_state.borrow_mut();
            if let Some(comp) =
                store.get_mut::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
            {
                comp.on_focus_lost();
            }
        }
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
    }

    /// 当键盘焦点（或顶层上下文菜单高亮行）位于可用嵌入式滑块行时，按 `direction`（`-1`/`+1`）步进并提交。
    pub(crate) fn try_step_focused_context_menu_slider(
        &mut self,
        direction: i32,
    ) -> Option<DirtyFlags> {
        let resolved = self
            .ctx
            .focused_raw()
            .and_then(|focused| self.resolve_context_menu_slider(focused))
            .or_else(|| {
                let menu = self.active_context_menus.last()?;
                let level = menu.levels.last()?;
                let idx = level.highlighted?;
                let meta = level.items.get(idx)?;
                if !meta.selectable {
                    return None;
                }
                let slider = meta.slider.as_ref()?.clone();
                let mut full_path = level.path.clone();
                full_path.push(idx);
                Some((menu.owner_key, full_path, slider))
            })?;
        let (menu_owner_key, path, slider) = resolved;
        let next_value = slider.spec.step_delta(direction);
        self.update_active_context_menu_slider_value(menu_owner_key, &path, next_value);
        self.force_rebuild = true;
        let dirty = if (next_value - slider.spec.value).abs() > f32::EPSILON {
            self.dispatch(AppEvent::ContextMenuSliderChanged {
                menu: menu_owner_key,
                path,
                value: next_value,
                committed: true,
            })
            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
        } else {
            DirtyFlags::NONE
        };
        Some(dirty)
    }

    pub(crate) fn reconcile_focus_tree(&mut self) -> bool {
        let auto_focus_scopes = core::mem::take(&mut self.pending_flyout_auto_focus_scopes);
        if let Some((key, cause)) = self.pending_focus_request.take() {
            self.focus.request_focus(FocusId::new(key), cause);
        } else if !auto_focus_scopes.is_empty() {
            let tree = self.collector.focus_tree();
            if let Some(target) =
                auto_focus_scopes
                    .into_iter()
                    .rev()
                    .find_map(|(overlay_key, scope_id)| {
                        if !self.overlays.stack().contains(overlay_key) {
                            return None;
                        }
                        if self.focus.is_focus_within(tree, scope_id) {
                            return None;
                        }
                        tree.first_focusable_in_scope(scope_id)
                            .filter(|&fid| self.focus.is_allowed_by_trap(tree, fid))
                    })
            {
                self.focus.request_focus(target, FocusCause::Programmatic);
            }
        }
        // 停靠态 DevTools 面板的 `FocusPayload` 在本帧后续 `DEBUG_LAYER` 合流阶段回放并对账；
        // 当焦点位于 DevTools 域内且停靠态激活时，跳过主树阶段的过早失焦，避免每帧清空 DevTools 焦点。
        let defer_docked_devtools_reconcile = self.inspector.enabled()
            && self.inspector.devtools().dock.is_docked()
            && (self
                .focus
                .focused()
                .is_some_and(unbound_devtools::is_devtools_focus_id)
                || self
                    .focus
                    .pending_focus()
                    .is_some_and(|(id, _)| unbound_devtools::is_devtools_focus_id(id)));
        let defer_perf_monitor_reconcile = self.performance.managed_overlay
            && self.performance.is_overlay_visible()
            && !self.performance.click_through
            && (self.focus.focused().is_some_and(is_perf_monitor_focus_id)
                || self
                    .focus
                    .pending_focus()
                    .is_some_and(|(id, _)| is_perf_monitor_focus_id(id)));
        let defer_exploded_hud_reconcile = self.exploded_view.is_active()
            && (self
                .focus
                .focused()
                .is_some_and(unbound_devtools::is_exploded_hud_focus_id)
                || self
                    .focus
                    .pending_focus()
                    .is_some_and(|(id, _)| unbound_devtools::is_exploded_hud_focus_id(id)));
        let prev_focused = self.focus.focused();
        let auto_blur_reason = if defer_docked_devtools_reconcile
            || defer_perf_monitor_reconcile
            || defer_exploded_hud_reconcile
        {
            None
        } else {
            prev_focused.and_then(|fid| {
                let tree = self.collector.focus_tree();
                let is_focusable = tree.is_focusable(fid);
                let allowed_by_trap = self.focus.is_allowed_by_trap(tree, fid);
                let became_read_only = self.did_focused_text_input_become_read_only(fid);
                classify_auto_blur(is_focusable, allowed_by_trap, became_read_only)
            })
        };
        if let Some(reason) = auto_blur_reason
            && let Some(fid) = prev_focused
        {
            // 强制失焦前先优雅取消/收口当前控件的 IME 预编辑组合状态，严禁组合串泄漏至新焦点控件。
            let settled_ime = self.settle_ime_preedit_for_node(fid.raw());
            if settled_ime {
                self.force_rebuild = true;
                self.mark(DirtyFlags::PAINT);
            }
            let _ = reason;
        }
        let changed = if defer_docked_devtools_reconcile
            || defer_perf_monitor_reconcile
            || defer_exploded_hud_reconcile
        {
            None
        } else if auto_blur_reason == Some(AutoBlurReason::ReadOnly) {
            // 文本输入控件切换为只读态时仍可能保持可聚焦以支持选区复制，但编辑态必须自动失焦；
            // 失焦操作不清理 FocusScope 的 last_focused 记忆（对齐 ADR-0158）。
            self.focus.blur()
        } else {
            self.focus.reconcile(self.collector.focus_tree())
        };
        if let Some(ref fc) = changed
            && matches!(fc.cause, FocusCause::Keyboard | FocusCause::Programmatic)
            && let Some(next) = fc.to
        {
            self.pending_bring_into_view =
                Some(keyboard_dispatch::BringIntoViewRequest::new(next.raw()));
        }
        self.sync_focus_context();
        if let Some(fc) = changed {
            let _ = self.emit_focus_changed(fc);
            self.mark(DirtyFlags::PAINT);
            true
        } else {
            false
        }
    }

    /// 判定当前聚焦的文本输入控件是否在本帧从可编辑态切换为只读态。
    fn did_focused_text_input_become_read_only(&self, fid: FocusId) -> bool {
        if self.ctx.focused_id != Some(fid) {
            return false;
        }
        if !matches!(
            self.ctx.focused_text_input_mode,
            unbound_input::TextInputMode::Active { .. }
        ) {
            return false;
        }
        let tree = self.collector.focus_tree();
        if !tree.is_focusable(fid)
            || !matches!(
                tree.text_input_mode(fid),
                unbound_input::TextInputMode::None
            )
        {
            return false;
        }
        self.collector
            .semantics
            .get(fid.raw())
            .is_some_and(|node| node.read_only)
    }

    /// 在节点失焦前优雅取消其持有的 IME 预编辑组合状态并清除全局预编辑标志。
    ///
    /// 返回 `true` 表示确实清理了活跃组合状态或预编辑标志。
    pub(crate) fn settle_ime_preedit_for_node(&mut self, node_key: u64) -> bool {
        let mut cleared = false;
        {
            let mut store = self.widget_state.borrow_mut();
            if let Some(edit) = store.get_mut::<unbound_widgets::TextEditState>(node_key)
                && edit.cancel_composition()
            {
                cleared = true;
            }
            if let Some(editor) = store.get_mut::<unbound_widgets::CodeEditorState>(node_key)
                && editor.cancel_ime()
            {
                cleared = true;
            }
        }
        if self.ctx.ime_preedit_active {
            self.ctx.ime_preedit_active = false;
            cleared = true;
        }
        cleared
    }

    /// 统一的焦点生命周期通知出口。
    ///
    /// 仅在 `changed.from != changed.to` 时向宿主 [`Application::reduce`] 派发
    /// [`AppEvent::FocusChanged`]；默认不强制触发重排，仅合并宿主主动返回的脏标记。
    pub(crate) fn emit_focus_changed(&mut self, changed: FocusChanged) -> DirtyFlags {
        if changed.from == changed.to {
            return DirtyFlags::NONE;
        }
        let outcome = self.app.reduce(
            &mut self.state,
            AppEvent::FocusChanged(changed),
            &mut self.ctx,
        );
        self.mark(outcome.dirty);
        outcome.dirty
    }

    pub(crate) fn sync_focus_context(&mut self) {
        if let Some(policy) = self.ctx.take_pending_focus_visual_policy() {
            self.focus.set_visual_policy(policy);
        }
        let prev_focused = self.ctx.focused_id;
        let _ = self.sync_modal_stack_press_guard();
        let focused = self.focus.focused();
        if self
            .pressed_key_session
            .is_some_and(|session| focused.map(FocusId::raw) != Some(session.node))
        {
            let _ = self.clear_pressed_key_session();
        }
        let tree = self.collector.focus_tree();
        self.ctx.focused_id = focused;
        self.ctx.focus_visual_active = self.focus.visual_active();
        self.ctx.focus_visual_policy = self.focus.visual_policy();
        self.ctx.focused_scope_ancestors.clear();
        if let Some(fid) = focused {
            self.ctx.focused_scope_ancestors.extend(tree.ancestors(fid));
        }
        self.ctx.focused_text_input_mode = self.focus.text_input_mode(tree);
        if self.icon_motions.on_focus_changed(
            prev_focused.map(FocusId::raw),
            focused.map(FocusId::raw),
            self.ctx.focus_visual_active,
            self.ctx.motion_policy,
        ) {
            self.mark(DirtyFlags::PAINT);
        }
        self.collector
            .semantics
            .sync_focus(focused.map(FocusId::raw), self.focus.window_active());
        self.sync_a11y_projection();
        if let Some(prev_fid) = prev_focused
            && prev_focused != focused
        {
            let prev_key = prev_fid.raw();
            // 任意失焦路径（包括只读切换、隐藏、卸载、点击外部与快捷键切焦）均须收口 IME 组合串，
            // 避免旧控件的预编辑状态泄漏至新焦点控件。
            if self.settle_ime_preedit_for_node(prev_key) {
                self.force_rebuild = true;
                self.mark(DirtyFlags::PAINT);
            }
            if self.path_picker_inputs.contains_key(&prev_key) {
                self.on_path_picker_focus_lost(prev_key);
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            if (self.path_picker_inputs.contains_key(&prev_key)
                || self.form_bindings.contains_commit(prev_key))
                && self.commit_text_input(prev_key, false)
            {
                self.force_rebuild = true;
                self.mark(DirtyFlags::ALL);
            }
        }
        if let Some(fid) = focused
            && prev_focused != focused
        {
            let focused_key = fid.raw();
            if self.path_picker_inputs.contains_key(&focused_key) {
                self.on_path_picker_focus_gained(focused_key);
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            } else {
                self.last_programmatic_focus_key = None;
            }
            if !self.path_picker_inputs.contains_key(&focused_key)
                && self.form_bindings.contains_commit(focused_key)
            {
                let baseline = self
                    .widget_state
                    .borrow()
                    .get::<unbound_widgets::TextEditState>(focused_key)
                    .map(|st| st.text().to_owned())
                    .unwrap_or_default();
                self.text_input_last_committed.insert(focused_key, baseline);
            }
        }
    }
}

/// 运行时帧调和阶段触发自动失焦的原因分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoBlurReason {
    /// 持焦文本输入控件从可编辑态切换为只读态。
    ReadOnly,
    /// 持焦控件被隐藏、禁用或从树真卸载（不再可聚焦）。
    UnfocusableOrUnmounted,
    /// 持焦控件越出当前活跃模态焦点陷阱边界。
    TrappedOutsideModal,
}

/// 判定当前聚焦节点在帧调和阶段是否应触发自动安全失焦。
#[inline]
pub(crate) const fn classify_auto_blur(
    is_focusable: bool,
    allowed_by_trap: bool,
    became_read_only: bool,
) -> Option<AutoBlurReason> {
    if !is_focusable {
        Some(AutoBlurReason::UnfocusableOrUnmounted)
    } else if !allowed_by_trap {
        Some(AutoBlurReason::TrappedOutsideModal)
    } else if became_read_only {
        Some(AutoBlurReason::ReadOnly)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoBlurReason, classify_auto_blur};
    use unbound_input::{
        FocusCause, FocusId, FocusManager, FocusNode, FocusScope, FocusTree, ScopeId, TextInputMode,
    };
    use unbound_math::Rect;
    use unbound_widgets::{TextEditState, TextInputDesc, TextInputEvent, reduce_text_input};

    #[test]
    fn classify_auto_blur_detects_read_only_hidden_unmounted_and_trapped() {
        assert_eq!(
            classify_auto_blur(false, true, false),
            Some(AutoBlurReason::UnfocusableOrUnmounted)
        );
        assert_eq!(
            classify_auto_blur(true, false, false),
            Some(AutoBlurReason::TrappedOutsideModal)
        );
        assert_eq!(
            classify_auto_blur(true, true, true),
            Some(AutoBlurReason::ReadOnly)
        );
        assert_eq!(classify_auto_blur(true, true, false), None);
    }

    #[test]
    fn reconcile_unmounted_and_disabled_auto_blurs_and_preserves_scope_memory() {
        let scope = ScopeId::from_raw(10);
        let input_a = FocusId::new(101);
        let input_b = FocusId::new(102);

        let mut tree = FocusTree::default();
        tree.begin_scope(FocusScope::new(scope));
        tree.push_node(FocusNode::new(input_a).with_text_input(TextInputMode::active(true)));
        tree.push_node(FocusNode::new(input_b).with_text_input(TextInputMode::active(true)));
        tree.end_scope();

        let mut manager = FocusManager::default();
        let fc = manager
            .request_focus_in_tree(&tree, input_a, FocusCause::Programmatic)
            .expect("focus should move to input_a");
        assert_eq!(fc.to, Some(input_a));
        assert_eq!(manager.last_focused_for(scope), Some(input_a));

        // 模拟虚拟列表临时回收或跨标签隐藏：input_a 从新焦点树消失，仅 input_b 存活。
        let mut next_tree = FocusTree::default();
        next_tree.begin_scope(FocusScope::new(scope));
        next_tree.push_node(FocusNode::new(input_b).with_text_input(TextInputMode::active(true)));
        next_tree.end_scope();

        let fallback = manager
            .reconcile(&next_tree)
            .expect("unmounted focused input must auto-blur and fall back");
        assert_eq!(fallback.from, Some(input_a));
        assert_eq!(fallback.to, Some(input_b));

        // 模拟只读态主动失焦：不硬清 FocusScope 的 last_focused 记忆（对齐 ADR-0158）。
        let blurred = manager.blur().expect("blur should clear active focus");
        assert_eq!(blurred.to, None);
        assert_eq!(manager.last_focused_for(scope), Some(input_b));
    }

    #[test]
    fn ime_preedit_is_cancelled_before_blur_without_leaking_to_next_input() {
        let desc = TextInputDesc::new(Rect::new(0.0, 0.0, 160.0, 32.0));
        let mut source = TextEditState::with_text("hello ");
        let target = TextEditState::with_text("world");

        let _ = reduce_text_input(
            &desc,
            &mut source,
            &TextInputEvent::ImePreedit {
                text: "ni".to_owned(),
                cursor: Some(2),
            },
        );
        assert!(source.preedit().is_some());

        // 失焦前收口组合态：源控件回滚预编辑，目标控件完全不受污染。
        assert!(source.cancel_composition());
        assert!(source.preedit().is_none());
        assert_eq!(source.text(), "hello ");
        assert!(target.preedit().is_none());
        assert_eq!(target.text(), "world");
    }
}
