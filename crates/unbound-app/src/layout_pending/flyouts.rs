//! 统一 `Flyout` 单帧自适应测量落位、声明式排除区实时解析与非重叠同级 `split_z` 合批阶段。
//!
//! 在 `layout_pending` 首趟 Taffy 求解结束之后、图元发射循环开始之前运行：
//! 1. 先实时解析本帧声明式 [`crate::flyout::FrameExclusionZoneDecl`]（绑定 `NodeKey` 的条目直接读取
//!    Taffy 刚算出的 `world_rect`，零帧滞后），无条件刷新 `AvoidanceSession` 帧级排除区；
//! 2. 基于首趟自然测量尺寸、内部滚动区未裁切内容尺寸与扣除跨层 `ExclusionZone` 的 `effective_safe`，
//!    统一求解当帧唯一 [`crate::resizable_popup::ResolvedResizeBounds`]；对仅锁定单轴的 `Flyout`
//!    以显式 `effective_safe` 可用空间执行局部子树重排，保持未锁轴自适应跟随折行变化；
//! 3. 对配置了 `avoidance` 的自由定位 `Flyout` 使用尊重节点 `safe_margin` 的安全视口（不对贴边
//!    `ExclusionZone` 双重扣减）调用 `AvoidanceSession::solve`，传入真实 `dt_sec` 与
//!    `motion_policy.reduced_motion`，并在 `out.animating == true` 时调度重绘唤醒；
//! 4. 对判定为 `AutoSuspended` 的浮层归零其边界并返回整棵子树 `NodeId`，在图元发射阶段彻底跳过
//!    图元、命中区、滚动区与焦点注册；
//! 5. 对存活的 `Anchored` / `Floating` 浮层执行无压缩平移或单次局部子树重排，完成非重叠同级
//!    `split_z` 合批与材质降级，并基于最终矩形发射 8 向缩放热区与唯一边界记录。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::Dim;
use unbound_layout::LayoutEngine;
use unbound_math::{Rect, Vec2};
use unbound_text::TextEngine;
use unbound_theme::SurfaceOverride;
use unbound_widgets::Placement;
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayoutConfig, AvoidanceRole, ExclusionZone,
};
use unbound_widgets::overlay::{OverlayKind, POPUP_GAP, place_adaptive_popup};
use unbound_world::{NodeId, UiWorld};

use super::ZResolver;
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

/// 单个存活 `Flyout` 在首趟测量与单轴预重排后的中间状态。
struct PreparedFlyout {
    effective_safe: Rect,
    content_fit: Vec2,
    target_size: Vec2,
    current_node_size: Vec2,
    bounds: Option<ResolvedResizeBounds>,
    has_user_desired: bool,
}

impl<A: Application> AppRuntime<A> {
    /// 在 Taffy 首趟布局求解后实时解析本帧声明式排除区，并无条件刷新 `AvoidanceSession` 帧级存储。
    ///
    /// 当本帧未声明任何排除区时，同样会清空上一帧的帧级排除区（且不影响持久命令式排除区），
    /// 彻底消除障碍消失后的幽灵残留与 `NodeKey` 绑定排除区的 1 帧滞后。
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

    /// 单帧自适应落位与非重叠同级 `Flyout` `split_z` 合批主入口。
    ///
    /// 返回因 `AutoSuspended` 而被挂起的浮层子树全部 `NodeId` 集合，供后续图元发射循环彻底跳过。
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

