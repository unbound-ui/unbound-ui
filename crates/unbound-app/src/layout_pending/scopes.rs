//! 滚动裁剪作用域发射以及帧末滚动区与浮层收尾逻辑。

use super::EmitCtx;
use crate::AppEvent;
use crate::AppRuntime;
use crate::Application;
use crate::DirtyFlags;
use crate::LogicalScrollSource;
use crate::LogicalViewportArea;
use crate::PendingWidget;
use crate::WidgetSpec;
use rustc_hash::FxHashSet;
use unbound_abi::PORTAL_Z_BASE;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;

impl<A: Application> AppRuntime<A> {
    /// 开启滚动裁剪与平移作用域并同步滚动偏移与滚动条。
    #[inline(never)]
    pub(super) fn emit_scroll_scope_begin(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ScrollScopeBegin(spec) = &entry.spec else {
            return;
        };
        let crate::ScrollScopeBeginSpec {
            scroll_key,
            content_node,
            axis,
            scrollbar_visibility,
            scrollbar_style,
            persistence,
            viewport_depth_z,
            scrollbar_host_rect,
            scrollbar_host_node,
        } = spec.as_ref();
        let rect = ctx.rect;
        let state = ctx.state;
        let content_size = self
            .world
            .get(*content_node)
            .map(|n| n.world_rect.size)
            .unwrap_or(rect.size);
        let effective_host_rect = scrollbar_host_rect
            .or_else(|| {
                scrollbar_host_node
                    .and_then(|node_id| self.world.get(node_id))
                    .map(|n| n.world_rect)
                    .filter(|r| !r.is_empty())
            })
            .unwrap_or(rect);
        let mut scroll_desc = unbound_widgets::ScrollViewDesc::new(rect, content_size);
        scroll_desc.axis = *axis;
        let scrollbar_offset: u16 = if i32::from(entry.z_base) >= PORTAL_Z_BASE {
            56
        } else {
            740
        };
        scroll_desc.z = entry.z_base.saturating_add(scrollbar_offset);
        scroll_desc.scrollbar_visibility = *scrollbar_visibility;
        scroll_desc.scrollbar_style = *scrollbar_style;
        scroll_desc.scrollbar_width = scrollbar_style.hit_width.max(1.0);
        scroll_desc.scrollbar_host_rect = Some(effective_host_rect);
        let scroll_state = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                *scroll_key,
                unbound_widgets::ScrollState::new,
            );
            let clamped = scroll_desc.clamp_offset(st.offset());
            if (clamped - st.offset()).length() > 0.01 {
                st.jump_to(&scroll_desc, clamped);
            }
            st.reveal_scrollbar();
            st.clone()
        };
        let sv_layer = if i32::from(entry.z_base) >= PORTAL_Z_BASE {
            unbound_input::PORTAL_LAYER
        } else {
            unbound_widgets::scroll::SCROLL_LAYER
        };
        let sv_area = match *axis {
            unbound_widgets::ScrollAxis::Vertical => unbound_widgets::ScrollableArea::vertical(
                *scroll_key,
                rect,
                content_size.y,
                persistence.clone(),
            ),
            unbound_widgets::ScrollAxis::Horizontal => unbound_widgets::ScrollableArea::horizontal(
                *scroll_key,
                rect,
                content_size.x,
                persistence.clone(),
            ),
            unbound_widgets::ScrollAxis::Both => unbound_widgets::ScrollableArea::both(
                *scroll_key,
                rect,
                content_size,
                persistence.clone(),
            ),
        }
        .with_visibility(*scrollbar_visibility)
        .with_scrollbar_style(*scrollbar_style)
        .with_scrollbar_host_rect(effective_host_rect)
        .with_z(scroll_desc.z.saturating_add(1))
        .with_layer(sv_layer)
        .with_synthesize_scrollbar(false);
        self.scroll_areas.push(sv_area);
        let mut sb_pressed = false;
        let mut sb_hovered = false;
        for (sb_axis, enabled) in [
            (unbound_widgets::ScrollbarAxis::Vertical, axis.vertical()),
            (
                unbound_widgets::ScrollbarAxis::Horizontal,
                axis.horizontal(),
            ),
        ] {
            if !enabled {
                continue;
            }
            let sb_thumb = unbound_widgets::scrollbar_thumb_node(*scroll_key, sb_axis);
            let sb_track = unbound_widgets::scrollbar_track_node(*scroll_key, sb_axis);
            let bar_desc = scroll_desc.scrollbar_desc(scroll_state.offset(), sb_axis);
            let pointer_on_bar =
                bar_desc.is_overflowing() && bar_desc.track_rect().contains_point(self.ctx.pointer);
            if self.ctx.pressed == Some(sb_thumb)
                || self.ctx.pressed == Some(sb_track)
                || scroll_state.dragging() == Some(sb_axis)
            {
                sb_pressed = true;
            }
            if self.ctx.hovered == Some(sb_thumb)
                || self.ctx.hovered == Some(sb_track)
                || pointer_on_bar
            {
                sb_hovered = true;
            }
        }
        let sb_control = ControlState {
            phase: if sb_pressed {
                unbound_widgets::PointerPhase::Pressed
            } else if sb_hovered {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            },
            focused: state.focused,
            focus_visible: state.focus_visible,
            disabled: state.disabled,
            selected: state.selected,
        };
        let mut sv_out =
            unbound_widgets::emit_scroll_view(*scroll_key, &scroll_desc, &scroll_state, sb_control);
        // `ScrollScopeBegin` 上文已按完整 `persistence`、`sv_layer` 与 `scrollbar_host_rect`
        // 注册 `sv_area`，此处移除 `emit_scroll_view` 默认生成的 Ephemeral 区域，避免覆盖持久化策略。
        sv_out.output.scroll_areas.clear();
        // 视口命中热区按树深度对齐至 `entry.z_base + viewport_depth_z`（80..=480），
        // 严格高于外层有表面容器（如 `Flyout`）的背景拦截热区，
        // 同时严格低于内部子容器、按钮/输入框（+700..720）与滚动条（+740）。
        let viewport_hit_z = u32::from(entry.z_base.saturating_add(*viewport_depth_z));
        if let Some(hit) = sv_out.output.hit.as_mut() {
            hit.z = viewport_hit_z;
            if i32::from(entry.z_base) >= PORTAL_Z_BASE {
                hit.layer = unbound_input::PORTAL_LAYER;
            }
        }
        if i32::from(entry.z_base) >= PORTAL_Z_BASE {
            for hit in &mut sv_out.hits {
                hit.layer = unbound_input::PORTAL_LAYER;
            }
        }
        let clip = sv_out.clip;
        let transform = sv_out.transform;
        sv_out.push_into(&mut self.collector, *scroll_key);
        self.collector.push_scroll_clip(clip, rect);
        self.collector.push_transform(transform);
    }

    /// 开启虚拟视口 `f64` 逻辑滚动裁剪作用域并挂载逻辑叠加滚动条（零物理假占位、零平移变换）。
    #[inline(never)]
    pub(super) fn emit_virtual_viewport_scope_begin(
        &mut self,
        entry: &PendingWidget,
        ctx: EmitCtx,
    ) {
        let WidgetSpec::VirtualViewportScopeBegin {
            viewport_key,
            config,
            viewport_depth_z,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let sv_layer = if i32::from(entry.z_base) >= PORTAL_Z_BASE {
            unbound_input::PORTAL_LAYER
        } else {
            unbound_widgets::scroll::SCROLL_LAYER
        };
        let sb_z = entry
            .z_base
            .saturating_add(if i32::from(entry.z_base) >= PORTAL_Z_BASE {
                56
            } else {
                740
            });
        let area = LogicalViewportArea {
            id: *viewport_key,
            viewport: rect,
            scroll_ratio: config.scroll_ratio,
            viewport_fraction: config.viewport_fraction,
            min_thumb_px: config.min_thumb_px,
            axis: config.axis,
            scrollbar_visibility: config.scrollbar_visibility,
            scrollbar_style: config.scrollbar_style,
            overscroll_behavior: config.overscroll_behavior,
            persistence: config.persistence.clone(),
            content_ready: config.content_ready,
            z: sb_z,
            layer: sv_layer,
            clip_idx: None,
            synthesize_scrollbar: true,
        };
        let mut bar_desc = area.scrollbar_desc();
        let is_dragging = {
            let mut store = self.widget_state.borrow_mut();
            let st = store
                .use_state_or_init::<unbound_widgets::LogicalScrollbar>(*viewport_key, || {
                    unbound_widgets::LogicalScrollbar::from_desc(&bar_desc)
                });
            st.sync_from_desc(&bar_desc);
            st.is_dragging()
        };
        let sb_thumb = unbound_widgets::scrollbar_thumb_node(*viewport_key, config.axis);
        let sb_track = unbound_widgets::scrollbar_track_node(*viewport_key, config.axis);
        let pointer_on_bar =
            bar_desc.is_overflowing() && bar_desc.track_rect().contains_point(self.ctx.pointer);
        bar_desc.dragging =
            is_dragging || self.ctx.pressed == Some(sb_thumb) || self.ctx.pressed == Some(sb_track);
        bar_desc.hovered = pointer_on_bar
            || self.ctx.hovered == Some(sb_thumb)
            || self.ctx.hovered == Some(sb_track);
        bar_desc.disabled = ctx.state.disabled;

        self.logical_viewports.push(area);

        // 注册视口本身命中热区，使滚轮与命中路径能解析到虚拟视口节点。
        let viewport_hit_z = u32::from(entry.z_base.saturating_add(*viewport_depth_z));
        let vp_out = unbound_widgets::WidgetOutput {
            hit: Some(unbound_input::HitRegion::new(
                *viewport_key,
                sv_layer,
                viewport_hit_z,
                rect,
            )),
            ..Default::default()
        };
        self.collector.push(*viewport_key, vp_out);

        // 发射 `f64` 逻辑叠加滚动条（受视口同级 z_guard 保护）。
        let bar_out = unbound_widgets::emit_logical_scrollbar(*viewport_key, &bar_desc);
        bar_out.push_into(&mut self.collector, *viewport_key);

        // 仅压入滚动视口裁剪，不压入内容平移矩阵：子节点直接布局于 `[0, viewport]` 小 `f32` 坐标空间。
        let clip = unbound_gpu::GpuClipNode::from_aabb(rect.to_min_max_array());
        self.collector.push_scroll_clip(clip, rect);
    }

    /// 收口本帧全部 `ScrollableArea`、虚拟视口、叠加滚动条、自动滚动锚点与子菜单状态。
    #[inline(never)]
    pub(super) fn finalize_scroll_areas_and_overlays(&mut self) {
        // 统一收口本帧全部 `ScrollableArea`（涵盖 `WidgetOutput`、壳层显式注册与声明式容器）。
        let collected_areas = self.collector.take_scroll_areas();
        for mut area in collected_areas {
            if let Some(existing) = self.scroll_areas.iter_mut().find(|a| a.id == area.id) {
                if matches!(
                    existing.persistence,
                    unbound_widgets::ScrollPersistence::Persist(_)
                ) && matches!(
                    area.persistence,
                    unbound_widgets::ScrollPersistence::Ephemeral
                ) {
                    area.persistence = existing.persistence.clone();
                }
                *existing = area;
            } else {
                self.scroll_areas.push(area);
            }
        }
        if self.flush_scroll_commands() {
            self.force_rebuild = true;
        }
        // 自动边界 Clamp + 惰性回收消失的区域 + 统一合成 Win11 叠加滚动条。
        let now_ms = self.now_ms();
        let mut active_ids = FxHashSet::default();
        let mut clamped_any = false;
        let areas_snapshot = self.scroll_areas.clone();
        for area in &areas_snapshot {
            active_ids.insert(area.id);
            self.managed_scroll_area_persistence
                .insert(area.id, area.persistence.clone());
            let desc = area.to_scroll_view_desc();
            let state_snapshot = {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                    area.id,
                    unbound_widgets::ScrollState::new,
                );
                if st.clamp_to(&desc) {
                    clamped_any = true;
                }
                if self
                    .scroll_persistence
                    .resolve_frame_area(area, &desc, st, now_ms)
                {
                    clamped_any = true;
                }
                st.clone()
            };
            if area.synthesize_scrollbar {
                let bars = unbound_widgets::synthesize_scrollable_area_scrollbars(
                    area,
                    &state_snapshot,
                    self.ctx.hovered,
                    self.ctx.pressed,
                    self.ctx.pointer,
                );
                self.collector
                    .set_active_z_guard(Some((area.z, crate::z_band_for_base(area.z))));
                for bar in bars {
                    bar.push_into(&mut self.collector, area.id);
                }
                self.collector.set_active_z_guard(None);
            }
        }
        let mut restored_logical_events: Vec<(u64, unbound_widgets::ScrollbarAxis, f64)> =
            Vec::new();
        let logical_snapshot = self.logical_viewports.clone();
        for area in &logical_snapshot {
            active_ids.insert(area.id);
            self.managed_scroll_area_persistence
                .insert(area.id, area.persistence.clone());
            let is_overflowing = area.viewport_fraction < 1.0 && !area.viewport.is_empty();
            if let Some(restored_ratio) = self.scroll_persistence.resolve_frame_logical_viewport(
                area.id,
                &area.persistence,
                area.scroll_ratio,
                is_overflowing,
                area.content_ready,
                now_ms,
            ) {
                restored_logical_events.push((area.id, area.axis, restored_ratio));
                clamped_any = true;
            }
        }
        for (target, axis, ratio) in restored_logical_events {
            let dirty = self.dispatch(AppEvent::LogicalScrollRatioChanged {
                target,
                axis,
                ratio,
                source: LogicalScrollSource::PersistenceRestore,
            });
            if dirty != DirtyFlags::NONE {
                self.mark(dirty);
            }
        }
        if clamped_any {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if !self.window_content_overlay.is_occluding_background() {
            let stale_ids: Vec<u64> = self
                .managed_scroll_area_persistence
                .keys()
                .copied()
                .filter(|id| !active_ids.contains(id))
                .collect();
            if !stale_ids.is_empty() {
                let mut store = self.widget_state.borrow_mut();
                for stale_id in stale_ids {
                    let is_ephemeral = matches!(
                        self.managed_scroll_area_persistence.get(&stale_id),
                        None | Some(unbound_widgets::ScrollPersistence::Ephemeral)
                    );
                    if is_ephemeral {
                        self.managed_scroll_area_persistence.remove(&stale_id);
                        if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(stale_id) {
                            st.end_drag();
                            let zero = unbound_widgets::ScrollViewDesc::new(Rect::ZERO, Vec2::ZERO);
                            st.jump_to(&zero, Vec2::ZERO);
                        }
                        if let Some(st) =
                            store.get_mut::<unbound_widgets::LogicalScrollbar>(stale_id)
                        {
                            st.end_drag();
                            st.set_scroll_ratio(0.0);
                        }
                    } else {
                        if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(stale_id) {
                            st.end_drag();
                        }
                        if let Some(st) =
                            store.get_mut::<unbound_widgets::LogicalScrollbar>(stale_id)
                        {
                            st.end_drag();
                        }
                        // 持久化（Persist）滚动区在切换标签页或暂隐期间保留原偏移，防止帧末回收清空状态。
                        store.retain_key(stale_id);
                    }
                }
            }
        }
        if let Some(session) = self.auto_scroll {
            let anchor_out = unbound_widgets::build_auto_scroll_anchor_output(
                session.anchor,
                session.axes,
                u16::MAX - 10,
            );
            self.collector
                .push(session.scroll_key ^ 0x4155_544F_5343_524C, anchor_out);
        }
        *self.ctx.scroll_areas.borrow_mut() = self.scroll_areas.clone();
        *self.ctx.logical_viewports.borrow_mut() = self.logical_viewports.clone();
        if !self.context_menu_submenu_paths.is_empty()
            || !self.context_menu_lazy_dispatched.is_empty()
            || !self.context_menu_hover_popovers.is_empty()
            || !self.context_menu_hover_sessions.is_empty()
        {
            let active_owners: FxHashSet<u64> = self
                .active_context_menus
                .iter()
                .map(|m| m.owner_key)
                .collect();
            self.context_menu_submenu_paths
                .retain(|owner, _| active_owners.contains(owner));
            self.context_menu_lazy_dispatched
                .retain(|owner, _| active_owners.contains(owner));
            self.context_menu_hover_popovers
                .retain(|owner, _| active_owners.contains(owner));
            self.context_menu_hover_sessions
                .retain(|owner, _| active_owners.contains(owner));
        }
    }
}
