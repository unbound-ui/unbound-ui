//! `StandardModal` 单帧内容适应测量、局部子树重排与居中热区同步阶段（ADR-0118）。
//!
//! 在 `layout_pending` 首趟 Taffy 求解结束之后、图元发射循环开始之前运行：
//! 1. 基于首趟自然测量尺寸与内部 `adaptive_scroll_view_with` 未裁切内容尺寸计算真实 `content_fit`；
//! 2. 严格按整窗扣除 `DIALOG_VIEWPORT_INSET`（不扣除底层非模态 `ExclusionZone`）计算居中对称安全区，
//!    并产出当帧唯一 [`ResolvedResizeBounds`]；
//! 3. 仅当用户期望尺寸（拖拽预览优先于持久化存储）与首趟测量尺寸存在偏差时，传入显式安全区
//!    `available_space` 执行单次局部子树重排，保持未锁轴自适应跟随折行变化；
//! 4. 按 [`ModalPlacement`] 同步平移卡片子树至精确居中或贴边坐标，并基于最终卡片矩形同步 8 向
//!    缩放热区、`OverlayStack` 边界与 `RegisteredResizableModal` 注册记录。

use unbound_abi::Dim;
use unbound_math::{Rect, Vec2};
use unbound_world::{NodeId, UiWorld};

use crate::dialogs::{
    DIALOG_VIEWPORT_INSET, ModalPlacement, PendingResizableModal, RegisteredResizableModal,
};
use crate::persistence::AxisDesiredSize;
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, compute_handle_rects,
};
use crate::{AppRuntime, Application};

const MODAL_ANCHOR_GAP: f32 = 8.0;

impl<A: Application> AppRuntime<A> {
    /// 单帧解析所有可缩放 `StandardModal` 的内容适应边界、局部重排、居中坐标与 8 向缩放热区。
    #[inline(never)]
    pub(super) fn resolve_resizable_modals(&mut self, font_scale: f32) {
        self.registered_resizable_modals.clear();
        let pending_modals = core::mem::take(&mut self.pending_resizable_modals);
        if pending_modals.is_empty() {
            return;
        }

        let viewport = self.ctx.viewport;
        let vp_w = viewport.x.max(0.0);
        let vp_h = viewport.y.max(0.0);
        // 居中模态框严格遵循整窗对称安全区，绝不扣除底层非模态工具条 `ExclusionZone`。
        let safe_size = Vec2::new(
            (vp_w - DIALOG_VIEWPORT_INSET).max(1.0).min(vp_w.max(1.0)),
            (vp_h - DIALOG_VIEWPORT_INSET).max(1.0).min(vp_h.max(1.0)),
        );

        for m in pending_modals {
            if !self.overlays.stack().contains(m.overlay_key)
                || self.world.get(m.card_node).is_none()
            {
                continue;
            }

            let measured_rect = self
                .world
                .get(m.card_node)
                .map_or(Rect::ZERO, |n| n.world_rect);
            let measured_size = Vec2::new(
                measured_rect.width().max(1.0),
                measured_rect.height().max(1.0),
            );
            let content_fit = super::flyouts::measure_subtree_content_fit(
                &self.world,
                &self.pending,
                m.pending_range,
                measured_size,
                None,
            );

            let mut resolved = m.spec.resolve_bounds(content_fit, measured_size, safe_size);
            if let Some(active) = self.popup_resize_session.active()
                && active.popup_key == m.overlay_key
            {
                resolved.min = resolved
                    .min
                    .min(active.bounds.min)
                    .min(active.start_size)
                    .min(resolved.max);
                self.popup_resize_session
                    .update_bounds(m.overlay_key, resolved);
            }

            let clamped_desired = self
                .resolve_popup_desired_size(m.overlay_key, &m.spec)
                .and_then(|d| resolved.clamp_axis_desired(d).validated());

            if let Some(desired_axes) = clamped_desired {
                let needs_relayout = match (desired_axes.width, desired_axes.height) {
                    (Some(eff_w), Some(eff_h)) => {
                        (eff_w - measured_size.x).abs() > 0.5
                            || (eff_h - measured_size.y).abs() > 0.5
                    }
                    (Some(eff_w), None) => {
                        (eff_w - measured_size.x).abs() > 0.5 || measured_size.y > safe_size.y + 0.5
                    }
                    (None, Some(eff_h)) => {
                        (eff_h - measured_size.y).abs() > 0.5 || measured_size.x > safe_size.x + 0.5
                    }
                    (None, None) => false,
                };
                if needs_relayout {
                    apply_modal_relayout_desc(
                        &mut self.world,
                        m.card_node,
                        &m,
                        desired_axes,
                        measured_size,
                        safe_size,
                    );
                    super::flyouts::solve_popup_subtree(
                        &mut self.layout,
                        &mut self.world,
                        &mut self.text_engine,
                        &self.pending,
                        m.pending_range,
                        m.card_node,
                        viewport,
                        safe_size,
                        font_scale,
                    );
                }
            }

            let relaid_rect = self
                .world
                .get(m.card_node)
                .map_or(measured_rect, |n| n.world_rect);
            let final_size = Vec2::new(relaid_rect.width().max(1.0), relaid_rect.height().max(1.0));
            let final_origin = resolve_modal_origin(m.placement, viewport, final_size);
            let delta = final_origin - relaid_rect.origin;
            if delta.length_squared() > 1e-6 {
                super::flyouts::translate_subtree(&mut self.world, m.card_node, delta);
            }
            let final_card_rect =
                Rect::new(final_origin.x, final_origin.y, final_size.x, final_size.y);

            // 基于最终卡片矩形同步更新 8 向缩放热区节点，彻底消除首帧或高度自适应变化时的热区漂移。
            let local_card_rect = Rect::new(0.0, 0.0, final_size.x, final_size.y);
            let handle_rects = compute_handle_rects(
                local_card_rect,
                m.resize_edges_mask,
                DEFAULT_RESIZE_EDGE_THICKNESS_DP,
                DEFAULT_RESIZE_CORNER_SIZE_DP,
            );
            let mut registered_handles = Vec::with_capacity(handle_rects.len());
            for (handle, local_rect) in handle_rects {
                if let Some(&(_, scoped_handle_key, handle_node)) =
                    m.handles.iter().find(|(h, _, _)| *h == handle)
                {
                    if let Some(node) = self.world.get_mut(handle_node) {
                        node.rect = local_rect;
                        node.world_rect = local_rect.translate(final_card_rect.origin);
                    }
                    registered_handles.push((handle, scoped_handle_key));
                }
            }

            let _ = self
                .overlays
                .set_entry_bounds(m.overlay_key, final_card_rect);

            self.registered_resizable_modals
                .push(RegisteredResizableModal {
                    overlay_key: m.overlay_key,
                    mode: m.mode,
                    card_rect: final_card_rect,
                    bounds: resolved,
                    spec: m.spec,
                    handles: registered_handles,
                });
        }
    }
}

