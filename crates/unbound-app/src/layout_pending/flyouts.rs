use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::Dim;
use unbound_math::{Rect, Vec2};
use unbound_theme::SurfaceOverride;
use unbound_widgets::Placement;
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayoutConfig, AvoidanceRole, ExclusionZone,
};
use unbound_widgets::overlay::{OverlayKind, POPUP_GAP, place_adaptive_popup};
use unbound_world::{NodeId, UiWorld};

use super::ZResolver;
use super::popup_fit::{
    clamp_active_resize_min, measure_subtree_content_fit, needs_single_axis_relayout,
    solve_popup_subtree, translate_subtree,
};
use crate::flyout::{
    ActiveResizableFlyout, DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutExtent, FlyoutPlacement, FlyoutSizing,
    FrameExclusionZoneDecl, PendingFlyoutPlacement, resolve_flyout_surface_override,
};
use crate::persistence::AxisDesiredSize;
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, ResolvedResizeBounds,
    compute_handle_rects,
};
use crate::{AppRuntime, Application, DirtyFlags, PendingWidget, WidgetSpec};

struct PreparedFlyout {
    effective_safe: Rect,
    content_fit: Vec2,
    target_size: Vec2,
    current_node_size: Vec2,
    bounds: Option<ResolvedResizeBounds>,
    has_user_desired: bool,
}

impl<A: Application> AppRuntime<A> {
    #[inline(never)]
    pub(super) fn resolve_frame_avoidance_exclusion_zones(&mut self) {
        let decls = core::mem::take(&mut self.pending_frame_exclusion_zones);
        let mut resolved = Vec::with_capacity(decls.len());
        for decl in decls {
            match decl {
                FrameExclusionZoneDecl::Static(zone) => {
                    if !zone.rect.is_empty() && zone.rect.is_finite() {
                        resolved.push(zone);
                    }
                }
                FrameExclusionZoneDecl::NodeKey { node_key, gap } => {
                    if let Some(rect) = self.resolve_live_anchor_rect(node_key)
                        && !rect.is_empty()
                        && rect.is_finite()
                    {
                        let mut zone = ExclusionZone::new(rect);
                        if let Some(g) = gap {
                            zone = zone.with_gap(g);
                        }
                        resolved.push(zone);
                    }
                }
            }
        }
        self.avoidance_session.set_frame_exclusion_zones(resolved);
    }

