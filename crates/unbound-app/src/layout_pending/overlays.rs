//! 气泡框、工具提示外壳、右键上下文菜单与全局命令面板的延迟发射逻辑。

use super::EmitCtx;
use crate::ActiveContextMenu;
use crate::ActiveContextMenuItemMeta;
use crate::ActiveContextMenuLevel;
use crate::ActiveContextMenuSliderMeta;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::context_menu_quick_action_phases;
use crate::context_menu_row_phases;
use crate::emit_popover_widget_spec;
use crate::mix_key;
use crate::push_resolved_widget_output;
use crate::push_resolved_widget_output_with_owner;
use crate::resolve_menu_item_icons;
use crate::resolve_quick_action_icons;
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_math::Rect;
use unbound_math::Vec2;

impl<A: Application> AppRuntime<A> {
    /// 发射锚定气泡浮层外壳。
    #[inline(never)]
    pub(super) fn emit_popover(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Popover { anchor_key, desc } = &entry.spec else {
            return;
        };
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        emit_popover_widget_spec(
            &mut self.collector,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            entry.key,
            entry.z_base,
            *anchor_key,
            desc,
            state,
        );
    }

    /// 发射纯展示富内容或托管快捷键工具提示浮层外壳。
    #[inline(never)]
    pub(super) fn emit_tooltip_shell(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::TooltipShell {
            anchor_key,
            desc,
            render_content,
        } = &entry.spec
        else {
            return;
        };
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
        desc.z = entry.z_base.saturating_add(desc.z.min(100));
        let (mut out, _) = if *render_content {
            desc.render_with_text_ctx(entry.key, *anchor_key, state, &mut text_ctx)
        } else {
            unbound_widgets::emit_tooltip(entry.key, *anchor_key, &desc, state)
        };
        // 工具提示浮层外壳严格保持鼠标穿透与不可聚焦。
        out.hit = None;
        out.sub_hits.clear();
        out.focusable = false;
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射多级右键上下文菜单并登记本帧菜单几何信息。
    #[inline(never)]
    pub(super) fn emit_context_menu(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ContextMenu {
            owner_key,
            anchor_key,
            session_token,
            desc,
            menu_state,
        } = &entry.spec
        else {
            return;
        };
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
        desc.z = entry.z_base.saturating_add(desc.z.min(100));
        let mut inspect_item_index = desc.items.iter().position(|item| {
            item.id
                .as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
        });
        if inspect_item_index.is_none() && self.devtools_policy.injects_context_menu_item() {
            if !desc.items.is_empty() {
                desc.items.push(unbound_widgets::MenuItem::separator());
            }
            inspect_item_index = Some(desc.items.len());
            desc.items.push(
                unbound_widgets::MenuItem::action("Inspect Element")
                    .with_id(unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
                    .with_shortcut("Ctrl+Shift+C"),
            );
            let new_h = desc.content_height();
            desc.rect.size.y = new_h;
            let vp_h = desc.viewport.map_or(self.ctx.viewport.y, |v| v.max().y);
            if desc.rect.max().y > vp_h {
                desc.rect.origin.y = (vp_h - new_h).max(0.0);
            }
        }
        let inspect_origin = self.last_right_click_pos.unwrap_or(desc.rect.origin);
        desc.sync_shortcuts(&self.command_registry, &self.keymap_overrides);
        resolve_quick_action_icons(&self.asset_hub, &mut desc.quick_actions);
        resolve_menu_item_icons(&self.asset_hub, &mut desc.items);
        let raw_open_path = self
            .context_menu_submenu_paths
            .get(owner_key)
            .cloned()
            .unwrap_or_else(|| menu_state.open_path.clone());
        let mut open_submenu_path = Vec::with_capacity(raw_open_path.len());
        {
            let mut cur_items: &[unbound_widgets::MenuItem] = &desc.items;
            for &idx in &raw_open_path {
                let Some(item) = cur_items.get(idx) else {
                    break;
                };
                if state.disabled || !item.selectable() || !item.has_submenu() {
                    break;
                }
                if item.needs_lazy_submenu_load() {
                    open_submenu_path.push(idx);
                    break;
                }
                let Some(sub_items) = item.submenu.as_deref().filter(|s| !s.is_empty()) else {
                    break;
                };
                open_submenu_path.push(idx);
                cur_items = sub_items;
            }
        }
        if open_submenu_path.is_empty() {
            self.context_menu_submenu_paths.remove(owner_key);
        } else {
            self.context_menu_submenu_paths
                .insert(*owner_key, open_submenu_path.clone());
        }

        let mut root_state = menu_state.clone();
        root_state.open_path = open_submenu_path.clone();
        let scroll_offset = root_state.scroll_offset();
        let row_phases = context_menu_row_phases(
            &desc,
            entry.key,
            state.disabled,
            self.ctx.hovered,
            self.ctx.pressed,
        );
        let quick_action_phases = context_menu_quick_action_phases(
            &desc,
            entry.key,
            state.disabled,
            self.ctx.hovered,
            self.ctx.pressed,
        );
        let (mut out, _) = unbound_widgets::menu::emit_menu_with_quick_actions_text_ctx(
            entry.key,
            *anchor_key,
            &desc,
            &root_state,
            state,
            &row_phases,
            &quick_action_phases,
            unbound_theme::typography::font_size::BODY,
            &mut text_ctx,
        );
        if out.a11y.is_none() {
            out.a11y = Some(A11yNode::new(Role::Menu, "ContextMenu", desc.rect));
        }
        if let Some(hit) = out.hit.as_mut() {
            hit.layer = unbound_input::PORTAL_LAYER;
            hit.z = hit.z.saturating_add(u32::from(entry.z_base));
        }
        for sub_hit in &mut out.sub_hits {
            sub_hit.layer = unbound_input::PORTAL_LAYER;
            sub_hit.z = sub_hit.z.saturating_add(u32::from(entry.z_base));
        }
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );

        let quick_actions: Vec<(bool, unbound_widgets::MenuItemId)> = desc
            .quick_actions
            .iter()
            .map(|qa| (!state.disabled && qa.enabled, qa.id.clone()))
            .collect();
        let mut levels = Vec::with_capacity(1 + open_submenu_path.len());
        levels.push(ActiveContextMenuLevel {
            panel_key: entry.key,
            path: Vec::new(),
            rect: desc.rect,
            highlighted: root_state.highlighted,
            items: desc
                .items
                .iter()
                .enumerate()
                .map(|(idx, item)| ActiveContextMenuItemMeta {
                    selectable: !state.disabled && item.selectable(),
                    has_submenu: item.has_submenu(),
                    keep_open: item.is_keep_open(),
                    needs_lazy_load: item.needs_lazy_submenu_load(),
                    id: item.id.clone(),
                    slider: item.slider.as_ref().and_then(|spec| {
                        desc.slider_track_rect_at(idx, scroll_offset.y)
                            .map(|track_rect| ActiveContextMenuSliderMeta {
                                track_rect,
                                spec: spec.clone(),
                            })
                    }),
                })
                .collect(),
        });

        // 逐级展开级联子菜单浮层（支持 2~3+ 级嵌套），复用同一 OverlaySurface / Popup 通道。
        let viewport_rect = desc
            .viewport
            .unwrap_or_else(|| Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y));
        let mut parent_desc = desc;
        let mut parent_scroll_y = scroll_offset.y;
        let mut path_prefix = Vec::with_capacity(open_submenu_path.len());
        for (depth, &item_idx) in open_submenu_path.iter().enumerate() {
            let Some(parent_item) = parent_desc.items.get(item_idx) else {
                break;
            };
            let sub_items_owned: Vec<unbound_widgets::MenuItem> =
                if parent_item.needs_lazy_submenu_load() {
                    let placeholder_id = parent_item
                        .id
                        .as_ref()
                        .map(|id| format!("{}.__loading", id.as_str()))
                        .unwrap_or_else(|| "__lazy_submenu_loading".to_owned());
                    vec![unbound_widgets::MenuItem::loading_placeholder(
                        placeholder_id,
                        "Loading...",
                    )]
                } else if let Some(items) = parent_item
                    .submenu
                    .as_ref()
                    .filter(|items| !items.is_empty())
                {
                    items.clone()
                } else {
                    break;
                };
            let parent_item_rect = parent_desc
                .item_rect(item_idx)
                .translate(Vec2::new(0.0, -parent_scroll_y));
            path_prefix.push(item_idx);
            let sub_width = unbound_widgets::measure_menu_width(&sub_items_owned, 180.0, 360.0);
            let mut sub_desc = unbound_widgets::MenuDesc::context_menu(
                Rect::new(0.0, 0.0, sub_width, 0.0),
                sub_items_owned,
            );
            let sub_size = Vec2::new(sub_width, sub_desc.content_height());
            sub_desc.rect =
                unbound_widgets::place_submenu_rect(parent_item_rect, sub_size, viewport_rect);
            sub_desc.viewport = Some(viewport_rect);
            sub_desc.z = parent_desc.z.saturating_add(4);
            let panel_key = unbound_widgets::submenu_panel_node(entry.key, &path_prefix);
            let mut sub_state = unbound_widgets::MenuState::new();
            if let Some(&next_idx) = open_submenu_path.get(depth + 1) {
                sub_state.open_path.push(next_idx);
            }
            let sub_phases = context_menu_row_phases(
                &sub_desc,
                panel_key,
                state.disabled,
                self.ctx.hovered,
                self.ctx.pressed,
            );
            let (mut sub_out, _) = unbound_widgets::menu::emit_menu_with_text_ctx(
                panel_key,
                entry.key,
                &sub_desc,
                &sub_state,
                state,
                &sub_phases,
                unbound_theme::typography::font_size::BODY,
                &mut text_ctx,
            );
            if let Some(hit) = sub_out.hit.as_mut() {
                hit.layer = unbound_input::PORTAL_LAYER;
                hit.z = hit.z.saturating_add(u32::from(entry.z_base));
            }
            for sub_hit in &mut sub_out.sub_hits {
                sub_hit.layer = unbound_input::PORTAL_LAYER;
                sub_hit.z = sub_hit.z.saturating_add(u32::from(entry.z_base));
            }
            // 将级联子菜单面板与子项热区归属至根菜单节点，确保轻关闭不会误判子菜单为外部点击。
            push_resolved_widget_output_with_owner(
                &mut self.collector,
                panel_key,
                entry.key,
                sub_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            levels.push(ActiveContextMenuLevel {
                panel_key,
                path: path_prefix.clone(),
                rect: sub_desc.rect,
                highlighted: sub_state.highlighted,
                items: sub_desc
                    .items
                    .iter()
                    .enumerate()
                    .map(|(idx, item)| ActiveContextMenuItemMeta {
                        selectable: !state.disabled && item.selectable(),
                        has_submenu: item.has_submenu(),
                        keep_open: item.is_keep_open(),
                        needs_lazy_load: item.needs_lazy_submenu_load(),
                        id: item.id.clone(),
                        slider: item.slider.as_ref().and_then(|spec| {
                            sub_desc.slider_track_rect_at(idx, 0.0).map(|track_rect| {
                                ActiveContextMenuSliderMeta {
                                    track_rect,
                                    spec: spec.clone(),
                                }
                            })
                        }),
                    })
                    .collect(),
            });
            parent_desc = sub_desc;
            parent_scroll_y = 0.0;
        }

        self.active_context_menus.push(ActiveContextMenu {
            owner_key: *owner_key,
            session_token: *session_token,
            root_panel_key: entry.key,
            quick_actions,
            open_submenu_path,
            levels,
            inspect_item_index,
            inspect_origin,
        });
    }

    /// 发射全局命令面板及其结果项命中区。
    #[inline(never)]
    pub(super) fn emit_command_palette(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CommandPalette {
            desc,
            state: cp_state,
        } = &entry.spec
        else {
            return;
        };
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
        desc.z = entry.z_base.saturating_add(desc.z.min(100));
        let tokens = unbound_widgets::CommandPaletteTokens::standard();
        let mut out = unbound_widgets::emit_command_palette(&desc, cp_state, tokens);
        if out.a11y.is_none() {
            out.a11y = Some(A11yNode::new(Role::Dialog, "CommandPalette", desc.rect));
        }
        if let Some(hit) = out.hit.as_mut() {
            hit.layer = unbound_input::PORTAL_LAYER;
            hit.z = hit.z.saturating_add(u32::from(entry.z_base));
        }
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        let visible = cp_state.visible_results(&desc);
        for (vis_idx, cmd_idx) in visible.into_iter().enumerate() {
            if let Some(cmd) = cp_state.commands.get(cmd_idx) {
                let row_out = unbound_widgets::command_palette::emit_command_row_with_text_ctx(
                    &desc,
                    cp_state,
                    vis_idx,
                    state,
                    unbound_theme::typography::font_size::BODY,
                    tokens,
                    &mut text_ctx,
                );
                push_resolved_widget_output_with_owner(
                    &mut self.collector,
                    mix_key(entry.key, cmd.id),
                    entry.key,
                    row_out,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
        }
    }
}
