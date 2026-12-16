//! 统一 `Flyout` 单帧自适应测量落位、声明式排除区实时解析与非重叠同级 `split_z` 合批阶段。
//!
//! 在 `layout_pending` 首趟 Taffy 求解结束之后、图元发射循环开始之前运行：
//! 1. 先实时解析本帧声明式 [`crate::flyout::FrameExclusionZoneDecl`]（绑定 `NodeKey` 的条目直接读取
//!    Taffy 刚算出的 `world_rect`，零帧滞后），无条件刷新 `AvoidanceSession` 帧级排除区；
//! 2. 对配置了 `avoidance` 的自由定位 `Flyout` 使用尊重节点 `safe_margin` 的安全视口（不对贴边
//!    `ExclusionZone` 双重扣减）调用 `AvoidanceSession::solve`，传入真实 `dt_sec` 与
//!    `motion_policy.reduced_motion`，并在 `out.animating == true` 时调度重绘唤醒；
//! 3. 对判定为 `AutoSuspended` 的浮层归零其边界并返回整棵子树 `NodeId`，在图元发射阶段彻底跳过
//!    图元、命中区、滚动区与焦点注册；
//! 4. 对存活的 `Anchored` / `Floating` 浮层执行无压缩平移或单次局部子树重排，并完成非重叠同级
//!    `split_z` 合批与材质降级。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::Dim;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::SurfaceOverride;
use unbound_widgets::Placement;
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayoutConfig, AvoidanceRole, ExclusionZone,
};
use unbound_widgets::overlay::{OverlayKind, POPUP_GAP, place_adaptive_popup};
use unbound_world::{NodeId, UiWorld};