/// 为可缩放 `StandardModal` 覆写卡片根节点局部重排样式：锁定轴写为 `Dim::px`，未锁轴保持自适应或默认尺寸。
fn apply_modal_relayout_desc(
    world: &mut UiWorld,
    card_node: NodeId,
    modal: &PendingResizableModal,
    clamped_desired: AxisDesiredSize,
    measured_size: Vec2,
    safe_size: Vec2,
) {
    let Some(mut desc) = world.get(card_node).map(|n| n.desc) else {
        return;
    };
    let safe_w = safe_size.x.max(1.0);
    let safe_h = safe_size.y.max(1.0);

    if let Some(eff_w) = clamped_desired.width {
        let w = eff_w.max(1.0).min(safe_w);
        desc.width = Dim::px(w);
        desc.min_width = Dim::px(w);
        desc.max_width = Dim::px(w);
    } else {
        let default_w = modal.default_card_bounds.width().max(1.0).min(safe_w);
        desc.width = Dim::px(default_w);
        desc.min_width = Dim::px(0.0);
        desc.max_width = Dim::px(default_w);
    }

    if let Some(eff_h) = clamped_desired.height {
        let h = eff_h.max(1.0).min(safe_h);
        desc.height = Dim::px(h);
        desc.min_height = Dim::px(h);
        desc.max_height = Dim::px(h);
    } else if modal.uses_adaptive_height {
        desc.height = Dim::AUTO;
        desc.min_height = Dim::px(modal.default_min_adaptive_h.min(safe_h));
        desc.max_height = Dim::px(safe_h);
    } else {
        let h = measured_size.y.max(1.0).min(safe_h);
        desc.height = Dim::px(h);
        desc.min_height = Dim::px(0.0);
        desc.max_height = Dim::px(h);
    }

    world.set_desc(card_node, desc);
}

/// 按 [`ModalPlacement`] 与最终尺寸计算模态卡片在视口内的精确左上角坐标。
fn resolve_modal_origin(placement: ModalPlacement, viewport: Vec2, size: Vec2) -> Vec2 {
    let vp_w = viewport.x.max(0.0);
    let vp_h = viewport.y.max(0.0);
    let w = size.x;
    let h = size.y;

    match placement {
        ModalPlacement::Center => {
            Vec2::new(((vp_w - w) * 0.5).max(0.0), ((vp_h - h) * 0.5).max(0.0))
        }
        ModalPlacement::DockedRight { margin } => {
            let safe_margin = if margin.is_finite() {
                margin.max(0.0)
            } else {
                0.0
            };
            Vec2::new(
                (vp_w - w - safe_margin).max(0.0),
                ((vp_h - h) * 0.5).max(0.0),
            )
        }
        ModalPlacement::DockedLeft { margin } => {
            let safe_margin = if margin.is_finite() {
                margin.max(0.0)
            } else {
                0.0
            };
            let max_x = (vp_w - w).max(0.0);
            Vec2::new(safe_margin.min(max_x), ((vp_h - h) * 0.5).max(0.0))
        }
        ModalPlacement::DockedBottom { margin } => {
            let safe_margin = if margin.is_finite() {
                margin.max(0.0)
            } else {
                0.0
            };
            Vec2::new(
                ((vp_w - w) * 0.5).max(0.0),
                (vp_h - h - safe_margin).max(0.0),
            )
        }
        ModalPlacement::Anchored(anchor) => {
            let inset = DIALOG_VIEWPORT_INSET * 0.5;
            let min_x = inset.min((vp_w - w).max(0.0));
            let max_x = (vp_w - inset - w).max(min_x);
            let anchor_x = if anchor.origin.x.is_finite() {
                anchor.origin.x
            } else {
                min_x
            };
            let x = anchor_x.clamp(min_x, max_x);

            let min_y = inset.min((vp_h - h).max(0.0));
            let max_y = (vp_h - inset - h).max(min_y);
            let anchor_top = if anchor.origin.y.is_finite() {
                anchor.origin.y
            } else {
                min_y
            };
            let anchor_bottom = {
                let b = anchor.max().y;
                if b.is_finite() { b } else { anchor_top }
            };
            let below_y = anchor_bottom + MODAL_ANCHOR_GAP;
            let raw_y = if below_y + h <= vp_h - inset {
                below_y
            } else {
                anchor_top - MODAL_ANCHOR_GAP - h
            };
            let y = if raw_y.is_finite() {
                raw_y.clamp(min_y, max_y)
            } else {
                min_y
            };
            Vec2::new(x, y)
        }
    }
}
