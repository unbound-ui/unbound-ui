use unbound_abi::Dim;
use unbound_math::{Rect, Vec2};
use unbound_world::{NodeId, UiWorld};

use super::popup_fit::{
    clamp_active_resize_min, measure_subtree_content_fit, needs_popup_relayout,
    solve_popup_subtree, sync_resize_handle_nodes, translate_subtree,
};
use crate::dialogs::{
    DIALOG_VIEWPORT_INSET, ModalPlacement, PendingResizableModal, RegisteredResizableModal,
};
use crate::persistence::AxisDesiredSize;
use crate::{AppRuntime, Application};

const MODAL_ANCHOR_GAP: f32 = 8.0;

impl<A: Application> AppRuntime<A> {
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
            let content_fit = measure_subtree_content_fit(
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
                clamp_active_resize_min(&mut resolved, active.bounds.min, active.start_size);
                self.popup_resize_session
                    .update_bounds(m.overlay_key, resolved);
            }

            let clamped_desired = self
                .resolve_popup_desired_size(m.overlay_key, &m.spec)
                .and_then(|d| resolved.clamp_axis_desired(d).validated());

            if let Some(desired_axes) = clamped_desired {
                if needs_popup_relayout(desired_axes, measured_size, safe_size) {
                    apply_modal_relayout_desc(
                        &mut self.world,
                        m.card_node,
                        &m,
                        desired_axes,
                        measured_size,
                        safe_size,
                    );
                    solve_popup_subtree(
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
                translate_subtree(&mut self.world, m.card_node, delta);
            }
            let final_card_rect =
                Rect::new(final_origin.x, final_origin.y, final_size.x, final_size.y);

            let registered_handles = sync_resize_handle_nodes(
                &mut self.world,
                final_card_rect,
                m.resize_edges_mask,
                &m.handles,
            );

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
