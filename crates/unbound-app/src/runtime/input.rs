use crate::ActiveContextMenuSliderDrag;

#[derive(Debug, Clone)]
pub(crate) struct LastLeftClickRecord {
    pub(crate) target: u64,
    pub(crate) isolated_control_owner: Option<u64>,
    pub(crate) path: Vec<u64>,
    pub(crate) position: Vec2,
    pub(crate) time: f64,
    pub(crate) from_pointer_down_rebuild: bool,
}
use crate::ActiveFlyoutResizeDrag;
use crate::AppEvent;
use crate::AppKey;
use crate::AppRuntime;
use crate::Application;
use crate::AutoScrollMode;
use crate::AutoScrollSession;
use crate::BUILTIN_TEXT_CONTEXT_MENU_KEY;
use crate::BubbleTrace;
use crate::DirtyFlags;
use crate::EdgeAutoScrollLease;
use crate::LogicalScrollSource;
use crate::MAX_BUBBLE_DEPTH;
use crate::Modifiers;
use crate::NATIVE_POPUP_ANCHOR_SUPPRESS_WINDOW_SEC;
use crate::PendingSelectCommit;
use crate::Propagation;
use crate::SelectOptionClickOutcome;
use crate::TabSubHit;
use crate::TooltipTriggerSource;
use crate::ViewBuilder;
use crate::WindowCommand;
use crate::auto_scroll_cursor;
use crate::collapsible_split_pane::CollapsiblePaneRuntimeState;
use crate::cursor_kind_from_node_icon;
use crate::live_sub_widget_rect;
use crate::panel_stack::PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP;
use crate::panel_stack::PanelStackRuntimeState;
use crate::performance::is_perf_monitor_focus_id;
use crate::performance::is_perf_monitor_key;
use crate::persistence::PersistedPanelStackState;
use crate::resizable_popup::ResizeBehaviorMode;
use crate::scale_osd::ScaleOsdButton;
use crate::settings::select_popup_key;
use crate::ui_state_scope::UiStateScope;
use unbound_abi::NodeFlags;
use unbound_input::CommandId;
use unbound_input::InputChord;
use unbound_input::PointerButton;
use unbound_input::PointerEvent;
use unbound_input::PointerTargetContext;
use unbound_input::ShortcutContextStack;
use unbound_input::ShortcutInputEvent;
use unbound_input::TriggerPhase;
use unbound_input::WheelDirection;
use unbound_input::{FocusCause, FocusId};
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_workspace::ActiveDragKind;
use unbound_world::NodeId;

impl<A: Application> AppRuntime<A> {
    pub fn clear_shortcut_pending(&mut self) {
        self.shortcut_engine.clear_pending_sequence();
        self.passthrough_shortcut_engine.clear_pending_sequence();
    }

    fn sync_text_input_key_context(&mut self) {
        self.ctx.text_input_key_context = self.key_context.as_deref() == Some("TextInput")
            || self
                .shortcut_context_stack
                .context_names()
                .contains(&"TextInput");
    }

    pub fn set_key_context(&mut self, context: Option<&str>) {
        self.key_context = context.map(str::to_owned);
        self.sync_text_input_key_context();
        self.shortcut_engine.clear_pending_sequence();
        self.passthrough_shortcut_engine.clear_pending_sequence();
    }

    #[must_use]
    pub const fn shortcut_context_stack(&self) -> &ShortcutContextStack {
        &self.shortcut_context_stack
    }

    pub fn shortcut_context_stack_mut(&mut self) -> &mut ShortcutContextStack {
        self.shortcut_engine.clear_pending_sequence();
        self.passthrough_shortcut_engine.clear_pending_sequence();
        &mut self.shortcut_context_stack
    }

    pub fn set_shortcut_context_stack(&mut self, stack: ShortcutContextStack) {
        self.shortcut_context_stack = stack;
        self.sync_text_input_key_context();
        self.shortcut_engine.clear_pending_sequence();
        self.passthrough_shortcut_engine.clear_pending_sequence();
    }

    #[must_use]
    pub fn shortcut_label_for(&self, id: &str) -> Option<String> {
        self.command_registry
            .shortcut_label_for(&CommandId::new(id), &self.keymap_overrides)
    }

    pub(crate) fn rebuild_shortcut_engine(&mut self) {
        self.shortcut_engine = self.command_registry.build_engine(&self.keymap_overrides);
        self.passthrough_shortcut_engine = crate::runtime::build_passthrough_shortcut_engine(
            &self.command_registry,
            &self.keymap_overrides,
        );
    }

    #[must_use]
    pub fn active_shortcut_context_stack(&self) -> ShortcutContextStack {
        self.collect_active_shortcut_context_stack()
    }

    pub(crate) fn dispatch_shortcut_matches_with_stack(
        &mut self,
        matches: Vec<unbound_input::ShortcutMatch<CommandId>>,
        active_stack: &ShortcutContextStack,
    ) -> (DirtyFlags, bool) {
        let mut dirty = DirtyFlags::NONE;
        let mut handled = false;
        for m in matches {
            if let Some(host_dirty) = self.try_dispatch_host_command(&m.action, m.phase) {
                dirty = dirty.merge(host_dirty);
                handled = true;
                continue;
            }
            let target = active_stack
                .resolve_target_for_context(m.context.as_deref())
                .or_else(|| self.ctx.focused_raw());
            let outcome = self.dispatch_outcome(AppEvent::Command {
                id: m.action,
                target,
                phase: m.phase,
            });
            dirty = dirty.merge(outcome.dirty);
            if outcome.propagation == Propagation::Stop || outcome.dirty != DirtyFlags::NONE {
                handled = true;
            }
        }
        (dirty, handled)
    }

    pub(crate) fn dispatch_shortcut_matches_with_pointer(
        &mut self,
        matches: Vec<unbound_input::ShortcutMatch<CommandId>>,
        pointer_target: Option<&PointerTargetContext>,
    ) -> DirtyFlags {
        let active_stack = self.collect_active_shortcut_context_stack();
        let mut dirty = DirtyFlags::NONE;
        for m in matches {
            let target =
                active_stack.resolve_target_with_pointer(m.context.as_deref(), pointer_target);
            dirty = dirty.merge(self.dispatch(AppEvent::Command {
                id: m.action,
                target,
                phase: m.phase,
            }));
        }
        dirty
    }

    fn build_wheel_chord(&self, delta: Vec2) -> Option<InputChord> {
        let dir = if delta.y.abs() >= delta.x.abs() {
            if delta.y > 0.0 {
                Some(WheelDirection::Up)
            } else if delta.y < 0.0 {
                Some(WheelDirection::Down)
            } else {
                None
            }
        } else if delta.x < 0.0 {
            Some(WheelDirection::Left)
        } else if delta.x > 0.0 {
            Some(WheelDirection::Right)
        } else {
            None
        }?;
        let mut chord = InputChord::wheel(dir);
        chord.ctrl = self.current_modifiers.ctrl;
        chord.shift = self.current_modifiers.shift;
        chord.alt = self.current_modifiers.alt;
        chord.meta = self.current_modifiers.meta;
        Some(chord)
    }

    fn is_hotkey_recording(&self) -> bool {
        self.ctx.focused_raw().is_some_and(|fk| {
            self.widget_state
                .borrow()
                .get::<unbound_widgets::HotkeyInputState>(fk)
                .is_some_and(|st| st.recording)
        })
    }

    fn try_record_hotkey_input(&mut self, chord: InputChord) -> bool {
        let Some(focused_key) = self.ctx.focused_raw() else {
            return false;
        };
        let existing = self
            .command_registry
            .resolve_effective_bindings(&self.keymap_overrides);
        let cmd_id = CommandId::new("hotkey_input.recording");
        let mut store = self.widget_state.borrow_mut();
        let Some(st) = store.get_mut::<unbound_widgets::HotkeyInputState>(focused_key) else {
            return false;
        };
        if !st.recording {
            return false;
        }
        let outcome = st.handle_input(chord, None, &existing, &cmd_id);
        !matches!(
            outcome,
            unbound_widgets::hotkey_input::HotkeyRecordOutcome::Ignored
        )
    }

    fn resolve_pointer_target_context(&self, node: u64) -> Option<PointerTargetContext> {
        if let Some(target) = self.pointer_target_contexts.get(&node) {
            return Some(target.clone());
        }
        if let Some((tabs_key, hit_target)) = self.resolve_tab_middle_close_target(node) {
            return Some(PointerTargetContext::tab_item(
                unbound_widgets::tab_item_node(tabs_key, hit_target.index),
            ));
        }
        None
    }

    pub(crate) fn collect_shortcut_contexts_with_pointer(
        &self,
        pointer_target: Option<&PointerTargetContext>,
    ) -> Vec<String> {
        let active_stack = self.collect_active_shortcut_context_stack();
        let mut contexts: Vec<String> = active_stack
            .context_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if let Some(pt) = pointer_target {
            if let Some(pos) = contexts.iter().position(|c| c == &pt.context) {
                contexts.remove(pos);
            }
            contexts.push(pt.context.clone());
        }
        contexts
    }

    fn has_matching_shortcut_binding(
        &self,
        chord: InputChord,
        phase: Option<TriggerPhase>,
        contexts: &[&str],
    ) -> bool {
        self.shortcut_engine.bindings().iter().any(|b| {
            b.sequence.steps().first() == Some(&chord)
                && phase.is_none_or(|p| b.phase == p)
                && b.context
                    .as_deref()
                    .is_none_or(|ctx| contexts.contains(&ctx))
        })
    }