        // 筛选本帧在浮层栈与世界树中均存活的 Flyout。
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
        // 筛选仅经由声明式 `ViewBuilder::overlay_layer` 登记、且尚未纳入 `Flyout` 通道的存活浮层。
        let mut declarative_surviving: Vec<(u64, NodeId, OverlayKind, Option<u64>, Rect)> =
            Vec::new();
        if !declarative_overlay_nodes.is_empty() {
            let mut seen_decl_keys: FxHashSet<u64> = FxHashSet::default();
            for (overlay_key, overlay_node) in declarative_overlay_nodes {
                if surviving_flyout_keys.contains(&overlay_key)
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

        // 第一阶段：基于首趟自然测量尺寸计算 `content_fit`、`effective_safe` 与初始 `ResolvedResizeBounds`；
        // 对仅锁定单轴的可缩放 Flyout 执行带显式 `effective_safe` 可用空间的局部子树重排，
        // 使未锁轴随文本折行与内容变化自动伸缩。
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
            let excl_safe = self
                .avoidance_session
                .compute_safe_viewport(viewport_rect, margin);
            // 与基础 `margin` 内缩视口取交集，确保已由排除区扣减的边界不再被二次扣减 `safe_margin`。
            let effective_safe = merge_safe_viewport_with_margin(viewport_rect, excl_safe, margin);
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
                    resolved.min = resolved
                        .min
                        .min(active.bounds.min)
                        .min(active.start_size)
                        .min(resolved.max);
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
                            let needs_single_axis_relayout =
                                match (desired_axes.width, desired_axes.height) {
                                    (Some(eff_w), None) => {
                                        (eff_w - measured_size.x).abs() > 0.5
                                            || measured_size.y > effective_safe.height() + 0.5
                                    }
                                    (None, Some(eff_h)) => {
                                        (eff_h - measured_size.y).abs() > 0.5
                                            || measured_size.x > effective_safe.width() + 0.5
                                    }
                                    _ => false,
                                };
                            if needs_single_axis_relayout {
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

        // 第二阶段：若存在配置了 `avoidance` 的自由定位 Flyout，统一经由视口级 `AvoidanceSession` 求解。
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
            // 直接按节点声明的 `safe_margin` 内缩主视口作为 `safe_area`，
            // 不再预先调用 `compute_safe_viewport` 裁剪 `ExclusionZone`，避免与求解器内部注入形成双重扣减。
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

        // 第三阶段：最终落位、按需局部子树重排、回写唯一 `ResolvedResizeBounds` 与合批准备。
        let mut suspended_nodes: FxHashSet<NodeId> = FxHashSet::default();
        let mut active_surviving: Vec<(
            &PendingFlyoutPlacement,
            Rect,
            Option<Placement>,
            Option<ResolvedResizeBounds>,
        )> = Vec::with_capacity(surviving.len());

        for (p, prep) in surviving.iter().zip(prepared.iter()) {
            if suspended_keys.contains(&p.overlay_key) {
                // `AutoSuspended` 真隐藏：归零子树边界与浮层命中区，登记整棵子树以跳过全部发射。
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
                        solved_rect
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
                // 快路径：目标尺寸与当前子树一致，仅原地平移子树，零二次 Taffy 求解。
                let delta = placed_rect.origin - current_rect.origin;
                translate_subtree(&mut self.world, p.overlay_node, delta);
            } else {
                // 重排路径：将根节点约束为最终目标尺寸并调用一次局部子树重排，不重排主界面。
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

            // 同步回写 OverlayEntry.bounds，保证后续轻关闭命中与原生越界弹窗检测精确一致。
            let final_rect = self
                .world
                .get(p.overlay_node)
                .map_or(placed_rect, |n| n.world_rect);
            let _ = self.overlays.set_entry_bounds(p.overlay_key, final_rect);

            // 细化当帧唯一真值 `ResolvedResizeBounds`：
            // 当处于默认态（无用户期望尺寸）时，以经过避让后的真实 `final_rect.size` 作为默认渲染尺寸，
            // 确保 `effective_min` 向下兼容默认避让压缩尺寸，彻底消除起手拖拽跳变。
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

        // 由单一深度模块 `LayerAllocator` 执行唯一一次后序拓扑分配，同步派生 `packed_z` 与 4 段毛玻璃预算。
        // 按 `OverlayStack` 实际栈序统一登记 `flyout_simple` 与声明式 `overlay_layer`，
        // 消除双源 Z 分配分叉并保持 `packed_z` / `dismiss_rank` 与浮层栈序完全一致。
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
                    let (tier, slot) = overlay_tier_and_slot(p.kind, p.z_band_override);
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
                    let (tier, slot) = overlay_tier_and_slot(kind, None);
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
        // 将已登记的 `Select` 弹层一并纳入同一 `LayerAllocator`，基于隐式 `owner_key` 自动派生严格高于宿主的 `PackedZ`。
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
                allocator.register(
                    owner,
                    crate::layer_allocator::AllocationInput::new(
                        unbound_abi::LayerTier::ModalStack,
                        unbound_abi::LocalSlot::Backdrop,
                    ),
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
        // 严守 ADR-0150:30：不强迁 `active_address_bars` 与 `active_search_boxes` 的生命周期/轻退容器，
        // 仅将其与 `window_content_overlay` 的 Z 深度分配统一登记进单一 `LayerAllocator`，并在分配后回填。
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
            // 毛玻璃 4 段预算完全由 `LayerAllocator::arbitrate_backdrop_tiers` 单源裁决。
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

            // 挂载可拖拽调尺寸边/角热区，并将 hit_owners 归属到浮层根节点保证 Light-Dismiss 子树保护。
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
                        // 浮层域原子 Z 包络内拖拽热区：经由单一真相源 `ZResolver` 解析（边 +60、角 +62）。
                        let handle_z = u32::from(ZResolver::resolve_resize_handle(
                            final_batched_z,
                            handle.is_corner(),
                        ));
                        self.collector.regions.push(
                            unbound_input::HitRegion::new(
                                handle_key,
                                unbound_input::PORTAL_LAYER,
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

        // 同步回填声明式 `overlay_layer` 的最终 `PackedZ`（保留其子节点自身的 `surface_override`）。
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

        // 同步回填 `Select` 弹层的最终 `PackedZ` 与毛玻璃降级裁决。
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

        // 同步回填 `active_address_bars`、`active_search_boxes` 与 `window_content_overlay` 的最终 `PackedZ` 与毛玻璃降级裁决。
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

        for entry in &mut self.pending {
            if suspended_nodes.contains(&entry.node) {
                continue;
            }
            // `Select` 等弹层的 `PopupSlideScopeBegin` 挂在宿主节点上，需优先按 `panel_key` 直接只读查表同步 `z_base`。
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
            let Some((batched_z, resolved_override_patch)) =
                find_ancestor_flyout_batch(&self.world, entry.node, &node_batch_map)
            else {
                continue;
            };
            // `BoxSurface`、`BoxOutline` 与 `InteractiveHit` 仅存相对偏移 `local_z_offset`，
            // 在发射阶段由 `ZResolver` 结合此处更新后的最终 `entry.z_base` 统一解析，无需手工重基准补丁。
            entry.z_base = batched_z;
            if let WidgetSpec::SurfaceChrome(chrome) = &mut entry.spec {
                chrome.z = batched_z;
                if let Some(resolved_override) = resolved_override_patch {
                    chrome.surface_override = resolved_override;
                }
            }
        }

        suspended_nodes
    }

    /// 估算 `Flyout` 在未手动缩放时的默认落位渲染尺寸（用于构建 `ResolvedResizeBounds::min`）。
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

    /// 优先从本帧最新布局树读取锚点矩形，消除上一帧缓存导致的 1 帧滞后。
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

/// 清洗浮层安全边距，非有限或负值回退默认安全边距。
#[inline]
fn sanitize_margin(raw: f32) -> f32 {
    if raw.is_finite() && raw >= 0.0 {
        raw
    } else {
        DEFAULT_FLYOUT_SAFE_MARGIN
    }
}

/// 结合首趟自然测量尺寸与内部 `ScrollableArea` / 虚拟滚动未裁切内容尺寸，计算真实 `content_fit`。
///
/// 对存在固定默认宽度或折行文本的浮层，水平基准取 `default_measured_size.x.max(unclipped_scroll_w)`，
/// 垂直基准取 `default_measured_size.y.max(unclipped_scroll_h)`，既防止无折行长段撑爆整屏，
/// 又保证长列表可识别完整未裁切高度并平滑贴合安全区上限。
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

/// 结合首趟自然测量尺寸与子树内部 `ScrollScopeBegin` / 虚拟滚动未裁切内容尺寸，计算真实 `content_fit`。
pub(super) fn measure_subtree_content_fit(
    world: &UiWorld,
    pending: &[PendingWidget],
    pending_range: (usize, usize),
    measured_size: Vec2,
    virtual_content: Option<(f32, Option<NodeId>)>,
) -> Vec2 {
    let mut fit_w = measured_size.x.max(1.0);
    let mut fit_h = measured_size.y.max(1.0);

    let (start, end) = pending_range;
    if start < end && end <= pending.len() {
        for entry in &pending[start..end] {
            if let WidgetSpec::ScrollScopeBegin(spec) = &entry.spec {
                let scroll_size = world
                    .get(entry.node)
                    .map(|n| n.world_rect.size)
                    .unwrap_or(Vec2::ZERO);
                let content_size = world
                    .get(spec.content_node)
                    .map(|n| n.world_rect.size)
                    .unwrap_or(Vec2::ZERO);
                if scroll_size.x.is_finite()
                    && scroll_size.y.is_finite()
                    && content_size.x.is_finite()
                    && content_size.y.is_finite()
                {
                    let chrome_w = (measured_size.x - scroll_size.x).max(0.0);
                    let chrome_h = (measured_size.y - scroll_size.y).max(0.0);
                    if content_size.x > 0.0 {
                        fit_w = fit_w.max(chrome_w + content_size.x);
                    }
                    if content_size.y > 0.0 {
                        fit_h = fit_h.max(chrome_h + content_size.y);
                    }
                }
            }
        }
    }

    if let Some((vh, body_node)) = virtual_content
        && vh.is_finite()
        && vh > 0.0
    {
        let chrome_h = body_node.and_then(|id| world.get(id)).map_or(0.0, |node| {
            let body_h = node.world_rect.size.y;
            if !body_h.is_finite() {
                return 0.0;
            }
            let pad_v = (node.desc.padding.top + node.desc.padding.bottom).max(0.0);
            (measured_size.y - body_h).max(0.0) + pad_v
        });
        fit_h = fit_h.max(chrome_h + vh);
    }

    Vec2::new(fit_w.max(1.0), fit_h.max(1.0))
}

/// 为仅锁定单轴的 `Flyout` 覆写根节点布局样式：锁定轴写为 `Dim::px`，未锁轴保留默认自适应并以 `effective_safe` 封顶。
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

/// 携带文本折行测量回调与显式 `available_space` 对单个弹窗/浮层子树执行局部重排。
#[expect(clippy::too_many_arguments)]
pub(super) fn solve_popup_subtree(
    layout: &mut LayoutEngine,
    world: &mut UiWorld,
    text_engine: &mut TextEngine,
    pending: &[PendingWidget],
    pending_range: (usize, usize),
    overlay_node: NodeId,
    viewport: Vec2,
    available_space: Vec2,
    font_scale: f32,
) {
    let (start, end) = pending_range;
    let pending_slice = if start < end && end <= pending.len() {
        &pending[start..end]
    } else {
        &[]
    };
    let text_map = super::build_measurable_text_map(pending_slice, world);
    let viewport_width = viewport.x;
    let _ = layout.solve_subtree_with_measurer_and_available_space(
        world,
        overlay_node,
        viewport,
        available_space,
        |id, known_width, available| {
            let Some(item) = text_map.get(&id).copied() else {
                return Vec2::ZERO;
            };
            super::measure_text_node(
                text_engine,
                item,
                known_width,
                available.width,
                viewport_width,
                font_scale,
            )
        },
    );
}

/// 按给定边缘留白内缩主视口（确保内缩量不超过视口半宽/半高，绝不产出负尺寸）。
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

/// 在不修改 `place_adaptive_popup` 纯函数签名的前提下，将自定义 `gap` 相对 `POPUP_GAP` 的差值
/// 折算至锚点边缘，保证最终落位精确遵守 `FlyoutPlacement::Anchored { gap }`。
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

/// 将 `AvoidanceSession::compute_safe_viewport` 已扣除贴边排除区的安全视口与基础 `margin`
/// 内缩视口取交集，保证无排除区边仅扣减一次 `margin`，已由排除区扣减的边不再二次扣减。
fn merge_safe_viewport_with_margin(viewport: Rect, excl_safe: Rect, margin: f32) -> Rect {
    let base_safe = inset_viewport(viewport, margin);
    let left = excl_safe.origin.x.max(base_safe.origin.x);
    let top = excl_safe.origin.y.max(base_safe.origin.y);
    let right = excl_safe.max().x.min(base_safe.max().x);
    let bottom = excl_safe.max().y.min(base_safe.max().y);
    Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

/// 将自由定位矩形钳制在已扣减安全边距与排除区的安全视口内。
fn clamp_floating_to_safe(rect: Rect, safe: Rect) -> Rect {
    let w = rect.width().min(safe.width()).max(1.0);
    let h = rect.height().min(safe.height()).max(1.0);
    let max_x = (safe.max().x - w).max(safe.origin.x);
    let max_y = (safe.max().y - h).max(safe.origin.y);
    let x = rect.origin.x.clamp(safe.origin.x, max_x);
    let y = rect.origin.y.clamp(safe.origin.y, max_y);
    Rect::new(x, y, w, h)
}

/// 归零挂起浮层整棵子树全部节点的矩形，并将所有节点 `NodeId` 收集至 `out`。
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

/// 递归平移指定子树全部节点的 `world_rect`（根节点同步平移局部 `rect`）。
pub(super) fn translate_subtree(world: &mut UiWorld, root: NodeId, delta: Vec2) {
    if delta.length_squared() <= 1e-6 {
        return;
    }
    let mut stack = vec![(root, true)];
    while let Some((id, is_root)) = stack.pop() {
        if let Some(node) = world.get_mut(id) {
            node.world_rect = node.world_rect.translate(delta);
            if is_root {
                node.rect = node.rect.translate(delta);
            }
        }
        let children: Vec<NodeId> = world.children(id).collect();
        for child in children {
            stack.push((child, false));
        }
    }
}

/// 将 `OverlayKind` 与可选 `z_band_override` 映射为 `LayerAllocator` 的 `(LayerTier, LocalSlot)`。
fn overlay_tier_and_slot(
    kind: OverlayKind,
    z_band_override: Option<unbound_abi::LayerTier>,
) -> (unbound_abi::LayerTier, unbound_abi::LocalSlot) {
    match z_band_override {
        Some(unbound_abi::LayerTier::TopMost) => (
            unbound_abi::LayerTier::TopMost,
            unbound_abi::LocalSlot::DragProxy,
        ),
        _ => match kind {
            OverlayKind::Modal => (
                unbound_abi::LayerTier::ModalStack,
                unbound_abi::LocalSlot::Backdrop,
            ),
            OverlayKind::Toast | OverlayKind::HoverPreview => (
                unbound_abi::LayerTier::GlobalNotice,
                unbound_abi::LocalSlot::NoticeHost,
            ),
            OverlayKind::Tooltip => (
                unbound_abi::LayerTier::TopMost,
                unbound_abi::LocalSlot::Tooltip,
            ),
            OverlayKind::FloatingChrome | OverlayKind::WindowOverlay => (
                unbound_abi::LayerTier::GlobalIsland,
                unbound_abi::LocalSlot::Body,
            ),
            OverlayKind::Popover | OverlayKind::Menu => (
                unbound_abi::LayerTier::TransientPopup,
                unbound_abi::LocalSlot::Body,
            ),
        },
    }
}

/// 沿世界树父链向上查找所属 `Flyout` / 声明式 `overlay_layer` 根节点的合批结果（树深极浅，最多向上 32 层防环）。
fn find_ancestor_flyout_batch(
    world: &UiWorld,
    start: NodeId,
    map: &FxHashMap<NodeId, (u16, Option<Option<SurfaceOverride>>)>,
) -> Option<(u16, Option<Option<SurfaceOverride>>)> {
    let mut current = Some(start);
    for _ in 0..32 {
        let id = current?;
        if let Some(&entry) = map.get(&id) {
            return Some(entry);
        }
        current = world
            .get(id)
            .and_then(|node| (!node.parent.is_none()).then_some(node.parent));
    }
    None
}
