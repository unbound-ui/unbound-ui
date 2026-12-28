use unbound_layout::LayoutEngine;
use unbound_math::{Rect, Vec2};
use unbound_text::TextEngine;
use unbound_world::{NodeId, UiWorld};

use crate::persistence::AxisDesiredSize;
use crate::resizable_popup::{
    DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP, ResizeHandle,
    ResolvedResizeBounds, compute_handle_rects,
};
use crate::{PendingWidget, WidgetSpec};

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

#[inline]
pub(super) fn clamp_active_resize_min(
    resolved: &mut ResolvedResizeBounds,
    active_bounds_min: Vec2,
    active_start_size: Vec2,
) {
    resolved.min = resolved
        .min
        .min(active_bounds_min)
        .min(active_start_size)
        .min(resolved.max);
}

#[inline]
pub(super) fn needs_single_axis_relayout(
    desired_axes: AxisDesiredSize,
    measured_size: Vec2,
    safe_size: Vec2,
) -> bool {
    match (desired_axes.width, desired_axes.height) {
        (Some(eff_w), None) => {
            (eff_w - measured_size.x).abs() > 0.5 || measured_size.y > safe_size.y + 0.5
        }
        (None, Some(eff_h)) => {
            (eff_h - measured_size.y).abs() > 0.5 || measured_size.x > safe_size.x + 0.5
        }
        _ => false,
    }
}

#[inline]
pub(super) fn needs_popup_relayout(
    desired_axes: AxisDesiredSize,
    measured_size: Vec2,
    safe_size: Vec2,
) -> bool {
    match (desired_axes.width, desired_axes.height) {
        (Some(eff_w), Some(eff_h)) => {
            (eff_w - measured_size.x).abs() > 0.5 || (eff_h - measured_size.y).abs() > 0.5
        }
        (Some(_), None) | (None, Some(_)) => {
            needs_single_axis_relayout(desired_axes, measured_size, safe_size)
        }
        (None, None) => false,
    }
}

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

