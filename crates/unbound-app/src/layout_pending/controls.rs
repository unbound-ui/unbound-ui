//! 标准控件族与声明式 `UiWidget` 的延迟发射逻辑。

use super::EmitCtx;
use super::apply_z_base;
use crate::AppRuntime;
use crate::Application;
use crate::CaretBlinkController;
use crate::CaretBlinkSnapshot;
use crate::ErasedUiWidget;
use crate::PendingWidget;
use crate::WORKSPACE_CONTENT_OVERLAY_NODE_KEY;
use crate::WidgetSpec;
use crate::WidgetStateStore;
use crate::layout_transition::{LayoutTransitionRuntime, OverlayFlipOptions, OverlayFlipWave};
use crate::push_resolved_widget_output;
use crate::resolve_widget_icon;
use std::sync::Arc;
use unbound_abi::PORTAL_Z_BASE;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_widgets::ControlState;
use unbound_widgets::UiWidget;

impl<A: Application> AppRuntime<A> {
    /// 识别声明式 [`UiWidget`] 中的聚焦/编辑态文本输入控件并上报至运行时光标闪烁控制器。
    fn report_ui_widget_caret_blink(
        caret_blink: &mut CaretBlinkController,
        node_key: u64,
        widget: &dyn ErasedUiWidget,
        control: ControlState,
        store: &WidgetStateStore,
        window_focused: bool,
        now_ms: u64,
    ) -> bool {
        if let Some(ti_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::TextInputDesc>()
        {
            if control.focused {
                let edit = store
                    .get::<unbound_widgets::TextEditState>(node_key)
                    .cloned()
                    .unwrap_or_default();
                return caret_blink.report_active(
                    CaretBlinkSnapshot {
                        target: node_key,
                        cursor: edit.cursor(),
                        selection_is_some: edit.selection().is_some(),
                        text_len: edit.text().len(),
                        preedit_is_some: edit.preedit().is_some(),
                        editable: !ti_desc.disabled && !ti_desc.read_only && !control.disabled,
                    },
                    window_focused,
                    now_ms,
                );
            }
        } else if let Some(sb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::SearchBoxDesc>()
        {
            if control.focused {
                let sb_state = store
                    .get::<unbound_widgets::SearchBoxState>(node_key)
                    .cloned()
                    .unwrap_or_default();
                return caret_blink.report_active(
                    CaretBlinkSnapshot {
                        target: node_key,
                        cursor: sb_state.edit.cursor(),
                        selection_is_some: sb_state.edit.selection().is_some(),
                        text_len: sb_state.edit.text().len(),
                        preedit_is_some: sb_state.edit.preedit().is_some(),
                        editable: !sb_desc.disabled && !control.disabled,
                    },
                    window_focused,
                    now_ms,
                );
            }
        } else if widget
            .as_any()
            .downcast_ref::<unbound_widgets::AddressBarDesc>()
            .is_some()
        {
            if let Some(bar_state) = store.get::<unbound_widgets::AddressBarState>(node_key) {
                if bar_state.editing {
                    return caret_blink.report_active(
                        CaretBlinkSnapshot {
                            target: node_key,
                            cursor: bar_state.edit_core.cursor(),
                            selection_is_some: bar_state.edit_core.selection().is_some(),
                            text_len: bar_state.edit_core.text().len(),
                            preedit_is_some: bar_state.edit_core.preedit().is_some(),
                            editable: !control.disabled,
                        },
                        window_focused,
                        now_ms,
                    );
                }
                if bar_state.search_focused {
                    return caret_blink.report_active(
                        CaretBlinkSnapshot {
                            target: node_key ^ 0x4142_5352_4348,
                            cursor: bar_state.search_core.cursor(),
                            selection_is_some: bar_state.search_core.selection().is_some(),
                            text_len: bar_state.search_core.text().len(),
                            preedit_is_some: bar_state.search_core.preedit().is_some(),
                            editable: !control.disabled,
                        },
                        window_focused,
                        now_ms,
                    );
                }
            }
        } else if let Some(ed_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::CodeEditorDesc>()
        {
            if control.focused {
                let ed_state = store.get::<unbound_widgets::CodeEditorState>(node_key);
                let cursor_key = ed_state.map_or(0, |s| {
                    s.cursor_line
                        .wrapping_mul(100_000)
                        .wrapping_add(s.cursor_col)
                });
                let text_len = ed_state.map_or(0, |s| s.source.len());
                let selection_is_some = ed_state.map_or(
                    ed_desc.selection_range.is_some() || ed_desc.selection.is_some(),
                    |s| s.selection.is_some(),
                );
                let preedit_is_some =
                    ed_state.map_or(ed_desc.ime_preedit.is_some(), |s| s.ime_preedit.is_some());
                let read_only =
                    ed_state.map_or(ed_desc.read_only, |s| s.read_only || ed_desc.read_only);
                return caret_blink.report_active(
                    CaretBlinkSnapshot {
                        target: node_key,
                        cursor: cursor_key,
                        selection_is_some,
                        text_len,
                        preedit_is_some,
                        editable: !read_only && !control.disabled,
                    },
                    window_focused,
                    now_ms,
                );
            }
        }
        true
    }

    /// 发射声明式 [`UiWidget`] 控件（含标签页、地址栏与按钮外部纹理图标解析）。
    #[inline(never)]
    pub(super) fn emit_ui_widget(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::UiWidget(widget) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let scrolled_rect = rect.translate(self.collector.active_offset());
        self.mounted_widgets
            .insert(entry.key, (scrolled_rect, Arc::clone(widget)));
        let is_active_tick = {
            let mut store_mut = self.widget_state.borrow_mut();
            widget.ensure_state_erased(entry.key, &mut store_mut);
            let active = widget
                .tick_erased(entry.key, 0.0, self.ctx.motion_policy, &mut store_mut)
                .keep_animating;
            if active {
                self.active_tick_widgets.push(entry.key);
            }
            active
        };
        if let Some(controlled) = widget
            .as_any()
            .downcast_ref::<crate::ControlledAddressBarWidget>()
        {
            self.emit_address_bar(entry, ctx, &controlled.desc, &controlled.external_state);
            return;
        }
        if let Some(tabs_desc) = widget.as_any().downcast_ref::<unbound_widgets::TabsDesc>() {
            let mut resolved = tabs_desc.clone();
            resolved.rect = rect;
            let mut store_mut = self.widget_state.borrow_mut();
            if let Some(tabs_state) = store_mut.get_mut::<unbound_widgets::TabsState>(entry.key) {
                tabs_state.set_motion_policy(self.ctx.motion_policy);
                tabs_state.sync(&resolved);
                if tabs_state.is_animating() {
                    let mut anims = self.active_content_animations.borrow_mut();
                    anims.tabs.push(entry.key);
                    anims.has_continuous = true;
                }
            }
        } else if let Some(nav_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::NavigationViewDesc>()
        {
            let mut resolved = nav_desc.clone();
            resolved.rect = rect;
            let mut store_mut = self.widget_state.borrow_mut();
            crate::sync_navigation_view_reorder_on_mount(entry.key, &resolved, &mut store_mut);
            if let Some(nav_state) =
                store_mut.get_mut::<unbound_widgets::NavigationViewState>(entry.key)
            {
                nav_state.set_motion_policy(self.ctx.motion_policy, &resolved);
                if nav_state.is_animating() {
                    let mut anims = self.active_content_animations.borrow_mut();
                    anims.nav_views.push((entry.key, resolved));
                    anims.has_continuous = true;
                }
            }
        }
        if let Some(tv_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::TerminalViewDesc>()
        {
            let mut store_mut = self.widget_state.borrow_mut();
            let scroll_key = unbound_widgets::TerminalViewState::scroll_key(entry.key);
            let runtime_scroll_y = store_mut
                .get::<unbound_widgets::ScrollState>(scroll_key)
                .map_or(0.0, |st| f64::from(st.offset().y));
            let mut resolved = tv_desc.clone();
            resolved.rect = rect;
            let viewport_h = f64::from(resolved.viewport_rect().height());
            let pin_target = if let Some(tv_state) =
                store_mut.get_mut::<unbound_widgets::TerminalViewState>(entry.key)
            {
                tv_state.sync_scroll_from_runtime(&resolved, viewport_h, runtime_scroll_y)
            } else {
                None
            };
            if let Some(target_y) = pin_target {
                let scroll_state = store_mut.use_state::<unbound_widgets::ScrollState>(scroll_key);
                scroll_state.set_offset_unclamped(unbound_math::Vec2::new(0.0, target_y as f32));
            }
        }
        let now_ms = self.now_ms();
        let window_focused = self.ctx.window_focused;
        let store = self.widget_state.borrow();
        let caret_blink_visible = Self::report_ui_widget_caret_blink(
            &mut self.caret_blink,
            entry.key,
            widget.as_ref(),
            state,
            &store,
            window_focused,
            now_ms,
        );
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible,
        };
        let raw_output = if let Some(tabs_desc) =
            widget.as_any().downcast_ref::<unbound_widgets::TabsDesc>()
        {
            let mut resolved = tabs_desc.clone();
            resolved.rect = rect;
            for it in &mut resolved.items {
                it.widget_icon =
                    resolve_widget_icon(&self.asset_hub, core::mem::take(&mut it.widget_icon));
            }
            for action in resolved
                .leading_actions
                .iter_mut()
                .chain(resolved.trailing_actions.iter_mut())
            {
                if let unbound_widgets::TabStripAction::IconButton { icon, .. } = action {
                    *icon = resolve_widget_icon(&self.asset_hub, core::mem::take(icon));
                }
            }
            let tabs_state = store
                .get::<unbound_widgets::TabsState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let logical_focused_key = self.ctx.focused_raw();
            let visual_focused_key =
                logical_focused_key.filter(|&k| self.ctx.focus_visual(k).show_focus_ring);
            let hovered_key = self.ctx.hovered;
            let pressed_key = self.ctx.pressed;
            let resolve_sub = |sub_key: u64| -> ControlState {
                let sub_phase = if pressed_key == Some(sub_key) {
                    unbound_widgets::PointerPhase::Pressed
                } else if hovered_key == Some(sub_key) {
                    unbound_widgets::PointerPhase::Hovered
                } else {
                    unbound_widgets::PointerPhase::Idle
                };
                ControlState {
                    phase: sub_phase,
                    focused: logical_focused_key == Some(sub_key),
                    focus_visible: visual_focused_key == Some(sub_key),
                    disabled: state.disabled,
                    selected: false,
                }
            };
            let tabs_out = unbound_widgets::emit_tabs_with_action_control_states(
                entry.key,
                &resolved,
                &tabs_state,
                &mut text_ctx,
                |idx| {
                    let item_key = unbound_widgets::tab_item_node(entry.key, idx);
                    let close_key = unbound_widgets::tab_close_node(entry.key, idx);
                    let mut ctrl = resolve_sub(item_key);
                    // 指针悬停或按下所属关闭按钮时，当前标签卡片维持悬停底板，
                    // 绝不影响其他标签页或关闭按钮的独立状态。
                    if ctrl.phase == unbound_widgets::PointerPhase::Idle
                        && (hovered_key == Some(close_key) || pressed_key == Some(close_key))
                    {
                        ctrl.phase = unbound_widgets::PointerPhase::Hovered;
                    }
                    ctrl
                },
                |idx| resolve_sub(unbound_widgets::tab_close_node(entry.key, idx)),
                resolve_sub,
            );
            let active_offset = self.collector.active_offset();
            for sub_hit in &tabs_out.sub_hits {
                self.sub_widget_rects.insert(
                    sub_hit.node,
                    (
                        sub_hit.bounds.translate(active_offset),
                        self.layout_revision,
                    ),
                );
            }
            tabs_out
        } else if let Some(addr_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::AddressBarDesc>()
        {
            if addr_desc
                .segments
                .iter()
                .any(|seg| seg.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .breadcrumb_dropdown_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .history_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
                || addr_desc
                    .completion_items
                    .iter()
                    .any(|it| it.widget_icon.external_texture_slot().is_some())
            {
                let mut resolved = addr_desc.clone();
                for seg in &mut resolved.segments {
                    seg.widget_icon =
                        resolve_widget_icon(&self.asset_hub, core::mem::take(&mut seg.widget_icon));
                }
                for item in &mut resolved.breadcrumb_dropdown_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                for item in &mut resolved.history_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                for item in &mut resolved.completion_items {
                    item.widget_icon = resolve_widget_icon(
                        &self.asset_hub,
                        core::mem::take(&mut item.widget_icon),
                    );
                }
                resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            } else {
                widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            }
        } else if let Some(btn_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::ButtonDesc>()
        {
            if btn_desc.widget_icon.external_texture_slot().is_some() {
                let mut resolved = btn_desc.clone();
                resolved.widget_icon = resolve_widget_icon(
                    &self.asset_hub,
                    core::mem::take(&mut resolved.widget_icon),
                );
                resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            } else {
                widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
            }
        } else if let Some(tsb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::ToggleSplitButtonDesc>()
        {
            let mut resolved = tsb_desc.clone();
            if resolved
                .widget_icon
                .as_ref()
                .and_then(unbound_widgets::WidgetIcon::external_texture_slot)
                .is_some()
            {
                if let Some(icon) = resolved.widget_icon.take() {
                    resolved.widget_icon = Some(resolve_widget_icon(&self.asset_hub, icon));
                }
            }
            let tsb_state = store
                .get::<unbound_widgets::ToggleSplitButtonState>(entry.key)
                .copied()
                .unwrap_or_else(|| unbound_widgets::UiWidget::initial_state(&resolved));
            let logical_focused_key = self.ctx.focused_raw();
            let visual_focused_key =
                logical_focused_key.filter(|&k| self.ctx.focus_visual(k).show_focus_ring);
            let hovered_key = self.ctx.hovered;
            let pressed_key = self.ctx.pressed;
            let main_key = unbound_widgets::toggle_split_main_node(entry.key);
            let dropdown_key = unbound_widgets::toggle_split_dropdown_node(entry.key);
            let disabled = state.disabled || resolved.disabled;
            let resolve_part = |part_key: u64, root_focus: bool| -> ControlState {
                let phase = if disabled {
                    unbound_widgets::PointerPhase::Idle
                } else if pressed_key == Some(part_key) {
                    unbound_widgets::PointerPhase::Pressed
                } else if hovered_key == Some(part_key) {
                    unbound_widgets::PointerPhase::Hovered
                } else {
                    unbound_widgets::PointerPhase::Idle
                };
                let part_focused = logical_focused_key == Some(part_key)
                    || (root_focus && logical_focused_key == Some(entry.key));
                let part_focus_visible = visual_focused_key == Some(part_key)
                    || (root_focus && visual_focused_key == Some(entry.key));
                ControlState {
                    phase,
                    focused: part_focused,
                    focus_visible: part_focus_visible,
                    disabled,
                    selected: tsb_state.checked,
                }
            };
            let tsb_out = resolved.render_laid_out_with_part_states(
                entry.key,
                rect,
                resolve_part(main_key, true),
                resolve_part(dropdown_key, false),
                &tsb_state,
                &mut text_ctx,
            );
            let active_offset = self.collector.active_offset();
            for sub_hit in &tsb_out.sub_hits {
                self.sub_widget_rects.insert(
                    sub_hit.node,
                    (
                        sub_hit.bounds.translate(active_offset),
                        self.layout_revision,
                    ),
                );
            }
            tsb_out
        } else if let Some(combo_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::ComboboxDesc>()
        {
            let mut resolved = combo_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else if let Some(select_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::SelectDesc>()
        {
            let mut resolved = select_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else if let Some(cascader_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::CascaderDesc>()
        {
            let mut resolved = cascader_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else if let Some(sb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::SearchBoxDesc>()
        {
            let mut resolved = sb_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else if let Some(ac_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::AutoCompleteDesc>()
        {
            let mut resolved = ac_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else if let Some(rsb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::RichSuggestBoxDesc>()
        {
            let mut resolved = rsb_desc.clone();
            if resolved.viewport.is_none() && self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0
            {
                resolved.viewport = Some(unbound_math::Rect::new(
                    0.0,
                    0.0,
                    self.ctx.viewport.x,
                    self.ctx.viewport.y,
                ));
            }
            resolved.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        } else {
            widget.emit_laid_out_erased(entry.key, rect, state, &store, &mut text_ctx)
        };
        let fallback_viewport = if self.ctx.viewport.x > 0.0 && self.ctx.viewport.y > 0.0 {
            unbound_math::Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y)
        } else {
            unbound_math::Rect::new(0.0, 0.0, rect.max().x.max(1280.0), rect.max().y.max(800.0))
        };
        let overlay_dropdown_flip: Option<(
            u64,
            Option<unbound_widgets::layout_transition::OverlayLayoutTransitionSnapshot>,
        )> = if let Some(combo_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::ComboboxDesc>()
        {
            let mut resolved = combo_desc.clone();
            resolved.rect = rect;
            let vp = resolved.viewport.unwrap_or(fallback_viewport);
            let cb_state = store
                .get::<unbound_widgets::ComboboxState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, &cb_state, vp))
                .flatten();
            Some((
                unbound_widgets::combobox::combobox_overlay_key(entry.key),
                snap,
            ))
        } else if let Some(select_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::SelectDesc>()
        {
            let mut resolved = select_desc.clone();
            resolved.rect = rect;
            let vp = resolved.viewport.unwrap_or(fallback_viewport);
            let sel_state = store
                .get::<unbound_widgets::SelectState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, &sel_state, vp))
                .flatten();
            Some((unbound_widgets::select::select_overlay_key(entry.key), snap))
        } else if let Some(cascader_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::CascaderDesc>()
        {
            let mut resolved = cascader_desc.clone();
            resolved.rect = rect;
            let vp = resolved.viewport.unwrap_or(fallback_viewport);
            let cas_state = store
                .get::<unbound_widgets::cascader::CascaderState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, &cas_state, vp))
                .flatten();
            Some((
                unbound_widgets::cascader::cascader_overlay_key(entry.key),
                snap,
            ))
        } else if let Some(sb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::SearchBoxDesc>()
        {
            let mut resolved = sb_desc.clone();
            resolved.rect = rect;
            let vp = resolved.viewport.unwrap_or(fallback_viewport);
            let sb_state = store
                .get::<unbound_widgets::SearchBoxState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, &sb_state, vp))
                .flatten();
            Some((
                unbound_widgets::search_box::search_box_overlay_key(entry.key),
                snap,
            ))
        } else if let Some(ac_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::AutoCompleteDesc>()
        {
            let mut resolved = ac_desc.clone();
            resolved.rect = rect;
            let ac_state = store
                .get::<unbound_widgets::AutoCompleteState>(entry.key)
                .cloned()
                .unwrap_or_default();
            resolved.open = resolved.open || ac_state.open;
            resolved.suggestions = ac_state
                .filter(&ac_desc.suggestions)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let vp = resolved.viewport.or(Some(fallback_viewport));
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, vp))
                .flatten();
            Some((
                unbound_widgets::autocomplete::autocomplete_overlay_key(entry.key),
                snap,
            ))
        } else if let Some(rsb_desc) = widget
            .as_any()
            .downcast_ref::<unbound_widgets::RichSuggestBoxDesc>()
        {
            let mut resolved = rsb_desc.clone();
            resolved.rect = rect;
            let vp = resolved.viewport.unwrap_or(fallback_viewport);
            let rsb_state = store
                .get::<unbound_widgets::SearchBoxState>(entry.key)
                .cloned()
                .unwrap_or_default();
            let snap = (!state.disabled)
                .then(|| resolved.overlay_layout_transition_snapshot(entry.key, &rsb_state, vp))
                .flatten();
            Some((
                unbound_widgets::rich_suggest_box::rich_suggest_box_overlay_key(entry.key),
                snap,
            ))
        } else {
            None
        };
        let is_task_hud = widget
            .as_any()
            .downcast_ref::<unbound_widgets::TaskHudDesc>()
            .is_some();
        let mut output = apply_z_base(raw_output, entry.z_base);
        if entry.key == WORKSPACE_CONTENT_OVERLAY_NODE_KEY
            && i32::from(entry.z_base) >= PORTAL_Z_BASE
        {
            // `WorkspaceContentOverlayScrim` 自带 L3 绝对深度（660）；挂载于 Portal 级
            // `window_content_overlay`（`z_base >= PORTAL_Z_BASE`）内时，若再与 `z_base`
            // 相加会跃升至 `1680` 并反向盖死同层 `InteractiveHit` 容器（`z_base + 80..=480`）。
            // 此处将其锚定在 `z_base + 1`（紧贴覆盖层底层遮罩之上、严守所有子交互容器之下）。
            let scrim_z = entry.z_base.saturating_add(1);
            for prim in &mut output.primitives {
                let op = prim.opacity();
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(scrim_z, op);
            }
            if let Some(hit) = output.hit.as_mut() {
                hit.z = u32::from(scrim_z);
            }
            for sub_hit in &mut output.sub_hits {
                sub_hit.z = u32::from(scrim_z);
            }
        }
        let mut ov_flip_opts = None;
        let lt_snapshot = if let Some((ov_key, ov_snap_opt)) = overlay_dropdown_flip.as_ref() {
            if let Some(ov_snap) = ov_snap_opt {
                let opts = OverlayFlipOptions::new()
                    .with_dataset_epoch(ov_snap.dataset_epoch)
                    .with_suppressed(ov_snap.suppressed)
                    .with_clip_rect(ov_snap.clip_rect);
                self.layout_transitions.reconcile_overlay_widget_snapshot(
                    *ov_key,
                    &ov_snap.snapshot,
                    opts,
                    self.ctx.viewport,
                    self.ctx.motion_policy,
                );
                ov_flip_opts = Some(opts);
            } else {
                // 浮层收起或禁用时立即清理旧基线，避免下次打开继承陈旧快照。
                self.layout_transitions.clear_scope(*ov_key);
            }
            None
        } else {
            let snap = if is_task_hud && state.disabled {
                None
            } else {
                widget.layout_transition_snapshot_erased(entry.key, rect, &store)
            };
            if let Some(snap_ref) = snap.as_ref() {
                self.layout_transitions.reconcile_widget_snapshot(
                    entry.key,
                    snap_ref,
                    self.ctx.viewport,
                    self.ctx.motion_policy,
                );
            } else if is_task_hud {
                // TaskHud 折叠、空队列或禁用时立即清理作用域，确保下次展开首帧 0ms 静默建基线。
                self.layout_transitions.clear_scope(entry.key);
            }
            snap
        };
        let lt_prims_start = self.collector.primitives.len();
        let lt_base_tx = self.collector.active_transform_index();
        let can_record_tier2 = is_active_tick
            && lt_snapshot.is_none()
            && overlay_dropdown_flip.is_none()
            && widget.supports_tier2_direct_patch_erased()
            && output.pass_layer == unbound_gpu::data::PassLayer::Ui
            && output.surfaces.is_empty()
            && output.transforms.is_empty()
            && output.clips.is_empty()
            && output.overlays.is_empty()
            && output.inspector_params.is_empty()
            && output.focus_visual.is_none();
        let tier2_meta = can_record_tier2.then(|| {
            (
                self.collector.primitives.len(),
                self.collector.payloads.len(),
                self.collector.active_clip_index(),
                self.collector.active_transform_index(),
                self.collector.active_opacity(),
                self.collector.active_z_guard(),
            )
        });
        self.overlay_motion
            .apply_to_widget_overlays(&mut output, self.ctx.motion_policy);
        let ov_wave_meta = overlay_dropdown_flip
            .as_ref()
            .and_then(|(ov_key, snap_opt)| {
                snap_opt.as_ref()?;
                LayoutTransitionRuntime::inspect_widget_overlay(&output, *ov_key)
            });
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        if let (Some((ov_key, Some(ov_snap))), Some(opts)) =
            (overlay_dropdown_flip.as_ref(), ov_flip_opts)
        {
            if let Some((overlay_bounds, slide_sample)) = ov_wave_meta {
                self.layout_transitions
                    .record_overlay_wave(OverlayFlipWave {
                        overlay_key: *ov_key,
                        prims_start: lt_prims_start,
                        prims_end: self.collector.primitives.len(),
                        overlay_bounds,
                        slide_sample,
                    });
            }
            self.layout_transitions.apply_recorded_overlay_flip(
                *ov_key,
                ov_snap.overlay_key,
                &ov_snap.snapshot,
                opts,
                &mut self.collector,
            );
        } else if let Some(snap) = lt_snapshot.as_ref() {
            if is_task_hud && !snap.viewport_rect.is_empty() {
                let clip_idx = self.collector.push_visual_clip(
                    crate::GpuClipNode::from_aabb(snap.viewport_rect.to_min_max_array()),
                    snap.viewport_rect,
                );
                let before_ghosts = self.collector.primitives.len();
                self.layout_transitions
                    .apply_widget_snapshot_transforms_and_ghosts(
                        entry.key,
                        snap,
                        lt_prims_start,
                        lt_base_tx,
                        &mut self.collector,
                    );
                self.collector.pop_clip();
                // 活跃位移中的任务行同样绑定列表视口裁切，避免越过 TaskHud 顶栏或底边。
                for p in &mut self.collector.primitives[lt_prims_start..before_ghosts] {
                    if p.transform_idx != lt_base_tx && p.clip_idx == unbound_gpu::data::CLIP_NONE {
                        p.clip_idx = clip_idx;
                    }
                }
            } else {
                self.layout_transitions
                    .apply_widget_snapshot_transforms_and_ghosts(
                        entry.key,
                        snap,
                        lt_prims_start,
                        lt_base_tx,
                        &mut self.collector,
                    );
            }
        }
        if let Some((prim_start, payload_start, clip_idx, transform_idx, active_opacity, z_guard)) =
            tier2_meta
        {
            let prim_end = self.collector.primitives.len();
            let payload_end = self.collector.payloads.len();
            self.retained_anim_slots.push(crate::RetainedAnimSlot {
                key: entry.key,
                rect,
                control_state: state,
                z_base: entry.z_base,
                prim_range: (prim_start, prim_end),
                payload_range: (payload_start, payload_end),
                clip_idx,
                transform_idx,
                active_opacity,
                z_guard,
            });
        }
    }

    /// 发射进度条或环形进度指示器控件。
    #[inline(never)]
    pub(super) fn emit_progress(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Progress {
            desc,
            state: pstate,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, pstate, &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射胶囊徽章控件。
    #[inline(never)]
    pub(super) fn emit_badge(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Badge(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射细分割线控件。
    #[inline(never)]
    pub(super) fn emit_divider(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Divider(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        desc.rect = rect;
        let output = apply_z_base(
            desc.emit_laid_out(entry.key, rect, state, &(), &mut text_ctx),
            entry.z_base,
        );
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }
}
