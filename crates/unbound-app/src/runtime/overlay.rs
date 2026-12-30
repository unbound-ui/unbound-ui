use crate::ActiveAddressBarOverlay;
use crate::ActiveContextMenuSliderMeta;
use crate::ActiveSearchBoxOverlay;
use crate::AppEvent;
use crate::AppRuntime;
use crate::Application;
use crate::BUILTIN_TEXT_CONTEXT_MENU_KEY;
use crate::BuiltinTextContextMenu;
use crate::DirtyFlags;
use crate::MAX_BUBBLE_DEPTH;
use crate::PendingWidget;
use crate::TooltipTriggerSource;
use crate::ViewBuilder;
use crate::overlay_manager::OverlayManager;
use crate::panel_stack::PanelStackHostMenuActionCallback;
use crate::panel_stack::PanelStackRuntimeState;
use crate::performance::is_perf_monitor_key;
use crate::persistence::PersistedPanelStackState;
use crate::resizable_popup::ResizableSpec;
use crate::resizable_popup::ResizeHandle;
use crate::resizable_popup::ResolvedResizeBounds;
use crate::settings::select_popup_key;
use crate::text_copy_fallback;
use crate::ui_state_scope::UiStateScope;
use crate::window_content_overlay::WindowContentOverlayState;
use rustc_hash::FxHashSet;
use unbound_abi::NodeFlags;
use unbound_input::FocusId;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;
use unbound_world::NodeId;

impl<A: Application> AppRuntime<A> {
    #[must_use]
    pub fn has_active_overlay_motions(&self) -> bool {
        self.overlay_motion.has_active_animations()
    }

    #[must_use]
    pub fn active_managed_tooltip(&self) -> Option<u64> {
        self.managed_tooltip.visible_anchor()
    }

    pub(crate) fn resolve_tooltip_anchor(&self, raw_key: Option<u64>) -> Option<u64> {
        let key = raw_key?;
        if self.managed_tooltip.registered_anchors.contains_key(&key) {
            return Some(key);
        }
        let owner = self.hit_owners.get(&key).copied()?;
        self.managed_tooltip
            .registered_anchors
            .contains_key(&owner)
            .then_some(owner)
    }