    pub(crate) fn is_key_in_overlay_subtree(&self, key: u64, overlay_node: u64) -> bool {
        if self.overlay_hit_owners.get(&key).copied() == Some(overlay_node) {
            return true;
        }
        let lookup_key = self.hit_owners.get(&key).copied().unwrap_or(key);
        if key == overlay_node || lookup_key == overlay_node {
            return true;
        }
        let Some(mut cur) = self
            .node_keys
            .get(&lookup_key)
            .copied()
            .or_else(|| self.world.find_key(lookup_key))
        else {
            return false;
        };
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(d) = self.world.get(cur) else {
                break;
            };
            if d.desc.key == overlay_node {
                return true;
            }
            if d.parent == cur {
                break;
            }
            cur = d.parent;
        }
        false
    }

    pub(crate) fn is_pointer_tooltip_suppressed(&self) -> bool {
        self.router.pointer().pressed().is_some()
            || self.router.pointer().capture().is_some()
            || self.active_context_menu_slider_drag.is_some()
            || self.active_split_drag.is_some()
            || self.popup_resize_session.is_dragging()
            || self.active_flyout_resize_drag.is_some()
            || self.active_modal_resize_drag
    }

    fn update_managed_tooltip_pointer(&mut self) -> bool {
        if self.is_pointer_tooltip_suppressed() {
            self.managed_tooltip.last_pointer_hover = None;
            self.managed_tooltip.cancel_timer(&mut self.timers);
            return if self.managed_tooltip.source == Some(TooltipTriggerSource::Pointer) {
                self.dismiss_managed_tooltip(false)
            } else {
                false
            };
        }
        let hovered = self.resolve_tooltip_anchor(self.router.hover());
        if hovered == self.managed_tooltip.last_pointer_hover {
            return false;
        }
        self.managed_tooltip.last_pointer_hover = hovered;
        let now_ms = self.now_ms();
        match hovered {
            Some(anchor)
                if self.ctx.window_focused
                    && !self.has_tooltip_blocking_overlay_for_anchor(Some(anchor)) =>
            {
                let delay_ms = self
                    .managed_tooltip
                    .registered_anchors
                    .get(&anchor)
                    .copied()
                    .unwrap_or(unbound_widgets::TOOLTIP_DELAY_MS as u64);
                let warm = self.managed_tooltip.in_warmup(now_ms);
                self.managed_tooltip.cancel_timer(&mut self.timers);
                let was_visible = self.managed_tooltip.visible;
                let prev_anchor = self.managed_tooltip.active_anchor;
                if was_visible && prev_anchor != Some(anchor) {
                    self.managed_tooltip.last_hidden_ms = Some(now_ms);
                }
                self.managed_tooltip.active_anchor = Some(anchor);
                self.managed_tooltip.source = Some(TooltipTriggerSource::Pointer);
                if warm || delay_ms == 0 {
                    self.managed_tooltip.visible = true;
                    let changed = !was_visible || prev_anchor != Some(anchor);
                    if changed {
                        self.force_rebuild = true;
                        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    changed
                } else {
                    self.managed_tooltip.visible = false;
                    let token = self.ctx.allocate_timer();
                    self.timers
                        .schedule(token, now_ms, delay_ms, None, AppEvent::Timer { token });
                    self.managed_tooltip.pending_timer = Some(token);
                    if was_visible {
                        self.force_rebuild = true;
                        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                    was_visible
                }
            }
            _ => {
                if self.managed_tooltip.source == Some(TooltipTriggerSource::Pointer) {
                    self.dismiss_managed_tooltip(false)
                } else {
                    false
                }
            }
        }
    }

    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.ctx.single_click_cooldown_ms
    }

    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.ctx.single_click_cooldown_ms = cooldown_ms;
        let _ = self.ctx.take_pending_single_click_cooldown_ms();
        self.router.set_single_click_cooldown_ms(cooldown_ms);
    }

    pub(crate) fn sync_pointer_cooldown_from_context(&mut self) {
        if let Some(cooldown_ms) = self.ctx.take_pending_single_click_cooldown_ms() {
            self.router.set_single_click_cooldown_ms(cooldown_ms);
        }
    }

    pub fn pointer_move(&mut self, pos: Vec2) -> DirtyFlags {
        self.router.set_last_position(pos);
        if self.performance.managed_overlay
            && self.performance.is_overlay_visible()
            && !self.performance.click_through
        {
            if self.performance.is_dragging() {
                self.performance.update_drag(pos);
                self.ctx.pointer = self.to_host_pointer(pos);
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                return DirtyFlags::PAINT;
            }
            let hover_key = self
                .router
                .pick(pos)
                .map(|hit| hit.node)
                .filter(|&k| is_perf_monitor_key(k));
            if hover_key != self.performance.last_hover_key {
                self.performance.last_hover_key = hover_key;
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        } else if self.performance.last_hover_key.is_some() {
            self.performance.last_hover_key = None;
        }
        if let Some(flags) = self.handle_exploded_hud_pointer_move(pos) {
            self.ctx.pointer = self.to_host_pointer(pos);
            return flags;
        }
        if let Some(flags) = self.handle_devtools_pointer_move(pos) {
            self.ctx.pointer = self.to_host_pointer(pos);
            return flags;
        }
        if let Some(flags) = self.handle_exploded_camera_pointer_move(pos) {
            self.ctx.pointer = self.to_host_pointer(pos);
            return flags;
        }
        let exploded_hover_changed = self.update_exploded_3d_hover(pos);
        let (exploded_resolved, effective_pos, host_pos) =
            match self.resolve_exploded_host_pointer(pos, false) {
                crate::exploded_host::ExplodedHostPointer::PassThrough2D => {
                    (false, pos, self.to_host_pointer(pos))
                }
                crate::exploded_host::ExplodedHostPointer::Blocked => {
                    return if exploded_hover_changed {
                        DirtyFlags::PAINT
                    } else {
                        DirtyFlags::NONE
                    };
                }
                crate::exploded_host::ExplodedHostPointer::Mapped {
                    window_pos,
                    host_pos,
                    ..
                } => (true, window_pos, host_pos),
            };
        self.ctx.pointer = host_pos;
        if let Some(session) = self.auto_scroll.as_mut() {
            session.pointer = pos;
            if session.mode == AutoScrollMode::PendingMiddleDown
                && (pos - session.anchor).length() >= unbound_widgets::AUTO_SCROLL_DRAG_THRESHOLD
            {
                session.mode = AutoScrollMode::HoldDrag;
            }
            let (_, dir) =
                unbound_widgets::compute_auto_scroll_velocity(pos - session.anchor, session.axes);
            session.direction = dir;
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.cursor = auto_scroll_cursor::auto_scroll_cursor_kind(session.axes, dir);
            self.mark(DirtyFlags::PAINT);
            return DirtyFlags::PAINT;
        }
        let mut flags = if exploded_hover_changed {
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        };
        if let Some(ps_flags) = self.try_panel_stack_pointer_move(effective_pos) {
            return flags.merge(ps_flags);
        }
        if !self.shortcut_engine.bindings().is_empty()
            && !self.ctx.ime_preedit_active
            && !self.has_active_direct_manipulation_capture()
        {
            let locked_pt = self
                .locked_pointer_target
                .as_ref()
                .map(|(_, target)| target.clone());
            let ctx_owned = self.collect_shortcut_contexts_with_pointer(locked_pt.as_ref());
            let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
            let matches = self.shortcut_engine.process(
                ShortcutInputEvent::Move {
                    position: effective_pos,
                    now: self.time,
                },
                &ctx_refs,
            );
            if !matches.is_empty() {
                if let Some(btn) = self.resolve_consumed_mouse_button(&matches) {
                    self.shortcut_consumed_pointer_button = Some(btn);
                }
                let cancelled = self.router.cancel();
                self.sync_router_context();
                if let Some(ev) = cancelled {
                    flags = flags.merge(self.reduce_pointer(ev));
                }
                flags = flags.merge(DirtyFlags::PAINT).merge(
                    self.dispatch_shortcut_matches_with_pointer(matches, locked_pt.as_ref()),
                );
                self.mark(flags);
                return flags;
            }
        }
        let prev_hovered = self.ctx.hovered;
        let prev_hovered_ancestors = self.ctx.hovered_ancestors.clone();
        let prev_cursor = self.ctx.cursor;
        let prev_pressed = self.ctx.pressed;
        let prev_cursor_override = self.app_cursor_override;
        let event = if exploded_resolved {
            self.router.pointer_move_resolved(pos, effective_pos)
        } else {
            self.router.pointer_move(pos)
        };
        if self.router.pointer().capture().is_none() && !self.popup_resize_session.is_dragging() {
            self.app_cursor_override = None;
        }
        self.sync_router_context();
        let synced_cursor = self.ctx.cursor;
        if let Some(event) = event {
            flags = flags.merge(self.reduce_pointer(event));
        } else if let Some(slider_dirty) = self.try_drag_active_context_menu_slider(effective_pos) {
            flags = flags.merge(slider_dirty);
        }
        if self.ctx.cursor != synced_cursor {
            self.app_cursor_override = Some(self.ctx.cursor);
        }
        if self.ctx.hovered != prev_hovered
            || self.ctx.hovered_ancestors != prev_hovered_ancestors
            || self.ctx.cursor != prev_cursor
            || self.ctx.pressed != prev_pressed
            || self.app_cursor_override != prev_cursor_override
            || (self.inspector.enabled() && self.inspector.devtools().pick_mode.is_active())
        {
            flags = flags.merge(DirtyFlags::PAINT);
        }
        let hovered_with_rect = self.router.hover().and_then(|node| {
            let rect = self.widget_rect(node).or_else(|| {
                self.router
                    .pick(pos)
                    .filter(|region| region.node == node)
                    .map(|region| region.bounds)
            })?;
            Some((node, rect))
        });
        for hover_event in self.local_hover.update(pos, hovered_with_rect) {
            flags = flags.merge(self.dispatch(hover_event));
        }
        let now_ms = self.now_ms();
        let mut nested_hover_changed = false;
        for bar in &mut self.active_address_bars {
            if bar.shortcut_popover.update_pointer(host_pos, now_ms)
                || bar.shortcut_popover.tick(now_ms)
            {
                nested_hover_changed = true;
            }
            self.address_bar_hover_popovers
                .insert(bar.bar_key, bar.shortcut_popover);
        }
        for sb in &mut self.active_search_boxes {
            if sb.shortcut_popover.update_pointer(host_pos, now_ms)
                || sb.shortcut_popover.tick(now_ms)
            {
                nested_hover_changed = true;
            }
            self.search_box_hover_popovers
                .insert(sb.box_key, sb.shortcut_popover);
        }
        for menu in &mut self.active_context_menus {
            if !menu.has_footer_popover {
                continue;
            }
            let was_open = menu.footer_popover.open;
            if menu.footer_popover.update_pointer(host_pos, now_ms)
                || menu.footer_popover.tick(now_ms)
            {
                nested_hover_changed = true;
            }
            if menu.footer_popover.open
                && (!was_open || menu.footer_popover.close_deadline_ms.is_none())
                && self
                    .context_menu_submenu_paths
                    .remove(&menu.owner_key)
                    .is_some()
            {
                nested_hover_changed = true;
            }
            self.context_menu_hover_popovers
                .insert(menu.owner_key, menu.footer_popover);
        }
        if nested_hover_changed {
            self.force_rebuild = true;
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if self.ctx.update_scale_osd_hover(host_pos) {
            self.force_rebuild = true;
            flags = flags.merge(DirtyFlags::PAINT);
        }
        if self.global_drag_state.is_in_app_data_drag() {
            let prev_phase = self.global_drag_state.guard_phase;
            let prev_hovered = self.global_drag_state.hovered_target;
            let _ = self
                .drag_guard
                .on_pointer_move([f64::from(host_pos.x), f64::from(host_pos.y)], now_ms);
            self.global_drag_state.cursor = Some([host_pos.x, host_pos.y]);
            let hovered_target = self.sync_in_app_data_drag_hover(host_pos, now_ms);
            let next_phase = self.drag_guard.phase();
            self.global_drag_state.guard_phase = next_phase;
            self.global_drag_state.hovered_target = hovered_target;
            if next_phase != prev_phase || hovered_target != prev_hovered {
                self.bump_global_drag_generation();
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            } else {
                self.ctx.global_drag_state.cursor = self.global_drag_state.cursor;
            }
        }
        if self.update_managed_tooltip_pointer() {
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        self.mark(flags);
        flags
    }

    pub fn pointer_down(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags {
        if let Some(flags) = self.handle_exploded_hud_pointer_down(pos, button) {
            return flags;
        }
        if let Some(flags) = self.handle_devtools_pointer_down(pos, button) {
            return flags;
        }
        if let Some(flags) = self.handle_exploded_camera_pointer_down(pos, button) {
            return flags;
        }
        let (exploded_resolved, effective_pos, exploded_host_pos, exploded_down_plane) =
            match self.resolve_exploded_host_pointer(pos, true) {
                crate::exploded_host::ExplodedHostPointer::PassThrough2D => {
                    (false, pos, self.to_host_pointer(pos), None)
                }
                crate::exploded_host::ExplodedHostPointer::Blocked => {
                    self.suppress_pointer_up_button = Some(button);
                    return DirtyFlags::NONE;
                }
                crate::exploded_host::ExplodedHostPointer::Mapped {
                    window_pos,
                    host_pos,
                    plane,
                } => (true, window_pos, host_pos, plane),
            };
        self.sync_pointer_cooldown_from_context();
        self.sync_drag_guard_config_from_context();
        let (bypass_select_popup_cooldown, bypass_outside_light_dismiss_cooldown) = if button
            == PointerButton::Left
        {
            let hit_node = if exploded_resolved {
                self.router.pick_resolved(exploded_host_pos).map(|h| h.node)
            } else {
                self.router.pick(pos).map(|h| h.node)
            };
            let is_same_target_chatter =
                hit_node.is_some() && hit_node == self.last_left_click_target;
            let hits_select_option = !is_same_target_chatter
                && !self.active_select_popups.is_empty()
                && hit_node.is_some_and(|node| {
                    self.active_select_popups
                        .iter()
                        .any(|popup| popup.option_keys.contains(&node))
                });
            let hits_toast = hit_node
                .and_then(|node| self.resolve_node_overlay_info(node))
                .is_some_and(|(_, kind, _)| kind == unbound_widgets::overlay::OverlayKind::Toast);
            let outside_select_popup = !self.active_select_popups.is_empty() && {
                let host_pos = self.to_host_pointer(pos);
                !self.active_select_popups.iter().any(|popup| {
                    popup.bounds.contains_point(host_pos)
                        || self
                            .widget_rect(popup.select_key)
                            .is_some_and(|rect| rect.contains_point(host_pos))
                })
            };
            let outside_light_dismiss_overlay = self.overlays.stack().top_light_dismiss().is_some()
                && !self.pointer_hits_top_light_dismiss_overlay_subtree(effective_pos)
                && self
                    .overlays
                    .stack()
                    .peek_outside_cascade(effective_pos)
                    .closed_non_tooltip;
            (
                hits_select_option,
                !is_same_target_chatter
                    && !hits_toast
                    && (outside_select_popup || outside_light_dismiss_overlay),
            )
        } else {
            (false, false)
        };
        if button == PointerButton::Left
            && !bypass_select_popup_cooldown
            && !bypass_outside_light_dismiss_cooldown
            && self.router.is_left_click_in_cooldown(self.time)
        {
            self.ctx.pointer = if exploded_resolved {
                exploded_host_pos
            } else {
                pos
            };
            self.suppress_pointer_up_button = Some(PointerButton::Left);
            return DirtyFlags::NONE;
        }
        if button == PointerButton::Right {
            self.last_right_click_pos = Some(effective_pos);
            if self.current_modifiers.shift && self.devtools_policy.allows_shift_right_click() {
                self.ctx.pointer = pos;
                let _ = self.inspect_at(pos);
                self.suppress_pointer_up_button = Some(PointerButton::Right);
                return DirtyFlags::PAINT;
            }
        }
        if self.performance.managed_overlay
            && self.performance.is_overlay_visible()
            && !self.performance.click_through
            && let Some(hit_node) = self.router.pick(pos).map(|hit| hit.node)
            && is_perf_monitor_key(hit_node)
        {
            if button != PointerButton::Left {
                self.suppress_pointer_up_button = Some(button);
                self.ctx.pointer = self.to_host_pointer(pos);
                return DirtyFlags::NONE;
            }
            let fid = FocusId::new(hit_node);
            if is_perf_monitor_focus_id(fid) {
                let prev_focus = self.focus.focused();
                self.record_perf_monitor_return_focus(prev_focus, Some(fid));
                if self.collector.focus_tree().is_focusable(fid) {
                    let changed = self.focus.request_focus_in_tree(
                        self.collector.focus_tree(),
                        fid,
                        FocusCause::Pointer,
                    );
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        let _ = self.emit_focus_changed(fc);
                    }
                }
            }
            if let Some(perf_dirty) = self.handle_perf_monitor_control_action(hit_node) {
                return perf_dirty;
            }
            self.performance.begin_drag(pos);
            self.ctx.pointer = self.to_host_pointer(pos);
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return DirtyFlags::PAINT;
        }
        if self.auto_scroll.is_some() {
            self.ctx.pointer = pos;
            self.suppress_pointer_up_button = Some(button);
            self.exit_auto_scroll();
            return DirtyFlags::PAINT;
        }
        let is_interactive_menu_drag = self.drag_guard.phase()
            != unbound_workspace::DragGuardPhase::Idle
            && self.drag_guard.profile() == unbound_workspace::DragGuardProfile::InteractiveMenu;
        let right_cancel_active_drag = !is_interactive_menu_drag
            && (self.drag_arbitrator.active().is_marquee_select()
                || matches!(
                    self.drag_arbitrator.active(),
                    ActiveDragKind::ItemReorder { .. } | ActiveDragKind::DataDrag { .. }
                )
                || self.drag_guard.is_dragging());
        if button == PointerButton::Right && right_cancel_active_drag {
            self.ctx.pointer = pos;
            let flags = self.cancel_pointer();
            self.suppress_pointer_up_button = Some(PointerButton::Right);
            return flags.merge(DirtyFlags::PAINT);
        }
        let mut flags = self.reset_caret_blink_on_interaction();
        self.overlays.clear_dismissed_gesture();
        if let Some(suppress) = self.native_popup_dismiss_suppress {
            let elapsed = self.time - suppress.dismissed_at;
            if !(0.0..=NATIVE_POPUP_ANCHOR_SUPPRESS_WINDOW_SEC).contains(&elapsed) {
                self.native_popup_dismiss_suppress = None;
            } else if let Some(hit) = self.router.pick(pos) {
                let hit_anchor = suppress
                    .geometry_anchor
                    .is_some_and(|anchor| self.is_node_within_subtree(hit.node, anchor))
                    || suppress
                        .lifecycle_anchor
                        .is_some_and(|anchor| self.is_node_within_subtree(hit.node, anchor));
                self.native_popup_dismiss_suppress = None;
                if hit_anchor {
                    self.ctx.pointer = pos;
                    self.suppress_pointer_up_button = Some(button);
                    self.pointer_gesture_absorption.suppress_double_click();
                    self.mark(flags);
                    return flags;
                }
            } else {
                self.native_popup_dismiss_suppress = None;
            }
        }
        if self.ctx.scale_osd.is_interactive() {
            let host_pos = self.to_host_pointer(pos);
            let (inside_pill, hit_btn) = self.ctx.hit_test_scale_osd(host_pos);
            if inside_pill {
                self.ctx.pointer = host_pos;
                let _ = self.ctx.update_scale_osd_hover(host_pos);
                if button == PointerButton::Left {
                    self.scale_osd_captured_left = true;
                    let _ = self.ctx.set_scale_osd_pressed(hit_btn);
                }
                self.force_rebuild = true;
                let consumed_flags = flags.merge(DirtyFlags::PAINT);
                self.mark(consumed_flags);
                return consumed_flags;
            }
            self.ctx.begin_scale_osd_fade_out();
            self.force_rebuild = true;
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if self.builtin_text_context_menu.is_some() {
            let host_pos = self.to_host_pointer(pos);
            let hit_item_id = self.active_context_menus.iter().rev().find_map(|menu| {
                if menu.owner_key != BUILTIN_TEXT_CONTEXT_MENU_KEY {
                    return None;
                }
                menu.levels.first().and_then(|lvl| {
                    lvl.items
                        .iter()
                        .find(|item| item.rect.contains_point(host_pos))
                        .and_then(|item| item.id.clone())
                })
            });
            let inside_builtin_menu = hit_item_id.is_some()
                || self.active_context_menus.iter().any(|menu| {
                    menu.owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY
                        && menu
                            .levels
                            .iter()
                            .any(|lvl| lvl.rect.contains_point(host_pos))
                });
            if button == PointerButton::Left
                && let Some(item_id) = hit_item_id
                && let Some(menu) = self.builtin_text_context_menu.take()
            {
                self.activate_builtin_text_menu_item(&menu, item_id.as_str());
                self.pointer_gesture_absorption.suppress_double_click();
                self.force_rebuild = true;
                let dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                self.mark(dirty);
                return dirty;
            }
            if !inside_builtin_menu {
                self.builtin_text_context_menu = None;
                self.force_rebuild = true;
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        if self.dismiss_managed_tooltip(false) {
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        let top_hit_node = if exploded_resolved {
            self.router
                .pick_resolved(exploded_host_pos)
                .map(|hit| hit.node)
        } else {
            self.router.pick(effective_pos).map(|hit| hit.node)
        };
        let top_hit_overlay = top_hit_node.and_then(|node| self.resolve_node_overlay_info(node));
        let top_hit_is_toast = top_hit_overlay
            .is_some_and(|(_, kind, _)| kind == unbound_widgets::overlay::OverlayKind::Toast);
        let is_light_dismiss_button = matches!(
            button,
            PointerButton::Left | PointerButton::Right | PointerButton::Middle
        );
        let mut select_popup_hit = false;
        let mut select_popup_dismissed = false;
        if !top_hit_is_toast && is_light_dismiss_button && !self.active_select_popups.is_empty() {
            let host_pos = self.to_host_pointer(pos);
            let select_meta: Vec<(u64, [u64; 1], [Rect; 2], bool)> = self
                .active_select_popups
                .iter()
                .map(|p| {
                    let popup_key = select_popup_key(p.select_key);
                    let trigger_rect = self.widget_rect(p.select_key).unwrap_or(Rect::ZERO);
                    let occluded = self.is_occluded_by_higher_non_toast_overlay(
                        top_hit_overlay,
                        p.select_key,
                        &[popup_key],
                    );
                    (
                        p.select_key,
                        [popup_key],
                        [p.bounds, trigger_rect],
                        occluded,
                    )
                })
                .collect();
            let targets: Vec<crate::overlay_manager::ManagedPopupDismissTarget<'_>> = select_meta
                .iter()
                .map(|(owner_key, overlay_keys, hit_rects, occluded)| {
                    crate::overlay_manager::ManagedPopupDismissTarget {
                        owner_key: *owner_key,
                        own_overlay_keys: overlay_keys,
                        hit_rects,
                        occluded: *occluded,
                    }
                })
                .collect();
            let outcome = self
                .overlays
                .dismiss_outside_targets(host_pos, &targets, true);
            if outcome.any_hit {
                select_popup_hit = true;
            } else if !outcome.dismissed_owners.is_empty() {
                let mut store = self.widget_state.borrow_mut();
                for &select_key in &outcome.dismissed_owners {
                    store
                        .entry::<unbound_widgets::SelectState>(select_key)
                        .close();
                }
                drop(store);
                for popup_key in outcome.dismissed_overlay_keys {
                    self.dismissed_select_popups.insert(popup_key);
                }
                let closed_select_keys = outcome.dismissed_owners;
                self.active_select_popups
                    .retain(|p| !closed_select_keys.contains(&p.select_key));
                let tree = self.collector.focus_tree();
                if let Some(cur) = self.focus.focused() {
                    let focused_in_closed_select = closed_select_keys.contains(&cur.raw())
                        || self
                            .ancestors_of(cur.raw())
                            .iter()
                            .any(|k| closed_select_keys.contains(k));
                    if focused_in_closed_select || self.focus.visual_active() {
                        let target = if focused_in_closed_select {
                            closed_select_keys
                                .first()
                                .copied()
                                .map(FocusId::new)
                                .unwrap_or(cur)
                        } else {
                            cur
                        };
                        let _ = self.focus.request_focus_in_tree(
                            tree,
                            target,
                            FocusCause::Restoration {
                                inherit_visible: false,
                            },
                        );
                        self.sync_focus_context();
                    }
                }
                self.sync_overlay_context();
                flags = flags.merge(DirtyFlags::ALL);
                select_popup_dismissed = true;
            }
        }
        if !top_hit_is_toast
            && (!self.active_address_bars.is_empty() || !self.active_search_boxes.is_empty())
        {
            let host_pos = self.to_host_pointer(pos);
            fn address_bar_own_overlay_keys(bar_key: u64) -> [u64; 4] {
                let bdd_key = unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(bar_key);
                [
                    unbound_widgets::address_bar_dropdown_overlay_key(bar_key),
                    bdd_key,
                    unbound_widgets::input_dropdown_shortcut_popover_key(bar_key),
                    unbound_widgets::input_dropdown_shortcut_popover_key(bdd_key),
                ]
            }
            let mut popup_meta: Vec<(u64, Vec<u64>, [Rect; 3], bool)> =
                Vec::with_capacity(self.active_address_bars.len() + self.active_search_boxes.len());
            for bar in &self.active_address_bars {
                if !bar.active {
                    continue;
                }
                let own_overlays = address_bar_own_overlay_keys(bar.bar_key);
                let occluded = self.is_occluded_by_higher_non_toast_overlay(
                    top_hit_overlay,
                    bar.bar_key,
                    &own_overlays,
                );
                let nested_rect = if bar.shortcut_popover.open {
                    bar.shortcut_popover.popover_rect
                } else {
                    Rect::ZERO
                };
                popup_meta.push((
                    bar.bar_key,
                    own_overlays.to_vec(),
                    [bar.bar_rect, bar.dropdown_rect, nested_rect],
                    occluded,
                ));
            }
            for sb in &self.active_search_boxes {
                let pop_key = unbound_widgets::input_dropdown_shortcut_popover_key(sb.box_key);
                let own_overlays = [pop_key, sb.box_key];
                let occluded = self.is_occluded_by_higher_non_toast_overlay(
                    top_hit_overlay,
                    sb.box_key,
                    &own_overlays[..1],
                );
                let nested_rect = if sb.shortcut_popover.open {
                    sb.shortcut_popover.popover_rect
                } else {
                    Rect::ZERO
                };
                popup_meta.push((
                    sb.box_key,
                    own_overlays.to_vec(),
                    [sb.box_rect, sb.dropdown_rect, nested_rect],
                    occluded,
                ));
            }
            let targets: Vec<crate::overlay_manager::ManagedPopupDismissTarget<'_>> = popup_meta
                .iter()
                .map(|(owner_key, overlay_keys, hit_rects, occluded)| {
                    crate::overlay_manager::ManagedPopupDismissTarget {
                        owner_key: *owner_key,
                        own_overlay_keys: overlay_keys,
                        hit_rects,
                        occluded: *occluded,
                    }
                })
                .collect();
            let outcome = self
                .overlays
                .dismiss_outside_targets(host_pos, &targets, false);
            if !outcome.dismissed_owners.is_empty() {
                for overlay_key in &outcome.dismissed_overlay_keys {
                    self.registered_address_bar_overlays.remove(overlay_key);
                }
                let mut should_blur = false;
                let focused_owner = self.focus.focused().map(|id| {
                    let raw = id.raw();
                    (raw, self.hit_owners.get(&raw).copied().unwrap_or(raw))
                });
                for &owner_key in &outcome.dismissed_owners {
                    if let Some((focused, focus_owner)) = focused_owner
                        && (focused == owner_key || focus_owner == owner_key)
                    {
                        should_blur = true;
                    }
                }
                for bar in &mut self.active_address_bars {
                    if outcome.dismissed_owners.contains(&bar.bar_key) {
                        bar.active = false;
                        bar.shortcut_popover.close();
                        self.address_bar_hover_popovers.remove(&bar.bar_key);
                    }
                }
                self.active_search_boxes.retain(|sb| {
                    if outcome.dismissed_owners.contains(&sb.box_key) {
                        self.search_box_hover_popovers.remove(&sb.box_key);
                        false
                    } else {
                        true
                    }
                });
                if should_blur {
                    if let Some(focused_id) = self.focus.focused() {
                        let _ = self.settle_ime_preedit_for_node(focused_id.raw());
                    }
                    let changed = self.focus.blur();
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        flags = flags.merge(self.emit_focus_changed(fc));
                    }
                }
                self.force_rebuild = true;
                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                for node in outcome.dismissed_owners {
                    flags = flags.merge(self.dispatch(AppEvent::OverlayDismissed { node }));
                }
            }
        }
        if is_light_dismiss_button
            && !select_popup_hit
            && !top_hit_is_toast
            && self.active_context_menu_slider_drag.is_none()
            && !self.pointer_hits_top_light_dismiss_overlay_subtree(effective_pos)
        {
            let cascade_preview = self.overlays.stack().peek_outside_cascade(effective_pos);
            let stack_anchors: Vec<(u64, Option<u64>, Option<u64>)> = self
                .overlays
                .stack()
                .entries()
                .iter()
                .map(|entry| (entry.node, entry.geometry_anchor, entry.lifecycle_anchor))
                .collect();
            let consumes_outside_pointer =
                button == PointerButton::Left && cascade_preview.consumes_outside_pointer;
            let skip_restore = !consumes_outside_pointer;
            let closed_nodes = self.overlays.handle_pointer_down_cascade(
                effective_pos,
                &mut self.focus,
                self.collector.focus_tree(),
                skip_restore,
            );
            if !closed_nodes.is_empty() {
                for &node in &closed_nodes {
                    self.overlays.record_dismissed_gesture(node);
                    if consumes_outside_pointer
                        && let Some((_, geo_anchor, life_anchor)) =
                            stack_anchors.iter().find(|(n, _, _)| *n == node)
                    {
                        if let Some(anchor) = geo_anchor {
                            self.overlays.record_dismissed_gesture(*anchor);
                        }
                        if let Some(anchor) = life_anchor {
                            self.overlays.record_dismissed_gesture(*anchor);
                        }
                    }
                    self.context_menu_submenu_paths.remove(&node);
                    self.context_menu_lazy_dispatched.remove(&node);
                    self.context_menu_hover_popovers.remove(&node);
                    self.context_menu_hover_sessions.remove(&node);
                    if self.active_context_menu_tooltip_overlay == Some(node) {
                        self.active_context_menu_tooltip_overlay = None;
                    }
                }
                self.sync_focus_context();
                self.sync_overlay_context();
                flags = flags.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                for node in closed_nodes {
                    flags = flags.merge(self.dispatch(AppEvent::OverlayDismissed { node }));
                }
                if consumes_outside_pointer
                    || (button == PointerButton::Left && select_popup_dismissed)
                {
                    self.ctx.pointer = pos;
                    self.suppress_pointer_up_button = Some(button);
                    self.sync_router_context();
                    self.mark(flags);
                    return flags;
                }
            }
        }
        if button == PointerButton::Left && select_popup_dismissed {
            self.ctx.pointer = pos;
            self.suppress_pointer_up_button = Some(button);
            self.sync_router_context();
            self.mark(flags.merge(DirtyFlags::PAINT));
            return flags;
        }
        if !select_popup_hit
            && self.active_context_menu_slider_drag.is_none()
            && !self.pointer_hits_top_light_dismiss_overlay_subtree(effective_pos)
            && let Some(top_modal_z) = self
                .overlays
                .top_modal_barrier_z(ViewBuilder::effective_overlay_z)
        {
            let barrier_z = Some(top_modal_z);
            let picked_node = if exploded_resolved {
                self.router.pick_resolved(effective_pos).map(|hit| hit.node)
            } else {
                self.router.pick(effective_pos).map(|hit| hit.node)
            };
            let entries = self.overlays.stack().entries();
            let hit_modal_or_above = entries.iter().enumerate().any(|(idx, entry)| {
                let entry_z = unbound_abi::PackedZ(ViewBuilder::effective_overlay_z(entries, idx));
                !unbound_widgets::layer_contract::is_node_inert_for_barrier(entry_z, barrier_z)
                    && (entry.bounds.contains_point(effective_pos)
                        || picked_node.is_some_and(|node| {
                            self.is_node_descendant_of_overlay(node, entry.node)
                        }))
            });
            if !hit_modal_or_above {
                self.ctx.pointer = exploded_host_pos;
                self.suppress_pointer_up_button = Some(button);
                self.mark(flags);
                return flags;
            }
        }
        let down_hit_node = if exploded_resolved {
            self.router.pick_resolved(effective_pos).map(|hit| hit.node)
        } else {
            self.router.pick(effective_pos).map(|hit| hit.node)
        };
        let pointer_target =
            down_hit_node.and_then(|node| self.resolve_pointer_target_context(node));
        let pointer_arbiter = crate::input_arbiter::PointerArbiterSnapshot {
            hotkey_recording: self.is_hotkey_recording(),
            ime_preedit_active: self.ctx.ime_preedit_active,
            shortcuts_active: !self.shortcut_engine.bindings().is_empty(),
            overlay_blocks_input: false,
        };
        let mut middle_shortcut_claimed = false;
        match crate::input_arbiter::InputArbiter::resolve_pointer_down(
            &pointer_arbiter,
            button,
            self.current_modifiers,
        ) {
            crate::input_arbiter::PointerArbitrationDecision::HotkeyRecording => {
                let chord = self.build_mouse_chord(button);
                if self.try_record_hotkey_input(chord) {
                    self.ctx.pointer = if exploded_resolved {
                        exploded_host_pos
                    } else {
                        pos
                    };
                    self.suppress_pointer_up_button = Some(button);
                    self.locked_pointer_target = None;
                    let dirty = flags.merge(DirtyFlags::PAINT);
                    self.mark(dirty);
                    return dirty;
                }
            }
            crate::input_arbiter::PointerArbitrationDecision::ShortcutMatch => {
                if let Some(ref pt) = pointer_target {
                    self.locked_pointer_target = Some((button, pt.clone()));
                } else if self
                    .locked_pointer_target
                    .as_ref()
                    .is_some_and(|(locked_btn, _)| *locked_btn == button)
                {
                    self.locked_pointer_target = None;
                }
                let chord = self.build_mouse_chord(button);
                let ctx_owned =
                    self.collect_shortcut_contexts_with_pointer(pointer_target.as_ref());
                let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
                middle_shortcut_claimed = button == PointerButton::Middle
                    && self.has_matching_shortcut_binding(chord, None, &ctx_refs);
                let matches = self.shortcut_engine.process(
                    ShortcutInputEvent::Press {
                        chord,
                        position: effective_pos,
                        now: self.time,
                    },
                    &ctx_refs,
                );
                if !matches.is_empty() {
                    self.ctx.pointer = if exploded_resolved {
                        exploded_host_pos
                    } else {
                        pos
                    };
                    self.shortcut_consumed_pointer_button = Some(button);
                    flags =
                        flags.merge(self.dispatch_shortcut_matches_with_pointer(
                            matches,
                            pointer_target.as_ref(),
                        ));
                    self.sync_router_context();
                    self.mark(flags.merge(DirtyFlags::PAINT));
                    return flags;
                }
            }
            crate::input_arbiter::PointerArbitrationDecision::NormalDispatch => {
                if let Some(ref pt) = pointer_target {
                    self.locked_pointer_target = Some((button, pt.clone()));
                } else if self
                    .locked_pointer_target
                    .as_ref()
                    .is_some_and(|(locked_btn, _)| *locked_btn == button)
                {
                    self.locked_pointer_target = None;
                }
            }
        }
        self.active_pointer_down_button = Some(button);
        let saved_cooldown_ms = if bypass_select_popup_cooldown {
            let prev = self.router.single_click_cooldown_ms();
            self.router.set_single_click_cooldown_ms(0);
            Some(prev)
        } else {
            None
        };
        let event = if exploded_resolved {
            self.router.pointer_down_button_resolved(
                pos,
                effective_pos,
                exploded_down_plane.map(|plane| plane.layer),
                button,
                self.time,
            )
        } else {
            self.router.pointer_down_button(pos, button, self.time)
        };
        if let Some(prev) = saved_cooldown_ms {
            self.router.set_single_click_cooldown_ms(prev);
        }
        self.ctx.pointer = if exploded_resolved {
            exploded_host_pos
        } else {
            pos
        };
        self.app_cursor_override = None;
        let synced_cursor = self.router.cursor();
        self.ctx.cursor = synced_cursor;
        self.last_pointer_down_stopped = false;
        self.last_pointer_down_stopped_node = None;
        self.try_panel_stack_pointer_down(pos, button);
        flags = flags.merge(event.map_or(DirtyFlags::NONE, |event| self.reduce_pointer(event)));
        self.sync_exploded_capture_after_host_down(exploded_down_plane);
        if self.ctx.cursor != synced_cursor {
            self.app_cursor_override = Some(self.ctx.cursor);
        }
        if button == PointerButton::Middle
            && !self.last_pointer_down_stopped
            && self.drag_arbitrator.allows_middle_auto_scroll()
        {
            if self.try_jump_scrollbar_track(pos) {
                let _ = self.router.cancel();
                self.last_pointer_down_target = None;
                self.last_pointer_down_path.clear();
                self.force_rebuild = true;
                let dirty = flags.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                self.mark(dirty);
                return dirty;
            }
            let custom_viewport_claimed = self
                .router
                .pick(pos)
                .is_some_and(unbound_input::HitRegion::suppresses_middle_auto_scroll);
            if !middle_shortcut_claimed && !custom_viewport_claimed {
                if let Some((area, axes)) = self.find_auto_scroll_target(pos) {
                    let _ = self.router.cancel();
                    if let Some(leave_event) = self.local_hover.clear() {
                        flags = flags.merge(self.dispatch(leave_event));
                    }
                    self.last_pointer_down_target = None;
                    self.last_pointer_down_path.clear();
                    self.auto_scroll = Some(AutoScrollSession {
                        scroll_key: area.id,
                        anchor: pos,
                        pointer: pos,
                        axes,
                        mode: AutoScrollMode::PendingMiddleDown,
                        direction: unbound_widgets::AutoScrollDirection::Center,
                    });
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = None;
                    self.ctx.pressed_ancestors.clear();
                    self.ctx.cursor = auto_scroll_cursor::auto_scroll_cursor_kind(
                        axes,
                        unbound_widgets::AutoScrollDirection::Center,
                    );
                    self.mark(flags.merge(DirtyFlags::PAINT));
                    return flags.merge(DirtyFlags::PAINT);
                }
            }
        }
        self.sync_router_context();
        if self.update_managed_tooltip_pointer() {
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        self.mark(flags.merge(DirtyFlags::PAINT));
        flags
    }

    pub fn pointer_up(&mut self, pos: Vec2, button: PointerButton) -> DirtyFlags {
        if button == PointerButton::Left && self.performance.is_dragging() {
            self.performance.update_drag(pos);
            let vp = self.devtools_content_viewport();
            let viewport_rect = Rect::new(vp.origin.x, vp.origin.y, vp.size.x, vp.size.y);
            let safe_insets = self.perf_monitor_safe_insets();
            self.performance.end_drag(viewport_rect, safe_insets);
            self.ctx.pointer = self.to_host_pointer(pos);
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return DirtyFlags::PAINT;
        }
        if let Some(flags) = self.handle_exploded_hud_pointer_up(pos, button) {
            return flags;
        }
        if let Some(flags) = self.handle_devtools_pointer_up(pos, button) {
            return flags;
        }
        if let Some(flags) = self.handle_exploded_camera_pointer_up(pos, button) {
            return flags;
        }
        if self.exploded_view.is_active()
            && (self.exploded_view.is_frozen() || self.host_capabilities.is_bare_surface())
        {
            if self.suppress_pointer_up_button == Some(button) {
                self.suppress_pointer_up_button = None;
            }
            return DirtyFlags::NONE;
        }
        let had_locked_layer = self.exploded_view.captured_exploded_layer.is_some();
        let exploded_up_host_pos = if self.exploded_view.is_active() {
            match self.resolve_exploded_host_pointer(pos, false) {
                crate::exploded_host::ExplodedHostPointer::Mapped { host_pos, .. } => {
                    Some(host_pos)
                }
                crate::exploded_host::ExplodedHostPointer::PassThrough2D => None,
                crate::exploded_host::ExplodedHostPointer::Blocked => self
                    .exploded_view
                    .last_valid_locked_host_pos
                    .or_else(|| Some(self.to_host_pointer(pos))),
            }
        } else {
            None
        };
        if button == PointerButton::Left && self.scale_osd_captured_left {
            self.scale_osd_captured_left = false;
            let old_eff = self.ctx.effective_scale();
            let prev_scale = self.ctx.ui_scale;
            let host_pos = self.to_host_pointer(pos);
            self.ctx.pointer = host_pos;
            let pressed_btn = self.ctx.scale_osd_pressed();
            let _ = self.ctx.set_scale_osd_pressed(None);
            let (inside_pill, up_btn) = self.ctx.hit_test_scale_osd(host_pos);
            let mut osd_dirty = DirtyFlags::PAINT;
            if inside_pill && pressed_btn.is_some() && pressed_btn == up_btn {
                match up_btn {
                    Some(ScaleOsdButton::ZoomOut) if self.ctx.scale_osd_state().can_zoom_out() => {
                        let _ = self.ctx.step_ui_scale(-1);
                        osd_dirty = DirtyFlags::ALL;
                    }
                    Some(ScaleOsdButton::ZoomIn) if self.ctx.scale_osd_state().can_zoom_in() => {
                        let _ = self.ctx.step_ui_scale(1);
                        osd_dirty = DirtyFlags::ALL;
                    }
                    Some(ScaleOsdButton::Reset) if self.ctx.scale_osd_state().can_reset() => {
                        let _ = self.ctx.set_ui_scale(1.0);
                        osd_dirty = DirtyFlags::ALL;
                    }
                    _ => {}
                }
            }
            let next_scale = self.ctx.ui_scale;
            let new_eff = self.ctx.effective_scale();
            let adjusted_pos = if (new_eff - old_eff).abs() > f32::EPSILON {
                let ratio = old_eff / new_eff;
                Vec2::new(host_pos.x * ratio, host_pos.y * ratio)
            } else {
                host_pos
            };
            self.ctx.pointer = adjusted_pos;
            let _ = self.ctx.update_scale_osd_hover(adjusted_pos);
            if (next_scale - prev_scale).abs() > f32::EPSILON {
                let event_dirty = self.dispatch(AppEvent::UiScaleChanged { scale: next_scale });
                osd_dirty = osd_dirty.merge(event_dirty);
            }
            self.force_rebuild = true;
            self.mark(osd_dirty);
            return osd_dirty;
        }
        if let Some(ps_flags) = self.try_panel_stack_pointer_up(pos, button) {
            self.overlays.clear_dismissed_gesture();
            return ps_flags;
        }
        if self.suppress_pointer_up_button == Some(button) {
            self.suppress_pointer_up_button = None;
            self.overlays.clear_dismissed_gesture();
            self.ctx.pointer = pos;
            return DirtyFlags::NONE;
        }
        if let Some(session) = self.auto_scroll.as_mut() {
            self.ctx.pointer = pos;
            session.pointer = pos;
            if session.mode == AutoScrollMode::PendingMiddleDown && button == PointerButton::Middle
            {
                session.mode = AutoScrollMode::ClickLocked;
                let (_, dir) = unbound_widgets::compute_auto_scroll_velocity(
                    pos - session.anchor,
                    session.axes,
                );
                session.direction = dir;
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.cursor = auto_scroll_cursor::auto_scroll_cursor_kind(session.axes, dir);
                self.mark(DirtyFlags::PAINT);
                return DirtyFlags::PAINT;
            }
            if (session.mode == AutoScrollMode::HoldDrag && button == PointerButton::Middle)
                || session.mode == AutoScrollMode::ClickLocked
            {
                self.exit_auto_scroll();
                return DirtyFlags::PAINT;
            }
            return DirtyFlags::NONE;
        }
        let locked_for_button = if self
            .locked_pointer_target
            .as_ref()
            .is_some_and(|(locked_btn, _)| *locked_btn == button)
        {
            self.locked_pointer_target.take().map(|(_, target)| target)
        } else {
            None
        };
        let was_press_consumed = if self.shortcut_consumed_pointer_button == Some(button) {
            self.shortcut_consumed_pointer_button = None;
            if self.active_pointer_down_button == Some(button) {
                self.active_pointer_down_button = None;
            }
            true
        } else {
            false
        };
        let effective_up_pos = exploded_up_host_pos
            .map(|host_pos| host_pos + self.devtools_content_viewport().origin)
            .unwrap_or(pos);
        let up_hit_node = if exploded_up_host_pos.is_some() {
            self.router
                .pick_resolved(effective_up_pos)
                .map(|hit| hit.node)
        } else {
            self.router.pick(effective_up_pos).map(|hit| hit.node)
        };
        let up_pointer_target =
            up_hit_node.and_then(|node| self.resolve_pointer_target_context(node));
        let suppress_release_shortcut =
            !was_press_consumed && self.has_active_direct_manipulation_capture();
        let mut shortcut_release_matches = Vec::new();
        if !self.shortcut_engine.bindings().is_empty() && !self.ctx.ime_preedit_active {
            let chord = self.build_mouse_chord(button);
            let effective_pt = match (&locked_for_button, &up_pointer_target) {
                (Some(locked_pt), Some(up_pt)) if locked_pt == up_pt => Some(locked_pt),
                (None, Some(up_pt)) => Some(up_pt),
                _ => None,
            };
            let ctx_owned = self.collect_shortcut_contexts_with_pointer(effective_pt);
            let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
            let mut matches = self.shortcut_engine.process(
                ShortcutInputEvent::Release {
                    chord,
                    position: effective_up_pos,
                    now: self.time,
                },
                &ctx_refs,
            );
            if let Some(ref locked_pt) = locked_for_button {
                let same_locked_target = up_pointer_target.as_ref() == Some(locked_pt);
                matches.retain(|m| {
                    if m.phase == TriggerPhase::Click
                        && m.context.as_deref() == Some(locked_pt.context.as_str())
                    {
                        same_locked_target
                    } else {
                        true
                    }
                });
            }
            if !suppress_release_shortcut {
                shortcut_release_matches = matches;
            }
        }
        if !shortcut_release_matches.is_empty() || was_press_consumed {
            if self.active_pointer_down_button == Some(button) {
                self.active_pointer_down_button = None;
            }
            let _ = self.router.cancel();
            if button == PointerButton::Left {
                self.router.record_left_click_release(self.time);
            }
            if had_locked_layer {
                self.exploded_view.clear_capture();
            }
            self.router.refresh_at(effective_up_pos);
            self.ctx.pointer = exploded_up_host_pos.unwrap_or(pos);
            let mut flags = DirtyFlags::PAINT;
            if !shortcut_release_matches.is_empty() {
                let dispatch_pt = locked_for_button.as_ref().or(up_pointer_target.as_ref());
                flags =
                    flags.merge(self.dispatch_shortcut_matches_with_pointer(
                        shortcut_release_matches,
                        dispatch_pt,
                    ));
            }
            self.sync_router_context();
            self.overlays.clear_dismissed_gesture();
            self.mark(flags);
            return flags;
        }
        let pre_up_rebuild_click_target =
            if button == PointerButton::Left && !self.router.pointer().is_dragging() {
                match (self.router.pointer().pressed(), up_hit_node) {
                    (Some(pressed), Some(up_node)) if pressed != up_node => Some(up_node),
                    _ => None,
                }
            } else {
                None
            };
        let mut events = if let Some(host_pos) = exploded_up_host_pos {
            let window_pos = host_pos + self.devtools_content_viewport().origin;
            self.router
                .pointer_up_button_resolved(pos, window_pos, button, self.time)
        } else {
            self.router.pointer_up_button(pos, button, self.time)
        };
        if let Some(up_node) = pre_up_rebuild_click_target
            && !events.iter().any(|event| {
                matches!(
                    event,
                    PointerEvent::Click { .. } | PointerEvent::DragEnd { .. }
                )
            })
            && self
                .resolve_pointer_down_rebuild_common_path(up_node, effective_up_pos)
                .is_some()
        {
            events.push(PointerEvent::Click {
                target: up_node,
                position: effective_up_pos,
                count: 1,
            });
        }
        if had_locked_layer {
            self.exploded_view.clear_capture();
            self.router.refresh_at(pos);
        }
        self.ctx.pointer = exploded_up_host_pos.unwrap_or(pos);
        self.suppress_context_menu_on_up = events.iter().any(|event| {
            matches!(
                event,
                PointerEvent::DragEnd {
                    button: PointerButton::Right,
                    ..
                }
            )
        });
        self.app_cursor_override = None;
        let synced_cursor = self.router.cursor();
        self.ctx.cursor = synced_cursor;
        let mut flags = DirtyFlags::PAINT;
        if button == PointerButton::Left && self.global_drag_state.is_in_app_data_drag() {
            let release_pos = exploded_up_host_pos.unwrap_or(pos);
            if self.hit_test_path_picker_drop_target(release_pos).is_some() {
                let _ = self.finish_in_app_data_drag_release(release_pos);
                flags = flags.merge(DirtyFlags::ALL);
            }
        }
        for event in events {
            flags = flags.merge(self.reduce_pointer(event));
        }
        self.pointer_gesture_absorption
            .finish_pointer_up_cycle(button);
        self.overlays.clear_dismissed_gesture();
        if self.ctx.cursor != synced_cursor {
            self.app_cursor_override = Some(self.ctx.cursor);
        }
        self.suppress_context_menu_on_up = false;
        if self.active_pointer_down_button == Some(button) {
            self.active_pointer_down_button = None;
        }
        self.sync_router_context();
        self.mark(flags);
        flags
    }

    pub fn cancel_pointer(&mut self) -> DirtyFlags {
        self.suppress_pointer_up_button = None;
        self.overlays.clear_dismissed_gesture();
        self.locked_pointer_target = None;
        self.shortcut_consumed_pointer_button = None;
        self.active_pointer_down_button = None;
        self.shortcut_engine.clear_transient();
        self.passthrough_shortcut_engine.clear_transient();
        self.scale_osd_captured_left = false;
        let _ = self.ctx.set_scale_osd_pressed(None);
        self.app_cursor_override = None;
        self.inspector.cancel_drags();
        self.performance.cancel_drag();
        self.inspector.clear_pick_swallow_next_up();
        self.inspector.clear_panel_swallow_next_up();
        self.clear_exploded_capture_and_gestures();
        self.exit_auto_scroll();
        self.clear_edge_autoscroll();
        let _ = self.cancel_marquee_select();
        let _ = self.cancel_active_panel_stack_drag();
        let _ = self.cancel_item_reorder();
        if !self.outbound_drag_active {
            let _ = self
                .drag_guard
                .cancel_with_arbitrator(&mut self.drag_arbitrator);
            self.clear_global_drag_state_if_active();
        }
        let cancelled = self.router.cancel();
        self.sync_router_context();
        let mut flags = DirtyFlags::LAYOUT;
        if let Some(event) = cancelled {
            flags = flags.merge(self.reduce_pointer(event));
        } else {
            flags = flags.merge(self.cleanup_internal_pointer_drags());
            flags = flags.merge(self.dispatch(AppEvent::PointerCancel { target: None }));
        }
        if let Some(leave_event) = self.local_hover.clear() {
            flags = flags.merge(self.dispatch(leave_event));
        }
        self.managed_tooltip.last_pointer_hover = None;
        let _ = self.dismiss_managed_tooltip(false);
        self.mark(flags);
        flags
    }

    pub fn handoff_pointer_to_outbound_drag(&mut self) -> DirtyFlags {
        self.outbound_drag_active = true;
        let _ = self.cancel_active_panel_stack_drag();
        self.suppress_pointer_up_button = None;
        self.scale_osd_captured_left = false;
        let _ = self.ctx.set_scale_osd_pressed(None);
        self.app_cursor_override = None;
        self.inspector.cancel_drags();
        self.inspector.clear_pick_swallow_next_up();
        self.inspector.clear_panel_swallow_next_up();
        self.clear_exploded_capture_and_gestures();
        self.exit_auto_scroll();
        self.clear_edge_autoscroll();
        let _ = self.router.cancel();
        self.sync_router_context();
        let mut flags = self.cleanup_internal_pointer_drags();
        if let Some(leave_event) = self.local_hover.clear() {
            flags = flags.merge(self.dispatch(leave_event));
        }
        self.managed_tooltip.last_pointer_hover = None;
        let _ = self.dismiss_managed_tooltip(false);
        self.mark(flags);
        flags
    }

    pub fn wheel(&mut self, pos: Vec2, delta: Vec2) -> DirtyFlags {
        self.wheel_consumed(pos, delta).0
    }

    pub fn wheel_consumed(&mut self, pos: Vec2, delta: Vec2) -> (DirtyFlags, bool) {
        if let Some(flags) = self.handle_exploded_hud_wheel(pos, delta) {
            return (flags, true);
        }
        if let Some(flags) = self.handle_devtools_wheel(pos, delta) {
            return (flags, true);
        }
        if let Some(res) = self.handle_exploded_camera_wheel(pos, delta) {
            return res;
        }
        let screen_pos = pos;
        let (exploded_wheel_resolved, pos) = if self.exploded_view.is_active() {
            match self.resolve_exploded_host_pointer(screen_pos, false) {
                crate::exploded_host::ExplodedHostPointer::Mapped { window_pos, .. } => {
                    (true, window_pos)
                }
                crate::exploded_host::ExplodedHostPointer::Blocked => {
                    return (DirtyFlags::NONE, true);
                }
                crate::exploded_host::ExplodedHostPointer::PassThrough2D => (false, screen_pos),
            }
        } else {
            (false, screen_pos)
        };
        if self.auto_scroll.is_some() {
            return (DirtyFlags::NONE, true);
        }
        let mut scroll_dirty = DirtyFlags::NONE;
        if self.dismiss_managed_tooltip(false) {
            scroll_dirty = scroll_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        let mut pre_dispatched_wheel_node: Option<u64> = None;
        let wheel_top_hit = if exploded_wheel_resolved {
            self.router
                .pick_resolved(pos)
                .map(|hit| (hit.node, hit.policy, hit.layer))
        } else {
            self.router
                .pick(pos)
                .map(|hit| (hit.node, hit.policy, hit.layer))
        };
        let wheel_top_hit_node = wheel_top_hit.map(|(node, _, _)| node);
        let overlay_blocks_wheel = self.window_content_overlay.blocks_workspace_wheel(pos);
        let top_hit_occluded = wheel_top_hit.is_some_and(|(node, _, layer)| {
            self.resolve_wheel_occlusion(node, None, layer, pos, exploded_wheel_resolved)
                .blocked
        });
        let top_hit_has_wheel_policy = wheel_top_hit.is_some_and(|(_, policy, _)| {
            policy.contains(unbound_input::HitPolicyFlags::CONSUME_WHEEL)
                || policy.contains(unbound_input::HitPolicyFlags::PRE_DISPATCH_WHEEL)
        });
        let pointer_in_passthrough = self.is_pointer_in_input_passthrough(wheel_top_hit_node, pos);
        let wheel_shortcuts_active = if pointer_in_passthrough {
            !self.passthrough_shortcut_engine.bindings().is_empty()
        } else {
            !self.shortcut_engine.bindings().is_empty()
        };
        let wheel_plan =
            unbound_input::InputRoutingPipeline::plan_wheel(&unbound_input::WheelRoutingSnapshot {
                engine_intercept_active: false,
                hotkey_recording: self.is_hotkey_recording(),
                ime_preedit_active: self.ctx.ime_preedit_active,
                shortcuts_active: wheel_shortcuts_active,
                overlay_blocks_wheel,
                top_hit_has_wheel_policy,
                top_hit_occluded,
                ctrl_held: self.current_modifiers.ctrl,
                ctrl_wheel_zoom_enabled: self
                    .effective_ctrl_wheel_zoom_enabled(wheel_top_hit_node, pos),
                has_vertical_delta: delta.y.abs() > f32::EPSILON,
            });
        if wheel_plan.allows_stage(unbound_input::WheelRoutingStage::HotkeyRecording)
            && let Some(chord) = self.build_wheel_chord(delta)
            && self.try_record_hotkey_input(chord)
        {
            let dirty = scroll_dirty.merge(DirtyFlags::PAINT);
            self.mark(dirty);
            return (dirty, true);
        }
        if wheel_plan.allows_stage(unbound_input::WheelRoutingStage::ShortcutMatch)
            && let Some(chord) = self.build_wheel_chord(delta)
        {
            let pointer_target =
                wheel_top_hit_node.and_then(|node| self.resolve_pointer_target_context(node));
            let ctx_owned = self.collect_shortcut_contexts_with_pointer(pointer_target.as_ref());
            let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
            let wheel_evt = ShortcutInputEvent::Wheel {
                chord,
                position: pos,
                now: self.time,
            };
            let matches = if pointer_in_passthrough {
                self.passthrough_shortcut_engine
                    .process(wheel_evt, &ctx_refs)
            } else {
                self.shortcut_engine.process(wheel_evt, &ctx_refs)
            };
            if !matches.is_empty() {
                let dirty = scroll_dirty.merge(
                    self.dispatch_shortcut_matches_with_pointer(matches, pointer_target.as_ref()),
                );
                self.mark(dirty);
                return (dirty, true);
            }
        }
        if wheel_plan.allow_top_hit_policy
            && let Some((hit_node, hit_policy, _)) = wheel_top_hit
        {
            let consume_wheel = hit_policy.contains(unbound_input::HitPolicyFlags::CONSUME_WHEEL);
            self.ctx.scroll_consumed = Vec2::ZERO;
            self.ctx.event_target = Some(hit_node);
            let outcome = self.dispatch_outcome(AppEvent::Wheel {
                pos,
                delta,
                target: Some(hit_node),
            });
            self.ctx.event_target = None;
            scroll_dirty = scroll_dirty.merge(outcome.dirty);
            let stopped_or_consumed = consume_wheel
                || outcome.propagation == Propagation::Stop
                || self.ctx.scroll_consumed.length() > 0.01;
            if stopped_or_consumed {
                if scroll_dirty != DirtyFlags::NONE {
                    self.mark(scroll_dirty);
                }
                return (scroll_dirty, true);
            }
            pre_dispatched_wheel_node = Some(hit_node);
        }
        let shift_horizontal =
            self.current_modifiers.shift && delta.x.abs() <= 1e-4 && delta.y.abs() > 1e-4;
        if wheel_plan.allows_stage(unbound_input::WheelRoutingStage::ScrollTarget) {
            for target in self.scroll_targets_top_to_bottom() {
                let area_id = target.id();
                if !target.viewport().contains_point(pos) {
                    continue;
                }
                let occlusion = self.resolve_wheel_occlusion(
                    area_id,
                    target.host_node(),
                    target.layer(),
                    pos,
                    exploded_wheel_resolved,
                );
                if occlusion.blocked {
                    continue;
                }
                let effective_delta = if shift_horizontal && target.axis().horizontal() {
                    Vec2::new(delta.y, 0.0)
                } else {
                    delta
                };
                match &target {
                    crate::runtime::scroll::ScrollTarget::Logical(_) => {
                        self.scroll_persistence.cancel_on_user_interrupt(area_id);
                        let delta_px =
                            Vec2::new(-effective_delta.x * 44.0, -effective_delta.y * 44.0);
                        if target.logical_can_scroll_delta(delta_px) {
                            let app_dirty = self.dispatch(AppEvent::LogicalScrollWheel {
                                target: area_id,
                                pos,
                                delta_px,
                            });
                            scroll_dirty = scroll_dirty.merge(app_dirty);
                            if scroll_dirty != DirtyFlags::NONE {
                                self.force_rebuild = true;
                                self.mark(scroll_dirty);
                            }
                            return (scroll_dirty, true);
                        }
                    }
                    crate::runtime::scroll::ScrollTarget::Physical(area) => {
                        self.scroll_persistence.cancel_on_user_interrupt(area_id);
                        let desc = area.to_scroll_view_desc();
                        let step_px =
                            Vec2::new(-effective_delta.x * 44.0, -effective_delta.y * 44.0);
                        let moved_offset = {
                            let mut store = self.widget_state.borrow_mut();
                            let state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                                area_id,
                                unbound_widgets::ScrollState::new,
                            );
                            let before = state.offset();
                            state.jump_to(&desc, before + step_px);
                            let after = state.offset();
                            ((after - before).length() > 0.01).then_some(after)
                        };
                        if let Some(after) = moved_offset {
                            scroll_dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                            self.force_rebuild = true;
                            let app_dirty = self.dispatch(AppEvent::ScrollChanged {
                                target: area_id,
                                offset: after,
                            });
                            scroll_dirty = scroll_dirty.merge(app_dirty);
                            self.mark(scroll_dirty);
                            return (scroll_dirty, true);
                        }
                    }
                }
                let is_modal_portal_boundary = occlusion.in_portal
                    && self.is_scroll_target_modal_portal_boundary(
                        area_id,
                        target.host_node(),
                        target.layer(),
                    );
                if unbound_input::WheelBoundaryPolicy::new(
                    target.overscroll_behavior() == unbound_widgets::OverscrollBehavior::Contain,
                    is_modal_portal_boundary,
                )
                .should_hard_stop()
                {
                    return (scroll_dirty, true);
                }
            }
        }
        let hit_nodes: Vec<u64> = if exploded_wheel_resolved {
            self.router
                .wheel_resolved(delta, screen_pos, pos)
                .iter()
                .map(|region| region.node)
                .collect()
        } else {
            self.router
                .wheel(delta, pos)
                .iter()
                .map(|region| region.node)
                .collect()
        };
        let path: Vec<u64> = match hit_nodes.first().copied() {
            Some(top) if self.resolves_to_world_node(top) => {
                let mut path = self.ancestors_for_wheel(top);
                let hit_boundary = path
                    .last()
                    .is_some_and(|boundary| self.is_key_wheel_bubble_boundary(*boundary));
                if !hit_boundary {
                    for node in hit_nodes.iter().skip(1) {
                        if !path.contains(node) && !self.resolves_to_world_node(*node) {
                            path.push(*node);
                        }
                    }
                }
                path
            }
            _ => hit_nodes,
        };
        let path: Vec<u64> = if overlay_blocks_wheel {
            let scrim_key = self
                .window_content_overlay
                .active()
                .map(|a| a.key.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1));
            path.into_iter()
                .filter(|node| {
                    if Some(*node) == scrim_key {
                        return false;
                    }
                    self.ctx.is_mounted_widget(*node)
                        || self
                            .node_keys
                            .get(node)
                            .and_then(|id| self.world.get(*id))
                            .is_some_and(|w| {
                                w.desc.has(NodeFlags::INTERACTIVE)
                                    || cursor_kind_from_node_icon(w.desc.resolved_cursor_icon())
                                        .is_some()
                            })
                })
                .collect()
        } else {
            path
        };
        let mut flags = scroll_dirty;
        let mut consumed = if path.is_empty() {
            if overlay_blocks_wheel {
                return (scroll_dirty, true);
            }
            self.ctx.scroll_consumed = Vec2::ZERO;
            let outcome = self.dispatch_outcome(AppEvent::Wheel {
                pos,
                delta,
                target: None,
            });
            flags = flags.merge(outcome.dirty);
            self.ctx.scroll_consumed.length() > 0.01 || outcome.propagation == Propagation::Stop
        } else {
            let mut remaining = delta;
            let mut stopped = false;
            let mut trace = BubbleTrace::new("Wheel", self.inspector.enabled());
            for node in path {
                if Some(node) == pre_dispatched_wheel_node {
                    continue;
                }
                if remaining.length() <= 0.01 {
                    break;
                }
                trace.visit(node);
                self.ctx.scroll_consumed = Vec2::ZERO;
                self.ctx.event_target = Some(node);
                let outcome = self.dispatch_outcome(AppEvent::Wheel {
                    pos,
                    delta: remaining,
                    target: Some(node),
                });
                remaining -= self.ctx.scroll_consumed;
                flags = flags.merge(outcome.dirty);
                if outcome.propagation == Propagation::Stop {
                    stopped = true;
                    trace.stop(node);
                    break;
                }
            }
            self.ctx.event_target = None;
            trace.finish(&mut self.inspector);
            (remaining - delta).length() > 0.01 || stopped
        };
        if !consumed && wheel_plan.allow_ui_scale_fallback {
            let step = if delta.y > 0.0 { 1 } else { -1 };
            let _ = self.ctx.step_ui_scale(step);
            self.force_rebuild = true;
            flags = flags.merge(DirtyFlags::ALL);
            self.mark(flags);
            consumed = true;
        }
        (flags, consumed)
    }

    pub fn pointer_event(&mut self, event: PointerEvent) -> DirtyFlags {
        self.reduce_pointer(event)
    }

    pub fn key_with_repeat(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
        repeat: bool,
    ) -> DirtyFlags {
        self.key_with_repeat_consumed(key, pressed, modifiers, repeat)
            .0
    }

    pub fn key_with_repeat_consumed(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
        repeat: bool,
    ) -> (DirtyFlags, bool) {
        let prev_repeat = core::mem::replace(&mut self.ctx.key_repeat, repeat);
        let (mut flags, consumed) = self.key_inner_with_consumed(key, pressed, modifiers);
        self.ctx.key_repeat = prev_repeat;
        if pressed {
            flags = flags.merge(self.reset_caret_blink_on_interaction());
        }
        (flags, consumed)
    }

    pub fn dispatch_desktop_key_input(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
        repeat: bool,
    ) -> DirtyFlags {
        let (mut flags, consumed) = self.key_with_repeat_consumed(key, pressed, modifiers, repeat);
        if pressed
            && !consumed
            && !self.ime_preedit_active()
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.meta
        {
            match key {
                AppKey::Character(ch) if !ch.is_control() => {
                    let mut buf = [0u8; 4];
                    let text = ch.encode_utf8(&mut buf);
                    flags = flags.merge(self.text(text));
                }
                AppKey::Space => {
                    flags = flags.merge(self.text(" "));
                }
                _ => {}
            }
        }
        flags
    }

    pub(crate) fn collect_active_shortcut_context_stack(&self) -> ShortcutContextStack {
        let mut ordered: Vec<(String, Option<u64>)> = Vec::new();
        let push_dedup =
            |out: &mut Vec<(String, Option<u64>)>, ctx: String, target: Option<u64>| {
                if let Some(pos) = out.iter().position(|(existing, _)| *existing == ctx) {
                    out.remove(pos);
                }
                out.push((ctx, target));
            };

        if self.exploded_view.is_active() {
            push_dedup(
                &mut ordered,
                unbound_input::commands::builtin_contexts::EXPLODED_VIEW.to_owned(),
                None,
            );
        }
        if self.devtools_panel_has_focus() {
            push_dedup(
                &mut ordered,
                unbound_input::commands::builtin_contexts::DEVTOOLS.to_owned(),
                None,
            );
            push_dedup(
                &mut ordered,
                unbound_input::commands::builtin_contexts::SEARCH.to_owned(),
                None,
            );
        }
        for frame in self.shortcut_context_stack.frames() {
            push_dedup(&mut ordered, frame.context.clone(), frame.target_node);
        }
        if let Some(ref kc) = self.key_context {
            push_dedup(&mut ordered, kc.clone(), self.ctx.focused_raw());
        }
        if let Some(focused_id) = self.ctx.focused_id() {
            let tree = self.collector.focus_tree();
            for scope_id in tree.ancestors(focused_id).into_iter().rev() {
                if let Some(name) = tree.scope(scope_id).and_then(|s| s.shortcut_context) {
                    push_dedup(&mut ordered, name.to_owned(), Some(scope_id.raw()));
                }
                if let Some(name) = self.scope_shortcut_contexts.get(&scope_id) {
                    push_dedup(&mut ordered, name.clone(), Some(scope_id.raw()));
                }
            }
            if let Some(name) = tree.node(focused_id).and_then(|node| node.shortcut_context) {
                push_dedup(&mut ordered, name.to_owned(), Some(focused_id.raw()));
            }
        } else if self.focus.active_modal_scope().is_none()
            && let Some((&scope_id, _)) = self.scope_shortcut_contexts.iter().find(|(_, ctx)| {
                ctx.as_str() == unbound_input::commands::builtin_contexts::TAB_VIEW
            })
        {
            push_dedup(
                &mut ordered,
                unbound_input::commands::builtin_contexts::TAB_VIEW.to_owned(),
                Some(scope_id.raw()),
            );
        }

        let mut stack = ShortcutContextStack::new();
        for (ctx, target) in ordered {
            stack.push(ctx, target);
        }
        stack
    }

    pub(crate) fn handle_a11y_click(&mut self, target: u64) -> Option<DirtyFlags> {
        match self.handle_select_option_click(target) {
            SelectOptionClickOutcome::Committed => return Some(DirtyFlags::ALL),
            SelectOptionClickOutcome::BlockedDisabled => return Some(DirtyFlags::NONE),
            SelectOptionClickOutcome::NotHandled => {}
        }
        if self.trigger_managed_path_picker_browse(target) {
            return Some(DirtyFlags::PAINT);
        }
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        if let Some((_, widget)) = self.mounted_widgets.get(&owner_key).cloned() {
            let any = widget.as_any();
            if let Some(desc) = any.downcast_ref::<unbound_widgets::CheckboxDesc>() {
                {
                    let mut store = self.widget_state.borrow_mut();
                    let st = store.use_state_or_init(owner_key, || desc.state);
                    *st = match *st {
                        unbound_widgets::CheckState::Checked => {
                            unbound_widgets::CheckState::Unchecked
                        }
                        unbound_widgets::CheckState::Unchecked
                        | unbound_widgets::CheckState::Indeterminate => {
                            unbound_widgets::CheckState::Checked
                        }
                    };
                }
                let _ = self.sync_form_binding(owner_key);
                self.force_rebuild = true;
                self.mark(DirtyFlags::ALL);
                return Some(DirtyFlags::ALL);
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::SwitchDesc>() {
                {
                    let mut store = self.widget_state.borrow_mut();
                    let st = store.use_state_or_init(owner_key, || desc.on);
                    *st = !*st;
                }
                let _ = self.sync_form_binding(owner_key);
                self.force_rebuild = true;
                self.mark(DirtyFlags::ALL);
                return Some(DirtyFlags::ALL);
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::ToggleButtonDesc>() {
                {
                    let mut store = self.widget_state.borrow_mut();
                    let st = store.use_state_or_init(owner_key, || {
                        unbound_widgets::ToggleButtonState::new(desc.checked)
                    });
                    st.toggle();
                }
                let _ = self.sync_form_binding(owner_key);
                self.force_rebuild = true;
                self.mark(DirtyFlags::ALL);
                return Some(DirtyFlags::ALL);
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectDesc>() {
                let now_open = {
                    let mut store = self.widget_state.borrow_mut();
                    let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                        open: false,
                        selected: desc.initial_selection,
                        highlighted: desc.initial_selection,
                    });
                    st.toggle();
                    st.open
                };
                if !now_open {
                    let popup_key = select_popup_key(owner_key);
                    self.dismissed_select_popups.insert(popup_key);
                    self.overlays.unregister_layer_overlay(popup_key);
                    self.active_select_popups
                        .retain(|p| p.select_key != owner_key);
                    self.sync_overlay_context();
                }
                self.force_rebuild = true;
                self.mark(DirtyFlags::ALL);
                return Some(DirtyFlags::ALL);
            }
            if any.is::<unbound_widgets::ButtonDesc>()
                || any.is::<unbound_widgets::IconButtonDesc>()
                || any.is::<unbound_widgets::SplitButtonDesc>()
                || any.is::<unbound_widgets::ToggleSplitButtonDesc>()
                || any.is::<unbound_widgets::DropDownButtonDesc>()
            {
                let pos = self.node_center_logical(target);
                let dirty = self.dispatch(AppEvent::Click {
                    node: target,
                    pos,
                    count: 1,
                });
                return Some(dirty.merge(DirtyFlags::PAINT));
            }
        }
        if self.bound_action_keys.contains(&target)
            || self.active_settings_expanders.borrow().contains(&target)
        {
            let pos = self.node_center_logical(target);
            let dirty = self.dispatch(AppEvent::Click {
                node: target,
                pos,
                count: 1,
            });
            return Some(dirty.merge(DirtyFlags::PAINT));
        }
        None
    }

    #[inline]
    pub(crate) const fn pointer_modifiers_from(
        modifiers: Modifiers,
    ) -> unbound_widgets::PointerModifiers {
        unbound_widgets::PointerModifiers {
            shift: modifiers.shift,
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            meta: modifiers.meta,
        }
    }

    #[inline]
    pub(crate) const fn current_pointer_modifiers(&self) -> unbound_widgets::PointerModifiers {
        Self::pointer_modifiers_from(self.current_modifiers)
    }

    fn try_panel_stack_pointer_down(&mut self, pos: Vec2, button: PointerButton) {
        if button != PointerButton::Left {
            return;
        }
        if self.external_drag_hover_active || self.outbound_drag_active {
            return;
        }
        if !matches!(
            self.drag_arbitrator.active(),
            unbound_workspace::ActiveDragKind::None
        ) {
            return;
        }
        let Some(hit) = self.router.pick(pos) else {
            return;
        };
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return;
        }
        let modifiers = self.current_pointer_modifiers();
        let now_ms = self.panel_stack_now_ms();
        let mut store = self.widget_state.borrow_mut();
        for stack_key in active_keys {
            if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                && let Some(panel_id) = ps.header_main_keys.get(&hit.node).cloned()
            {
                let items = ps.items.clone();
                let allow_reorder = ps.allow_reorder;
                let _ = ps.state.begin_header_press_at(
                    &panel_id,
                    pos,
                    modifiers,
                    allow_reorder,
                    &items,
                    now_ms,
                );
                break;
            }
        }
    }

    fn try_panel_stack_pointer_move(&mut self, pos: Vec2) -> Option<DirtyFlags> {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return None;
        }
        if self.external_drag_hover_active || self.outbound_drag_active {
            if self.cancel_active_panel_stack_drag() {
                self.force_rebuild = true;
                let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.mark(dirty);
                return Some(dirty);
            }
            return None;
        }

        let mut candidate = None;
        {
            let store = self.widget_state.borrow();
            for stack_key in &active_keys {
                if let Some(ps) = store.get::<PanelStackRuntimeState>(*stack_key)
                    && (ps.state.drag.is_pending()
                        || unbound_widgets::is_panel_stack_dragging(&ps.state))
                {
                    let rects: Vec<(String, Rect)> = ps
                        .ordered_item_keys
                        .iter()
                        .filter_map(|(pid, item_key)| {
                            self.widget_rect(*item_key).map(|r| (pid.clone(), r))
                        })
                        .collect();
                    candidate = Some((*stack_key, ps.scroll_key, rects));
                    break;
                }
            }
        }
        let (stack_key, scroll_key, panel_rects) = candidate?;

        let now_ms = self.panel_stack_now_ms();
        let (update, is_dragging, source_id_opt) = {
            let mut store = self.widget_state.borrow_mut();
            let ps = store.get_mut::<PanelStackRuntimeState>(stack_key)?;
            let upd = ps.state.update_header_drag_at(pos, &panel_rects, now_ms);
            let dragging = unbound_widgets::is_panel_stack_dragging(&ps.state);
            let sid = ps.state.drag.source_id().map(ToOwned::to_owned);
            (upd, dragging, sid)
        };

        if matches!(
            update,
            unbound_widgets::reorder::DragUpdate::StartedDragging
        ) && let Some(item_id) = source_id_opt
        {
            let item_num = unbound_widgets::stable_reorder_item_id(&item_id);
            if self.begin_item_reorder(stack_key, item_num).is_err() {
                let _ = self.cancel_active_panel_stack_drag();
                self.force_rebuild = true;
                let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.mark(dirty);
                return Some(dirty);
            }
        }

        if is_dragging {
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            if let Some(viewport) = self.widget_rect(scroll_key) {
                let mut lease = EdgeAutoScrollLease::new(
                    scroll_key,
                    viewport,
                    pos,
                    unbound_widgets::EdgeScrollAxes::VERTICAL,
                );
                lease.config.edge_margin_dp = PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP;
                self.set_edge_autoscroll(Some(lease));
            }
            self.force_rebuild = true;
            let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            self.mark(dirty);
            return Some(dirty);
        }

        None
    }

    fn try_panel_stack_pointer_up(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        if button != PointerButton::Left {
            return None;
        }
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return None;
        }

        let policy = self.ctx.motion_policy;
        let now_ms = self.panel_stack_now_ms();
        let mut anim_stack: Option<u64> = None;
        let mut handled: Option<(u64, bool, Option<u64>)> = None;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut header_keys_to_clear = Vec::new();
            let mut committed_sync: Option<(u64, UiStateScope, PersistedPanelStackState)> = None;

            for stack_key in active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key) {
                    let was_dragging = unbound_widgets::is_panel_stack_dragging(&ps.state);
                    let source_num = ps
                        .state
                        .drag
                        .source_id()
                        .map(unbound_widgets::stable_reorder_item_id);

                    if !was_dragging
                        && let Some(pending_pid) =
                            ps.state.pending_press_panel_id().map(ToOwned::to_owned)
                    {
                        let released_inside_header = ps
                            .header_main_keys
                            .iter()
                            .filter(|(_, pid)| **pid == pending_pid)
                            .any(|(hk, _)| {
                                self.widget_rect(*hk).is_some_and(|r| r.contains_point(pos))
                            });
                        if !released_inside_header {
                            let _ = ps.state.cancel_drag();
                            header_keys_to_clear.extend(ps.header_main_keys.keys().copied());
                            handled = Some((stack_key, false, None));
                            break;
                        }
                    }

                    let items = ps.items.clone();
                    let outcome = ps.state.finish_header_pointer_up_at(&items, now_ms);
                    let did_handle = was_dragging
                        || !matches!(outcome, unbound_widgets::PanelStackPointerOutcome::None);
                    if did_handle {
                        let anim_out = ps.state.tick_with_policy(0.0, policy, &items);
                        if anim_out.keep_animating {
                            anim_stack = Some(stack_key);
                        }
                        header_keys_to_clear.extend(ps.header_main_keys.keys().copied());
                        if let Some((scope, snap)) = ps.take_dirty_persisted() {
                            committed_sync = Some((stack_key, scope, snap));
                        }
                        handled = Some((stack_key, was_dragging, source_num));
                        break;
                    }
                }
            }
            for hk in header_keys_to_clear {
                if let Some(hst) = store.get_mut::<unbound_widgets::PanelStackHeaderState>(hk) {
                    *hst = unbound_widgets::PanelStackHeaderState::default();
                }
            }
            if let Some((sk, scope, snap)) = committed_sync {
                let _ = store.panel_stacks_mut().set(sk, &scope, snap);
            }
        }

        if let Some(sk) = anim_stack {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.panel_stacks.contains(&sk) {
                anims.panel_stacks.push(sk);
            }
            anims.has_continuous = true;
        }
        let (stack_key, was_dragging, source_num) = handled?;
        if was_dragging {
            if let Some(item_num) = source_num {
                let _ = self.finish_item_reorder(stack_key, item_num);
            } else {
                let _ = self.cancel_item_reorder();
            }
            self.clear_edge_autoscroll();
        }
        let _ = self.router.cancel();
        self.sync_router_context();
        self.force_rebuild = true;
        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        self.mark(dirty);
        Some(dirty)
    }

    pub fn set_window_click_through(
        &mut self,
        id: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.window_commands
            .push(WindowCommand::SetWindowClickThrough { id, click_through });
    }

    pub fn set_target_window_click_through(
        &mut self,
        target: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.window_commands
            .push(WindowCommand::SetTargetClickThrough {
                target,
                click_through,
            });
    }

    #[must_use]
    pub(crate) fn has_active_pointer_interaction(&self) -> bool {
        let ptr = self.router.pointer();
        let btns = ptr.buttons();
        ptr.pressed().is_some()
            || ptr.capture().is_some()
            || ptr.is_dragging()
            || btns.left
            || btns.right
            || btns.middle
            || btns.back
            || btns.forward
            || self.active_split_drag.is_some()
            || self.is_any_scrollbar_dragging()
            || self.auto_scroll.is_some()
            || self.drag_arbitrator.active().is_marquee_select()
            || self.exploded_view.captured_exploded_layer.is_some()
            || !matches!(
                self.exploded_view.gesture,
                crate::exploded_view::ExplodedCameraGesture::None
            )
            || self.exploded_view.hud_dragging_z_slider
            || self.pointer_gesture_absorption.is_active()
    }

    fn pointer_hits_top_light_dismiss_overlay_subtree(&self, pos: Vec2) -> bool {
        let Some(top) = self.overlays.stack().top_light_dismiss() else {
            return false;
        };
        let target_overlay = top.node;
        if self.active_context_menus.iter().any(|menu| {
            menu.owner_key == target_overlay
                && menu.footer_popover.open
                && menu.footer_popover.contains_point(pos)
        }) {
            return true;
        }
        let Some(hit) = self.router.pick(pos) else {
            return false;
        };
        if self.active_context_menus.iter().any(|menu| {
            menu.owner_key == target_overlay
                && (hit.node == unbound_widgets::menu_footer_keyboard_node(menu.root_panel_key)
                    || hit.node
                        == unbound_widgets::menu_footer_shortcut_popover_key(menu.root_panel_key))
        }) {
            return true;
        }
        let lookup_key = self.hit_owners.get(&hit.node).copied().unwrap_or(hit.node);
        if hit.node == target_overlay || lookup_key == target_overlay {
            return true;
        }
        let Some(mut cur) = self
            .node_keys
            .get(&lookup_key)
            .copied()
            .or_else(|| self.world.find_key(lookup_key))
        else {
            return false;
        };
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(d) = self.world.get(cur) else {
                break;
            };
            if d.desc.key == target_overlay {
                return true;
            }
            if d.parent == cur {
                break;
            }
            cur = d.parent;
        }
        false
    }

    pub(crate) fn reduce_pointer(&mut self, event: PointerEvent) -> DirtyFlags {
        match event {
            PointerEvent::Down {
                target,
                position,
                button,
                click_count,
            } => {
                self.pointer_gesture_absorption.on_pointer_down(button);
                if button == PointerButton::Left {
                    self.scrollbar_press_consumed = false;
                    self.last_click_consumed_target = None;
                    if let Some(node) = target
                        && let Some((modal_idx, handle)) = self.find_resizable_modal_handle(node)
                    {
                        let modal = self.registered_resizable_modals[modal_idx].clone();
                        self.popup_resize_drag_moved = false;
                        self.last_pointer_down_target = None;
                        self.last_pointer_down_path.clear();
                        if click_count >= 2 {
                            if modal.spec.double_click_reset {
                                let _ = self.reset_popup_size(modal.overlay_key, &modal.spec);
                            }
                            self.pointer_gesture_absorption.suppress_popup_resize(true);
                            let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            self.mark(dirty);
                            return dirty;
                        }
                        let _ = self.begin_popup_resize(
                            modal.overlay_key,
                            &modal.spec,
                            handle,
                            modal.mode,
                            position,
                            modal.card_rect.size,
                            modal.bounds,
                        );
                        self.active_modal_resize_drag = true;
                        let dirty = DirtyFlags::PAINT;
                        self.mark(dirty);
                        return dirty;
                    }
                    if let Some(node) = target {
                        if let Some((overlay_key, handle, spec, rect, bounds)) =
                            self.resolve_resizable_flyout_handle(node)
                        {
                            if click_count >= 2 {
                                if spec.double_click_reset {
                                    let _ = self.reset_popup_size(overlay_key, &spec);
                                }
                                self.active_flyout_resize_drag = None;
                                self.pointer_gesture_absorption.suppress_popup_resize(true);
                            } else {
                                let _ = self.begin_popup_resize(
                                    overlay_key,
                                    &spec,
                                    handle,
                                    ResizeBehaviorMode::SingleEdge,
                                    position,
                                    rect.size,
                                    bounds,
                                );
                                self.active_flyout_resize_drag =
                                    Some(ActiveFlyoutResizeDrag { moved: false });
                            }
                            self.last_pointer_down_target = None;
                            self.last_pointer_down_path.clear();
                            self.force_rebuild = true;
                            let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            self.mark(dirty);
                            return dirty;
                        }
                        if let Some((menu_owner_key, path, slider)) =
                            self.resolve_context_menu_slider(node)
                        {
                            let value = slider
                                .spec
                                .value_from_track_x(slider.track_rect, position.x);
                            self.active_context_menu_slider_drag =
                                Some(ActiveContextMenuSliderDrag {
                                    menu_owner_key,
                                    path: path.clone(),
                                    track_rect: slider.track_rect,
                                    spec: slider.spec,
                                    last_value: value,
                                });
                            self.update_active_context_menu_slider_value(
                                menu_owner_key,
                                &path,
                                value,
                            );
                            let slider_fid = FocusId::new(node);
                            let changed = if self
                                .focus
                                .is_allowed_by_trap(self.collector.focus_tree(), slider_fid)
                            {
                                self.focus.request_focus_in_tree(
                                    self.collector.focus_tree(),
                                    slider_fid,
                                    FocusCause::Pointer,
                                )
                            } else {
                                None
                            };
                            self.sync_focus_context();
                            if let Some(fc) = changed {
                                let _ = self.emit_focus_changed(fc);
                            }
                            self.pointer_gesture_absorption.suppress_double_click();
                            self.last_pointer_down_target = None;
                            self.last_pointer_down_path.clear();
                            self.force_rebuild = true;
                            let dirty = self
                                .dispatch(AppEvent::ContextMenuSliderChanged {
                                    menu: menu_owner_key,
                                    path,
                                    value,
                                    committed: false,
                                })
                                .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                            self.mark(dirty);
                            return dirty;
                        }
                    }
                    if self.current_modifiers.shift && self.try_jump_scrollbar_track(position) {
                        self.scrollbar_press_consumed = true;
                        self.pointer_gesture_absorption.suppress_scrollbar();
                        self.last_pointer_down_target = None;
                        self.active_split_drag = None;
                        self.last_pointer_down_path.clear();
                        self.force_rebuild = true;
                        let dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                        self.mark(dirty);
                        return dirty;
                    }
                    for scroll_target in self.scroll_targets_top_to_bottom() {
                        if scroll_target.scrollbar_visibility()
                            == unbound_widgets::ScrollBarVisibility::Hidden
                            || self
                                .resolve_wheel_occlusion(
                                    scroll_target.id(),
                                    scroll_target.host_node(),
                                    scroll_target.layer(),
                                    position,
                                    false,
                                )
                                .blocked
                        {
                            continue;
                        }
                        match scroll_target {
                            crate::runtime::scroll::ScrollTarget::Logical(area) => {
                                let desc = area.scrollbar_desc();
                                if !desc.is_overflowing() {
                                    continue;
                                }
                                let thumb_node =
                                    unbound_widgets::scrollbar_thumb_node(area.id, area.axis);
                                let track_node =
                                    unbound_widgets::scrollbar_track_node(area.id, area.axis);
                                let hit_std_bar =
                                    target == Some(thumb_node) || target == Some(track_node);
                                let in_track_rect = desc.track_rect().contains_point(position);
                                if hit_std_bar || in_track_rect {
                                    let hit_thumb = desc.thumb_rect().contains_point(position);
                                    let begin_ratio = {
                                        let mut store = self.widget_state.borrow_mut();
                                        let st = store
                                            .use_state_or_init::<unbound_widgets::LogicalScrollbar>(
                                                area.id,
                                                || {
                                                    unbound_widgets::LogicalScrollbar::from_desc(
                                                        &desc,
                                                    )
                                                },
                                            );
                                        st.begin_drag_at(&desc, position)
                                    };
                                    if let Some(ratio) = begin_ratio {
                                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                                        self.scroll_persistence
                                            .record_live_logical_ratio(area.id, ratio);
                                        self.scrollbar_press_consumed = true;
                                        self.pointer_gesture_absorption.suppress_scrollbar();
                                        self.last_pointer_down_target = None;
                                        self.active_split_drag = None;
                                        self.last_pointer_down_path.clear();
                                        self.force_rebuild = true;
                                        let mut dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                                        if !hit_thumb {
                                            dirty = dirty.merge(self.dispatch(
                                                AppEvent::LogicalScrollRatioChanged {
                                                    target: area.id,
                                                    axis: area.axis,
                                                    ratio,
                                                    source: LogicalScrollSource::TrackClick,
                                                },
                                            ));
                                        }
                                        self.mark(dirty);
                                        return dirty;
                                    }
                                }
                            }
                            crate::runtime::scroll::ScrollTarget::Physical(area) => {
                                let desc = area.to_scroll_view_desc();
                                let max = desc.max_offset();
                                let hit_std_bar = target.is_some_and(|t| {
                                    crate::runtime::scroll::ScrollTarget::Physical(area.clone())
                                        .matches_scrollbar_node(t)
                                });
                                let in_track_rect = (desc.axis.vertical()
                                    && max.y > 0.0
                                    && desc.track_rect(false).contains_point(position))
                                    || (desc.axis.horizontal()
                                        && max.x > 0.0
                                        && desc.track_rect(true).contains_point(position));
                                let on_scrollbar =
                                    hit_std_bar || (area.synthesize_scrollbar && in_track_rect);
                                if on_scrollbar {
                                    let (handled, changed_offset) = {
                                        let mut store = self.widget_state.borrow_mut();
                                        let st = store
                                            .use_state_or_init::<unbound_widgets::ScrollState>(
                                                area.id,
                                                unbound_widgets::ScrollState::new,
                                            );
                                        let before = st.offset();
                                        let changed = st.reduce_pointer(
                                            &desc,
                                            unbound_widgets::ScrollPointerEvent::Press(position),
                                        );
                                        if changed && st.dragging().is_none() {
                                            let tgt = st.target();
                                            st.jump_to(&desc, tgt);
                                        }
                                        let after = st.offset();
                                        (
                                            changed,
                                            ((after - before).length() > 0.01).then_some(after),
                                        )
                                    };
                                    if handled {
                                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                                        self.scrollbar_press_consumed = true;
                                        self.pointer_gesture_absorption.suppress_scrollbar();
                                        self.last_pointer_down_target = None;
                                        self.active_split_drag = None;
                                        self.last_pointer_down_path.clear();
                                        self.force_rebuild = true;
                                        let mut dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                                        if let Some(after) = changed_offset {
                                            dirty = dirty.merge(self.dispatch(
                                                AppEvent::ScrollChanged {
                                                    target: area.id,
                                                    offset: after,
                                                },
                                            ));
                                        }
                                        self.mark(dirty);
                                        return dirty;
                                    }
                                }
                            }
                        }
                    }
                }
                let down_path = match target {
                    Some(node) => self.ancestors_of(node),
                    None => Vec::new(),
                };
                self.last_pointer_down_target = target;
                self.last_pointer_down_path = down_path;
                self.last_pointer_down_position = Some(position);
                self.last_pointer_down_isolated_owner =
                    target.and_then(|node| self.isolated_double_click_control_owner(node));
                let mut flags = match target {
                    Some(node) => {
                        let (dirty, stopped_at) =
                            self.dispatch_bubbling_inner("PointerDown", node, |ancestor| {
                                AppEvent::PointerDown {
                                    pos: position,
                                    target: Some(ancestor),
                                    button,
                                    click_count,
                                }
                            });
                        self.last_pointer_down_stopped_node = stopped_at;
                        dirty
                    }
                    None => self.dispatch(AppEvent::PointerDown {
                        pos: position,
                        target: None,
                        button,
                        click_count,
                    }),
                };
                if button == PointerButton::Left {
                    self.active_split_drag =
                        self.find_dragging_split_pane(&self.last_pointer_down_path);
                    if let Some(split_key) = self.active_split_drag {
                        let preempted = {
                            let mut store = self.widget_state.borrow_mut();
                            store
                                .get_mut::<CollapsiblePaneRuntimeState>(split_key)
                                .is_some_and(CollapsiblePaneRuntimeState::preempt_to_expanded)
                        };
                        if preempted {
                            self.force_rebuild = true;
                            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                        }
                    }
                }
                flags
            }
            PointerEvent::Move {
                position,
                delta: _,
                target,
            } => {
                if self.router.pointer().pressed().is_none()
                    && (self.active_flyout_resize_drag.is_some() || self.active_modal_resize_drag)
                {
                    self.active_flyout_resize_drag = None;
                    self.active_modal_resize_drag = false;
                    self.popup_resize_session.cancel_drag();
                }
                if let Some(dirty) = self.try_drag_active_flyout_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_modal_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_context_menu_slider(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_scrollbar(position) {
                    return dirty;
                }
                let hovered_node = target.or_else(|| self.router.hover());
                let submenu_dirty = self.update_context_menu_hover(hovered_node);
                submenu_dirty.merge(self.dispatch(AppEvent::PointerMove {
                    pos: position,
                    hovered: hovered_node,
                }))
            }
            PointerEvent::DragStart {
                target,
                position,
                button,
            } => {
                self.last_left_click_record = None;
                if let Some(dirty) = self.try_drag_active_flyout_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_modal_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_context_menu_slider(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_scrollbar(position) {
                    return dirty;
                }
                if let Some(owner_key) = self
                    .pointer_gesture_absorption
                    .active_widget_for_button(button)
                {
                    return self.reduce_absorbed_widget_event(
                        owner_key,
                        Some(target),
                        unbound_widgets::WidgetInputEvent::PointerDrag { pos: position },
                        false,
                    );
                }
                let effective_target = self.active_split_drag.unwrap_or(target);
                self.dispatch(AppEvent::DragStart {
                    node: effective_target,
                    pos: position,
                    button,
                })
            }
            PointerEvent::Drag {
                target,
                position,
                delta,
            } => {
                if let Some(dirty) = self.try_drag_active_flyout_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_modal_resize(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_context_menu_slider(position) {
                    return dirty;
                }
                if let Some(dirty) = self.try_drag_active_scrollbar(position) {
                    return dirty;
                }
                if let Some(owner_key) = self.pointer_gesture_absorption.active_widget_owner() {
                    return self.reduce_absorbed_widget_event(
                        owner_key,
                        Some(target),
                        unbound_widgets::WidgetInputEvent::PointerDrag { pos: position },
                        false,
                    );
                }
                let effective_target = self.active_split_drag.unwrap_or(target);
                self.dispatch(AppEvent::Drag {
                    node: effective_target,
                    pos: position,
                    delta,
                })
            }
            PointerEvent::DragEnd {
                target,
                position,
                button,
            } => {
                if button == PointerButton::Left
                    && (self.active_flyout_resize_drag.is_some()
                        || (self.active_modal_resize_drag
                            && self.popup_resize_session.is_dragging()))
                {
                    return DirtyFlags::NONE;
                }
                if button == PointerButton::Left && self.active_context_menu_slider_drag.is_some() {
                    return DirtyFlags::NONE;
                }
                if self.pointer_gesture_absorption.take_widget_drag_end() {
                    return DirtyFlags::NONE;
                }
                if button == PointerButton::Left
                    && (self.scrollbar_press_consumed
                        || self
                            .pointer_gesture_absorption
                            .is_scrollbar_click_suppressed()
                        || self.is_any_scrollbar_dragging())
                {
                    self.pointer_gesture_absorption.clear_scrollbar_click();
                    return DirtyFlags::NONE;
                }
                if button == PointerButton::Left && !self.active_select_popups.is_empty() {
                    let down_matches = self
                        .last_pointer_down_target
                        .is_none_or(|down| down == target);
                    let is_enabled_select_option = self.active_select_popups.iter().any(|popup| {
                        popup
                            .option_keys
                            .iter()
                            .position(|&k| k == target)
                            .is_some_and(|idx| !popup.is_option_disabled(idx))
                    });
                    let up_same_option = self
                        .router
                        .pick(position)
                        .is_some_and(|hit| hit.node == target);
                    if down_matches && is_enabled_select_option && up_same_option {
                        self.last_pointer_down_target = None;
                        self.last_pointer_down_path.clear();
                        self.last_left_click_target = Some(target);
                        return self.dispatch_bubbling("Click", target, |ancestor| {
                            AppEvent::Click {
                                node: ancestor,
                                pos: position,
                                count: 1,
                            }
                        });
                    }
                }
                let effective_target = self.active_split_drag.unwrap_or(target);
                self.dispatch(AppEvent::DragEnd {
                    node: effective_target,
                    pos: position,
                    button,
                })
            }
            PointerEvent::Up {
                target,
                position,
                button,
            } => {
                if button == PointerButton::Left {
                    if let Some(drag) = self.active_flyout_resize_drag.take() {
                        if drag.moved {
                            let _ = self.commit_popup_resize();
                        } else {
                            let _ = self.cancel_popup_resize();
                        }
                        self.last_pointer_down_target = None;
                        self.last_pointer_down_path.clear();
                        self.force_rebuild = true;
                        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        self.mark(dirty);
                        return dirty;
                    }
                    if core::mem::take(&mut self.active_modal_resize_drag)
                        && self.popup_resize_session.is_dragging()
                    {
                        let moved = core::mem::take(&mut self.popup_resize_drag_moved);
                        if moved {
                            let _ = self.commit_popup_resize();
                        } else {
                            let _ = self.cancel_popup_resize();
                        }
                        self.pointer_gesture_absorption.suppress_popup_resize(false);
                        self.last_pointer_down_target = None;
                        self.last_pointer_down_path.clear();
                        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        self.mark(dirty);
                        return dirty;
                    }
                    if let Some(drag) = self.active_context_menu_slider_drag.take() {
                        let value = drag.spec.value_from_track_x(drag.track_rect, position.x);
                        self.update_active_context_menu_slider_value(
                            drag.menu_owner_key,
                            &drag.path,
                            value,
                        );
                        self.pointer_gesture_absorption
                            .suppress_context_menu_slider();
                        self.last_pointer_down_target = None;
                        self.last_pointer_down_path.clear();
                        self.force_rebuild = true;
                        let dirty = self
                            .dispatch(AppEvent::ContextMenuSliderChanged {
                                menu: drag.menu_owner_key,
                                path: drag.path,
                                value,
                                committed: true,
                            })
                            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                        self.mark(dirty);
                        return dirty;
                    }
                    let mut scroll_released = false;
                    for scroll_target in self.scroll_targets_top_to_bottom() {
                        match scroll_target {
                            crate::runtime::scroll::ScrollTarget::Logical(area) => {
                                let mut store = self.widget_state.borrow_mut();
                                if let Some(st) =
                                    store.get_mut::<unbound_widgets::LogicalScrollbar>(area.id)
                                    && st.is_dragging()
                                {
                                    st.end_drag();
                                    scroll_released = true;
                                }
                            }
                            crate::runtime::scroll::ScrollTarget::Physical(area) => {
                                let desc = area.to_scroll_view_desc();
                                let mut store = self.widget_state.borrow_mut();
                                if let Some(st) =
                                    store.get_mut::<unbound_widgets::ScrollState>(area.id)
                                    && st.reduce_pointer(
                                        &desc,
                                        unbound_widgets::ScrollPointerEvent::Release,
                                    )
                                {
                                    scroll_released = true;
                                }
                            }
                        }
                    }
                    let press_consumed = core::mem::take(&mut self.scrollbar_press_consumed);
                    if scroll_released || press_consumed {
                        self.pointer_gesture_absorption.suppress_scrollbar();
                        self.last_pointer_down_target = None;
                        self.active_split_drag = None;
                        self.last_pointer_down_path.clear();
                        self.force_rebuild = true;
                        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        self.mark(dirty);
                        return dirty;
                    }
                }
                if let Some(owner_key) = self.pointer_gesture_absorption.finish_widget_up(button) {
                    let mut dirty = DirtyFlags::NONE;
                    if let Some(target_key) = target {
                        let target_released = self
                            .icon_motions
                            .on_node_release(target_key, self.ctx.motion_policy);
                        let others_released =
                            self.icon_motions.on_release_all(self.ctx.motion_policy);
                        if target_released || others_released {
                            dirty = dirty.merge(DirtyFlags::PAINT);
                        }
                    } else if self.icon_motions.on_release_all(self.ctx.motion_policy) {
                        dirty = dirty.merge(DirtyFlags::PAINT);
                    }
                    if button == PointerButton::Left {
                        self.active_split_drag = None;
                    }
                    self.last_pointer_down_target = None;
                    self.last_pointer_down_path.clear();
                    return dirty.merge(self.reduce_absorbed_widget_event(
                        owner_key,
                        target,
                        unbound_widgets::WidgetInputEvent::PointerUp {
                            pos: position,
                            button,
                        },
                        true,
                    ));
                }
                let split_drag_target = if button == PointerButton::Left {
                    self.active_split_drag.take()
                } else {
                    None
                };
                let mut flags = match target {
                    Some(node) => {
                        self.dispatch_bubbling("PointerUp", node, |ancestor| AppEvent::PointerUp {
                            pos: position,
                            target: Some(ancestor),
                            button,
                        })
                    }
                    None => self.dispatch(AppEvent::PointerUp {
                        pos: position,
                        target: None,
                        button,
                    }),
                };
                if let Some(split_key) = split_drag_target {
                    if self.is_split_widget_dragging(split_key) {
                        flags = flags.merge(self.dispatch(AppEvent::PointerUp {
                            pos: position,
                            target: Some(split_key),
                            button,
                        }));
                    }
                }
                if button == PointerButton::Right && !self.suppress_context_menu_on_up {
                    if let Some(node) = target {
                        if self.router.hover() == Some(node) {
                            if let Some((tabs_key, hit_target)) =
                                self.resolve_tab_context_target(node)
                            {
                                self.ctx.record_tab_context_target(tabs_key, hit_target);
                            }
                            let overlays_before = self.overlays.stack().len();
                            let (menu_dirty, stopped_at) =
                                self.dispatch_bubbling_inner("ContextMenu", node, |ancestor| {
                                    AppEvent::ContextMenu {
                                        node: ancestor,
                                        pos: position,
                                    }
                                });
                            flags = flags.merge(menu_dirty);
                            if stopped_at.is_none()
                                && self.overlays.stack().len() == overlays_before
                                && self.try_open_builtin_text_context_menu(node, position)
                            {
                                flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                            }
                        }
                    } else if self.router.hover().is_none()
                        && self.try_open_builtin_text_context_menu(0, position)
                    {
                        flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                flags
            }
            PointerEvent::Click {
                target,
                position,
                count,
            } => {
                if self.overlays.is_click_blocked_by_dismiss(target)
                    || self.pointer_gesture_absorption.take_widget_click()
                    || self.pointer_gesture_absorption.take_popup_resize_click()
                    || self.resolve_resizable_flyout_handle(target).is_some()
                    || self.find_resizable_modal_handle(target).is_some()
                    || self
                        .pointer_gesture_absorption
                        .take_context_menu_slider_click()
                    || self.pointer_gesture_absorption.take_scrollbar_click()
                {
                    self.clear_last_pointer_down();
                    return DirtyFlags::NONE;
                }
                let down_matches = self.last_pointer_down_target.is_none_or(|down| {
                    down == target || self.last_pointer_down_path.contains(&target)
                });
                let rebuild_common_path = if down_matches {
                    None
                } else {
                    self.resolve_pointer_down_rebuild_common_path(target, position)
                };
                self.clear_last_pointer_down();
                if !down_matches && rebuild_common_path.is_none() {
                    self.pointer_gesture_absorption.suppress_double_click();
                    return DirtyFlags::NONE;
                }
                let effective_target = rebuild_common_path
                    .as_ref()
                    .and_then(|path| path.first().copied())
                    .unwrap_or(target);
                self.last_left_click_target = Some(effective_target);
                if let Some((tabs_key, sub_hit)) = self.resolve_tab_sub_hit(target) {
                    match sub_hit {
                        TabSubHit::Close(hit_target) => {
                            self.ctx.record_tab_close_request(tabs_key, hit_target);
                        }
                        TabSubHit::Add => {
                            self.ctx.record_tab_add_request(tabs_key);
                        }
                        TabSubHit::AddDropdown => {
                            let anchor = live_sub_widget_rect(
                                &self.sub_widget_rects,
                                self.layout_revision,
                                target,
                            )
                            .unwrap_or(Rect::ZERO);
                            self.ctx.record_tab_add_dropdown_request(tabs_key, anchor);
                        }
                        TabSubHit::TabListDropdown => {
                            let anchor = live_sub_widget_rect(
                                &self.sub_widget_rects,
                                self.layout_revision,
                                target,
                            )
                            .unwrap_or(Rect::ZERO);
                            self.ctx.record_tab_list_dropdown_request(tabs_key, anchor);
                        }
                        TabSubHit::ScrollLeft | TabSubHit::ScrollRight => {
                            let dir = if matches!(sub_hit, TabSubHit::ScrollLeft) {
                                -1.0_f32
                            } else {
                                1.0_f32
                            };
                            if let Some((_, widget)) = self.mounted_widgets.get(&tabs_key)
                                && let Some(tabs_desc) =
                                    widget.as_any().downcast_ref::<unbound_widgets::TabsDesc>()
                            {
                                let step = tabs_desc.scroll_step() * dir;
                                let mut store = self.ctx.widget_state.borrow_mut();
                                let st = store.entry::<unbound_widgets::TabsState>(tabs_key);
                                st.scroll_by(tabs_desc, step);
                                self.force_rebuild = true;
                            }
                        }
                        TabSubHit::Action(action_id) => {
                            let anchor = live_sub_widget_rect(
                                &self.sub_widget_rects,
                                self.layout_revision,
                                target,
                            )
                            .unwrap_or(Rect::ZERO);
                            self.ctx
                                .record_tab_action_request(tabs_key, action_id, anchor);
                        }
                        TabSubHit::Item { .. } => {}
                    }
                }
                if let Some((menu_owner_key, item_id)) =
                    self.resolve_context_menu_quick_action(target)
                {
                    self.pointer_gesture_absorption.suppress_double_click();
                    self.context_menu_submenu_paths.remove(&menu_owner_key);
                    self.context_menu_lazy_dispatched.remove(&menu_owner_key);
                    self.context_menu_hover_popovers.remove(&menu_owner_key);
                    self.context_menu_hover_sessions.remove(&menu_owner_key);
                    let did_close = self.overlays.close(
                        menu_owner_key,
                        &mut self.focus,
                        self.collector.focus_tree(),
                    );
                    if did_close {
                        self.sync_focus_context();
                        self.sync_overlay_context();
                    }
                    let mut flags = self.dispatch(AppEvent::ContextMenuQuickAction {
                        menu: menu_owner_key,
                        item_id,
                    });
                    if did_close {
                        self.force_rebuild = true;
                        flags = flags.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT).merge(
                            self.dispatch(AppEvent::OverlayDismissed {
                                node: menu_owner_key,
                            }),
                        );
                    }
                    return flags.merge(self.dispatch_bubbling("Click", target, |ancestor| {
                        AppEvent::Click {
                            node: ancestor,
                            pos: position,
                            count,
                        }
                    }));
                }
                if let Some((
                    menu_owner_key,
                    session_token,
                    item_path,
                    has_submenu,
                    keep_open,
                    needs_lazy_load,
                    item_id,
                )) = self.resolve_context_menu_item_path(target)
                {
                    self.pointer_gesture_absorption.suppress_double_click();
                    if item_path.len() == 1 {
                        let screenshot_origin =
                            self.active_context_menus.iter().rev().find_map(|m| {
                                if m.owner_key == menu_owner_key
                                    && m.screenshot_item_index == Some(item_path[0])
                                {
                                    Some(m.inspect_origin)
                                } else {
                                    None
                                }
                            });
                        if let Some(origin) = screenshot_origin {
                            let mut did_close = false;
                            if menu_owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY {
                                self.builtin_text_context_menu = None;
                            } else {
                                self.context_menu_submenu_paths.remove(&menu_owner_key);
                                self.context_menu_lazy_dispatched.remove(&menu_owner_key);
                                self.context_menu_hover_popovers.remove(&menu_owner_key);
                                self.context_menu_hover_sessions.remove(&menu_owner_key);
                                did_close = self.overlays.close(
                                    menu_owner_key,
                                    &mut self.focus,
                                    self.collector.focus_tree(),
                                );
                                if did_close {
                                    self.sync_focus_context();
                                    self.sync_overlay_context();
                                }
                            }
                            let _ = self.request_context_menu_screenshot_at(origin);
                            let mut flags = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                            if did_close {
                                flags = flags.merge(self.dispatch(AppEvent::OverlayDismissed {
                                    node: menu_owner_key,
                                }));
                            }
                            self.force_rebuild = true;
                            self.mark(flags);
                            return flags;
                        }
                        let inspect_origin = self.active_context_menus.iter().rev().find_map(|m| {
                            if m.owner_key == menu_owner_key
                                && m.inspect_item_index == Some(item_path[0])
                            {
                                Some(m.inspect_origin)
                            } else {
                                None
                            }
                        });
                        if let Some(origin) = inspect_origin {
                            let mut did_close = false;
                            if menu_owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY {
                                self.builtin_text_context_menu = None;
                            } else {
                                self.context_menu_submenu_paths.remove(&menu_owner_key);
                                self.context_menu_lazy_dispatched.remove(&menu_owner_key);
                                self.context_menu_hover_popovers.remove(&menu_owner_key);
                                self.context_menu_hover_sessions.remove(&menu_owner_key);
                                did_close = self.overlays.close(
                                    menu_owner_key,
                                    &mut self.focus,
                                    self.collector.focus_tree(),
                                );
                                if did_close {
                                    self.sync_focus_context();
                                    self.sync_overlay_context();
                                }
                            }
                            let _ = self.inspect_at(origin);
                            let mut flags = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                            if did_close {
                                flags = flags.merge(self.dispatch(AppEvent::OverlayDismissed {
                                    node: menu_owner_key,
                                }));
                            }
                            self.force_rebuild = true;
                            self.mark(flags);
                            return flags;
                        }
                    }
                    if menu_owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY && item_path.len() == 1 {
                        if let Some(menu) = self.builtin_text_context_menu.take() {
                            if let Some(id) = item_id.as_ref() {
                                self.activate_builtin_text_menu_item(&menu, id.as_str());
                            }
                            self.force_rebuild = true;
                            let dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                            self.mark(dirty);
                            return dirty;
                        }
                    }
                    if has_submenu {
                        self.context_menu_submenu_paths
                            .insert(menu_owner_key, item_path);
                        if let Some(popover) =
                            self.context_menu_hover_popovers.get_mut(&menu_owner_key)
                        {
                            popover.close();
                        }
                        for menu in &mut self.active_context_menus {
                            if menu.owner_key == menu_owner_key {
                                menu.footer_popover.close();
                            }
                        }
                        self.force_rebuild = true;
                        let mut dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                        if needs_lazy_load {
                            if let Some(lazy_id) = item_id {
                                dirty = dirty.merge(self.dispatch_lazy_submenu_opening(
                                    menu_owner_key,
                                    session_token,
                                    lazy_id,
                                ));
                            }
                        }
                        self.mark(dirty);
                        return dirty;
                    }
                    self.ctx
                        .record_context_menu_activated_path(menu_owner_key, item_path.clone());
                    let closed = if keep_open {
                        false
                    } else {
                        self.context_menu_submenu_paths.remove(&menu_owner_key);
                        self.context_menu_hover_popovers.remove(&menu_owner_key);
                        self.context_menu_hover_sessions.remove(&menu_owner_key);
                        let did_close = self.overlays.close(
                            menu_owner_key,
                            &mut self.focus,
                            self.collector.focus_tree(),
                        );
                        if did_close {
                            self.sync_focus_context();
                            self.sync_overlay_context();
                        }
                        did_close
                    };
                    let mut flags = self.dispatch(AppEvent::ContextMenuAction {
                        menu: menu_owner_key,
                        path: item_path,
                    });
                    if keep_open {
                        self.force_rebuild = true;
                        flags = flags.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                    } else if closed {
                        self.force_rebuild = true;
                        flags = flags.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT).merge(
                            self.dispatch(AppEvent::OverlayDismissed {
                                node: menu_owner_key,
                            }),
                        );
                    }
                    return flags.merge(self.dispatch_bubbling("Click", target, |ancestor| {
                        AppEvent::Click {
                            node: ancestor,
                            pos: position,
                            count,
                        }
                    }));
                }
                let from_pointer_down_rebuild = rebuild_common_path.is_some();
                let (mut dirty, stopped_at) = if let Some(ref common_path) = rebuild_common_path {
                    self.dispatch_bubbling_with_path(
                        "Click",
                        target,
                        common_path.clone(),
                        |ancestor| AppEvent::Click {
                            node: ancestor,
                            pos: position,
                            count,
                        },
                    )
                } else {
                    self.dispatch_bubbling_inner("Click", target, |ancestor| AppEvent::Click {
                        node: ancestor,
                        pos: position,
                        count,
                    })
                };
                self.last_click_consumed_target = stopped_at;
                if count == 1 {
                    let current_path =
                        rebuild_common_path.unwrap_or_else(|| self.ancestors_of(target));
                    let current_isolated =
                        self.isolated_double_click_control_owner(effective_target);
                    let mut synthesized_double_click = false;
                    if let Some(prev) = self.last_left_click_record.take() {
                        let cfg = unbound_input::PointerConfig::default();
                        let dt = self.time - prev.time;
                        let within_window =
                            dt.is_finite() && dt >= 0.0 && dt <= cfg.double_click_window;
                        let within_slop = (position - prev.position).length_squared()
                            <= cfg.double_click_slop * cfg.double_click_slop;
                        if (prev.target != effective_target
                            || prev.from_pointer_down_rebuild
                            || from_pointer_down_rebuild)
                            && within_window
                            && within_slop
                            && prev.isolated_control_owner.is_none()
                            && current_isolated.is_none()
                        {
                            let mut common_path: Vec<u64> = current_path
                                .iter()
                                .copied()
                                .filter(|node| prev.path.contains(node))
                                .collect();
                            if !common_path.is_empty() {
                                let suppressed = self
                                    .pointer_gesture_absorption
                                    .take_double_click_suppression();
                                if !suppressed
                                    && !self.is_scrollbar_target(effective_target)
                                    && !self.is_context_menu_target(effective_target)
                                    && !self.is_select_popup_target(effective_target)
                                    && !self.is_tree_toggle_target(effective_target)
                                {
                                    if let Some(stopper) = stopped_at
                                        && let Some(pos) =
                                            common_path.iter().position(|&node| node == stopper)
                                    {
                                        common_path.truncate(pos + 1);
                                    }
                                    dirty = dirty.merge(
                                        self.dispatch_bubbling_with_path(
                                            "DoubleClick",
                                            effective_target,
                                            common_path,
                                            |ancestor| AppEvent::DoubleClick {
                                                node: ancestor,
                                                pos: position,
                                            },
                                        )
                                        .0,
                                    );
                                    synthesized_double_click = true;
                                }
                            }
                        }
                    }
                    if !synthesized_double_click {
                        self.last_left_click_record = Some(LastLeftClickRecord {
                            target: effective_target,
                            isolated_control_owner: current_isolated,
                            path: current_path,
                            position,
                            time: self.time,
                            from_pointer_down_rebuild,
                        });
                    }
                } else {
                    self.last_left_click_record = None;
                }
                dirty
            }
            PointerEvent::DoubleClick { target, position } => {
                let suppressed = self
                    .pointer_gesture_absorption
                    .take_double_click_suppression();
                if let Some((overlay_key, _, spec, _, _)) =
                    self.resolve_resizable_flyout_handle(target)
                {
                    if !suppressed && spec.double_click_reset {
                        let _ = self.reset_popup_size(overlay_key, &spec);
                        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        self.mark(dirty);
                        return dirty;
                    }
                    return DirtyFlags::NONE;
                }
                if let Some((modal_idx, _)) = self.find_resizable_modal_handle(target) {
                    if !suppressed {
                        let modal = self.registered_resizable_modals[modal_idx].clone();
                        if modal.spec.double_click_reset {
                            let _ = self.reset_popup_size(modal.overlay_key, &modal.spec);
                            let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            self.mark(dirty);
                            return dirty;
                        }
                    }
                    return DirtyFlags::NONE;
                }
                if suppressed
                    || self.is_scrollbar_target(target)
                    || self.is_context_menu_target(target)
                    || self.is_select_popup_target(target)
                    || self.is_tree_toggle_target(target)
                {
                    return DirtyFlags::NONE;
                }
                let mut path = self.ancestors_of(target);
                if let Some(control_owner) = self.isolated_double_click_control_owner(target) {
                    if let Some(pos) = path.iter().position(|&node| node == control_owner) {
                        path.truncate(pos + 1);
                    } else {
                        path.truncate(1);
                    }
                }
                if let Some(stopper) = self
                    .last_click_consumed_target
                    .or(self.last_pointer_down_stopped_node)
                    && let Some(pos) = path.iter().position(|&node| node == stopper)
                {
                    path.truncate(pos + 1);
                }
                self.dispatch_bubbling_with_path("DoubleClick", target, path, |ancestor| {
                    AppEvent::DoubleClick {
                        node: ancestor,
                        pos: position,
                    }
                })
                .0
            }
            PointerEvent::CaptureLost { target } => {
                let flags = self.cleanup_internal_pointer_drags();
                flags.merge(self.dispatch(AppEvent::PointerCancel {
                    target: Some(target),
                }))
            }
        }
    }

    fn cleanup_internal_pointer_drags(&mut self) -> DirtyFlags {
        let absorbed_owner = self.pointer_gesture_absorption.active_widget_owner();
        self.pointer_gesture_absorption.reset();
        self.scrollbar_press_consumed = false;
        self.active_context_menu_slider_drag = None;
        self.last_pointer_down_stopped_node = None;
        self.last_click_consumed_target = None;
        self.last_left_click_record = None;
        self.clear_last_pointer_down();
        let _ = self.cancel_marquee_select();
        let _ = self.cancel_item_reorder();
        {
            let mut store = self.widget_state.borrow_mut();
            for area in &self.scroll_areas {
                if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(area.id) {
                    st.end_drag();
                }
            }
        }
        self.active_flyout_resize_drag = None;
        self.active_modal_resize_drag = false;
        self.popup_resize_drag_moved = false;
        let mut dirty = DirtyFlags::NONE;
        if self.popup_resize_session.cancel_drag().is_some() {
            self.app_cursor_override = None;
            self.force_rebuild = true;
            dirty = dirty.merge(DirtyFlags::ALL);
        }
        let split_key = self.active_split_drag.take();
        if let Some(key) = split_key
            && self.clear_split_widget_drag(key)
        {
            self.force_rebuild = true;
            dirty = dirty.merge(DirtyFlags::ALL);
        }
        if let Some(owner_key) = absorbed_owner
            && Some(owner_key) != split_key
            && self.clear_split_widget_drag(owner_key)
        {
            self.force_rebuild = true;
            dirty = dirty.merge(DirtyFlags::ALL);
        }
        dirty
    }

    pub(crate) fn is_wheel_boundary(&self, key: u64, id: NodeId) -> bool {
        let stop_wheel = self
            .world
            .get(id)
            .is_some_and(|data| data.desc.has(NodeFlags::STOP_WHEEL_BUBBLE));
        if stop_wheel {
            return true;
        }
        if self.overlays.is_non_blocking_overlay(key) {
            return false;
        }
        self.is_overlay_or_portal_root(key, id)
    }

    pub(crate) fn is_key_wheel_bubble_boundary(&self, key: u64) -> bool {
        if self.is_active_context_menu_boundary(key) || self.is_active_select_popup_boundary(key) {
            return true;
        }
        if self.overlays.stack().contains(key) && !self.overlays.is_non_blocking_overlay(key) {
            return true;
        }
        let id = self
            .node_keys
            .get(&key)
            .copied()
            .or_else(|| self.world.find_key(key));
        id.is_some_and(|nid| self.is_wheel_boundary(key, nid))
    }

    fn clear_last_pointer_down(&mut self) {
        self.last_pointer_down_target = None;
        self.last_pointer_down_path.clear();
        self.last_pointer_down_position = None;
        self.last_pointer_down_isolated_owner = None;
    }

    fn is_interactive_click_container(&self, key: u64) -> bool {
        if self.isolated_double_click_control_owner(key).is_some() {
            return false;
        }
        let Some(node_id) = self.world.find_key(key) else {
            return false;
        };
        let Some(node) = self.world.get(node_id) else {
            return false;
        };
        (node.desc.flags & NodeFlags::INTERACTIVE.bits()) != 0
    }

    fn resolve_pointer_down_rebuild_common_path(
        &self,
        target: u64,
        position: Vec2,
    ) -> Option<Vec<u64>> {
        let down_target = self.last_pointer_down_target?;
        if self.last_pointer_down_isolated_owner.is_some()
            || self.isolated_double_click_control_owner(target).is_some()
        {
            return None;
        }
        let down_pos = self.last_pointer_down_position?;
        let cfg = unbound_input::PointerConfig::default();
        let slop = cfg.double_click_slop.max(cfg.drag_slop);
        if (position - down_pos).length_squared() > slop * slop {
            return None;
        }
        let current_path = self.ancestors_of(target);
        let common_path: Vec<u64> = current_path
            .iter()
            .copied()
            .filter(|node| self.last_pointer_down_path.contains(node))
            .collect();
        if common_path.is_empty() {
            return None;
        }
        let down_replaced_or_covered = current_path.contains(&down_target)
            || self
                .widget_rect(down_target)
                .is_none_or(|rect| rect.contains_point(position));
        if !down_replaced_or_covered {
            return None;
        }
        if !common_path
            .iter()
            .any(|&node| self.is_interactive_click_container(node))
        {
            return None;
        }
        Some(common_path)
    }

    fn isolated_double_click_control_owner(&self, key: u64) -> Option<u64> {
        let owner = self.resolve_mounted_widget_key(key)?;
        let (_, widget) = self.mounted_widgets.get(&owner)?;
        let any = widget.as_any();
        let isolated = any.is::<unbound_widgets::CheckboxDesc>()
            || any.is::<unbound_widgets::SwitchDesc>()
            || any.is::<unbound_widgets::ButtonDesc>()
            || any.is::<unbound_widgets::ToggleButtonDesc>()
            || any.is::<unbound_widgets::ToggleSplitButtonDesc>()
            || any.is::<unbound_widgets::IconButtonDesc>()
            || any.is::<unbound_widgets::SliderDesc>()
            || any.is::<unbound_widgets::TextInputDesc>()
            || any.is::<unbound_widgets::SearchBoxDesc>()
            || any.is::<unbound_widgets::SelectDesc>()
            || any.is::<unbound_widgets::RadioDesc>()
            || any.is::<unbound_widgets::RadioGroupDesc>();
        isolated.then_some(owner)
    }

    pub(crate) fn ancestors_for_wheel(&self, start_key: u64) -> Vec<u64> {
        self.ancestors_with_boundary(start_key, true)
    }

    pub(crate) fn handle_path_picker_dropdown_click(&mut self, node: u64) -> bool {
        enum PathPickerDropdownAction {
            Confirm(usize),
            RemoveHistory(usize),
            FooterAction,
        }
        let matched = self.path_picker_descs.iter().find_map(|(&root_key, desc)| {
            let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
            let store = self.widget_state.borrow();
            let comp = store.get::<unbound_widgets::PathPickerCompletionState>(dropdown_key)?;
            if !comp.dropdown_open {
                return None;
            }
            let mode = comp.active_dropdown_mode(desc)?;
            if mode == unbound_widgets::PathPickerDropdownMode::History
                && node == unbound_widgets::input_dropdown_footer_action_node(dropdown_key)
            {
                return Some((
                    root_key,
                    desc.clone(),
                    PathPickerDropdownAction::FooterAction,
                ));
            }
            let item_count = match mode {
                unbound_widgets::PathPickerDropdownMode::Completion => {
                    desc.completion_suggestions.len()
                }
                unbound_widgets::PathPickerDropdownMode::History => comp.search.history.len(),
            };
            if mode == unbound_widgets::PathPickerDropdownMode::History
                && let Some(idx) = (0..item_count).find(|&idx| {
                    unbound_widgets::input_dropdown_row_remove_node(dropdown_key, idx) == node
                })
            {
                return Some((
                    root_key,
                    desc.clone(),
                    PathPickerDropdownAction::RemoveHistory(idx),
                ));
            }
            (0..item_count).find_map(|idx| {
                let row_key = unbound_widgets::input_dropdown_row_node(dropdown_key, idx);
                (row_key == node).then(|| {
                    (
                        root_key,
                        desc.clone(),
                        PathPickerDropdownAction::Confirm(idx),
                    )
                })
            })
        });
        let Some((root_key, desc, action)) = matched else {
            return false;
        };
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let input_key = unbound_widgets::PathPickerDesc::input_key(root_key);
        let handled = {
            let mut store = self.widget_state.borrow_mut();
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            match action {
                PathPickerDropdownAction::Confirm(idx) => comp.confirm_item_at(&desc, idx),
                PathPickerDropdownAction::RemoveHistory(idx) => comp.delete_history_at(&desc, idx),
                PathPickerDropdownAction::FooterAction => {
                    if comp.has_history_undo() {
                        comp.undo_history_delete(&desc)
                    } else {
                        comp.clear_history(&desc)
                    }
                }
            }
        };
        if handled {
            let _ = self.drain_path_picker_completion_events(root_key, input_key);
            self.force_rebuild = true;
        }
        handled
    }

    pub(crate) fn handle_select_option_click(
        &mut self,
        target_key: u64,
    ) -> SelectOptionClickOutcome {
        let mut hit = None;
        for popup in &self.active_select_popups {
            if let Some(pos) = popup.option_keys.iter().position(|k| *k == target_key) {
                hit = Some((popup.select_key, pos, popup.is_option_disabled(pos)));
                break;
            }
        }
        if let Some((select_key, idx, popup_disabled)) = hit {
            let desc_disabled = self
                .mounted_widgets
                .get(&select_key)
                .and_then(|(_, w)| w.as_any().downcast_ref::<unbound_widgets::SelectDesc>())
                .is_some_and(|desc| desc.option_disabled(idx));
            if popup_disabled || desc_disabled {
                return SelectOptionClickOutcome::BlockedDisabled;
            }
            let prev_idx = {
                let mut store = self.widget_state.borrow_mut();
                let st = store.entry::<unbound_widgets::SelectState>(select_key);
                let prev = st.selected;
                st.selected = Some(idx);
                st.highlighted = Some(idx);
                st.close();
                prev
            };
            self.pending_select_commits.insert(
                select_key,
                PendingSelectCommit {
                    prev_idx,
                    committed_idx: idx,
                },
            );
            self.sync_form_binding(select_key);
            let popup_key = select_popup_key(select_key);
            self.dismissed_select_popups.insert(popup_key);
            self.overlays.unregister_layer_overlay(popup_key);
            self.active_select_popups
                .retain(|p| p.select_key != select_key);
            let select_fid = FocusId::new(select_key);
            let tree = self.collector.focus_tree();
            let changed = if tree.is_focusable(select_fid) {
                self.focus.request_focus_in_tree(
                    tree,
                    select_fid,
                    FocusCause::Restoration {
                        inherit_visible: false,
                    },
                )
            } else {
                self.focus.request_focus(
                    select_fid,
                    FocusCause::Restoration {
                        inherit_visible: false,
                    },
                );
                None
            };
            self.sync_focus_context();
            if let Some(fc) = changed {
                let _ = self.emit_focus_changed(fc);
            }
            self.sync_overlay_context();
            self.mark(DirtyFlags::ALL);
            return SelectOptionClickOutcome::Committed;
        }
        SelectOptionClickOutcome::NotHandled
    }
}

#[cfg(test)]
#[inline]
pub(crate) const fn should_enter_fallback_route(consumed: bool, ime_preedit_active: bool) -> bool {
    !consumed && !ime_preedit_active
}

#[cfg(test)]
#[inline]
pub(crate) fn route_unconsumed_event<R>(consumed: bool, fallback: impl FnOnce() -> R) -> Option<R> {
    if consumed { None } else { Some(fallback()) }
}

#[cfg(test)]
mod tests {
    use super::{route_unconsumed_event, should_enter_fallback_route};

    #[test]
    fn consumed_event_does_not_enter_fallback_route() {
        let mut fallback_called = false;
        let res = route_unconsumed_event(true, || {
            fallback_called = true;
            42
        });
        assert_eq!(res, None);
        assert!(!fallback_called);
        assert!(!should_enter_fallback_route(true, false));
        assert!(!should_enter_fallback_route(true, true));
    }

    #[test]
    fn unconsumed_event_enters_fallback_route_only_outside_ime_preedit() {
        let mut fallback_called = false;
        let res = route_unconsumed_event(false, || {
            fallback_called = true;
            "handled"
        });
        assert_eq!(res, Some("handled"));
        assert!(fallback_called);
        assert!(should_enter_fallback_route(false, false));
        assert!(!should_enter_fallback_route(false, true));
    }
}