use crate::flyout::{
    ActiveResizableFlyout, DEFAULT_FLYOUT_SAFE_MARGIN, FlyoutBatchInput, FlyoutPlacement,
    FrameExclusionZoneDecl, PendingFlyoutPlacement, assign_non_overlapping_flyout_tiers,
    resolve_flyout_surface_override,
};
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, compute_handle_rects,
};
use crate::{AppRuntime, Application, DirtyFlags, WidgetSpec, scale_text_style};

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
        let raw_dt_sec = core::mem::take(&mut self.pending_avoidance_dt_sec);
        let placements = core::mem::take(&mut self.pending_flyout_placements);
        if placements.is_empty() {
            self.has_active_avoidance_animations = false;
            return FxHashSet::default();
        }

        let viewport_rect = Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y);
        let runtime_resizing = self.avoidance_session.is_resizing();

        // 筛选本帧在浮层栈与世界树中均存活的 Flyout。
        let mut surviving = Vec::with_capacity(placements.len());
        for p in placements {
            if self.overlays.stack().contains(p.overlay_key)
                && self.world.get(p.overlay_node).is_some()
            {
                surviving.push(p);
            }
        }
        if surviving.is_empty() {
            self.has_active_avoidance_animations = false;
            return FxHashSet::default();
        }

        // 若存在配置了 `avoidance` 的自由定位 Flyout，先统一经由视口级 `AvoidanceSession` 求解。
        let mut avoidance_rects: FxHashMap<u64, Rect> = FxHashMap::default();
        let mut suspended_keys: FxHashSet<u64> = FxHashSet::default();
        let mut avoidance_items: Vec<AvoidanceItem> = Vec::new();
        let mut effective_safe_margin: Option<f32> = None;

        for p in &surviving {
            if let (Some(avoid_cfg), FlyoutPlacement::Floating { origin }) =
                (&p.avoidance, p.placement)
            {
                if let Some(node) = self.world.get(p.overlay_node) {
                    let margin = if p.safe_margin.is_finite() && p.safe_margin >= 0.0 {
                        p.safe_margin
                    } else {
                        DEFAULT_FLYOUT_SAFE_MARGIN
                    };
                    effective_safe_margin =
                        Some(effective_safe_margin.map_or(margin, |cur| cur.max(margin)));
                    let measured_size = node.world_rect.size;
                    let safe_for_sizing = inset_viewport(viewport_rect, margin);
                    let desired = Rect::new(
                        origin.x,
                        origin.y,
                        measured_size.x.max(1.0),
                        measured_size.y.max(1.0),
                    );
                    let min_sz = p.resolved_min_size(safe_for_sizing.size);
                    let mut item =
                        avoid_cfg.to_avoidance_item(p.overlay_key, desired, Some(min_sz));
                    if self.is_popup_resizing_node(p.overlay_key) {
                        item.role = AvoidanceRole::Dragging;
                    }
                    avoidance_items.push(item);
                }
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

        let mut suspended_nodes: FxHashSet<NodeId> = FxHashSet::default();
        let mut active_surviving: Vec<(&PendingFlyoutPlacement, Rect, Option<Placement>)> =
            Vec::with_capacity(surviving.len());
        let mut batch_inputs: Vec<FlyoutBatchInput> = Vec::with_capacity(surviving.len());

        for p in &surviving {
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

            let Some(measured_rect) = self.world.get(p.overlay_node).map(|n| n.world_rect) else {
                continue;
            };
            let measured_size = Vec2::new(
                measured_rect.width().max(1.0),
                measured_rect.height().max(1.0),
            );
            let margin = if p.safe_margin.is_finite() && p.safe_margin >= 0.0 {
                p.safe_margin
            } else {
                DEFAULT_FLYOUT_SAFE_MARGIN
            };
            let excl_safe = self
                .avoidance_session
                .compute_safe_viewport(viewport_rect, margin);
            // 与基础 `margin` 内缩视口取交集，确保已由排除区扣减的边界不再被二次扣减 `safe_margin`。
            let effective_safe = merge_safe_viewport_with_margin(viewport_rect, excl_safe, margin);
            let min_size = p.resolved_min_size(effective_safe.size);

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
                            measured_size,
                            min_size,
                            effective_safe,
                            placement,
                            0.0,
                        );
                        (placed.rect, Some(placed.chosen_placement))
                    } else {
                        (
                            clamp_floating_to_safe(
                                Rect::new(
                                    measured_rect.origin.x,
                                    measured_rect.origin.y,
                                    measured_size.x,
                                    measured_size.y,
                                ),
                                effective_safe,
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
                            Rect::new(origin.x, origin.y, measured_size.x, measured_size.y),
                            effective_safe,
                        )
                    };
                    (rect, None)
                }
            };

            let needs_shrink = (placed_rect.width() + 0.5 < measured_size.x)
                || (placed_rect.height() + 0.5 < measured_size.y);

            if !needs_shrink {
                // 快路径：无尺寸压缩，仅原地平移子树，零二次 Taffy 求解。
                let delta = placed_rect.origin - measured_rect.origin;
                translate_subtree(&mut self.world, p.overlay_node, delta);
            } else {
                // 压缩路径：将根节点约束为压缩后尺寸并调用一次局部子树重排，不重排主界面。
                if let Some(mut desc) = self.world.get(p.overlay_node).map(|n| n.desc) {
                    desc.width = Dim::px(placed_rect.width().max(1.0));
                    desc.height = Dim::px(placed_rect.height().max(1.0));
                    desc.min_width = Dim::px(0.0);
                    desc.min_height = Dim::px(0.0);
                    desc.max_width = Dim::px(placed_rect.width().max(1.0));
                    desc.max_height = Dim::px(placed_rect.height().max(1.0));
                    self.world.set_desc(p.overlay_node, desc);
                }
                let text_map: FxHashMap<NodeId, (&str, &TextStyle)> = self
                    .pending
                    .iter()
                    .filter_map(|entry| match &entry.spec {
                        WidgetSpec::Text { text, style, .. } => {
                            Some((entry.node, (text.as_str(), style)))
                        }
                        _ => None,
                    })
                    .collect();
                let viewport = self.ctx.viewport;
                let world = &mut self.world;
                let text_engine = &mut self.text_engine;
                let _ = self.layout.solve_subtree_with_measurer(
                    world,
                    p.overlay_node,
                    viewport,
                    |id, known_width, available| {
                        let Some((text, style)) = text_map.get(&id).copied() else {
                            return Vec2::ZERO;
                        };
                        let space = match available.width {
                            unbound_layout::AvailableSpace::Definite(width) => Some(width),
                            _ => None,
                        };
                        let width = known_width.or(space).unwrap_or(viewport.x).max(1.0);
                        let scaled = scale_text_style(style, font_scale);
                        let wrapped = text_engine.wrap(text, &scaled, width);
                        Vec2::new(wrapped.width, wrapped.height)
                    },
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

            active_surviving.push((p, final_rect, chosen_anchored_placement));
            batch_inputs.push(FlyoutBatchInput {
                key: p.overlay_key,
                bounds: final_rect,
                kind: p.kind,
                parent_overlay: p.parent_overlay,
            });
        }

        // 执行非重叠同级 Flyout `split_z` 合批，并同步回写子树 `z_base` 与超限自动降级策略。
        let assignments = assign_non_overlapping_flyout_tiers(&batch_inputs);
        let mut node_batch_map: FxHashMap<NodeId, (u16, Option<SurfaceOverride>)> =
            FxHashMap::default();
        let mut popup_slide_map: FxHashMap<u64, (Rect, unbound_anim::SlideEdge)> =
            FxHashMap::default();
        let mut topmost_tier: u16 = 0;
        for ((p, final_rect, chosen_anchored_placement), assign) in
            active_surviving.iter().zip(assignments.iter())
        {
            let rendered_in_native_popup =
                self.detached_native_popup_overlays.contains(&p.overlay_key);
            let is_dragging =
                p.is_dragging_or_resizing || self.is_popup_resizing_node(p.overlay_key);
            let resolved_override = resolve_flyout_surface_override(
                p.explicit_surface_override,
                assign.tier_rank,
                is_dragging,
                runtime_resizing,
                rendered_in_native_popup,
            );
            let final_batched_z = match p.z_band_override {
                Some(unbound_abi::ZBand::TopMost) => {
                    let z = unbound_abi::ZBand::TOP_MOST_BASE.saturating_add(
                        topmost_tier.saturating_mul(unbound_abi::ZBand::TOP_MOST_STRIDE),
                    );
                    topmost_tier = topmost_tier.saturating_add(1);
                    z
                }
                _ => assign.batched_z,
            };
            node_batch_map.insert(p.overlay_node, (final_batched_z, resolved_override));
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
                && let Some(ref spec) = p.resizable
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
                        let z_offset: u16 = if handle.is_corner() { 930 } else { 920 };
                        let handle_z = u32::from(assign.batched_z.saturating_add(z_offset));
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
                    });
                }
            }
        }

        for entry in &mut self.pending {
            if suspended_nodes.contains(&entry.node) {
                continue;
            }
            let Some((batched_z, resolved_override)) =
                find_ancestor_flyout_batch(&self.world, entry.node, &node_batch_map)
            else {
                continue;
            };
            let prev_z_base = entry.z_base;
            entry.z_base = batched_z;
            match &mut entry.spec {
                WidgetSpec::SurfaceChrome(chrome) => {
                    chrome.z = batched_z;
                    chrome.surface_override = resolved_override;
                }
                WidgetSpec::PopupSlideScopeBegin {
                    panel_key,
                    panel_rect,
                    edge,
                } => {
                    if let Some(&(resolved_rect, resolved_edge)) = popup_slide_map.get(panel_key) {
                        *panel_rect = resolved_rect;
                        *edge = resolved_edge;
                    }
                }
                // `BoxSurface`、`InteractiveHit` 与 `BoxOutline` 在构建期已预烘焙 `prev_z_base`，
                // 非重叠 Flyout 合批回写 `z_base` 后必须按相对偏移同步重基准，
                // 防止容器表面或命中屏障残留旧层深度并反向压过内部子交互控件。
                WidgetSpec::BoxSurface { z, .. }
                | WidgetSpec::BoxOutline { z, .. }
                | WidgetSpec::InteractiveHit { z, .. }
                    if batched_z != prev_z_base =>
                {
                    let offset = z.saturating_sub(prev_z_base);
                    *z = batched_z.saturating_add(offset);
                }
                _ => {}
            }
        }

        suspended_nodes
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
fn translate_subtree(world: &mut UiWorld, root: NodeId, delta: Vec2) {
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

/// 沿世界树父链向上查找所属 `Flyout` 根节点的合批结果（树深极浅，最多向上 32 层防环）。
fn find_ancestor_flyout_batch(
    world: &UiWorld,
    start: NodeId,
    map: &FxHashMap<NodeId, (u16, Option<SurfaceOverride>)>,
) -> Option<(u16, Option<SurfaceOverride>)> {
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