    #[inline(never)]
    pub(super) fn resolve_adaptive_flyouts_and_batch_split_z(
        &mut self,
        font_scale: f32,
    ) -> FxHashSet<NodeId> {
        self.flyout_subtree_relayout_count = 0;
        self.pending_flyout_auto_focus_scopes.clear();
        self.active_resizable_flyouts.clear();
        self.pending_backdrop_split_z.clear();
        let raw_dt_sec = core::mem::take(&mut self.pending_avoidance_dt_sec);
        let placements = core::mem::take(&mut self.pending_flyout_placements);
        let declarative_overlay_nodes =
            core::mem::take(&mut self.pending_declarative_overlay_nodes);
        let has_select_popups = !self.active_select_popups.is_empty();
        if placements.is_empty() && declarative_overlay_nodes.is_empty() && !has_select_popups {
            self.has_active_avoidance_animations = false;
            return FxHashSet::default();
        }

        let viewport_rect = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let runtime_resizing = self.avoidance_session.is_resizing();

        let mut surviving = Vec::with_capacity(placements.len());
        let mut surviving_flyout_keys: FxHashSet<u64> = FxHashSet::default();
        for p in placements {
            if self.overlays.stack().contains(p.overlay_key)
                && self.world.get(p.overlay_node).is_some()
            {
                surviving_flyout_keys.insert(p.overlay_key);
                surviving.push(p);
            }
        }
        let mut declarative_surviving: Vec<(u64, NodeId, OverlayKind, Option<u64>, Rect)> =
            Vec::new();
        if !declarative_overlay_nodes.is_empty() {
            let active_wco_key = self.window_content_overlay.active().map(|a| a.key);
            let mut seen_decl_keys: FxHashSet<u64> = FxHashSet::default();
            for (overlay_key, overlay_node) in declarative_overlay_nodes {
                if active_wco_key == Some(overlay_key)
                    || surviving_flyout_keys.contains(&overlay_key)
                    || !seen_decl_keys.insert(overlay_key)
                    || self.world.get(overlay_node).is_none()
                {
                    continue;
                }
                let Some(entry) = self
                    .overlays
                    .stack()
                    .entries()
                    .iter()
                    .find(|e| e.node == overlay_key)
                else {
                    continue;
                };
                let bounds = self.world.get(overlay_node).map_or(entry.bounds, |n| {
                    if n.world_rect.is_empty() {
                        entry.bounds
                    } else {
                        n.world_rect
                    }
                });
                declarative_surviving.push((
                    overlay_key,
                    overlay_node,
                    entry.kind,
                    entry.parent_overlay,
                    bounds,
                ));
            }
        }
        if surviving.is_empty() && declarative_surviving.is_empty() && !has_select_popups {
            self.has_active_avoidance_animations = false;
            return FxHashSet::default();
        }

        let mut prepared: Vec<PreparedFlyout> = Vec::with_capacity(surviving.len());
        for p in &surviving {
            let measured_rect = self
                .world
                .get(p.overlay_node)
                .map_or(Rect::ZERO, |n| n.world_rect);
            let measured_size = Vec2::new(
                measured_rect.width().max(1.0),
                measured_rect.height().max(1.0),
            );
            let margin = sanitize_margin(p.safe_margin);
            let bounds_rect =
                crate::flyout::resolve_constraint_bounds(viewport_rect, p.constrain_to_rect);
            let excl_safe = self
                .avoidance_session
                .compute_safe_viewport(bounds_rect, margin);
            let effective_safe = merge_safe_viewport_with_margin(bounds_rect, excl_safe, margin);
            let content_fit =
                measure_flyout_content_fit(&self.world, &self.pending, p, measured_size);
            let default_rendered_size = self.estimate_default_rendered_size(
                p,
                measured_rect,
                measured_size,
                effective_safe,
            );

            let mut target_size = measured_size;
            let mut current_node_size = measured_size;
            let mut bounds = None;
            let mut has_user_desired = false;

            if let Some(ref spec) = p.resizable {
                let mut resolved =
                    spec.resolve_bounds(content_fit, default_rendered_size, effective_safe.size);
                if let Some(active) = self.popup_resize_session.active()
                    && active.popup_key == p.overlay_key
                {
                    clamp_active_resize_min(&mut resolved, active.bounds.min, active.start_size);
                }
                let clamped_desired = self
                    .resolve_popup_desired_size(p.overlay_key, spec)
                    .and_then(|d| resolved.clamp_axis_desired(d).validated());

                if let Some(desired_axes) = clamped_desired {
                    has_user_desired = true;
                    match (desired_axes.width, desired_axes.height) {
                        (Some(eff_w), Some(eff_h)) => {
                            target_size = Vec2::new(eff_w, eff_h);
                        }
                        (Some(_), None) | (None, Some(_)) => {
                            if needs_single_axis_relayout(
                                desired_axes,
                                measured_size,
                                effective_safe.size,
                            ) {
                                apply_single_axis_relayout_desc(
                                    &mut self.world,
                                    p.overlay_node,
                                    p.sizing,
                                    desired_axes,
                                    effective_safe.size,
                                );
                                solve_popup_subtree(
                                    &mut self.layout,
                                    &mut self.world,
                                    &mut self.text_engine,
                                    &self.pending,
                                    p.pending_range,
                                    p.overlay_node,
                                    self.ctx.viewport,
                                    effective_safe.size,
                                    font_scale,
                                );
                                self.flyout_subtree_relayout_count =
                                    self.flyout_subtree_relayout_count.saturating_add(1);
                                let relaid_size =
                                    self.world.get(p.overlay_node).map_or(measured_size, |n| {
                                        Vec2::new(
                                            n.world_rect.width().max(1.0),
                                            n.world_rect.height().max(1.0),
                                        )
                                    });
                                target_size = relaid_size;
                                current_node_size = relaid_size;
                            } else {
                                target_size = Vec2::new(
                                    desired_axes.width.unwrap_or(measured_size.x),
                                    desired_axes.height.unwrap_or(measured_size.y),
                                );
                            }
                        }
                        (None, None) => {}
                    }
                }
                bounds = Some(resolved);
            }

            prepared.push(PreparedFlyout {
                effective_safe,
                content_fit,
                target_size,
                current_node_size,
                bounds,
                has_user_desired,
            });
        }

        let mut avoidance_rects: FxHashMap<u64, Rect> = FxHashMap::default();
        let mut suspended_keys: FxHashSet<u64> = FxHashSet::default();
        let mut avoidance_items: Vec<AvoidanceItem> = Vec::new();
        let mut effective_safe_margin: Option<f32> = None;

        for (p, prep) in surviving.iter().zip(prepared.iter()) {
            if let (Some(avoid_cfg), FlyoutPlacement::Floating { origin }) =
                (&p.avoidance, p.placement)
            {
                let margin = sanitize_margin(p.safe_margin);
                effective_safe_margin =
                    Some(effective_safe_margin.map_or(margin, |cur| cur.max(margin)));
                let desired = Rect::new(
                    origin.x,
                    origin.y,
                    prep.target_size.x.max(1.0),
                    prep.target_size.y.max(1.0),
                );
                let min_sz = if !prep.has_user_desired && p.resizable.is_some() {
                    let sizing_min = p.sizing.min_size(prep.effective_safe.size);
                    let spec_min = p.resolved_min_size(prep.effective_safe.size);
                    Vec2::new(sizing_min.x.min(spec_min.x), sizing_min.y.min(spec_min.y))
                } else {
                    p.resolved_min_size(prep.effective_safe.size)
                };
                let mut item = avoid_cfg.to_avoidance_item(p.overlay_key, desired, Some(min_sz));
                if self.is_popup_resizing_node(p.overlay_key) {
                    item.role = AvoidanceRole::Dragging;
                }
                avoidance_items.push(item);
            }
        }

        if !avoidance_items.is_empty() {
            let safe_area = inset_viewport(
                viewport_rect,
                effective_safe_margin.unwrap_or(DEFAULT_FLYOUT_SAFE_MARGIN),
            );
            let cfg = AvoidanceLayoutConfig::new(safe_area);
            let now_ms = self.now_ms();
            let policy = self.ctx.motion_policy;
            let dt_sec = raw_dt_sec.clamp(0.0, 0.25);
            let out = self
                .avoidance_session
                .solve(&avoidance_items, &cfg, now_ms, dt_sec, policy);
            self.has_active_avoidance_animations = out.animating;
            if out.animating {
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            for item in &out.solution.items {
                if item.is_suspended() {
                    suspended_keys.insert(item.id);
                } else {
                    let anim_rect = if self.is_popup_resizing_node(item.id) {
                        item.resolved_rect
                    } else {
                        self.avoidance_session
                            .animated_rect_of(item.id)
                            .unwrap_or(item.resolved_rect)
                    };
                    avoidance_rects.insert(item.id, anim_rect);
                }
            }
        } else {
            self.has_active_avoidance_animations = false;
        }

        let mut suspended_nodes: FxHashSet<NodeId> = FxHashSet::default();
        let mut active_surviving: Vec<(
            &PendingFlyoutPlacement,
            Rect,
            Option<Placement>,
            Option<ResolvedResizeBounds>,
        )> = Vec::with_capacity(surviving.len());

        for (p, prep) in surviving.iter().zip(prepared.iter()) {
            if suspended_keys.contains(&p.overlay_key) {
                zero_and_collect_subtree(&mut self.world, p.overlay_node, &mut suspended_nodes);
                let _ = self.overlays.set_entry_bounds(p.overlay_key, Rect::ZERO);
                continue;
            }
            if let Some(scope_id) = p.auto_focus_scope {
                self.pending_flyout_auto_focus_scopes
                    .push((p.overlay_key, scope_id));
            }

            let Some(current_rect) = self.world.get(p.overlay_node).map(|n| n.world_rect) else {
                continue;
            };
            let min_size = p.resolved_min_size(prep.effective_safe.size);

            let (placed_rect, chosen_anchored_placement) = match p.placement {
                FlyoutPlacement::Anchored {
                    anchor_key,
                    placement,
                    gap,
                } => {
                    if let Some(anchor_rect) = self.resolve_live_anchor_rect(anchor_key) {
                        let effective_anchor = adjust_anchor_for_gap(anchor_rect, placement, gap);
                        let placed = place_adaptive_popup(
                            effective_anchor,
                            prep.target_size,
                            min_size,
                            prep.effective_safe,
                            placement,
                            0.0,
                        );
                        (placed.rect, Some(placed.chosen_placement))
                    } else {
                        (
                            clamp_floating_to_safe(
                                Rect::new(
                                    current_rect.origin.x,
                                    current_rect.origin.y,
                                    prep.target_size.x,
                                    prep.target_size.y,
                                ),
                                prep.effective_safe,
                            ),
                            Some(placement),
                        )
                    }
                }
                FlyoutPlacement::Floating { origin } => {
                    let rect = if let Some(&solved_rect) = avoidance_rects.get(&p.overlay_key) {
                        if p.constrain_to_rect.is_some() {
                            clamp_floating_to_safe(solved_rect, prep.effective_safe)
                        } else {
                            solved_rect
                        }
                    } else {
                        clamp_floating_to_safe(
                            Rect::new(origin.x, origin.y, prep.target_size.x, prep.target_size.y),
                            prep.effective_safe,
                        )
                    };
                    (rect, None)
                }
            };

            let needs_relayout = (placed_rect.width() - prep.current_node_size.x).abs() > 0.5
                || (placed_rect.height() - prep.current_node_size.y).abs() > 0.5;

            if !needs_relayout {
                let delta = placed_rect.origin - current_rect.origin;
                translate_subtree(&mut self.world, p.overlay_node, delta);
            } else {
                if let Some(mut desc) = self.world.get(p.overlay_node).map(|n| n.desc) {
                    let final_w = placed_rect.width().max(1.0);
                    let final_h = placed_rect.height().max(1.0);
                    desc.width = Dim::px(final_w);
                    desc.height = Dim::px(final_h);
                    desc.min_width = Dim::px(0.0);
                    desc.min_height = Dim::px(0.0);
                    desc.max_width = Dim::px(final_w);
                    desc.max_height = Dim::px(final_h);
                    self.world.set_desc(p.overlay_node, desc);
                }
                solve_popup_subtree(
                    &mut self.layout,
                    &mut self.world,
                    &mut self.text_engine,
                    &self.pending,
                    p.pending_range,
                    p.overlay_node,
                    self.ctx.viewport,
                    prep.effective_safe.size,
                    font_scale,
                );
                if let Some(new_origin) =
                    self.world.get(p.overlay_node).map(|n| n.world_rect.origin)
                {
                    let delta = placed_rect.origin - new_origin;
                    translate_subtree(&mut self.world, p.overlay_node, delta);
                }
                self.flyout_subtree_relayout_count =
                    self.flyout_subtree_relayout_count.saturating_add(1);
            }

            let final_rect = self
                .world
                .get(p.overlay_node)
                .map_or(placed_rect, |n| n.world_rect);
            let _ = self.overlays.set_entry_bounds(p.overlay_key, final_rect);

            let final_bounds = p.resizable.as_ref().map(|spec| {
                let b = if !prep.has_user_desired {
                    spec.resolve_bounds(prep.content_fit, final_rect.size, prep.effective_safe.size)
                } else {
                    prep.bounds.unwrap_or_else(|| {
                        spec.resolve_bounds(
                            prep.content_fit,
                            final_rect.size,
                            prep.effective_safe.size,
                        )
                    })
                };
                if let Some(active) = self.popup_resize_session.active()
                    && active.popup_key == p.overlay_key
                {
                    let safe_bounds = ResolvedResizeBounds {
                        min: b.min.min(active.start_size).min(b.max),
                        max: b.max,
                        default_size: b.default_size,
                    };
                    self.popup_resize_session
                        .update_bounds(p.overlay_key, safe_bounds);
                    safe_bounds
                } else {
                    b
                }
            });

            active_surviving.push((p, final_rect, chosen_anchored_placement, final_bounds));
        }

        let stack_order: FxHashMap<u64, usize> = self
            .overlays
            .stack()
            .entries()
            .iter()
            .enumerate()
            .map(|(idx, e)| (e.node, idx))
            .collect();
        enum PendingAllocItem {
            Flyout(usize),
            Declarative(usize),
        }
        let mut alloc_items: Vec<(usize, usize, PendingAllocItem)> =
            Vec::with_capacity(active_surviving.len() + declarative_surviving.len());
        for (idx, (p, _, _, _)) in active_surviving.iter().enumerate() {
            let order = stack_order
                .get(&p.overlay_key)
                .copied()
                .unwrap_or(usize::MAX);
            alloc_items.push((order, idx, PendingAllocItem::Flyout(idx)));
        }
        let decl_order_offset = active_surviving.len();
        for (idx, (overlay_key, _, _, _, _)) in declarative_surviving.iter().enumerate() {
            let order = stack_order.get(overlay_key).copied().unwrap_or(usize::MAX);
            alloc_items.push((
                order,
                decl_order_offset + idx,
                PendingAllocItem::Declarative(idx),
            ));
        }
        alloc_items.sort_by_key(|&(order, tie, _)| (order, tie));

        let mut allocator = crate::layer_allocator::LayerAllocator::new();
        let mut registered_overlay_keys: FxHashSet<u64> = FxHashSet::default();
        for (_, _, item) in alloc_items {
            match item {
                PendingAllocItem::Flyout(idx) => {
                    let (p, final_rect, _, _) = &active_surviving[idx];
                    let (tier, slot) =
                        crate::layer_allocator::LayerAllocator::tier_and_slot_for_overlay_kind(
                            p.kind,
                            p.z_band_override,
                        );
                    let wants_backdrop = p.explicit_surface_override.is_none();
                    allocator.register(
                        p.overlay_key,
                        crate::layer_allocator::AllocationInput::new(tier, slot)
                            .with_owner(p.parent_overlay)
                            .with_bounds(*final_rect)
                            .with_backdrop(wants_backdrop),
                    );
                    registered_overlay_keys.insert(p.overlay_key);
                }
                PendingAllocItem::Declarative(idx) => {
                    let (overlay_key, _, kind, parent_overlay, bounds) = declarative_surviving[idx];
                    let (tier, slot) =
                        crate::layer_allocator::LayerAllocator::tier_and_slot_for_overlay_kind(
                            kind, None,
                        );
                    allocator.register(
                        overlay_key,
                        crate::layer_allocator::AllocationInput::new(tier, slot)
                            .with_owner(parent_overlay)
                            .with_bounds(bounds)
                            .with_backdrop(false),
                    );
                    registered_overlay_keys.insert(overlay_key);
                }
            }
        }
        let mut seeded_modal_owners: FxHashSet<u64> = FxHashSet::default();
        for select_popup in &self.active_select_popups {
            if let Some(owner) = select_popup.owner_key
                && !registered_overlay_keys.contains(&owner)
                && seeded_modal_owners.insert(owner)
                && self
                    .overlays
                    .stack()
                    .entries()
                    .iter()
                    .any(|e| e.node == owner && e.kind == OverlayKind::Modal)
            {
                let (modal_tier, modal_slot) =
                    crate::layer_allocator::LayerAllocator::tier_and_slot_for_overlay_kind(
                        OverlayKind::Modal,
                        None,
                    );
                allocator.register(
                    owner,
                    crate::layer_allocator::AllocationInput::new(modal_tier, modal_slot),
                );
            }
            allocator.register(
                select_popup.popup_key,
                crate::layer_allocator::AllocationInput::new(
                    unbound_abi::LayerTier::TransientPopup,
                    unbound_abi::LocalSlot::Body,
                )
                .with_owner(select_popup.owner_key)
                .with_bounds(select_popup.bounds)
                .with_backdrop(true),
            );
        }
        let mut extra_allocated_keys: Vec<u64> = Vec::new();
        for bar in &self.active_address_bars {
            if bar.active && bar.dropdown_rect != Rect::ZERO {
                let dd_key = unbound_widgets::address_bar_dropdown_overlay_key(bar.bar_key);
                if !registered_overlay_keys.contains(&dd_key) {
                    allocator.register(
                        dd_key,
                        crate::layer_allocator::AllocationInput::new(
                            unbound_abi::LayerTier::TransientPopup,
                            unbound_abi::LocalSlot::Body,
                        )
                        .with_bounds(bar.dropdown_rect)
                        .with_backdrop(false),
                    );
                    extra_allocated_keys.push(dd_key);
                }
                if bar.shortcut_popover.open {
                    let pop_key = unbound_widgets::input_dropdown_shortcut_popover_key(dd_key);
                    if !registered_overlay_keys.contains(&pop_key) {
                        allocator.register(
                            pop_key,
                            crate::layer_allocator::AllocationInput::new(
                                unbound_abi::LayerTier::TransientPopup,
                                unbound_abi::LocalSlot::Body,
                            )
                            .with_owner(Some(dd_key))
                            .with_bounds(bar.shortcut_popover.popover_rect)
                            .with_backdrop(false),
                        );
                        extra_allocated_keys.push(pop_key);
                    }
                }
            }
        }
        for sb in &self.active_search_boxes {
            if sb.dropdown_rect != Rect::ZERO && !registered_overlay_keys.contains(&sb.box_key) {
                allocator.register(
                    sb.box_key,
                    crate::layer_allocator::AllocationInput::new(
                        unbound_abi::LayerTier::TransientPopup,
                        unbound_abi::LocalSlot::Body,
                    )
                    .with_bounds(sb.dropdown_rect)
                    .with_backdrop(false),
                );
                extra_allocated_keys.push(sb.box_key);
                if sb.shortcut_popover.open {
                    let pop_key = unbound_widgets::input_dropdown_shortcut_popover_key(sb.box_key);
                    if !registered_overlay_keys.contains(&pop_key) {
                        allocator.register(
                            pop_key,
                            crate::layer_allocator::AllocationInput::new(
                                unbound_abi::LayerTier::TransientPopup,
                                unbound_abi::LocalSlot::Body,
                            )
                            .with_owner(Some(sb.box_key))
                            .with_bounds(sb.shortcut_popover.popover_rect)
                            .with_backdrop(false),
                        );
                        extra_allocated_keys.push(pop_key);
                    }
                }
            }
        }
        if let Some(wco) = self.window_content_overlay.active()
            && !registered_overlay_keys.contains(&wco.key)
        {
            allocator.register(
                wco.key,
                crate::layer_allocator::AllocationInput::new(
                    unbound_abi::LayerTier::ImmersiveStage,
                    unbound_abi::LocalSlot::Body,
                )
                .with_bounds(wco.bounds)
                .with_backdrop(false),
            );
        }
        let layer_plan = match allocator.allocate() {
            Ok(plan) => plan,
            Err(overflow) => {
                tracing::error!(%overflow, "LayerAllocator overflow invariant violated during overlay allocation");
                debug_assert!(
                    false,
                    "LayerAllocator overflow invariant violated: {overflow}"
                );
                return suspended_nodes;
            }
        };

        let mut node_batch_map: FxHashMap<NodeId, (u16, Option<Option<SurfaceOverride>>)> =
            FxHashMap::default();
        let mut popup_slide_map: FxHashMap<u64, (Rect, unbound_anim::SlideEdge)> =
            FxHashMap::default();
        for (p, final_rect, chosen_anchored_placement, final_bounds) in &active_surviving {
            let Some(plan_entry) = layer_plan.get(p.overlay_key) else {
                continue;
            };
            let rendered_in_native_popup =
                self.detached_native_popup_overlays.contains(&p.overlay_key);
            let is_dragging =
                p.is_dragging_or_resizing || self.is_popup_resizing_node(p.overlay_key);
            let effective_tier_rank = if plan_entry.backdrop_degraded {
                unbound_gpu::MAX_BACKDROP_TIERS
            } else {
                0
            };
            let resolved_override = resolve_flyout_surface_override(
                p.explicit_surface_override,
                effective_tier_rank,
                is_dragging,
                runtime_resizing,
                rendered_in_native_popup,
            );
            let final_batched_z = plan_entry.packed_z.raw();
            if let Some(split_z) = plan_entry.backdrop_split_z {
                self.pending_backdrop_split_z.insert(p.overlay_key, split_z);
            }
            if let Some(node) = self.world.get_mut(p.overlay_node) {
                node.desc.z_index = i32::from(final_batched_z);
            }
            node_batch_map.insert(p.overlay_node, (final_batched_z, Some(resolved_override)));
            if p.motion == unbound_widgets::OverlayMotionKind::PopupSlide {
                popup_slide_map.insert(
                    p.overlay_key,
                    (
                        *final_rect,
                        crate::overlay_motion::slide_edge_from_placement(
                            *chosen_anchored_placement,
                        ),
                    ),
                );
            }

            if p.kind != OverlayKind::Tooltip
                && let (Some(spec), Some(bounds)) = (&p.resizable, *final_bounds)
            {
                let handle_mask = match chosen_anchored_placement {
                    Some(placement) => spec.edges.resolve_mask_for_anchored(*placement),
                    None => spec.edges.resolve_mask_for_floating(),
                };
                if handle_mask != 0 {
                    for (handle, handle_rect) in compute_handle_rects(
                        *final_rect,
                        handle_mask,
                        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
                        DEFAULT_RESIZE_CORNER_SIZE_DP,
                    ) {
                        let handle_key = handle.handle_node_key(p.overlay_key);
                        let handle_z = u32::from(ZResolver::resolve_resize_handle(
                            final_batched_z,
                            handle.is_corner(),
                        ));
                        self.collector.regions.push(
                            unbound_input::HitRegion::new(
                                handle_key,
                                unbound_input::HitLayer::from_z(final_batched_z),
                                handle_z,
                                handle_rect,
                            )
                            .with_cursor(handle.cursor()),
                        );
                        self.collector.hit_owners.push((handle_key, p.overlay_key));
                    }
                    self.active_resizable_flyouts.push(ActiveResizableFlyout {
                        overlay_key: p.overlay_key,
                        spec: spec.clone(),
                        rect: *final_rect,
                        handle_mask,
                        bounds,
                    });
                }
            }
        }

        for (overlay_key, overlay_node, _, _, _) in &declarative_surviving {
            let Some(plan_entry) = layer_plan.get(*overlay_key) else {
                continue;
            };
            let final_batched_z = plan_entry.packed_z.raw();
            if let Some(split_z) = plan_entry.backdrop_split_z {
                self.pending_backdrop_split_z.insert(*overlay_key, split_z);
            }
            if let Some(node) = self.world.get_mut(*overlay_node) {
                node.desc.z_index = i32::from(final_batched_z);
            }
            node_batch_map.insert(*overlay_node, (final_batched_z, None));
        }

        for select_popup in &mut self.active_select_popups {
            let Some(plan_entry) = layer_plan.get(select_popup.popup_key) else {
                continue;
            };
            let final_z = plan_entry.packed_z.raw();
            select_popup.popup_z = final_z;
            let effective_tier_rank = if plan_entry.backdrop_degraded {
                unbound_gpu::MAX_BACKDROP_TIERS
            } else {
                0
            };
            let resolved_override = resolve_flyout_surface_override(
                None,
                effective_tier_rank,
                false,
                runtime_resizing,
                false,
            );
            node_batch_map.insert(select_popup.popup_node, (final_z, Some(resolved_override)));
        }

        if !extra_allocated_keys.is_empty() {
            let mut key_batch_map: FxHashMap<u64, (u16, Option<Option<SurfaceOverride>>)> =
                FxHashMap::default();
            for key in extra_allocated_keys {
                let Some(plan_entry) = layer_plan.get(key) else {
                    continue;
                };
                let final_z = plan_entry.packed_z.raw();
                if let Some(split_z) = plan_entry.backdrop_split_z {
                    self.pending_backdrop_split_z.insert(key, split_z);
                }
                let effective_tier_rank = if plan_entry.backdrop_degraded {
                    unbound_gpu::MAX_BACKDROP_TIERS
                } else {
                    0
                };
                let resolved_override = resolve_flyout_surface_override(
                    None,
                    effective_tier_rank,
                    false,
                    runtime_resizing,
                    false,
                );
                key_batch_map.insert(key, (final_z, Some(resolved_override)));
            }
            if !key_batch_map.is_empty() {
                for entry in &self.pending {
                    if let Some(&batch) = key_batch_map.get(&entry.key) {
                        node_batch_map.entry(entry.node).or_insert(batch);
                    }
                }
            }
        }

        type OverlayBatchEntry = (u16, Option<Option<SurfaceOverride>>);
        let mut expanded_batch_map: FxHashMap<NodeId, OverlayBatchEntry> = node_batch_map.clone();
        let mut propagate_stack: Vec<(NodeId, OverlayBatchEntry)> = node_batch_map
            .iter()
            .map(|(&node, &batch)| (node, batch))
            .collect();
        while let Some((node_id, batch)) = propagate_stack.pop() {
            for child in self.world.children(node_id) {
                if node_batch_map.contains_key(&child) {
                    continue;
                }
                if expanded_batch_map.insert(child, batch).is_none() {
                    propagate_stack.push((child, batch));
                }
            }
        }

        for entry in &mut self.pending {
            if suspended_nodes.contains(&entry.node) {
                continue;
            }
            if let WidgetSpec::PopupSlideScopeBegin {
                panel_key,
                panel_rect,
                edge,
            } = &mut entry.spec
            {
                if let Some(plan_z) = layer_plan.z_base(*panel_key) {
                    entry.z_base = plan_z;
                }
                if let Some(&(resolved_rect, resolved_edge)) = popup_slide_map.get(panel_key) {
                    *panel_rect = resolved_rect;
                    *edge = resolved_edge;
                }
                continue;
            }
            let Some(&(batched_z, resolved_override_patch)) = expanded_batch_map.get(&entry.node)
            else {
                continue;
            };
            let prev_z_base = entry.z_base;
            entry.z_base = batched_z;
            if let WidgetSpec::SurfaceChrome(chrome) = &mut entry.spec {
                let rel_offset = if chrome.role == unbound_widgets::SurfaceRole::Dialog
                    && prev_z_base > batched_z
                {
                    prev_z_base
                        .saturating_sub(batched_z)
                        .min(ZResolver::CONTAINER_MAX_DEPTH_OFFSET)
                } else {
                    0
                };
                let resolved_z = batched_z.saturating_add(rel_offset);
                entry.z_base = resolved_z;
                chrome.z = resolved_z;
                if let Some(resolved_override) = resolved_override_patch {
                    chrome.surface_override = resolved_override;
                }
            }
        }

        suspended_nodes
    }

    fn estimate_default_rendered_size(
        &self,
        p: &PendingFlyoutPlacement,
        measured_rect: Rect,
        measured_size: Vec2,
        effective_safe: Rect,
    ) -> Vec2 {
        let min_size = p.resolved_min_size(effective_safe.size);
        match p.placement {
            FlyoutPlacement::Anchored {
                anchor_key,
                placement,
                gap,
            } => {
                if let Some(anchor_rect) = self.resolve_live_anchor_rect(anchor_key) {
                    let effective_anchor = adjust_anchor_for_gap(anchor_rect, placement, gap);
                    place_adaptive_popup(
                        effective_anchor,
                        measured_size,
                        min_size,
                        effective_safe,
                        placement,
                        0.0,
                    )
                    .rect
                    .size
                } else {
                    clamp_floating_to_safe(
                        Rect::new(
                            measured_rect.origin.x,
                            measured_rect.origin.y,
                            measured_size.x,
                            measured_size.y,
                        ),
                        effective_safe,
                    )
                    .size
                }
            }
            FlyoutPlacement::Floating { origin } => {
                clamp_floating_to_safe(
                    Rect::new(origin.x, origin.y, measured_size.x, measured_size.y),
                    effective_safe,
                )
                .size
            }
        }
    }

    pub(super) fn resolve_live_anchor_rect(&self, anchor_key: u64) -> Option<Rect> {
        if let Some(&anchor_node) = self.node_keys.get(&anchor_key) {
            if let Some(node) = self.world.get(anchor_node) {
                if !node.world_rect.is_empty() {
                    return Some(node.world_rect);
                }
            }
        }
        if let Some(rect) =
            crate::live_sub_widget_rect(&self.sub_widget_rects, self.layout_revision, anchor_key)
        {
            if !rect.is_empty() {
                return Some(rect);
            }
        }
        self.mounted_widgets
            .get(&anchor_key)
            .map(|(rect, _)| *rect)
            .filter(|rect| !rect.is_empty())
    }
}

#[inline]
fn sanitize_margin(raw: f32) -> f32 {
    if raw.is_finite() && raw >= 0.0 {
        raw
    } else {
        DEFAULT_FLYOUT_SAFE_MARGIN
    }
}

fn measure_flyout_content_fit(
    world: &UiWorld,
    pending: &[PendingWidget],
    p: &PendingFlyoutPlacement,
    measured_size: Vec2,
) -> Vec2 {
    measure_subtree_content_fit(
        world,
        pending,
        p.pending_range,
        measured_size,
        p.virtual_content_height.map(|vh| (vh, p.virtual_body_node)),
    )
}

fn apply_single_axis_relayout_desc(
    world: &mut UiWorld,
    overlay_node: NodeId,
    sizing: FlyoutSizing,
    clamped_desired: AxisDesiredSize,
    effective_safe_size: Vec2,
) {
    let Some(mut desc) = world.get(overlay_node).map(|n| n.desc) else {
        return;
    };
    let safe_w = effective_safe_size.x.max(1.0);
    let safe_h = effective_safe_size.y.max(1.0);

    if let Some(eff_w) = clamped_desired.width {
        let w = eff_w.max(1.0).min(safe_w);
        desc.width = Dim::px(w);
        desc.min_width = Dim::px(w);
        desc.max_width = Dim::px(w);
    } else {
        match sizing.width {
            FlyoutExtent::Fixed(w) => {
                let clamped = w.max(1.0).min(safe_w);
                desc.width = Dim::px(clamped);
                desc.min_width = Dim::px(0.0);
                desc.max_width = Dim::px(clamped);
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                desc.width = Dim::AUTO;
                desc.min_width = Dim::px(sizing.width.resolved_min(safe_w).min(safe_w));
                desc.max_width = Dim::px(safe_w);
            }
        }
    }

    if let Some(eff_h) = clamped_desired.height {
        let h = eff_h.max(1.0).min(safe_h);
        desc.height = Dim::px(h);
        desc.min_height = Dim::px(h);
        desc.max_height = Dim::px(h);
    } else {
        match sizing.height {
            FlyoutExtent::Fixed(h) => {
                let clamped = h.max(1.0).min(safe_h);
                desc.height = Dim::px(clamped);
                desc.min_height = Dim::px(0.0);
                desc.max_height = Dim::px(clamped);
            }
            FlyoutExtent::Auto { .. } | FlyoutExtent::Capped { .. } => {
                desc.height = Dim::AUTO;
                desc.min_height = Dim::px(sizing.height.resolved_min(safe_h).min(safe_h));
                desc.max_height = Dim::px(safe_h);
            }
        }
    }

    world.set_desc(overlay_node, desc);
}

fn inset_viewport(viewport: Rect, margin: f32) -> Rect {
    let m = if margin.is_finite() && margin > 0.0 {
        margin
    } else {
        0.0
    };
    let vw = viewport.width().max(0.0);
    let vh = viewport.height().max(0.0);
    let ix = m.min(vw * 0.5);
    let iy = m.min(vh * 0.5);
    Rect::new(
        viewport.origin.x + ix,
        viewport.origin.y + iy,
        (vw - ix * 2.0).max(0.0),
        (vh - iy * 2.0).max(0.0),
    )
}

fn adjust_anchor_for_gap(anchor: Rect, placement: Placement, gap: f32) -> Rect {
    let extra = gap - POPUP_GAP;
    if !extra.is_finite() || extra.abs() <= 1e-3 {
        return anchor;
    }
    if matches!(
        placement,
        Placement::Top
            | Placement::TopStart
            | Placement::TopEnd
            | Placement::Bottom
            | Placement::BottomStart
            | Placement::BottomEnd
    ) {
        Rect::new(
            anchor.origin.x,
            anchor.origin.y - extra,
            anchor.width(),
            (anchor.height() + extra * 2.0).max(0.0),
        )
    } else {
        Rect::new(
            anchor.origin.x - extra,
            anchor.origin.y,
            (anchor.width() + extra * 2.0).max(0.0),
            anchor.height(),
        )
    }
}

fn merge_safe_viewport_with_margin(viewport: Rect, excl_safe: Rect, margin: f32) -> Rect {
    let base_safe = inset_viewport(viewport, margin);
    let left = excl_safe.origin.x.max(base_safe.origin.x);
    let top = excl_safe.origin.y.max(base_safe.origin.y);
    let right = excl_safe.max().x.min(base_safe.max().x);
    let bottom = excl_safe.max().y.min(base_safe.max().y);
    Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

fn clamp_floating_to_safe(rect: Rect, safe: Rect) -> Rect {
    let w = rect.width().min(safe.width()).max(1.0);
    let h = rect.height().min(safe.height()).max(1.0);
    let max_x = (safe.max().x - w).max(safe.origin.x);
    let max_y = (safe.max().y - h).max(safe.origin.y);
    let x = rect.origin.x.clamp(safe.origin.x, max_x);
    let y = rect.origin.y.clamp(safe.origin.y, max_y);
    Rect::new(x, y, w, h)
}

fn zero_and_collect_subtree(world: &mut UiWorld, root: NodeId, out: &mut FxHashSet<NodeId>) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !out.insert(id) {
            continue;
        }
        if let Some(node) = world.get_mut(id) {
            node.world_rect = Rect::ZERO;
            node.rect = Rect::ZERO;
        }
        let children: Vec<NodeId> = world.children(id).collect();
        for child in children {
            stack.push(child);
        }
    }
}