pub(super) fn sync_resize_handle_nodes(
    world: &mut UiWorld,
    final_card_rect: Rect,
    resize_edges_mask: u8,
    handles: &[(ResizeHandle, u64, NodeId)],
) -> Vec<(ResizeHandle, u64)> {
    let local_card_rect = Rect::new(0.0, 0.0, final_card_rect.width(), final_card_rect.height());
    let handle_rects = compute_handle_rects(
        local_card_rect,
        resize_edges_mask,
        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
        DEFAULT_RESIZE_CORNER_SIZE_DP,
    );
    let mut registered_handles = Vec::with_capacity(handle_rects.len());
    for (handle, local_rect) in handle_rects {
        if let Some(&(_, scoped_handle_key, handle_node)) =
            handles.iter().find(|(h, _, _)| *h == handle)
        {
            if let Some(node) = world.get_mut(handle_node) {
                node.rect = local_rect;
                node.world_rect = local_rect.translate(final_card_rect.origin);
            }
            registered_handles.push((handle, scoped_handle_key));
        }
    }
    registered_handles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScrollScopeBeginSpec;
    use core::panic::Location;
    use unbound_abi::{Dim, Edges, FlexDirection, NodeFlags, RawNodeDesc};
    use unbound_widgets::{ScrollAxis, ScrollBarStyle, ScrollBarVisibility, ScrollPersistence};

    #[track_caller]
    fn add_node(world: &mut UiWorld, parent: NodeId, desc: RawNodeDesc) -> NodeId {
        world.insert(parent, desc, Location::caller())
    }

    fn make_scroll_pending(scroll_node: NodeId, content_node: NodeId) -> PendingWidget {
        PendingWidget {
            key: 100,
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                scroll_key: 100,
                content_node,
                axis: ScrollAxis::Both,
                scrollbar_visibility: ScrollBarVisibility::Auto,
                scrollbar_style: ScrollBarStyle::default(),
                persistence: ScrollPersistence::Ephemeral,
                viewport_depth_z: 1,
                scrollbar_host_rect: None,
                scrollbar_host_node: None,
                overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
            })),
            z_base: 0,
            depth_z: 0,
        }
    }

    #[test]
    fn measure_subtree_content_fit_expands_from_scroll_scope_and_virtual_height() {
        let mut world = UiWorld::new();
        let root = world.root();
        let popup = add_node(&mut world, root, RawNodeDesc::default());
        let scroll = add_node(&mut world, popup, RawNodeDesc::default());
        let content = add_node(&mut world, scroll, RawNodeDesc::default());
        let virtual_body = add_node(
            &mut world,
            popup,
            RawNodeDesc {
                padding: Edges {
                    top: 8.0,
                    right: 8.0,
                    bottom: 8.0,
                    left: 8.0,
                },
                ..RawNodeDesc::default()
            },
        );

        world.get_mut(scroll).unwrap().world_rect = Rect::new(0.0, 40.0, 300.0, 200.0);
        world.get_mut(content).unwrap().world_rect = Rect::new(0.0, 40.0, 420.0, 680.0);
        world.get_mut(virtual_body).unwrap().world_rect = Rect::new(0.0, 40.0, 300.0, 180.0);

        let pending = vec![make_scroll_pending(scroll, content)];
        let measured = Vec2::new(320.0, 260.0);

        let scroll_fit = measure_subtree_content_fit(&world, &pending, (0, 1), measured, None);
        assert_eq!(scroll_fit, Vec2::new(440.0, 740.0));

        let virtual_fit = measure_subtree_content_fit(
            &world,
            &pending,
            (0, 1),
            measured,
            Some((900.0, Some(virtual_body))),
        );
        assert_eq!(virtual_fit, Vec2::new(440.0, 996.0));

        let fallback = measure_subtree_content_fit(
            &world,
            &pending,
            (5, 10),
            measured,
            Some((f32::NAN, Some(virtual_body))),
        );
        assert_eq!(fallback, measured);
    }

    #[test]
    fn solve_popup_subtree_respects_three_tier_viewports_and_single_axis_lock() {
        let cases = [
            (Vec2::new(360.0, 640.0), Vec2::new(328.0, 560.0), 300.0),
            (Vec2::new(800.0, 600.0), Vec2::new(752.0, 540.0), 420.0),
            (Vec2::new(1440.0, 900.0), Vec2::new(1392.0, 820.0), 560.0),
        ];

        for (viewport, safe_space, locked_w) in cases {
            let mut world = UiWorld::new();
            let mut layout = LayoutEngine::new();
            let mut text_engine = TextEngine::new();
            let root = world.root();

            let popup_desc = RawNodeDesc {
                direction: FlexDirection::Column as u8,
                width: Dim::px(locked_w),
                min_width: Dim::px(locked_w),
                max_width: Dim::px(locked_w),
                height: Dim::AUTO,
                min_height: Dim::px(40.0),
                max_height: Dim::px(safe_space.y),
                ..RawNodeDesc::default()
            };
            let popup = add_node(&mut world, root, popup_desc);
            let _child = add_node(
                &mut world,
                popup,
                RawNodeDesc {
                    width: Dim::px(locked_w * 0.5),
                    height: Dim::px(88.0),
                    min_height: Dim::px(88.0),
                    flex_shrink: 0.0,
                    ..RawNodeDesc::default()
                },
            );

            let _ = layout.solve_with_measurer(&mut world, root, viewport, |_, _, _| Vec2::ZERO);

            solve_popup_subtree(
                &mut layout,
                &mut world,
                &mut text_engine,
                &[],
                (0, 0),
                popup,
                viewport,
                safe_space,
                1.0,
            );

            let popup_rect = world.get(popup).unwrap().world_rect;
            assert!(
                (popup_rect.width() - locked_w).abs() <= 1.0,
                "viewport={viewport:?} locked_w={locked_w} got={}",
                popup_rect.width()
            );
            assert!(
                popup_rect.height() >= 88.0 - 1.0 && popup_rect.height() <= safe_space.y + 1.0,
                "viewport={viewport:?} height={} out of [88, {}]",
                popup_rect.height(),
                safe_space.y
            );
        }
    }

    #[test]
    fn translate_subtree_moves_root_rect_and_all_descendant_world_rects() {
        let mut world = UiWorld::new();
        let root = world.root();
        let popup = add_node(&mut world, root, RawNodeDesc::default());
        let child = add_node(&mut world, popup, RawNodeDesc::default());
        let grandchild = add_node(&mut world, child, RawNodeDesc::default());

        world.get_mut(popup).unwrap().rect = Rect::new(10.0, 20.0, 200.0, 100.0);
        world.get_mut(popup).unwrap().world_rect = Rect::new(10.0, 20.0, 200.0, 100.0);
        world.get_mut(child).unwrap().rect = Rect::new(8.0, 12.0, 100.0, 40.0);
        world.get_mut(child).unwrap().world_rect = Rect::new(18.0, 32.0, 100.0, 40.0);
        world.get_mut(grandchild).unwrap().rect = Rect::new(4.0, 4.0, 20.0, 20.0);
        world.get_mut(grandchild).unwrap().world_rect = Rect::new(22.0, 36.0, 20.0, 20.0);

        translate_subtree(&mut world, popup, Vec2::new(30.0, -10.0));

        assert_eq!(
            world.get(popup).unwrap().rect,
            Rect::new(40.0, 10.0, 200.0, 100.0)
        );
        assert_eq!(
            world.get(popup).unwrap().world_rect,
            Rect::new(40.0, 10.0, 200.0, 100.0)
        );
        assert_eq!(
            world.get(child).unwrap().rect,
            Rect::new(8.0, 12.0, 100.0, 40.0)
        );
        assert_eq!(
            world.get(child).unwrap().world_rect,
            Rect::new(48.0, 22.0, 100.0, 40.0)
        );
        assert_eq!(
            world.get(grandchild).unwrap().rect,
            Rect::new(4.0, 4.0, 20.0, 20.0)
        );
        assert_eq!(
            world.get(grandchild).unwrap().world_rect,
            Rect::new(52.0, 26.0, 20.0, 20.0)
        );
    }

    #[test]
    fn single_axis_relayout_and_active_resize_min_clamping_match_adr_0118() {
        let measured = Vec2::new(320.0, 240.0);
        let safe = Vec2::new(600.0, 500.0);

        assert!(!needs_single_axis_relayout(
            AxisDesiredSize {
                width: Some(320.2),
                height: None,
            },
            measured,
            safe,
        ));
        assert!(needs_single_axis_relayout(
            AxisDesiredSize {
                width: Some(400.0),
                height: None,
            },
            measured,
            safe,
        ));
        assert!(needs_single_axis_relayout(
            AxisDesiredSize {
                width: None,
                height: Some(240.0),
            },
            Vec2::new(650.0, 240.0),
            safe,
        ));
        let both_locked = AxisDesiredSize {
            width: Some(400.0),
            height: Some(240.0),
        };
        assert!(!needs_single_axis_relayout(both_locked, measured, safe));
        assert!(needs_popup_relayout(both_locked, measured, safe));

        let mut resolved = ResolvedResizeBounds {
            min: Vec2::new(280.0, 200.0),
            max: Vec2::new(500.0, 420.0),
            default_size: Vec2::new(320.0, 240.0),
        };
        clamp_active_resize_min(
            &mut resolved,
            Vec2::new(240.0, 220.0),
            Vec2::new(260.0, 180.0),
        );
        assert_eq!(resolved.min, Vec2::new(240.0, 180.0));
    }

    #[test]
    fn sync_resize_handle_nodes_aligns_world_rects_with_card_origin() {
        let mut world = UiWorld::new();
        let root = world.root();
        let right_node = add_node(&mut world, root, RawNodeDesc::default());
        let bottom_node = add_node(&mut world, root, RawNodeDesc::default());
        let br_node = add_node(&mut world, root, RawNodeDesc::default());

        let handles = vec![
            (ResizeHandle::Right, 11, right_node),
            (ResizeHandle::Bottom, 12, bottom_node),
            (ResizeHandle::BottomRight, 13, br_node),
        ];
        let mask = ResizeHandle::Right.bit()
            | ResizeHandle::Bottom.bit()
            | ResizeHandle::BottomRight.bit();
        let card_rect = Rect::new(120.0, 80.0, 300.0, 200.0);

        let registered = sync_resize_handle_nodes(&mut world, card_rect, mask, &handles);
        assert_eq!(registered.len(), 3);

        let right_world = world.get(right_node).unwrap().world_rect;
        let right_local = world.get(right_node).unwrap().rect;
        assert_eq!(right_world, right_local.translate(card_rect.origin));
        assert!(right_world.max().x >= card_rect.max().x - 1.0);
    }

    #[test]
    fn solve_popup_subtree_reflows_wrapped_content_on_narrower_locked_width() {
        let mut world = UiWorld::new();
        let mut layout = LayoutEngine::new();
        let mut text_engine = TextEngine::new();
        let root = world.root();

        let popup = add_node(
            &mut world,
            root,
            RawNodeDesc {
                direction: FlexDirection::Row as u8,
                flags: NodeFlags::WRAP.bits(),
                width: Dim::px(400.0),
                min_width: Dim::px(400.0),
                max_width: Dim::px(400.0),
                height: Dim::AUTO,
                ..RawNodeDesc::default()
            },
        );
        for _ in 0..2 {
            add_node(
                &mut world,
                popup,
                RawNodeDesc {
                    width: Dim::px(180.0),
                    height: Dim::px(40.0),
                    ..RawNodeDesc::default()
                },
            );
        }

        solve_popup_subtree(
            &mut layout,
            &mut world,
            &mut text_engine,
            &[],
            (0, 0),
            popup,
            Vec2::new(800.0, 600.0),
            Vec2::new(720.0, 520.0),
            1.0,
        );
        let wide_h = world.get(popup).unwrap().world_rect.height();
        assert!((wide_h - 40.0).abs() <= 1.0, "expected 40, got {wide_h}");

        let mut desc = world.get(popup).unwrap().desc;
        desc.width = Dim::px(240.0);
        desc.min_width = Dim::px(240.0);
        desc.max_width = Dim::px(240.0);
        world.set_desc(popup, desc);

        solve_popup_subtree(
            &mut layout,
            &mut world,
            &mut text_engine,
            &[],
            (0, 0),
            popup,
            Vec2::new(800.0, 600.0),
            Vec2::new(720.0, 520.0),
            1.0,
        );
        let narrow_h = world.get(popup).unwrap().world_rect.height();
        assert!(
            (narrow_h - 80.0).abs() <= 1.0,
            "expected 80, got {narrow_h}"
        );
    }
}
