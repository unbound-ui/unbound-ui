//! 统一 `Flyout` 单帧自适应测量落位与非重叠同级 `split_z` 合批阶段。
//!
//! 在 `layout_pending` 首趟 Taffy 求解结束之后、图元发射循环开始之前运行：
//! 1. 用本帧最新 `anchor_rect` 与首趟 Taffy 实测固有尺寸调用 `place_adaptive_popup`
//!    （自动扣除视口级 [`crate::avoidance_session::AvoidanceSession`] 收集的跨层 `ExclusionZone`）；
//! 2. 无空间压缩时仅原地平移子树（`flyout_subtree_relayout_count == 0`）；
//! 3. 仅当可用空间小于固有尺寸需要压缩时调用一次 `layout.solve_subtree_with_measurer`
//!    （`flyout_subtree_relayout_count == 1`）并回写 `OverlayEntry.bounds`；
//! 4. 对无 `parent_overlay` 嵌套且屏幕 AABB 不相交的同级 `Flyout` 合并共享同一 `split_z`，
//!    并对超 `MAX_FLYOUT_BACKDROP_TIERS (4)`、切入 `prefer_native_popup` 或拖拽/缩放过渡帧
//!    自动通过 `SurfaceOverride` 降级跳过模糊 Pass。

use rustc_hash::FxHashMap;
use unbound_abi::Dim;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{SurfaceOverride, SurfaceStyle};
use unbound_widgets::Placement;
use unbound_widgets::avoidance::{AvoidanceItem, AvoidanceLayoutConfig};
use unbound_widgets::overlay::{POPUP_GAP, place_adaptive_popup};
use unbound_world::{NodeId, UiWorld};

use crate::flyout::{
    FlyoutBatchInput, FlyoutPlacement, MAX_FLYOUT_BACKDROP_TIERS,
    assign_non_overlapping_flyout_tiers,
};
use crate::{AppRuntime, Application, WidgetSpec, scale_text_style};