    pub(crate) fn resolve_node_overlay_info(
        &self,
        node: u64,
    ) -> Option<(u64, unbound_widgets::overlay::OverlayKind, u16)> {
        let entries = self.overlays.stack().entries();
        entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.anchor_clipped)
            .filter(|(_, entry)| {
                entry.node == node || self.is_key_in_overlay_subtree(node, entry.node)
            })
            .map(|(idx, entry)| {
                (
                    entry.node,
                    entry.kind,
                    ViewBuilder::effective_overlay_z(entries, idx),
                )
            })
            .max_by_key(|(_, _, z)| *z)
    }

    pub(crate) fn is_node_in_toast_overlay(&self, node: u64) -> bool {
        self.resolve_node_overlay_info(node)
            .is_some_and(|(_, kind, _)| kind == unbound_widgets::overlay::OverlayKind::Toast)
    }

    pub(crate) fn is_occluded_by_higher_non_toast_overlay(
        &self,
        top_hit_overlay: Option<(u64, unbound_widgets::overlay::OverlayKind, u16)>,
        control_key: u64,
        own_overlay_keys: &[u64],
    ) -> bool {
        let Some((hit_overlay_node, hit_kind, hit_z)) = top_hit_overlay else {
            return false;
        };
        if !hit_kind.occludes_lower_dismiss_targets() {
            return false;
        }
        if own_overlay_keys.contains(&hit_overlay_node)
            || control_key == hit_overlay_node
            || self.is_key_in_overlay_subtree(control_key, hit_overlay_node)
        {
            return false;
        }
        let control_z = self
            .resolve_node_overlay_info(control_key)
            .map_or(0, |(_, _, z)| z);
        hit_z > control_z
    }

    pub(crate) fn find_active_context_menu_tooltip_anchor(
        &self,
        anchor: u64,
    ) -> Option<(u64, &str, Rect)> {
        for menu in self.active_context_menus.iter().rev() {
            for (idx, qa) in menu.quick_actions.iter().enumerate() {
                if qa.enabled
                    && unbound_widgets::menu_quick_action_node(menu.root_panel_key, idx) == anchor
                {
                    if let Some(text) = qa.tooltip.as_deref().filter(|t| !t.is_empty()) {
                        return Some((menu.owner_key, text, qa.rect));
                    }
                    return None;
                }
            }
            for level in menu.levels.iter().rev() {
                for (idx, meta) in level.items.iter().enumerate() {
                    if meta.selectable
                        && unbound_widgets::menu_item_node(level.panel_key, idx) == anchor
                    {
                        if let Some(text) = meta.tooltip.as_deref().filter(|t| !t.is_empty()) {
                            return Some((menu.owner_key, text, meta.rect));
                        }
                        return None;
                    }
                }
            }
        }
        None
    }

    pub(crate) fn find_active_select_popup_tooltip_anchor(
        &self,
        anchor: u64,
    ) -> Option<(u64, &str, Rect, u16)> {
        for popup in self.active_select_popups.iter().rev() {
            if let Some(idx) = popup.option_keys.iter().position(|&k| k == anchor) {
                if let Some(reason) = popup.option_disabled_reason(idx).filter(|t| !t.is_empty()) {
                    let rect = self
                        .mounted_widgets
                        .get(&anchor)
                        .map(|(r, _)| *r)
                        .or_else(|| self.widget_rect(anchor))
                        .unwrap_or(popup.bounds);
                    return Some((popup.popup_key, reason, rect, popup.popup_z));
                }
                return None;
            }
        }
        None
    }

    pub(crate) fn has_tooltip_blocking_overlay_for_anchor(&self, anchor: Option<u64>) -> bool {
        if anchor.is_some_and(|a| {
            self.performance.is_overlay_visible()
                && !self.performance.click_through
                && is_perf_monitor_key(a)
        }) {
            return false;
        }
        if !self.active_select_popups.is_empty() {
            let Some((popup_owner_key, _, _, _)) =
                anchor.and_then(|a| self.find_active_select_popup_tooltip_anchor(a))
            else {
                return true;
            };
            if !self.active_context_menus.is_empty() {
                return true;
            }
            let entries = self.overlays.stack().entries();
            if let Some(popup_idx) = entries.iter().position(|e| e.node == popup_owner_key) {
                return entries[popup_idx + 1..]
                    .iter()
                    .any(|e| e.kind.blocks_tooltips());
            }
            return entries.iter().any(|e| e.kind.blocks_tooltips());
        }
        if !self.active_context_menus.is_empty() {
            let Some((menu_owner_key, _, _)) =
                anchor.and_then(|a| self.find_active_context_menu_tooltip_anchor(a))
            else {
                return true;
            };
            let entries = self.overlays.stack().entries();
            let Some(menu_idx) = entries.iter().position(|e| e.node == menu_owner_key) else {
                return true;
            };
            return entries[menu_idx + 1..]
                .iter()
                .any(|e| e.kind.blocks_tooltips());
        }
        self.overlays
            .has_tooltip_blocking_overlay(anchor, |a, overlay_node| {
                self.is_key_in_overlay_subtree(a, overlay_node)
            })
    }

    pub(crate) fn has_tooltip_blocking_overlay(&self) -> bool {
        self.has_tooltip_blocking_overlay_for_anchor(self.managed_tooltip.active_anchor)
    }

    pub(crate) fn dismiss_managed_tooltip(&mut self, suppress_focus: bool) -> bool {
        let now_ms = self.now_ms();
        if suppress_focus && self.managed_tooltip.source == Some(TooltipTriggerSource::Keyboard) {
            self.managed_tooltip.suppressed_focus_anchor = self.managed_tooltip.active_anchor;
        }
        let changed = self.managed_tooltip.hide(&mut self.timers, now_ms);
        if changed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        changed
    }

    pub(crate) fn reconcile_managed_tooltip_after_view(&mut self) {
        let now_ms = self.now_ms();
        if !self.ctx.window_focused || self.has_tooltip_blocking_overlay() {
            let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            return;
        }
        if let Some(active) = self.managed_tooltip.active_anchor {
            if !self
                .managed_tooltip
                .registered_anchors
                .contains_key(&active)
            {
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
        }
    }

    pub(crate) fn is_node_in_non_blocking_overlay(&self, node: u64) -> bool {
        self.overlays.stack().entries().iter().any(|entry| {
            entry.kind.is_non_blocking()
                && (entry.node == node || self.is_key_in_overlay_subtree(node, entry.node))
        })
    }

    #[must_use]
    pub fn context_menu_open_submenu_path(&self, owner_key: u64) -> Option<&[usize]> {
        self.active_context_menus
            .iter()
            .rev()
            .find(|menu| menu.owner_key == owner_key)
            .map(|menu| menu.open_submenu_path.as_slice())
    }

    #[must_use]
    pub fn context_menu_level_rects(&self, owner_key: u64) -> Vec<Rect> {
        self.active_context_menus
            .iter()
            .rev()
            .find(|menu| menu.owner_key == owner_key)
            .map(|menu| menu.levels.iter().map(|lvl| lvl.rect).collect())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn has_active_context_menu(&self) -> bool {
        !self.active_context_menus.is_empty()
    }

    #[must_use]
    pub fn context_menu_desc(&self, owner_key: u64) -> Option<&unbound_widgets::MenuDesc> {
        self.active_context_menus
            .iter()
            .rev()
            .find(|menu| menu.owner_key == owner_key)
            .map(|menu| &menu.desc)
    }

    #[must_use]
    pub fn context_menu_hover_popover(
        &self,
        owner_key: u64,
    ) -> Option<unbound_widgets::NestedHoverPopoverState> {
        self.context_menu_hover_popovers.get(&owner_key).copied()
    }

    #[must_use]
    pub fn context_menu_hover_popover_count(&self) -> usize {
        self.context_menu_hover_popovers.len()
    }

    #[must_use]
    pub fn last_frame_overlay_audit(&self) -> &crate::testing::OverlayStackAudit {
        &self.last_overlay_audit
    }

    #[must_use]
    pub fn overlays(&self) -> &OverlayManager {
        &self.overlays
    }

    #[must_use]
    pub const fn flyout_subtree_relayout_count(&self) -> usize {
        self.flyout_subtree_relayout_count
    }

    pub fn overlays_mut(&mut self) -> &mut OverlayManager {
        &mut self.overlays
    }

    #[must_use]
    pub const fn window_content_overlay(&self) -> &WindowContentOverlayState {
        &self.window_content_overlay
    }

    pub fn open_overlay(&mut self, entry: unbound_widgets::overlay::OverlayEntry) -> u64 {
        let is_blocking = entry.kind.blocks_tooltips();
        let key = self.overlays.open(entry, &mut self.focus);
        if is_blocking {
            let _ = self.dismiss_managed_tooltip(false);
        }
        let _ = self.focus.reconcile(self.collector.focus_tree());
        self.sync_focus_context();
        self.sync_overlay_context();
        self.mark(DirtyFlags::PAINT);
        key
    }

    pub fn close_overlay(&mut self, node: u64) -> bool {
        let closed = self
            .overlays
            .close(node, &mut self.focus, self.collector.focus_tree());
        if closed {
            self.sync_focus_context();
            self.sync_overlay_context();
            self.mark(DirtyFlags::PAINT);
        }
        closed
    }

    pub(crate) fn is_node_descendant_of_overlay(&self, node_key: u64, overlay_key: u64) -> bool {
        if node_key == overlay_key {
            return true;
        }
        let owner_key = self.hit_owners.get(&node_key).copied();
        if owner_key == Some(overlay_key) {
            return true;
        }
        if self.overlays.stack().entries().iter().any(|entry| {
            entry.node == overlay_key
                && entry.focus_scope.is_some_and(|scope_id| {
                    self.collector
                        .focus_tree()
                        .is_within_scope(FocusId::new(node_key), scope_id)
                        || owner_key.is_some_and(|owner| {
                            self.collector
                                .focus_tree()
                                .is_within_scope(FocusId::new(owner), scope_id)
                        })
                })
        }) {
            return true;
        }
        if self.active_select_popups.iter().any(|popup| {
            select_popup_key(popup.select_key) == overlay_key
                && (popup.option_keys.contains(&node_key)
                    || owner_key.is_some_and(|owner| popup.option_keys.contains(&owner)))
        }) {
            return true;
        }
        let overlay_node_id = self
            .node_keys
            .get(&overlay_key)
            .copied()
            .or_else(|| self.world.find_key(overlay_key));
        let mut curr_id = self
            .node_keys
            .get(&node_key)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(node_key))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)));
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(id) = curr_id else {
                break;
            };
            if overlay_node_id == Some(id) {
                return true;
            }
            let Some(data) = self.world.get(id) else {
                break;
            };
            if data.desc.key == overlay_key
                || self.hit_owners.get(&data.desc.key).copied() == Some(overlay_key)
            {
                return true;
            }
            if data.parent == id {
                break;
            }
            curr_id = Some(data.parent);
        }
        false
    }

    pub(crate) fn find_resizable_modal_handle(&self, target: u64) -> Option<(usize, ResizeHandle)> {
        for (idx, modal) in self.registered_resizable_modals.iter().enumerate().rev() {
            for &(handle, handle_key) in &modal.handles {
                if handle_key == target {
                    return Some((idx, handle));
                }
            }
        }
        None
    }

    pub(crate) fn finalize_escape_dismissed_overlay(
        &mut self,
        node: u64,
        mut flags: DirtyFlags,
    ) -> DirtyFlags {
        if self.popup_resize_session.is_dragging_popup(node) {
            let _ = self.cancel_popup_resize();
            self.active_flyout_resize_drag = None;
            self.active_modal_resize_drag = false;
            self.popup_resize_drag_moved = false;
            self.pointer_gesture_absorption.clear_popup_resize();
        }
        self.context_menu_submenu_paths.remove(&node);
        self.context_menu_lazy_dispatched.remove(&node);
        self.context_menu_runtime_states.remove(&node);
        self.context_menu_hover_popovers.remove(&node);
        self.context_menu_hover_sessions.remove(&node);
        if self
            .active_context_menu_slider_drag
            .as_ref()
            .is_some_and(|drag| drag.menu_owner_key == node)
        {
            self.active_flyout_resize_drag = None;
            self.active_context_menu_slider_drag = None;
            self.pointer_gesture_absorption.clear_context_menu_slider();
            let _ = self.router.cancel();
        }
        self.registered_address_bar_overlays.remove(&node);
        if let Some(pos) = self
            .active_select_popups
            .iter()
            .position(|popup| select_popup_key(popup.select_key) == node)
        {
            let popup = self.active_select_popups.remove(pos);
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.entry::<unbound_widgets::SelectState>(popup.select_key);
                st.close();
            }
            self.dismissed_select_popups.insert(node);
            flags = flags.merge(DirtyFlags::ALL);
        }
        for bar in &mut self.active_address_bars {
            let bdd_key = unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(bar.bar_key);
            let dd_key = unbound_widgets::address_bar_dropdown_overlay_key(bar.bar_key);
            let dd_pop_key = unbound_widgets::input_dropdown_shortcut_popover_key(bar.bar_key);
            let bdd_pop_key = unbound_widgets::input_dropdown_shortcut_popover_key(bdd_key);
            if dd_pop_key == node || bdd_pop_key == node {
                bar.shortcut_popover.close();
                if let Some(state) = self.address_bar_hover_popovers.get_mut(&bar.bar_key) {
                    state.close();
                }
                if let Some(st) = self
                    .widget_state
                    .borrow_mut()
                    .get_mut::<unbound_widgets::AddressBarState>(bar.bar_key)
                {
                    if dd_pop_key == node {
                        st.dropdown_shortcut_popover.close();
                    } else {
                        st.breadcrumb_dropdown_shortcut_popover.close();
                    }
                }
                flags = flags.merge(DirtyFlags::ALL);
                break;
            }
            if dd_key == node || bdd_key == node {
                bar.shortcut_popover.close();
                self.address_bar_hover_popovers.remove(&bar.bar_key);
                if let Some(st) = self
                    .widget_state
                    .borrow_mut()
                    .get_mut::<unbound_widgets::AddressBarState>(bar.bar_key)
                {
                    if dd_key == node {
                        let _ = st.close_dropdown();
                    } else {
                        st.breadcrumb_dropdown_anchor = None;
                        st.breadcrumb_dropdown_shortcut_popover.close();
                    }
                }
                flags = flags.merge(DirtyFlags::ALL);
                break;
            }
        }
        for &root_key in &self.registered_path_pickers {
            if unbound_widgets::PathPickerDesc::dropdown_overlay_key(root_key) == node {
                let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
                if let Some(comp) =
                    self.widget_state
                        .borrow_mut()
                        .get_mut::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
                {
                    comp.dropdown_open = false;
                    comp.hovered_index = None;
                    comp.user_selected_suggestion = false;
                }
                flags = flags.merge(DirtyFlags::ALL);
                break;
            }
        }
        self.sync_focus_context();
        self.sync_overlay_context();
        flags = flags
            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            .merge(self.dispatch(AppEvent::OverlayDismissed { node }));
        if self.dismiss_managed_tooltip(true) {
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        flags
    }

    pub(crate) fn try_open_panel_stack_context_menu(&mut self, node: u64, pos: Vec2) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let return_focus = self.ctx.focused_raw();
        let mut store = self.widget_state.borrow_mut();
        for stack_key in active_keys {
            if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                && let Some(panel_id) = ps
                    .header_main_keys
                    .get(&node)
                    .or_else(|| ps.header_row_keys.get(&node))
                    .or_else(|| ps.hidden_header_body_keys.get(&node))
                    .cloned()
                    .or_else(|| {
                        if (node == stack_key || node == ps.scroll_key)
                            && ps.on_context_menu_items.is_some()
                        {
                            Some(String::new())
                        } else {
                            None
                        }
                    })
            {
                let menu_ctx = ps
                    .state
                    .menu_context(&panel_id, ps.allow_reorder, &ps.items);
                let host_items = ps
                    .on_context_menu_items
                    .as_ref()
                    .map(|hook| hook(&menu_ctx))
                    .unwrap_or_default();
                let composed = unbound_widgets::build_panel_stack_context_menu(
                    &menu_ctx, &ps.labels, host_items,
                );
                let footer =
                    unbound_widgets::build_panel_stack_context_menu_footer(&menu_ctx, &ps.labels);
                if ps
                    .context_menu
                    .open_with_footer(pos, node, return_focus, composed, Some(footer))
                    .is_some()
                {
                    ps.context_menu_target_panel = Some(panel_id);
                    self.force_rebuild = true;
                    return true;
                }
            }
        }
        false
    }

    pub fn refresh_panel_stack_context_menu(&mut self, stack_key: u64) -> bool {
        let refreshed = {
            let mut store = self.widget_state.borrow_mut();
            store
                .get_mut::<PanelStackRuntimeState>(stack_key)
                .is_some_and(Self::patch_open_panel_stack_context_menu)
        };
        if refreshed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        refreshed
    }

    fn patch_open_panel_stack_context_menu(ps: &mut PanelStackRuntimeState) -> bool {
        if !ps.context_menu.is_open() {
            return false;
        }
        let token = ps.context_menu.session_token();
        let target_panel_id = ps.context_menu_target_panel.clone().unwrap_or_default();
        let items = ps.items.clone();
        let next_ctx = ps
            .state
            .menu_context(&target_panel_id, ps.allow_reorder, &items);
        let host_items = ps
            .on_context_menu_items
            .as_ref()
            .map(|hook| hook(&next_ctx))
            .unwrap_or_default();
        let rebuilt =
            unbound_widgets::build_panel_stack_context_menu(&next_ctx, &ps.labels, host_items);
        ps.context_menu.patch_items(token, rebuilt)
    }

    pub(crate) fn try_handle_panel_stack_context_menu_action(
        &mut self,
        menu: u64,
        path: &[usize],
    ) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let policy = self.ctx.motion_policy;
        let mut anim_stack: Option<u64> = None;
        let mut host_callback: Option<(PanelStackHostMenuActionCallback, String, String)> = None;
        let mut absorbed_builtin = false;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut committed_sync: Option<(u64, UiStateScope, PersistedPanelStackState)> = None;
            for stack_key in active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                    && ps.context_menu_owner_key == menu
                    && ps.context_menu.is_open()
                {
                    let token = ps.context_menu.session_token();
                    let Some(interaction) = ps.context_menu.activate_by_path(path, token) else {
                        break;
                    };
                    let item_id = match interaction {
                        unbound_widgets::MenuInteraction::Activated { id, .. }
                        | unbound_widgets::MenuInteraction::Toggled { id, .. } => {
                            id.as_str().to_owned()
                        }
                        _ => break,
                    };
                    let target_panel_id = ps.context_menu_target_panel.clone().unwrap_or_default();
                    if let Some(builtin) =
                        unbound_widgets::PanelStackMenuAction::from_menu_id(&item_id)
                    {
                        let items = ps.items.clone();
                        let _ = ps
                            .state
                            .apply_menu_action(builtin, &target_panel_id, &items);
                        let anim_out = ps.state.tick_with_policy(0.0, policy, &items);
                        if anim_out.keep_animating {
                            anim_stack = Some(stack_key);
                        }
                        if let Some((scope, snap)) = ps.take_dirty_persisted() {
                            committed_sync = Some((stack_key, scope, snap));
                        }
                        if builtin == unbound_widgets::PanelStackMenuAction::ToggleExclusiveMode
                            && ps.context_menu.is_open()
                        {
                            let _ = Self::patch_open_panel_stack_context_menu(ps);
                        } else if !ps.context_menu.is_open() {
                            ps.context_menu_target_panel = None;
                        }
                        absorbed_builtin = true;
                        self.force_rebuild = true;
                    } else {
                        ps.pending_host_menu_action =
                            Some((target_panel_id.clone(), item_id.clone()));
                        if let Some(cb) = ps.on_context_menu_action.clone() {
                            host_callback = Some((cb, target_panel_id, item_id));
                        }
                        if !ps.context_menu.is_open() {
                            ps.context_menu_target_panel = None;
                        }
                        self.force_rebuild = true;
                    }
                    break;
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
        if let Some((cb, target_panel_id, item_id)) = host_callback {
            cb(&target_panel_id, &item_id);
        }
        absorbed_builtin
    }

    pub(crate) fn try_dismiss_panel_stack_context_menu(&mut self, node: u64) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let mut store = self.widget_state.borrow_mut();
        for stack_key in active_keys {
            if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                && ps.context_menu_owner_key == node
                && ps.context_menu.is_open()
            {
                let _ = ps
                    .context_menu
                    .dismiss(unbound_widgets::ContextMenuDismissReason::ClickOutside);
                ps.context_menu_target_panel = None;
                self.force_rebuild = true;
                return true;
            }
        }
        false
    }

    #[must_use]
    pub fn search_box_value(&self, key: u64) -> Option<String> {
        self.ctx.search_box_value(key)
    }

    pub fn set_search_box_value(&mut self, key: u64, text: impl Into<String>) {
        self.ctx.set_search_box_value(key, text);
    }

    pub(crate) fn finalize_declared_overlays(
        &mut self,
        declared_overlays: &FxHashSet<u64>,
        overlay_pending_ranges: &[(u64, NodeId, usize, usize)],
        workspace_pending_ranges: &[(usize, usize)],
    ) {
        self.tooltip_pending_indices.clear();
        self.pending_declarative_overlay_nodes.clear();
        let pruned_by_anchor = self.overlays.sync_declared_overlays(
            declared_overlays,
            &self.seen_keys,
            &self.hit_owners,
            &mut self.focus,
            self.collector.focus_tree(),
        );
        let cull_workspace = self.window_content_overlay.is_occluding_background()
            && !workspace_pending_ranges.is_empty();
        let single_tail_overlay_fast_path =
            !cull_workspace && overlay_pending_ranges.len() == 1 && {
                let (overlay_key, overlay_node, start, end) = overlay_pending_ranges[0];
                let clamped_end = end.min(self.pending.len());
                clamped_end == self.pending.len()
                    && self
                        .overlays
                        .stack()
                        .entries()
                        .iter()
                        .find(|e| e.node == overlay_key)
                        .is_some_and(|entry| {
                            if entry.kind == unbound_widgets::overlay::OverlayKind::Tooltip {
                                for idx in start..clamped_end {
                                    self.tooltip_pending_indices.insert(idx);
                                }
                            }
                            self.pending_declarative_overlay_nodes
                                .push((overlay_key, overlay_node));
                            true
                        })
            };
        if (!overlay_pending_ranges.is_empty() && !single_tail_overlay_fast_path) || cull_workspace
        {
            let mut is_overlay_idx = vec![false; self.pending.len()];
            for &(_, _, start, end) in overlay_pending_ranges {
                let end = end.min(self.pending.len());
                for flag in is_overlay_idx.iter_mut().take(end).skip(start) {
                    *flag = true;
                }
            }
            let mut is_culled_workspace_idx = vec![false; self.pending.len()];
            if cull_workspace {
                for &(start, end) in workspace_pending_ranges {
                    let end = end.min(self.pending.len());
                    for flag in is_culled_workspace_idx.iter_mut().take(end).skip(start) {
                        *flag = true;
                    }
                }
                self.window_content_overlay
                    .record_workspace_culled_post_build();
            }
            let old_pending = core::mem::take(&mut self.pending);
            let mut base_pending = Vec::with_capacity(old_pending.len());
            let mut slots: Vec<Option<PendingWidget>> = old_pending.into_iter().map(Some).collect();
            for (idx, flag) in is_overlay_idx.iter().enumerate() {
                if is_culled_workspace_idx[idx] {
                    if let Some(culled) = slots[idx].take() {
                        if culled.key != 0 {
                            self.seen_keys.remove(&culled.key);
                            self.node_keys.remove(&culled.key);
                        }
                        if self.world.get(culled.node).is_some() {
                            self.world.remove(culled.node);
                        }
                    }
                    continue;
                }
                if !*flag {
                    if let Some(item) = slots[idx].take() {
                        base_pending.push(item);
                    }
                }
            }
            let mut owner: Vec<Option<usize>> = vec![None; slots.len()];
            let mut range_order: Vec<usize> = (0..overlay_pending_ranges.len()).collect();
            range_order.sort_by_key(|&ri| {
                let (_, _, s, e) = overlay_pending_ranges[ri];
                (
                    core::cmp::Reverse(e.saturating_sub(s)),
                    core::cmp::Reverse(ri),
                )
            });
            for ri in range_order {
                let (_, _, start, end) = overlay_pending_ranges[ri];
                let end = end.min(owner.len());
                for slot_owner in owner.iter_mut().take(end).skip(start) {
                    *slot_owner = Some(ri);
                }
            }
            let mut surviving: Vec<(usize, usize, usize, usize, bool)> = Vec::new();
            for (ri, &(overlay_key, overlay_node, start, end)) in
                overlay_pending_ranges.iter().enumerate()
            {
                if let Some(order) = self
                    .overlays
                    .stack()
                    .entries()
                    .iter()
                    .position(|e| e.node == overlay_key)
                {
                    let is_tooltip =
                        self.overlays.stack().entries().get(order).is_some_and(|e| {
                            e.kind == unbound_widgets::overlay::OverlayKind::Tooltip
                        });
                    surviving.push((order, ri, start, end.min(slots.len()), is_tooltip));
                    self.pending_declarative_overlay_nodes
                        .push((overlay_key, overlay_node));
                } else {
                    self.seen_keys.remove(&overlay_key);
                    self.node_keys.remove(&overlay_key);
                    if self.world.get(overlay_node).is_some() {
                        self.world.remove(overlay_node);
                    }
                }
            }
            surviving.sort_by_key(|&(order, _, _, _, _)| order);
            for (_, ri, start, end, is_tooltip) in surviving {
                for idx in start..end {
                    if owner[idx] != Some(ri) {
                        continue;
                    }
                    if let Some(item) = slots[idx].take() {
                        if is_tooltip {
                            self.tooltip_pending_indices.insert(base_pending.len());
                        }
                        base_pending.push(item);
                    }
                }
            }
            self.pending = base_pending;
        }
        let mut dismissed_nodes = self.overlays.take_group_dismissed();
        for node in pruned_by_anchor {
            if !dismissed_nodes.contains(&node) {
                dismissed_nodes.push(node);
            }
        }
        if !dismissed_nodes.is_empty() {
            for node in dismissed_nodes {
                let _ = self.dispatch(AppEvent::OverlayDismissed { node });
            }
            self.mark(DirtyFlags::PAINT);
        }
    }

    #[inline(never)]
    pub(crate) fn track_address_bar_overlay(
        address_bar_hover_popovers: &mut rustc_hash::FxHashMap<
            u64,
            unbound_widgets::NestedHoverPopoverState,
        >,
        active_address_bars: &mut Vec<ActiveAddressBarOverlay>,
        viewport: Vec2,
        bar_key: u64,
        desc: &unbound_widgets::AddressBarDesc,
        layout: &unbound_widgets::AddressBarLayout,
        effective_state: &mut unbound_widgets::AddressBarState,
    ) -> [Option<(u64, unbound_widgets::overlay::OverlayLayerKind)>; 2] {
        let mut active_overlays = [None, None];
        let mut tracked_dropdown_rect = Rect::ZERO;
        let mut tracked_shortcut_popover = unbound_widgets::NestedHoverPopoverState::default();
        if let Some(dd) = layout.compute_dropdown_layout(
            desc,
            effective_state.editing,
            effective_state.dropdown_open,
        ) {
            tracked_dropdown_rect = dd.popup_rect;
            active_overlays[0] = Some((
                unbound_widgets::address_bar_dropdown_overlay_key(bar_key),
                unbound_widgets::overlay::OverlayLayerKind::Popup,
            ));
            if let Some(footer) = desc
                .dropdown_footer
                .as_ref()
                .filter(|f| f.is_active() && !f.shortcuts.is_empty())
            {
                let footer_h = unbound_widgets::INPUT_DROPDOWN_FOOTER_HEIGHT;
                let divider_y = (dd.popup_rect.max().y
                    - footer_h
                    - unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
                    .max(dd.popup_rect.origin.y);
                let footer_rect = Rect::new(
                    dd.popup_rect.origin.x,
                    divider_y + unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
                    dd.popup_rect.width(),
                    footer_h,
                );
                let btn = unbound_widgets::INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
                let kb_rect = Rect::new(
                    (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
                    footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
                    btn,
                    btn,
                );
                let vp = desc
                    .viewport
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, viewport.x, viewport.y));
                let pop_rect = unbound_widgets::compute_shortcut_popover_rect(kb_rect, footer, vp);
                let mut hover_state = address_bar_hover_popovers
                    .get(&bar_key)
                    .copied()
                    .unwrap_or(effective_state.dropdown_shortcut_popover);
                hover_state.set_geometry(kb_rect, pop_rect);
                effective_state.dropdown_footer_keyboard_rect = kb_rect;
                effective_state.dropdown_shortcut_popover = hover_state;
                address_bar_hover_popovers.insert(bar_key, hover_state);
                tracked_shortcut_popover = hover_state;
                if effective_state.dropdown_shortcut_popover.open {
                    active_overlays[1] = Some((
                        unbound_widgets::input_dropdown_shortcut_popover_key(bar_key),
                        unbound_widgets::overlay::OverlayLayerKind::Transient,
                    ));
                }
            } else {
                effective_state.dropdown_footer_keyboard_rect = Rect::ZERO;
                effective_state.dropdown_shortcut_popover.close();
                address_bar_hover_popovers.remove(&bar_key);
            }
        } else if let Some(bdd) =
            layout.compute_breadcrumb_dropdown_layout_for_state(desc, effective_state)
        {
            tracked_dropdown_rect = bdd.popup_rect;
            let bdd_overlay_key =
                unbound_widgets::address_bar_breadcrumb_dropdown_overlay_key(bar_key);
            active_overlays[0] = Some((
                bdd_overlay_key,
                unbound_widgets::overlay::OverlayLayerKind::Popup,
            ));
            if let Some(footer) = desc
                .breadcrumb_dropdown_footer
                .as_ref()
                .filter(|f| f.is_active() && !f.shortcuts.is_empty())
            {
                let footer_h = unbound_widgets::INPUT_DROPDOWN_FOOTER_HEIGHT;
                let divider_y = (bdd.popup_rect.max().y
                    - footer_h
                    - unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
                    .max(bdd.popup_rect.origin.y);
                let footer_rect = bdd.footer_rect.unwrap_or_else(|| {
                    Rect::new(
                        bdd.popup_rect.origin.x,
                        divider_y + unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
                        bdd.popup_rect.width(),
                        footer_h,
                    )
                });
                let btn = unbound_widgets::INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
                let kb_rect = Rect::new(
                    (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
                    footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
                    btn,
                    btn,
                );
                let vp = desc
                    .viewport
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, viewport.x, viewport.y));
                let pop_rect = unbound_widgets::compute_shortcut_popover_rect(kb_rect, footer, vp);
                let mut hover_state = address_bar_hover_popovers
                    .get(&bar_key)
                    .copied()
                    .unwrap_or(effective_state.breadcrumb_dropdown_shortcut_popover);
                hover_state.set_geometry(kb_rect, pop_rect);
                effective_state.breadcrumb_dropdown_footer_keyboard_rect = kb_rect;
                effective_state.breadcrumb_dropdown_shortcut_popover = hover_state;
                address_bar_hover_popovers.insert(bar_key, hover_state);
                tracked_shortcut_popover = hover_state;
                if effective_state.breadcrumb_dropdown_shortcut_popover.open {
                    active_overlays[1] = Some((
                        unbound_widgets::input_dropdown_shortcut_popover_key(bdd_overlay_key),
                        unbound_widgets::overlay::OverlayLayerKind::Transient,
                    ));
                }
            } else {
                effective_state.breadcrumb_dropdown_footer_keyboard_rect = Rect::ZERO;
                effective_state.breadcrumb_dropdown_shortcut_popover.close();
                address_bar_hover_popovers.remove(&bar_key);
            }
        } else {
            address_bar_hover_popovers.remove(&bar_key);
        }
        active_address_bars.push(ActiveAddressBarOverlay {
            bar_key,
            bar_rect: desc.rect,
            active: effective_state.editing
                || effective_state.search_focused
                || effective_state.dropdown_open
                || effective_state.is_breadcrumb_dropdown_open(),
            dropdown_rect: tracked_dropdown_rect,
            shortcut_popover: tracked_shortcut_popover,
        });
        active_overlays
    }

    #[inline(never)]
    pub(crate) fn emit_address_bar_chrome_shaped(
        bar_key: u64,
        desc: &unbound_widgets::AddressBarDesc,
        effective_state: &unbound_widgets::AddressBarState,
        control: ControlState,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        unbound_widgets::emit_address_bar_chrome_with_shaper(
            bar_key,
            desc,
            effective_state,
            control,
            |text, origin, size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(origin.x, origin.y, 1024.0, (size * 1.4).max(16.0)),
                    size,
                    400,
                    unbound_widgets::AlignX::Left,
                    unbound_widgets::AlignY::Top,
                )
            },
        )
    }

    #[inline(never)]
    pub fn track_search_box_overlay(
        &mut self,
        box_key: u64,
        desc: &unbound_widgets::SearchBoxDesc,
        state: &mut unbound_widgets::SearchBoxState,
    ) {
        if desc.mode != unbound_widgets::SearchBoxMode::DropdownSuggest
            || !state.open
            || desc.disabled
        {
            state.dropdown_footer_keyboard_rect = Rect::ZERO;
            state.dropdown_shortcut_popover.close();
            self.search_box_hover_popovers.remove(&box_key);
            self.active_search_boxes
                .retain(|item| item.box_key != box_key);
            return;
        }
        let viewport = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let resolved = state.resolve_items(desc);
        let row_h = desc.row_height.max(1.0);
        let footer_h =
            unbound_widgets::compute_input_dropdown_footer_height(desc.dropdown_footer.as_ref());
        let total_content_height = resolved.len() as f32 * row_h;
        let single_row_popup_h = row_h + unbound_widgets::SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h;
        let natural_popup_height =
            (total_content_height + unbound_widgets::SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h)
                .max(single_row_popup_h);
        let min_popup_height =
            (row_h * 3.0 + unbound_widgets::SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h)
                .min(natural_popup_height);
        let popup_width = desc.rect.width().max(desc.min_popup_width);
        let popup_rect: Rect = unbound_widgets::place_adaptive_popup(
            desc.rect,
            Vec2::new(popup_width, natural_popup_height),
            Vec2::new(popup_width, min_popup_height),
            viewport,
            unbound_widgets::Placement::BottomStart,
            unbound_widgets::TOOLTIP_VIEWPORT_MARGIN,
        )
        .rect;

        if let Some(footer) = desc.dropdown_footer.as_ref().filter(|f| f.is_active()) {
            if !footer.shortcuts.is_empty() {
                let fh = unbound_widgets::INPUT_DROPDOWN_FOOTER_HEIGHT;
                let divider_y = (popup_rect.max().y
                    - fh
                    - unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT)
                    .max(popup_rect.origin.y);
                let footer_rect = Rect::new(
                    popup_rect.origin.x,
                    divider_y + unbound_widgets::INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
                    popup_rect.width(),
                    fh,
                );
                let btn = unbound_widgets::INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE;
                let kb_rect = Rect::new(
                    (footer_rect.max().x - btn - 6.0).max(footer_rect.origin.x + 4.0),
                    footer_rect.origin.y + (footer_rect.height() - btn) * 0.5,
                    btn,
                    btn,
                );
                let pop_rect =
                    unbound_widgets::compute_shortcut_popover_rect(kb_rect, footer, viewport);
                let mut hover_state = self
                    .search_box_hover_popovers
                    .get(&box_key)
                    .copied()
                    .unwrap_or(state.dropdown_shortcut_popover);
                hover_state.set_geometry(kb_rect, pop_rect);
                state.dropdown_footer_keyboard_rect = kb_rect;
                state.dropdown_shortcut_popover = hover_state;
                self.search_box_hover_popovers.insert(box_key, hover_state);
            } else {
                state.dropdown_footer_keyboard_rect = Rect::ZERO;
                state.dropdown_shortcut_popover.close();
                self.search_box_hover_popovers.remove(&box_key);
            }
        } else {
            state.dropdown_footer_keyboard_rect = Rect::ZERO;
            state.dropdown_shortcut_popover.close();
            self.search_box_hover_popovers.remove(&box_key);
        }

        let tracked = ActiveSearchBoxOverlay {
            box_key,
            box_rect: desc.rect,
            dropdown_rect: popup_rect,
            shortcut_popover: state.dropdown_shortcut_popover,
        };
        if let Some(existing) = self
            .active_search_boxes
            .iter_mut()
            .find(|item| item.box_key == box_key)
        {
            *existing = tracked;
        } else {
            self.active_search_boxes.push(tracked);
        }
    }

    #[must_use]
    pub fn search_box_hover_popover(
        &self,
        box_key: u64,
    ) -> Option<unbound_widgets::NestedHoverPopoverState> {
        self.search_box_hover_popovers.get(&box_key).copied()
    }

    pub(crate) fn resolve_resizable_flyout_handle(
        &self,
        node_key: u64,
    ) -> Option<(u64, ResizeHandle, ResizableSpec, Rect, ResolvedResizeBounds)> {
        for entry in self.active_resizable_flyouts.iter().rev() {
            if let Some(handle) = ResizeHandle::decode_handle_node_key(entry.overlay_key, node_key)
                && (entry.handle_mask & handle.bit()) != 0
            {
                return Some((
                    entry.overlay_key,
                    handle,
                    entry.spec.clone(),
                    entry.rect,
                    entry.bounds,
                ));
            }
        }
        None
    }

    pub(crate) fn try_drag_active_flyout_resize(&mut self, position: Vec2) -> Option<DirtyFlags> {
        let drag = self.active_flyout_resize_drag.as_mut()?;
        if let Some(active) = self.popup_resize_session.active()
            && (position - active.start_pointer).length_squared() > 1e-4
        {
            drag.moved = true;
        }
        let _ = self.update_popup_resize_preview(position);
        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        self.mark(dirty);
        Some(dirty)
    }

    pub(crate) fn try_drag_active_modal_resize(&mut self, position: Vec2) -> Option<DirtyFlags> {
        if !self.active_modal_resize_drag || !self.popup_resize_session.is_dragging() {
            return None;
        }
        if let Some(active) = self.popup_resize_session.active()
            && (position - active.start_pointer).length_squared() > 1e-4
        {
            self.popup_resize_drag_moved = true;
        }
        let _ = self.update_popup_resize_preview(position);
        let dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        self.mark(dirty);
        Some(dirty)
    }

    pub(crate) fn is_active_context_menu_boundary(&self, key: u64) -> bool {
        self.active_context_menus.iter().any(|menu| {
            menu.owner_key == key
                || menu.levels.iter().any(|level| level.panel_key == key)
                || (menu.has_footer_popover
                    && (key == unbound_widgets::menu_footer_keyboard_node(menu.root_panel_key)
                        || key
                            == unbound_widgets::menu_footer_shortcut_popover_key(
                                menu.root_panel_key,
                            )))
        })
    }

    pub(crate) fn is_active_select_popup_boundary(&self, key: u64) -> bool {
        self.dismissed_select_popups.contains(&key)
            || self
                .active_select_popups
                .iter()
                .any(|popup| select_popup_key(popup.select_key) == key)
    }

    pub(crate) fn is_context_menu_target(&self, target: u64) -> bool {
        self.resolve_context_menu_item_path(target).is_some()
            || self.resolve_context_menu_quick_action(target).is_some()
            || self.is_active_context_menu_boundary(target)
    }

    pub(crate) fn is_select_popup_target(&self, target: u64) -> bool {
        self.is_active_select_popup_boundary(target)
            || self
                .active_select_popups
                .iter()
                .any(|popup| popup.option_keys.contains(&target))
    }

    pub(crate) fn is_overlay_or_portal_root(&self, key: u64, id: NodeId) -> bool {
        if self.overlays.stack().contains(key)
            || self.is_active_context_menu_boundary(key)
            || self.is_active_select_popup_boundary(key)
        {
            return true;
        }
        self.world
            .get(id)
            .is_some_and(|data| data.desc.has(NodeFlags::PORTAL_ROOT))
    }

    pub fn dismiss_transient_overlays(&mut self, restore_focus: bool) -> Vec<u64> {
        let closed = self.overlays.dismiss_all_light_dismiss(
            &mut self.focus,
            self.collector.focus_tree(),
            restore_focus,
        );
        if closed.is_empty() {
            return closed;
        }
        if restore_focus {
            self.sync_focus_context();
        }
        self.sync_overlay_context();
        let _ = self.dismiss_managed_tooltip(false);
        if let Some(tip_key) = self.active_context_menu_tooltip_overlay.take() {
            let _ = self
                .overlays
                .close(tip_key, &mut self.focus, self.collector.focus_tree());
            self.overlays.clear_dismissed(tip_key);
        }
        for &node in &closed {
            self.context_menu_submenu_paths.remove(&node);
            self.context_menu_hover_popovers.remove(&node);
            self.context_menu_hover_sessions.remove(&node);
            if self
                .active_context_menu_slider_drag
                .as_ref()
                .is_some_and(|drag| drag.menu_owner_key == node)
            {
                self.active_context_menu_slider_drag = None;
                self.pointer_gesture_absorption.clear_context_menu_slider();
            }
            let _ = self.dispatch(AppEvent::OverlayDismissed { node });
        }
        self.force_rebuild = true;
        self.mark(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
        closed
    }

    pub(crate) fn resolve_context_menu_quick_action(
        &self,
        target: u64,
    ) -> Option<(u64, unbound_widgets::MenuItemId)> {
        for menu in self.active_context_menus.iter().rev() {
            for (idx, qa) in menu.quick_actions.iter().enumerate() {
                if qa.enabled
                    && target == unbound_widgets::menu_quick_action_node(menu.root_panel_key, idx)
                {
                    return Some((menu.owner_key, qa.id.clone()));
                }
            }
        }
        None
    }

    #[expect(clippy::type_complexity)]
    pub(crate) fn resolve_context_menu_item_path(
        &self,
        target: u64,
    ) -> Option<(
        u64,
        unbound_widgets::SessionToken,
        Vec<usize>,
        bool,
        bool,
        bool,
        Option<unbound_widgets::MenuItemId>,
    )> {
        for menu in self.active_context_menus.iter().rev() {
            for level in menu.levels.iter().rev() {
                for (idx, meta) in level.items.iter().enumerate() {
                    if meta.selectable
                        && target == unbound_widgets::menu_item_node(level.panel_key, idx)
                    {
                        let mut full_path = level.path.clone();
                        full_path.push(idx);
                        return Some((
                            menu.owner_key,
                            menu.session_token,
                            full_path,
                            meta.has_submenu,
                            meta.keep_open,
                            meta.needs_lazy_load,
                            meta.id.clone(),
                        ));
                    }
                }
            }
        }
        None
    }

    pub(crate) fn update_context_menu_hover(&mut self, hovered: Option<u64>) -> DirtyFlags {
        let Some(target) = hovered else {
            return DirtyFlags::NONE;
        };
        if let Some((owner_key, _)) = self.resolve_context_menu_quick_action(target) {
            if self.context_menu_submenu_paths.remove(&owner_key).is_some() {
                let _ = self.dismiss_managed_tooltip(false);
                self.managed_tooltip.last_hidden_ms = None;
                self.force_rebuild = true;
                let dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                self.mark(dirty);
                return dirty;
            }
            return DirtyFlags::NONE;
        }
        let Some((
            owner_key,
            session_token,
            full_path,
            has_submenu,
            _keep_open,
            needs_lazy_load,
            item_id,
        )) = self.resolve_context_menu_item_path(target)
        else {
            return DirtyFlags::NONE;
        };
        let next_path = if has_submenu {
            full_path
        } else {
            let mut parent_path = full_path;
            parent_path.pop();
            parent_path
        };
        let changed = match self.context_menu_submenu_paths.get(&owner_key) {
            Some(prev) => prev != &next_path,
            None => !next_path.is_empty(),
        };
        let mut dirty = DirtyFlags::NONE;
        if changed {
            if next_path.is_empty() {
                self.context_menu_submenu_paths.remove(&owner_key);
            } else {
                self.context_menu_submenu_paths.insert(owner_key, next_path);
                if let Some(popover) = self.context_menu_hover_popovers.get_mut(&owner_key) {
                    popover.close();
                }
                for menu in &mut self.active_context_menus {
                    if menu.owner_key == owner_key {
                        menu.footer_popover.close();
                    }
                }
            }
            let _ = self.dismiss_managed_tooltip(false);
            self.managed_tooltip.last_hidden_ms = None;
            self.force_rebuild = true;
            dirty = dirty.merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
        }
        if needs_lazy_load {
            if let Some(lazy_id) = item_id {
                let lazy_dirty =
                    self.dispatch_lazy_submenu_opening(owner_key, session_token, lazy_id);
                if lazy_dirty != DirtyFlags::NONE {
                    self.force_rebuild = true;
                    dirty = dirty.merge(lazy_dirty);
                }
            }
        }
        if dirty != DirtyFlags::NONE {
            self.mark(dirty);
        }
        dirty
    }

    pub(crate) fn resolve_context_menu_slider(
        &self,
        target: u64,
    ) -> Option<(u64, Vec<usize>, ActiveContextMenuSliderMeta)> {
        for menu in self.active_context_menus.iter().rev() {
            for level in menu.levels.iter().rev() {
                for (idx, meta) in level.items.iter().enumerate() {
                    if meta.selectable
                        && target == unbound_widgets::menu_item_node(level.panel_key, idx)
                    {
                        if let Some(slider) = meta.slider.as_ref() {
                            let mut full_path = level.path.clone();
                            full_path.push(idx);
                            return Some((menu.owner_key, full_path, slider.clone()));
                        }
                    }
                }
            }
        }
        None
    }

    pub(crate) fn update_active_context_menu_slider_value(
        &mut self,
        menu_owner_key: u64,
        path: &[usize],
        value: f32,
    ) {
        let Some((&item_idx, parent_path)) = path.split_last() else {
            return;
        };
        for menu in self.active_context_menus.iter_mut().rev() {
            if menu.owner_key != menu_owner_key {
                continue;
            }
            for level in &mut menu.levels {
                if level.path.as_slice() == parent_path {
                    if let Some(meta) = level.items.get_mut(item_idx) {
                        if let Some(slider) = meta.slider.as_mut() {
                            slider.spec.value = value;
                        }
                    }
                    return;
                }
            }
        }
    }

    pub(crate) fn try_drag_active_context_menu_slider(
        &mut self,
        position: Vec2,
    ) -> Option<DirtyFlags> {
        let drag = self.active_context_menu_slider_drag.as_mut()?;
        let next_value = drag.spec.value_from_track_x(drag.track_rect, position.x);
        if (next_value - drag.last_value).abs() <= f32::EPSILON {
            return Some(DirtyFlags::NONE);
        }
        drag.last_value = next_value;
        let menu = drag.menu_owner_key;
        let path = drag.path.clone();
        self.update_active_context_menu_slider_value(menu, &path, next_value);
        self.force_rebuild = true;
        let dirty = self
            .dispatch(AppEvent::ContextMenuSliderChanged {
                menu,
                path,
                value: next_value,
                committed: false,
            })
            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
        self.mark(dirty);
        Some(dirty)
    }

    #[must_use]
    pub fn builtin_text_context_menu_item_rect(&self, index: usize) -> Option<Rect> {
        self.active_context_menus
            .iter()
            .rev()
            .find(|menu| menu.owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY)
            .and_then(|menu| menu.levels.first())
            .and_then(|lvl| lvl.items.get(index))
            .map(|item| item.rect)
    }

    #[must_use]
    pub fn builtin_text_context_menu_item_rect_by_id(&self, item_id: &str) -> Option<Rect> {
        self.active_context_menus
            .iter()
            .rev()
            .find(|menu| menu.owner_key == BUILTIN_TEXT_CONTEXT_MENU_KEY)
            .and_then(|menu| menu.levels.first())
            .and_then(|lvl| {
                lvl.items
                    .iter()
                    .find(|item| item.id.as_ref().is_some_and(|id| id.as_str() == item_id))
            })
            .map(|item| item.rect)
    }

    #[inline]
    const fn has_context_menu_system_items(&self) -> bool {
        self.context_menu_screenshot_policy
            .injects_context_menu_item(self.devtools_policy)
            || self.devtools_policy.injects_context_menu_item()
    }

    pub(crate) fn try_open_builtin_text_context_menu(&mut self, node: u64, anchor: Vec2) -> bool {
        let owner_key = self.resolve_mounted_widget_key(node);
        let allow_fallback = self.effective_text_context_menu_fallback(node, anchor);
        let in_passthrough = self.is_pointer_in_input_passthrough(Some(node), anchor);
        let copy_blocked = owner_key.is_some_and(|key| self.is_widget_copy_blocked(key))
            || self.is_widget_copy_blocked(node);
        if !copy_blocked {
            if self.is_explicit_editable_input_widget(owner_key, node) {
                self.builtin_text_context_menu = Some(BuiltinTextContextMenu {
                    target_key: owner_key.unwrap_or(node),
                    anchor,
                    mode: text_copy_fallback::BuiltinTextContextMenuMode::Editable,
                    copy_payload: None,
                });
                self.force_rebuild = true;
                return true;
            }
            if let Some(key) = owner_key
                && self
                    .selectable_widget_info(key)
                    .is_some_and(|(text, _)| !text.is_empty())
            {
                self.builtin_text_context_menu = Some(BuiltinTextContextMenu {
                    target_key: key,
                    anchor,
                    mode: text_copy_fallback::BuiltinTextContextMenuMode::Selectable,
                    copy_payload: None,
                });
                self.force_rebuild = true;
                return true;
            }
            if allow_fallback {
                if let Some(arena_text) = self.last_frame_text_arena.hit_test(anchor)
                    && !arena_text.is_empty()
                {
                    self.builtin_text_context_menu = Some(BuiltinTextContextMenu {
                        target_key: owner_key.unwrap_or(node),
                        anchor,
                        mode: text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly,
                        copy_payload: Some(arena_text.to_owned()),
                    });
                    self.force_rebuild = true;
                    return true;
                }
                let search_key = owner_key.unwrap_or(node);
                if let Some((target_key, text)) =
                    text_copy_fallback::resolve_a11y_copy_text(self.semantics(), search_key, anchor)
                {
                    if !self.is_widget_copy_blocked(target_key) && !text.is_empty() {
                        self.builtin_text_context_menu = Some(BuiltinTextContextMenu {
                            target_key,
                            anchor,
                            mode: text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly,
                            copy_payload: Some(text),
                        });
                        self.force_rebuild = true;
                        return true;
                    }
                }
            }
        }
        if self.host_capabilities.devtools
            && !in_passthrough
            && self.has_context_menu_system_items()
        {
            self.builtin_text_context_menu = Some(BuiltinTextContextMenu {
                target_key: owner_key.unwrap_or(node),
                anchor,
                mode: text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly,
                copy_payload: None,
            });
            self.force_rebuild = true;
            return true;
        }
        false
    }

    fn is_world_node_in_active_overlay(&self, start_key: u64, start_id: NodeId) -> bool {
        if self.is_active_portal_boundary(start_key, start_id) {
            return true;
        }
        let mut curr_id = start_id;
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(data) = self.world.get(curr_id) else {
                break;
            };
            let parent_id = data.parent;
            if parent_id == curr_id {
                break;
            }
            let Some(parent_data) = self.world.get(parent_id) else {
                break;
            };
            if self.is_active_portal_boundary(parent_data.desc.key, parent_id) {
                return true;
            }
            curr_id = parent_id;
        }
        false
    }

    pub(crate) fn sync_overlay_context(&mut self) {
        let _ = self.sync_modal_stack_press_guard();
        let mut nodes = core::mem::take(&mut *self.ctx.overlay_nodes.borrow_mut());
        nodes.clear();
        let mut rects = core::mem::take(&mut *self.ctx.overlay_rects.borrow_mut());
        rects.clear();

        let push_rect = |rects: &mut Vec<Rect>, rect: Rect| {
            if rect.width() > 0.0 && rect.height() > 0.0 {
                rects.push(rect);
            }
        };

        for entry in self.overlays.stack().visible_entries() {
            nodes.insert(entry.node);
            push_rect(&mut rects, entry.bounds);
        }

        for (&key, &id) in &self.node_keys {
            if self.is_active_portal_boundary(key, id) {
                nodes.insert(key);
                if let Some(data) = self.world.get(id) {
                    push_rect(&mut rects, data.world_rect);
                }
            } else if self.is_world_node_in_active_overlay(key, id) {
                nodes.insert(key);
            }
        }

        for menu in &self.active_context_menus {
            if self.overlays.is_dismissed(menu.owner_key) {
                continue;
            }
            nodes.insert(menu.owner_key);
            for level in &menu.levels {
                nodes.insert(level.panel_key);
                push_rect(&mut rects, level.rect);
                for idx in 0..level.items.len() {
                    nodes.insert(unbound_widgets::menu_item_node(level.panel_key, idx));
                }
            }
        }

        for popup in &self.active_select_popups {
            nodes.insert(select_popup_key(popup.select_key));
            for &opt_key in &popup.option_keys {
                nodes.insert(opt_key);
            }
            push_rect(&mut rects, popup.bounds);
        }

        for (&sub_key, &owner_key) in &self.hit_owners {
            if nodes.contains(&owner_key) {
                nodes.insert(sub_key);
            }
        }

        if !nodes.is_empty() {
            let host_offset = self.devtools_content_viewport().origin;
            let has_offset = host_offset.x.abs() > 0.01 || host_offset.y.abs() > 0.01;
            for region in self.router.regions() {
                if region.layer.is_above_flow()
                    && !region.layer.is_debug()
                    && nodes.contains(&region.node)
                {
                    let bounds = if has_offset {
                        region
                            .bounds
                            .translate(Vec2::new(-host_offset.x, -host_offset.y))
                    } else {
                        region.bounds
                    };
                    push_rect(&mut rects, bounds);
                }
            }
        }

        *self.ctx.overlay_nodes.borrow_mut() = nodes;
        *self.ctx.overlay_rects.borrow_mut() = rects;
        self.ctx.hover_preview_suppressed = self.overlays.should_suppress_hover_preview()
            || self
                .active_context_menus
                .iter()
                .any(|menu| !self.overlays.is_dismissed(menu.owner_key));
    }
}
