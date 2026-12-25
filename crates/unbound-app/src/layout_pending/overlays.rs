//! 气泡框、工具提示外壳、右键上下文菜单与全局命令面板的延迟发射逻辑。

use super::EmitCtx;
use super::z_resolver::ZResolver;
use crate::ActiveContextMenu;
use crate::ActiveContextMenuItemMeta;
use crate::ActiveContextMenuLevel;
use crate::ActiveContextMenuQuickActionMeta;
use crate::ActiveContextMenuSliderMeta;
use crate::AppRuntime;
use crate::Application;
use crate::BUILTIN_TEXT_CONTEXT_MENU_KEY;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::context_menu_quick_action_phases;
use crate::context_menu_row_phases;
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
        // 浮层外壳固定落在所属 `OverlayKind::Tooltip` 的基准层级，避免遮挡低 `z` 自定义子内容。
        desc.z = entry.z_base;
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
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射内置文本/卡片右键菜单（按 `Selectable` / `CopyOnly` 经 `MenuComposer` 装配）。
    #[inline(never)]
    pub(super) fn emit_builtin_text_context_menu(&mut self, raster_scale: f32) {
        let Some(menu) = self.builtin_text_context_menu.clone() else {
            return;
        };
        let has_valid_payload = match menu.mode {
            crate::text_copy_fallback::BuiltinTextContextMenuMode::Editable => {
                self.is_explicit_editable_input_widget(Some(menu.target_key), menu.target_key)
            }
            crate::text_copy_fallback::BuiltinTextContextMenuMode::Selectable => self
                .selectable_widget_info(menu.target_key)
                .is_some_and(|(text, _has_sel)| !text.is_empty()),
            crate::text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly => menu
                .copy_payload
                .as_deref()
                .is_some_and(|text| !text.is_empty()),
            crate::text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => {
                self.host_capabilities.devtools
                    && (self
                        .context_menu_screenshot_policy
                        .injects_context_menu_item(self.devtools_policy)
                        || self.devtools_policy.injects_context_menu_item())
            }
        };
        if !has_valid_payload {
            self.builtin_text_context_menu = None;
            return;
        }
        let strings =
            unbound_devtools::DevToolsStrings::for_locale(self.inspector.devtools().locale);
        let items = crate::text_copy_fallback::compose_builtin_text_menu_items(menu.mode, &strings);
        if items.is_empty()
            && menu.mode != crate::text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly
        {
            self.builtin_text_context_menu = None;
            return;
        }
        let mut ctx_state = unbound_widgets::ContextMenuState::new();
        ctx_state.open_at(menu.anchor, menu.target_key, None);
        let est_height = match menu.mode {
            crate::text_copy_fallback::BuiltinTextContextMenuMode::Editable => 144.0,
            crate::text_copy_fallback::BuiltinTextContextMenuMode::Selectable => 72.0,
            crate::text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly => 40.0,
            crate::text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => 0.0,
        };
        let raw_desc = unbound_widgets::MenuDesc::new(
            Rect::new(menu.anchor.x, menu.anchor.y, 180.0, est_height),
            items,
        );
        let viewport = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let placed_desc = ctx_state.desc_at(raw_desc, viewport);
        let menu_rect = placed_desc.rect;
        let menu_key = mix_key(BUILTIN_TEXT_CONTEXT_MENU_KEY, 0x4354_584D);
        let (menu_tier, menu_slot) =
            crate::layer_allocator::LayerAllocator::tier_and_slot_for_overlay_kind(
                unbound_widgets::overlay::OverlayKind::Menu,
                None,
            );
        let menu_z_base = unbound_abi::pack_layer_z(menu_tier, 0, menu_slot, 0)
            .map_or(menu_tier.base(), unbound_abi::PackedZ::raw);
        let pending = PendingWidget {
            key: menu_key,
            node: unbound_world::NodeId::default(),
            z_base: menu_z_base,
            depth_z: crate::container_depth_z_offset(menu_z_base, 0),
            spec: WidgetSpec::ContextMenu(Box::new(crate::ContextMenuSpec {
                owner_key: BUILTIN_TEXT_CONTEXT_MENU_KEY,
                anchor_key: menu.target_key,
                session_token: ctx_state.session_token,
                desc: placed_desc,
                menu_state: ctx_state.menu,
            })),
        };
        self.emit_context_menu(
            &pending,
            EmitCtx {
                rect: menu_rect,
                state: unbound_widgets::ControlState::default(),
                raster_scale,
            },
        );
    }

    /// 发射多级右键上下文菜单并登记本帧菜单几何信息。
    #[inline(never)]
    pub(super) fn emit_context_menu(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ContextMenu(spec) = &entry.spec else {
            return;
        };
        let crate::ContextMenuSpec {
            owner_key,
            anchor_key,
            session_token,
            desc,
            menu_state,
        } = spec.as_ref();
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
        desc.z = ZResolver::resolve_overlay_panel_z(entry.z_base, 0, 3);
        let mut screenshot_item_index = desc.items.iter().position(|item| {
            item.id
                .as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID)
        });
        let mut inspect_item_index = desc.items.iter().position(|item| {
            item.id
                .as_ref()
                .is_some_and(|id| id.as_str() == unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
        });
        let need_screenshot = screenshot_item_index.is_none()
            && self
                .context_menu_screenshot_policy
                .injects_context_menu_item(self.devtools_policy);
        let need_inspect =
            inspect_item_index.is_none() && self.devtools_policy.injects_context_menu_item();
        if need_screenshot || need_inspect {
            if !desc.items.is_empty() {
                desc.items.push(unbound_widgets::MenuItem::separator());
            }
            let strings =
                unbound_devtools::DevToolsStrings::for_locale(self.inspector.devtools().locale);
            if need_screenshot {
                screenshot_item_index = Some(desc.items.len());
                desc.items.push(
                    unbound_widgets::MenuItem::action(strings.copy_screenshot)
                        .with_id(unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID),
                );
            }
            if need_inspect {
                inspect_item_index = Some(desc.items.len());
                desc.items.push(
                    unbound_widgets::MenuItem::action(strings.inspect_element)
                        .with_id(unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID)
                        .with_shortcut("Ctrl+Shift+C"),
                );
            }
            let viewport_rect = desc
                .viewport
                .unwrap_or_else(|| Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y));
            let anchor_pos = self.last_right_click_pos.unwrap_or(desc.rect.origin);
            let natural_size = Vec2::new(desc.rect.size.x, desc.content_height());
            let min_h =
                (unbound_widgets::CONTEXT_MENU_ITEM_HEIGHT * 3.0 + 8.0 + desc.footer_height())
                    .min(natural_size.y.max(0.0));
            let placed = unbound_widgets::place_adaptive_popup(
                Rect::new(anchor_pos.x, anchor_pos.y, 0.0, 0.0),
                natural_size,
                Vec2::new(natural_size.x, min_h),
                viewport_rect,
                unbound_widgets::Placement::BottomStart,
                unbound_widgets::TOOLTIP_VIEWPORT_MARGIN,
            );
            // 右键菜单以光标点为锚点，不保留控件间 `POPUP_GAP`：按最终落位方向收回单倍间距，
            // 避免向下偏离光标或向上翻转时产生双倍 `POPUP_GAP` 偏移，并保持在视口安全区内。
            let mut rect = placed.rect;
            let safe_top = viewport_rect.origin.y + unbound_widgets::TOOLTIP_VIEWPORT_MARGIN;
            let safe_bottom =
                (viewport_rect.max().y - unbound_widgets::TOOLTIP_VIEWPORT_MARGIN).max(safe_top);
            match placed.chosen_placement {
                unbound_widgets::Placement::Bottom
                | unbound_widgets::Placement::BottomStart
                | unbound_widgets::Placement::BottomEnd => {
                    rect.origin.y = (rect.origin.y - unbound_widgets::POPUP_GAP).max(safe_top);
                }
                unbound_widgets::Placement::Top
                | unbound_widgets::Placement::TopStart
                | unbound_widgets::Placement::TopEnd => {
                    let max_y = (safe_bottom - rect.size.y).max(safe_top);
                    rect.origin.y = (rect.origin.y + unbound_widgets::POPUP_GAP).min(max_y);
                }
                _ => {}
            }
            desc.rect = rect;
            desc.viewport = Some(viewport_rect);
        }
        let inspect_origin = self.last_right_click_pos.unwrap_or(desc.rect.origin);
        desc.sync_shortcuts(&self.command_registry, &self.keymap_overrides);
        resolve_quick_action_icons(&self.asset_hub, &mut desc.quick_actions);
        resolve_menu_item_icons(&self.asset_hub, &mut desc.items);
        let root_desc = desc.clone();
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
        if let Some(rt_state) = self.context_menu_runtime_states.get(owner_key)
            && rt_state.session_token == *session_token
            && rt_state.menu.highlighted.is_some()
        {
            root_state.highlighted = rt_state.menu.highlighted;
        }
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
        if self
            .context_menu_hover_sessions
            .get(owner_key)
            .is_some_and(|prev| *prev != *session_token)
        {
            self.context_menu_hover_popovers.remove(owner_key);
        }
        self.context_menu_hover_sessions
            .insert(*owner_key, *session_token);
        let has_footer_popover = desc.footer.as_ref().is_some_and(|f| f.is_active())
            && desc.footer_keyboard_rect().is_some();
        let mut footer_popover = if has_footer_popover {
            self.context_menu_hover_popovers
                .get(owner_key)
                .copied()
                .unwrap_or_default()
        } else {
            self.context_menu_hover_popovers.remove(owner_key);
            unbound_widgets::NestedHoverPopoverState::new()
        };
        let (mut out, _) = unbound_widgets::menu::emit_menu_with_quick_actions_and_footer_text_ctx(
            entry.key,
            *anchor_key,
            &desc,
            &root_state,
            state,
            &row_phases,
            &quick_action_phases,
            unbound_theme::typography::font_size::BODY,
            &mut text_ctx,
            has_footer_popover.then_some(&mut footer_popover),
        );
        if has_footer_popover {
            self.context_menu_hover_popovers
                .insert(*owner_key, footer_popover);
        }
        if out.a11y.is_none() {
            out.a11y = Some(A11yNode::new(Role::Menu, "ContextMenu", desc.rect));
        }
        // `emit_menu` 已基于含 `entry.z_base` 的 `desc.z` 写入 `hit.z` 与 `sub_hit.z`，
        // 此处仅抬升至 `PORTAL_LAYER`，严禁二次累加 `entry.z_base`。
        ZResolver::ensure_portal_hit_layer(&mut out, desc.z.max(entry.z_base));
        let high_contrast = self.ctx.theme == unbound_theme::ThemeKind::HighContrast;
        if desc.motion == unbound_widgets::OverlayMotionKind::PopupSlide {
            crate::overlay_motion::with_popup_slide_scope_with_group(
                &mut self.overlay_motion,
                &mut self.collector,
                self.ctx.motion_policy,
                entry.key,
                desc.rect,
                unbound_anim::SlideEdge::FromTop,
                entry.z_base,
                unbound_anim::GhostPolicy::Snapshot,
                Some(crate::overlay_motion::OverlayMotionGroup {
                    root_key: entry.key,
                    depth: 0,
                }),
                |collector| {
                    push_resolved_widget_output(
                        collector,
                        entry.key,
                        out,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        &mut self.icon_motions,
                        self.ctx.motion_policy,
                        raster_scale,
                        high_contrast,
                    );
                },
            );
        } else {
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                high_contrast,
            );
        }

        let tooltip_delay_ms = unbound_widgets::TOOLTIP_DELAY_MS as u64;
        let quick_actions: Vec<ActiveContextMenuQuickActionMeta> = desc
            .quick_actions
            .iter()
            .enumerate()
            .map(|(qa_idx, qa)| {
                let enabled = !state.disabled && qa.enabled;
                let rect = desc
                    .quick_action_rect(qa_idx)
                    .map(|r| r.translate(Vec2::new(0.0, -scroll_offset.y)))
                    .unwrap_or(Rect::ZERO);
                if enabled && qa.tooltip.as_deref().is_some_and(|t| !t.is_empty()) {
                    let qa_key = unbound_widgets::menu_quick_action_node(entry.key, qa_idx);
                    self.managed_tooltip
                        .registered_anchors
                        .insert(qa_key, tooltip_delay_ms);
                }
                ActiveContextMenuQuickActionMeta {
                    enabled,
                    id: qa.id.clone(),
                    tooltip: qa.tooltip.clone(),
                    rect,
                }
            })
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
                .map(|(idx, item)| {
                    let selectable = !state.disabled && item.selectable();
                    let rect = desc
                        .item_rect(idx)
                        .translate(Vec2::new(0.0, -scroll_offset.y));
                    if selectable && item.tooltip.as_deref().is_some_and(|t| !t.is_empty()) {
                        let item_key = unbound_widgets::menu_item_node(entry.key, idx);
                        self.managed_tooltip
                            .registered_anchors
                            .insert(item_key, tooltip_delay_ms);
                    }
                    ActiveContextMenuItemMeta {
                        selectable,
                        has_submenu: item.has_submenu(),
                        keep_open: item.is_keep_open(),
                        needs_lazy_load: item.needs_lazy_submenu_load(),
                        id: item.id.clone(),
                        tooltip: item.tooltip.clone(),
                        rect,
                        slider: item.slider.as_ref().and_then(|spec| {
                            desc.slider_track_rect_at(idx, scroll_offset.y)
                                .map(|track_rect| ActiveContextMenuSliderMeta {
                                    track_rect,
                                    spec: spec.clone(),
                                })
                        }),
                    }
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
            if item_idx >= parent_desc.items.len() {
                break;
            }
            let parent_item_rect = parent_desc
                .item_rect(item_idx)
                .translate(Vec2::new(0.0, -parent_scroll_y));
            let Some(parent_item) = parent_desc.items.get_mut(item_idx) else {
                break;
            };
            let sub_items_owned: Vec<unbound_widgets::MenuItem> = if parent_item
                .needs_lazy_submenu_load()
            {
                let placeholder_id = parent_item
                    .id
                    .as_ref()
                    .map(|id| format!("{}.__loading", id.as_str()))
                    .unwrap_or_else(|| "__lazy_submenu_loading".to_owned());
                vec![unbound_widgets::MenuItem::loading_placeholder(
                    placeholder_id,
                    "Loading...",
                )]
            } else if let Some(items) = parent_item.submenu.take().filter(|items| !items.is_empty())
            {
                items
            } else {
                break;
            };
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
            let submenu_depth = u16::try_from(depth.saturating_add(1)).unwrap_or(u16::MAX);
            sub_desc.z = ZResolver::resolve_overlay_panel_z(entry.z_base, submenu_depth, 3);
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
            ZResolver::ensure_portal_hit_layer(&mut sub_out, sub_desc.z.max(entry.z_base));
            // 二级及更深层级联子菜单默认统一启用 `PopupSlide` + `SlideEdge::FromTop` 滑出动效，
            // 并将面板与子项热区归属至根菜单节点，确保轻关闭不会误判子菜单为外部点击。
            let sub_high_contrast = self.ctx.theme == unbound_theme::ThemeKind::HighContrast;
            crate::overlay_motion::with_popup_slide_scope_with_group(
                &mut self.overlay_motion,
                &mut self.collector,
                self.ctx.motion_policy,
                panel_key,
                sub_desc.rect,
                unbound_anim::SlideEdge::FromTop,
                sub_desc.z,
                unbound_anim::GhostPolicy::Snapshot,
                Some(crate::overlay_motion::OverlayMotionGroup {
                    root_key: entry.key,
                    depth: submenu_depth,
                }),
                |collector| {
                    push_resolved_widget_output_with_owner(
                        collector,
                        panel_key,
                        entry.key,
                        sub_out,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        &mut self.icon_motions,
                        self.ctx.motion_policy,
                        raster_scale,
                        sub_high_contrast,
                    );
                },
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
                    .map(|(idx, item)| {
                        let selectable = !state.disabled && item.selectable();
                        let rect = sub_desc.item_rect(idx);
                        if selectable && item.tooltip.as_deref().is_some_and(|t| !t.is_empty()) {
                            let item_key = unbound_widgets::menu_item_node(panel_key, idx);
                            self.managed_tooltip
                                .registered_anchors
                                .insert(item_key, tooltip_delay_ms);
                        }
                        ActiveContextMenuItemMeta {
                            selectable,
                            has_submenu: item.has_submenu(),
                            keep_open: item.is_keep_open(),
                            needs_lazy_load: item.needs_lazy_submenu_load(),
                            id: item.id.clone(),
                            tooltip: item.tooltip.clone(),
                            rect,
                            slider: item.slider.as_ref().and_then(|spec| {
                                sub_desc.slider_track_rect_at(idx, 0.0).map(|track_rect| {
                                    ActiveContextMenuSliderMeta {
                                        track_rect,
                                        spec: spec.clone(),
                                    }
                                })
                            }),
                        }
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
            desc: root_desc,
            quick_actions,
            open_submenu_path,
            levels,
            screenshot_item_index,
            inspect_item_index,
            inspect_origin,
            has_footer_popover,
            footer_popover,
        });
    }

    /// 当托管工具提示当前激活锚点命中活跃上下文菜单（含快捷栏与级联子菜单）时，
    /// 发射置顶、鼠标穿透、不抢焦点且不触发外部点击误关闭的 `OverlayKind::Tooltip` 浮层；
    /// 否则自动注销上一帧残留的上下文菜单工具提示浮层。
    #[inline(never)]
    pub(super) fn emit_active_context_menu_tooltip(&mut self) {
        let active_tip = if self.ctx.window_focused {
            self.managed_tooltip
                .visible_anchor()
                .filter(|&anchor| !self.has_tooltip_blocking_overlay_for_anchor(Some(anchor)))
                .and_then(|anchor| {
                    self.find_active_context_menu_tooltip_anchor(anchor)
                        .map(|(_, text, rect)| (anchor, text.to_owned(), rect, 0u16))
                        .or_else(|| {
                            self.find_active_select_popup_tooltip_anchor(anchor).map(
                                |(_, text, rect, popup_z)| (anchor, text.to_owned(), rect, popup_z),
                            )
                        })
                })
        } else {
            None
        };

        let Some((active_anchor, tooltip_text, anchor_rect, min_owner_z)) = active_tip else {
            if let Some(prev_key) = self.active_context_menu_tooltip_overlay.take() {
                let _ = self
                    .overlays
                    .close(prev_key, &mut self.focus, self.collector.focus_tree());
                self.overlays.clear_dismissed(prev_key);
            }
            return;
        };

        let tip_key = mix_key(active_anchor, 0x5454_4950);
        if let Some(prev_key) = self.active_context_menu_tooltip_overlay {
            if prev_key != tip_key {
                let _ = self
                    .overlays
                    .close(prev_key, &mut self.focus, self.collector.focus_tree());
                self.overlays.clear_dismissed(prev_key);
            }
        }

        let viewport_rect = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let raster_scale = self.ctx.effective_scale();
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut tip_desc =
            unbound_widgets::TooltipDesc::labeled(anchor_rect, viewport_rect, tooltip_text)
                .measured_with_text_ctx(&mut text_ctx);
        let default_tip_z = crate::ViewBuilder::resolve_layer_tier_z(
            unbound_widgets::overlay::OverlayKind::Tooltip,
            0,
        );
        let tip_z_base = default_tip_z.max(min_owner_z.saturating_add(10));
        tip_desc.z = ZResolver::resolve_overlay_panel_z(tip_z_base, 0, 2);
        let bounds = tip_desc.rect();
        let (mut tip_out, _) = tip_desc.render_with_text_ctx(
            tip_key,
            active_anchor,
            unbound_widgets::ControlState::default(),
            &mut text_ctx,
        );
        // 严格保证鼠标穿透与不可聚焦，绝不抢焦或触发菜单外部点击误关闭。
        tip_out.hit = None;
        tip_out.sub_hits.clear();
        tip_out.focusable = false;
        push_resolved_widget_output(
            &mut self.collector,
            tip_key,
            tip_out,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        let mut entry =
            unbound_widgets::overlay::OverlayEntry::tooltip(tip_key, active_anchor, bounds);
        // 由 `active_context_menu_tooltip_overlay` 精确托管生命周期，避免声明式锚点裁剪误删。
        entry.lifecycle_anchor = None;
        let _ = self.overlays.open(entry, &mut self.focus);
        self.active_context_menu_tooltip_overlay = Some(tip_key);
    }

    /// 发射全局命令面板及其结果项命中区。
    #[inline(never)]
    pub(super) fn emit_command_palette(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CommandPalette(spec) = &entry.spec else {
            return;
        };
        let crate::CommandPaletteSpec {
            desc,
            state: cp_state,
        } = spec.as_ref();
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
        desc.z = ZResolver::resolve_overlay_panel_z(entry.z_base, 0, 2);
        let tokens = unbound_widgets::CommandPaletteTokens::standard();
        let mut out = unbound_widgets::emit_command_palette(&desc, cp_state, tokens);
        if out.a11y.is_none() {
            out.a11y = Some(A11yNode::new(Role::Dialog, "CommandPalette", desc.rect));
        }
        // `emit_command_palette` 已基于含 `entry.z_base` 的 `desc.z` 写入 `hit.z`，仅抬升至 `PORTAL_LAYER`。
        ZResolver::ensure_portal_hit_layer(&mut out, desc.z.max(entry.z_base));
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        let rt_scroll_y = self.ctx.scroll_offset(desc.scroll_area_id()).y;
        let mut effective_state = cp_state.clone();
        if rt_scroll_y > 0.0 {
            effective_state.set_scroll_y(&desc, rt_scroll_y);
        }
        let cp_lt_snapshot = desc.layout_transition_snapshot(&effective_state);
        self.layout_transitions.reconcile_widget_snapshot(
            entry.key,
            &cp_lt_snapshot,
            self.ctx.viewport,
            self.ctx.motion_policy,
        );
        let cp_capture_ghosts = self.layout_transitions.should_capture_ghosts(entry.key);
        let cp_scope_origin = desc.list_rect().origin;

        let shortcut_col_w = effective_state.shortcut_column_width(Some(&mut text_ctx));
        let aligned_shortcut_col_w = (shortcut_col_w > 0.0).then_some(shortcut_col_w);
        if effective_state.results().is_empty() {
            let mut empty_out = unbound_widgets::command_palette::emit_command_palette_empty_state(
                &desc,
                entry.key,
                !effective_state.query().trim().is_empty(),
                tokens,
                &mut text_ctx,
            );
            ZResolver::ensure_portal_hit_layer(&mut empty_out, desc.z.max(entry.z_base));
            push_resolved_widget_output_with_owner(
                &mut self.collector,
                mix_key(entry.key, 0x454D_5054),
                entry.key,
                empty_out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        } else if desc.show_group_headers {
            let display_rows = effective_state.visible_display_rows(&desc);
            for (slot_idx, (row, row_rect)) in display_rows.into_iter().enumerate() {
                match row {
                    unbound_widgets::CommandPaletteDisplayRow::GroupHeader { label, count } => {
                        let header_out =
                            unbound_widgets::command_palette::emit_command_group_header(
                                &desc,
                                row_rect,
                                &label,
                                count,
                                tokens,
                                &mut text_ctx,
                            );
                        push_resolved_widget_output_with_owner(
                            &mut self.collector,
                            mix_key(entry.key, 0x4752_5000u64 ^ (slot_idx as u64)),
                            entry.key,
                            header_out,
                            &mut self.icon_atlas,
                            &mut text_ctx,
                            &mut self.icon_motions,
                            self.ctx.motion_policy,
                            raster_scale,
                            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                        );
                    }
                    unbound_widgets::CommandPaletteDisplayRow::Command {
                        command_index,
                        result_index,
                    } => {
                        if let Some(cmd) = effective_state.commands.get(command_index) {
                            let row_out = unbound_widgets::command_palette::emit_command_row_at_rect_with_text_ctx(
                                &desc,
                                &effective_state,
                                command_index,
                                result_index,
                                row_rect,
                                state,
                                unbound_theme::typography::font_size::BODY,
                                tokens,
                                aligned_shortcut_col_w,
                                &mut text_ctx,
                            );
                            push_resolved_widget_output_with_owner(
                                &mut self.collector,
                                mix_key(entry.key, cmd.id),
                                entry.key,
                                row_out,
                                &mut self.icon_atlas,
                                &mut text_ctx,
                                &mut self.icon_motions,
                                self.ctx.motion_policy,
                                raster_scale,
                                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                            );
                        }
                    }
                }
            }
        } else {
            let visible = effective_state.visible_results(&desc);
            for (vis_idx, cmd_idx) in visible.into_iter().enumerate() {
                if let Some(cmd) = effective_state.commands.get(cmd_idx) {
                    let row_rect = desc.row_rect(vis_idx);
                    let row_lt_key = unbound_widgets::layout_transition::stable_layout_item_key_u64(
                        "command_palette",
                        cmd.id,
                    );
                    let mut row_pushed_tx = false;
                    let mut row_pushed_op = false;
                    let mut row_op_val = 1.0_f32;
                    if let Some(tr) = self
                        .layout_transitions
                        .item_transform(entry.key, row_lt_key)
                    {
                        if !tr.is_spatial_identity() {
                            let affine = tr.to_affine_around_rect(row_rect);
                            self.collector
                                .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
                            row_pushed_tx = true;
                        }
                        if (tr.opacity - 1.0).abs() > 1e-4 {
                            self.collector.push_opacity(tr.opacity);
                            row_pushed_op = true;
                            row_op_val = tr.opacity;
                        }
                    }
                    let row_prims_start = self.collector.primitives.len();
                    let row_out =
                        unbound_widgets::command_palette::emit_command_row_with_text_ctx_aligned(
                            &desc,
                            &effective_state,
                            vis_idx,
                            state,
                            unbound_theme::typography::font_size::BODY,
                            tokens,
                            aligned_shortcut_col_w,
                            &mut text_ctx,
                        );
                    push_resolved_widget_output_with_owner(
                        &mut self.collector,
                        mix_key(entry.key, cmd.id),
                        entry.key,
                        row_out,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        &mut self.icon_motions,
                        self.ctx.motion_policy,
                        raster_scale,
                        self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                    );
                    if row_pushed_op {
                        self.collector.pop_opacity();
                    }
                    if row_pushed_tx {
                        self.collector.pop_transform();
                    }
                    if cp_capture_ghosts && self.collector.primitives.len() > row_prims_start {
                        let prim_slice = &self.collector.primitives[row_prims_start..];
                        self.layout_transitions.capture_item_snapshot(
                            entry.key,
                            row_lt_key,
                            cp_scope_origin,
                            row_rect,
                            prim_slice,
                            &[],
                            row_op_val,
                        );
                    }
                }
            }
        }
        self.layout_transitions.emit_exiting_ghosts(
            entry.key,
            cp_scope_origin,
            &mut self.collector,
        );
    }
}