impl<A: Application> AppRuntime<A> {
    /// 单帧自适应落位与非重叠同级 `Flyout` `split_z` 合批主入口。
    #[inline(never)]
    pub(super) fn resolve_adaptive_flyouts_and_batch_split_z(&mut self, font_scale: f32) {
        self.flyout_subtree_relayout_count = 0;
        let placements = core::mem::take(&mut self.pending_flyout_placements);
        if placements.is_empty() {
            return;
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
            return;
        }

        // 若存在配置了 `avoidance` 的自由定位 Flyout，先统一经由视口级 `AvoidanceSession` 求解。
        let mut avoidance_rects: FxHashMap<u64, Rect> = FxHashMap::default();
        let mut avoidance_items: Vec<AvoidanceItem> = Vec::new();
        for p in &surviving {
            if let (Some(avoid_cfg), FlyoutPlacement::Floating { desired_rect }) =
                (&p.avoidance, p.placement)
            {
                if let Some(node) = self.world.get(p.overlay_node) {
                    let measured_size = node.world_rect.size;
                    let safe_vp = self
                        .avoidance_session
                        .compute_safe_viewport(viewport_rect, p.safe_margin);
                    let desired = Rect::new(
                        desired_rect.origin.x,
                        desired_rect.origin.y,
                        measured_size.x.max(1.0),
                        measured_size.y.max(1.0),
                    );
                    let min_sz = p.sizing.min_size(safe_vp.size);
                    avoidance_items.push(avoid_cfg.to_avoidance_item(
                        p.overlay_key,
                        desired,
                        Some(min_sz),
                    ));
                }
            }
        }
        if !avoidance_items.is_empty() {
            let safe_vp = self
                .avoidance_session
                .compute_safe_viewport(viewport_rect, 8.0);
            let cfg = AvoidanceLayoutConfig::new(safe_vp);
            let now_ms = self.now_ms();
            let out = self
                .avoidance_session
                .solve(&avoidance_items, &cfg, now_ms, 0.016, false);
            for item in &out.solution.items {
                if !item.is_suspended() {
                    let anim_rect = self
                        .avoidance_session
                        .animated_rect_of(item.id)
                        .unwrap_or(item.resolved_rect);
                    avoidance_rects.insert(item.id, anim_rect);
                }
            }
        }

        let mut batch_inputs: Vec<FlyoutBatchInput> = Vec::with_capacity(surviving.len());

        for p in &surviving {
            let Some(measured_rect) = self.world.get(p.overlay_node).map(|n| n.world_rect) else {
                continue;
            };
            let measured_size = Vec2::new(
                measured_rect.width().max(1.0),
                measured_rect.height().max(1.0),
            );
            let safe_viewport = self
                .avoidance_session
                .compute_safe_viewport(viewport_rect, p.safe_margin);
            let min_size = p.sizing.min_size(safe_viewport.size);

            let placed_rect = match p.placement {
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
                            safe_viewport,
                            placement,
                            p.safe_margin,
                        );
                        placed.rect
                    } else {
                        clamp_floating_to_safe(
                            Rect::new(
                                measured_rect.origin.x,
                                measured_rect.origin.y,
                                measured_size.x,
                                measured_size.y,
                            ),
                            safe_viewport,
                            p.safe_margin,
                        )
                    }
                }
                FlyoutPlacement::Floating { desired_rect } => {
                    if let Some(&solved_rect) = avoidance_rects.get(&p.overlay_key) {
                        solved_rect
                    } else {
                        clamp_floating_to_safe(
                            Rect::new(
                                desired_rect.origin.x,
                                desired_rect.origin.y,
                                measured_size.x,
                                measured_size.y,
                            ),
                            safe_viewport,
                            p.safe_margin,
                        )
                    }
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
        for (p, assign) in surviving.iter().zip(assignments.iter()) {
            let resolved_override = if let Some(explicit) = p.explicit_surface_override {
                Some(explicit)
            } else if assign.tier_rank >= MAX_FLYOUT_BACKDROP_TIERS
                || p.prefer_native_popup
                || p.is_dragging_or_resizing
                || runtime_resizing
            {
                Some(SurfaceOverride::Style(SurfaceStyle::Translucent))
            } else {
                None
            };
            node_batch_map.insert(p.overlay_node, (assign.batched_z, resolved_override));
        }

        for entry in &mut self.pending {
            let Some((batched_z, resolved_override)) =
                find_ancestor_flyout_batch(&self.world, entry.node, &node_batch_map)
            else {
                continue;
            };
            entry.z_base = batched_z;
            if let WidgetSpec::SurfaceChrome(chrome) = &mut entry.spec {
                chrome.z = batched_z;
                chrome.surface_override = resolved_override;
            }
        }
    }

    /// 优先从本帧最新布局树读取锚点矩形，消除上一帧缓存导致的 1 帧滞后。
    fn resolve_live_anchor_rect(&self, anchor_key: u64) -> Option<Rect> {
        if let Some(&anchor_node) = self.node_keys.get(&anchor_key) {
            if let Some(node) = self.world.get(anchor_node) {
                if !node.world_rect.is_empty() {
                    return Some(node.world_rect);
                }
            }
        }
        if let Some(&rect) = self.sub_widget_rects.get(&anchor_key) {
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

/// 将自由定位矩形钳制在扣除 `margin` 的安全视口内。
fn clamp_floating_to_safe(rect: Rect, safe_viewport: Rect, margin: f32) -> Rect {
    let m = margin.max(0.0);
    let vw = safe_viewport.width().max(0.0);
    let vh = safe_viewport.height().max(0.0);
    let inset_x = m.min(vw * 0.5);
    let inset_y = m.min(vh * 0.5);
    let inner = Rect::new(
        safe_viewport.origin.x + inset_x,
        safe_viewport.origin.y + inset_y,
        (vw - inset_x * 2.0).max(0.0),
        (vh - inset_y * 2.0).max(0.0),
    );
    let w = rect.width().min(inner.width()).max(1.0);
    let h = rect.height().min(inner.height()).max(1.0);
    let max_x = (inner.max().x - w).max(inner.origin.x);
    let max_y = (inner.max().y - h).max(inner.origin.y);
    let x = rect.origin.x.clamp(inner.origin.x, max_x);
    let y = rect.origin.y.clamp(inner.origin.y, max_y);
    Rect::new(x, y, w, h)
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
