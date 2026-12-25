//! Wave-5 hit-testing, pointer capture, and event routing boundary regression tests.
//!
//! Covers:
//! 1. Overlapping z-order hit priority (`HitLayer`, `z`, explicit `order`, registration order).
//! 2. Clip rect outside click pass-through (rect, rounded/superellipse, and degenerate clips).
//! 3. Disabled / invisible / pass-through node skipping (zero-size, negative-size, `receive_events = false`).
//! 4. Pointer capture lifecycle, capture/bubble dispatch order, `stop_propagation` blocking,
//!    ancestor hover bubbling isolation, and `InputRoutingPipeline` / `WheelBoundaryPolicy` arbitration.
//! 5. Extreme coordinate (`negative`, `huge`, `NaN`, `±Inf`, zero-width/zero-height) zero-panic
//!    sanitization and double-run determinism verification.

use unbound_abi::LayerTier;
use unbound_input::{
    Buttons, ClipRect, CursorKind, DEBUG_LAYER, HitLayer, HitPolicyFlags, HitRegion,
    InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, PointerButton, PointerConfig,
    PointerEvent, PointerState, ResizeEdge, RoutedKeyKind, Router, Shape, UI_LAYER,
    WheelBoundaryPolicy, WheelRoutingSnapshot, WheelRoutingStage, pick, pick_index, pick_stack,
    point_in_obb, point_in_polygon, point_in_rotated_rect, resize_edge, rounded_rect_sdf,
    superellipse_rect_sdf,
};
use unbound_math::{Affine2, CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, Rect, Vec2};
use unbound_vector::QuadSegment;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DispatchPhase {
    Capture,
    Target,
    Bubble,
}

/// Dispatches an event along a top-to-bottom pick stack in DOM-style capture -> target -> bubble
/// order, halting further propagation as soon as `handler` returns `true` (`stop_propagation`).
fn dispatch_capture_then_bubble<F>(
    pick_stack_top_first: &[&HitRegion],
    mut handler: F,
) -> Vec<(DispatchPhase, u64)>
where
    F: FnMut(DispatchPhase, u64) -> bool,
{
    let mut trace = Vec::new();
    let Some((target, ancestors_top_first)) = pick_stack_top_first.split_first() else {
        return trace;
    };

    // Capture phase: outermost ancestor -> innermost ancestor.
    for ancestor in ancestors_top_first.iter().rev() {
        trace.push((DispatchPhase::Capture, ancestor.node));
        if handler(DispatchPhase::Capture, ancestor.node) {
            return trace;
        }
    }

    // Target phase.
    trace.push((DispatchPhase::Target, target.node));
    if handler(DispatchPhase::Target, target.node) {
        return trace;
    }

    // Bubble phase: innermost ancestor -> outermost ancestor.
    for ancestor in ancestors_top_first {
        trace.push((DispatchPhase::Bubble, ancestor.node));
        if handler(DispatchPhase::Bubble, ancestor.node) {
            return trace;
        }
    }

    trace
}

#[test]
fn w5_overlapping_z_order_layer_order_and_registration_priority() {
    let probe = Vec2::new(50.0, 50.0);
    let bounds = rect(0.0, 0.0, 100.0, 100.0);

    // 1. Strict layer precedence overrides arbitrarily large z, order, and node IDs.
    let regions = vec![
        HitRegion::new(u64::MAX, HitLayer::Canvas, u32::MAX, bounds).with_order(u32::MAX),
        HitRegion::new(10, HitLayer::Flow, 500, bounds).with_order(50),
        HitRegion::new(20, HitLayer::PageChrome, 10, bounds).with_order(1),
        HitRegion::new(30, HitLayer::TransientPopup, 0, bounds).with_order(0),
        HitRegion::new(40, HitLayer::ModalStack, 0, bounds).with_order(0),
        HitRegion::new(50, HitLayer::TopMost, 0, bounds).with_order(0),
        HitRegion::new(60, DEBUG_LAYER, 0, bounds).with_order(0),
    ];

    let stack_nodes: Vec<u64> = pick_stack(&regions, probe).iter().map(|r| r.node).collect();
    assert_eq!(stack_nodes, vec![60, 50, 40, 30, 20, 10, u64::MAX]);
    assert_eq!(pick(&regions, probe).map(|r| r.node), Some(60));
    assert_eq!(pick_index(&regions, probe), Some(6));

    // 2. Within same layer: z > explicit order > registration index (never node ID hash).
    let same_layer = vec![
        HitRegion::ui(999, 10, bounds).with_order(5),
        HitRegion::ui(1, 10, bounds).with_order(5),
        HitRegion::ui(2, 10, bounds).with_order(9),
        HitRegion::ui(3, 11, bounds).with_order(0),
        HitRegion::ui(4, 9, bounds).with_order(999),
    ];
    let ordered: Vec<u64> = pick_stack(&same_layer, probe)
        .iter()
        .map(|r| r.node)
        .collect();
    assert_eq!(ordered, vec![3, 2, 1, 999, 4]);
    assert_eq!(pick(&same_layer, probe).map(|r| r.node), Some(3));
    assert_eq!(pick_index(&same_layer, probe), Some(3));

    // Router pick / pick_all / hover must agree with free hit functions.
    let mut router = Router::default();
    router.set_regions(same_layer);
    let _ = router.pointer_move(probe);
    assert_eq!(router.hover(), Some(3));
    assert_eq!(router.pick(probe).map(|r| r.node), Some(3));
    assert_eq!(
        router
            .pick_all(probe)
            .iter()
            .map(|r| r.node)
            .collect::<Vec<_>>(),
        vec![3, 2, 1, 999, 4]
    );
}

#[test]
fn w5_clip_rect_outside_clicks_pass_through_to_underlying_node() {
    let underlay =
        HitRegion::ui(100, 1, rect(0.0, 0.0, 200.0, 200.0)).with_cursor(CursorKind::Default);
    let clipped_overlay = HitRegion::ui(200, 10, rect(0.0, 0.0, 200.0, 200.0))
        .with_clip(ClipRect::new(rect(20.0, 20.0, 80.0, 80.0)))
        .with_cursor(CursorKind::Pointer);
    let rounded_clipped = HitRegion::ui(300, 20, rect(20.0, 20.0, 80.0, 80.0))
        .with_clip(
            ClipRect::rounded(rect(20.0, 20.0, 80.0, 80.0), 30.0)
                .with_corner_n(CORNER_N_IOS_SQUIRCLE),
        )
        .with_cursor(CursorKind::Grab);
    let zero_clip_node = HitRegion::ui(400, 30, rect(0.0, 0.0, 200.0, 200.0))
        .with_clip(ClipRect::new(rect(50.0, 50.0, 0.0, 0.0)));

    let mut router = Router::default();
    router.set_regions(vec![
        underlay,
        clipped_overlay,
        rounded_clipped,
        zero_clip_node,
    ]);

    // Inside rounded clip interior -> hits 300; zero-area clip node 400 is skipped.
    let inside_center = Vec2::new(60.0, 60.0);
    let _ = router.pointer_move(inside_center);
    assert_eq!(router.hover(), Some(300));
    assert_eq!(router.cursor(), CursorKind::Grab);

    // Inside rectangular clip (20..100)^2 but cut off by rounded clip corner at (21, 21) ->
    // passes through 300 and hits 200.
    let rounded_corner_miss = Vec2::new(21.0, 21.0);
    let _ = router.pointer_move(rounded_corner_miss);
    assert_eq!(router.hover(), Some(200));
    assert_eq!(router.cursor(), CursorKind::Pointer);

    // Outside both clip rects at (150, 150) -> passes through 400, 300, 200 and clicks 100.
    let outside_clip = Vec2::new(150.0, 150.0);
    let down = router.pointer_down(outside_clip, 1.0);
    assert!(matches!(
        down,
        Some(PointerEvent::Down {
            target: Some(100),
            ..
        })
    ));
    let up = router.pointer_up(outside_clip, 1.05);
    assert!(up.iter().any(|e| matches!(
        e,
        PointerEvent::Click {
            target: 100,
            count: 1,
            ..
        }
    )));
    assert_eq!(router.hover(), Some(100));
}

#[test]
fn w5_disabled_invisible_and_zero_size_nodes_are_skipped() {
    let probe = Vec2::new(40.0, 40.0);
    let active_base =
        HitRegion::ui(1, 1, rect(0.0, 0.0, 100.0, 100.0)).with_cursor(CursorKind::Pointer);

    // Simulated disabled / pointer-events:none overlay above active_base.
    let disabled_passthrough =
        HitRegion::new(2, HitLayer::ModalStack, 99, rect(0.0, 0.0, 100.0, 100.0))
            .pass_through()
            .with_cursor(CursorKind::NotAllowed);

    // Collapsed / invisible zero-width, zero-height, zero-area, and negative-size nodes positioned
    // right on the probe coordinate.
    let zero_width = HitRegion::ui(3, 50, rect(40.0, 0.0, 0.0, 100.0));
    let zero_height = HitRegion::ui(4, 51, rect(0.0, 40.0, 100.0, 0.0));
    let zero_area_rounded =
        HitRegion::ui(5, 52, rect(40.0, 40.0, 0.0, 0.0)).with_shape(Shape::rounded([8.0; 4]));
    let negative_size = HitRegion::ui(6, 53, rect(40.0, 40.0, -20.0, -20.0));
    let zero_obb = HitRegion::ui(7, 54, rect(40.0, 40.0, 0.0, 10.0))
        .with_obb(rect(40.0, 40.0, 0.0, 10.0), Affine2::IDENTITY);
    let degenerate_poly =
        HitRegion::ui(8, 55, rect(0.0, 0.0, 100.0, 100.0)).with_shape(Shape::Polygon(vec![
            Vec2::new(40.0, 40.0),
            Vec2::new(60.0, 60.0),
        ]));

    let regions = vec![
        active_base,
        disabled_passthrough,
        zero_width,
        zero_height,
        zero_area_rounded,
        negative_size,
        zero_obb,
        degenerate_poly,
    ];

    assert_eq!(pick(&regions, probe).map(|r| r.node), Some(1));
    assert_eq!(
        pick_stack(&regions, probe)
            .iter()
            .map(|r| r.node)
            .collect::<Vec<_>>(),
        vec![1]
    );

    let mut router = Router::default();
    router.set_regions(regions);
    let _ = router.pointer_move(probe);
    assert_eq!(router.hover(), Some(1));
    assert_eq!(router.cursor(), CursorKind::Pointer);
    let down = router.pointer_down(probe, 0.1);
    assert!(matches!(
        down,
        Some(PointerEvent::Down {
            target: Some(1),
            ..
        })
    ));
    let wheel_stack = router.wheel(Vec2::new(0.0, -3.0), probe);
    assert_eq!(
        wheel_stack.iter().map(|r| r.node).collect::<Vec<_>>(),
        vec![1]
    );
}

#[test]
fn w5_pointer_capture_eviction_cancel_and_drag_isolation() {
    let mut router = Router::new(PointerConfig {
        drag_slop: 4.0,
        double_click_window: 0.5,
        double_click_slop: 4.0,
        single_click_cooldown_ms: 0,
    });
    router.set_regions(vec![
        HitRegion::ui(10, 1, rect(0.0, 0.0, 100.0, 100.0)).with_cursor(CursorKind::Grab),
        HitRegion::ui(20, 2, rect(120.0, 0.0, 100.0, 100.0)).with_cursor(CursorKind::Pointer),
    ]);

    // 1. Press node 10, cross drag slop outside viewport -> capture stays on 10.
    let down = router.pointer_down(Vec2::new(50.0, 50.0), 1.0);
    assert!(matches!(
        down,
        Some(PointerEvent::Down {
            target: Some(10),
            click_count: 1,
            ..
        })
    ));
    assert_eq!(router.pointer().capture(), Some(10));

    let drag_start = router.pointer_move(Vec2::new(150.0, 50.0));
    assert!(matches!(
        drag_start,
        Some(PointerEvent::DragStart {
            target: 10,
            button: PointerButton::Left,
            ..
        })
    ));
    assert_eq!(router.cursor(), CursorKind::Grabbing);

    // Secondary button press/release during active left drag must not break primary capture.
    let _ = router.pointer_down_button(Vec2::new(155.0, 50.0), PointerButton::Right, 1.05);
    let sec_up = router.pointer_up_button(Vec2::new(155.0, 50.0), PointerButton::Right, 1.08);
    assert_eq!(sec_up.len(), 1);
    assert!(router.pointer().is_dragging());
    assert_eq!(router.pointer().capture(), Some(10));

    // Drag continues to negative coordinates outside all regions.
    let drag_out = router.pointer_move(Vec2::new(-50.0, -25.0));
    assert!(matches!(
        drag_out,
        Some(PointerEvent::Drag { target: 10, .. })
    ));

    // Primary release emits Up + DragEnd (no Click) and re-resolves hover.
    let up = router.pointer_up(Vec2::new(150.0, 50.0), 1.2);
    assert!(up.iter().any(|e| matches!(
        e,
        PointerEvent::DragEnd {
            target: 10,
            button: PointerButton::Left,
            ..
        }
    )));
    assert!(!up.iter().any(|e| matches!(e, PointerEvent::Click { .. })));
    assert_eq!(router.pointer().capture(), None);
    assert_eq!(router.hover(), Some(20));
    assert_eq!(router.cursor(), CursorKind::Pointer);

    // 2. Explicit grab_capture eviction and release_capture.
    assert_eq!(router.grab_capture(10), None);
    assert_eq!(
        router.grab_capture(20),
        Some(PointerEvent::CaptureLost { target: 10 })
    );
    assert_eq!(
        router.release_capture(),
        Some(PointerEvent::CaptureLost { target: 20 })
    );
    assert_eq!(router.pointer().capture(), None);

    // 3. Sub-slop release outside pressed target withholds Click and resets double-click sequence.
    let _ = router.pointer_down(Vec2::new(99.0, 50.0), 2.0);
    let miss_up = router.pointer_up(Vec2::new(101.0, 50.0), 2.05);
    assert!(!miss_up.iter().any(|e| matches!(
        e,
        PointerEvent::Click { .. } | PointerEvent::DoubleClick { .. }
    )));
    let next_down = router.pointer_down(Vec2::new(99.0, 50.0), 2.1);
    assert!(matches!(
        next_down,
        Some(PointerEvent::Down {
            target: Some(10),
            click_count: 1,
            ..
        })
    ));

    // 4. Physical button sync self-heals stuck capture.
    let lost = router.sync_pointer_buttons(Buttons::default());
    assert_eq!(lost, Some(PointerEvent::CaptureLost { target: 10 }));
    assert_eq!(router.pointer().capture(), None);
}

#[test]
fn w5_event_capture_bubble_order_and_stop_propagation_barriers() {
    let probe = Vec2::new(50.0, 50.0);
    let bounds = rect(0.0, 0.0, 100.0, 100.0);

    // Hierarchy (bottom -> top): root(1) -> card(2, ancestor_hover) -> panel(3, block_ancestor_hover)
    // -> inner_group(4, ancestor_hover) -> leaf(5).
    let mut router = Router::default();
    router.set_regions(vec![
        HitRegion::ui(1, 1, bounds).with_ancestor_hover(true),
        HitRegion::ui(2, 2, bounds).with_ancestor_hover(true),
        HitRegion::ui(3, 3, bounds)
            .with_ancestor_hover(true)
            .with_block_ancestor_hover(true),
        HitRegion::ui(4, 4, bounds).with_ancestor_hover(true),
        HitRegion::ui(5, 5, bounds),
    ]);

    // 1. Ancestor hover bubbling stops at block_ancestor_hover barrier (node 3):
    // 5 is direct hover, 4 and 3 receive ancestor hover, 2 and 1 are blocked.
    let _ = router.pointer_move(probe);
    assert_eq!(router.hover(), Some(5));
    assert_eq!(router.hovered_ancestors(), &[4, 3]);
    assert!(router.is_hovered(5));
    assert!(router.is_hovered(4));
    assert!(router.is_hovered(3));
    assert!(!router.is_hovered(2));
    assert!(!router.is_hovered(1));

    // 2. Capture -> Target -> Bubble order and stop_propagation at capture/target/bubble stages.
    let stack = router.pick_all(probe);
    assert_eq!(
        stack.iter().map(|r| r.node).collect::<Vec<_>>(),
        vec![5, 4, 3, 2, 1]
    );

    let full_trace = dispatch_capture_then_bubble(&stack, |_, _| false);
    assert_eq!(
        full_trace,
        vec![
            (DispatchPhase::Capture, 1),
            (DispatchPhase::Capture, 2),
            (DispatchPhase::Capture, 3),
            (DispatchPhase::Capture, 4),
            (DispatchPhase::Target, 5),
            (DispatchPhase::Bubble, 4),
            (DispatchPhase::Bubble, 3),
            (DispatchPhase::Bubble, 2),
            (DispatchPhase::Bubble, 1),
        ]
    );

    // Stop during capture at node 2 -> prevents reaching 3, 4, target 5, and bubble phase.
    let stop_in_capture = dispatch_capture_then_bubble(&stack, |phase, node| {
        phase == DispatchPhase::Capture && node == 2
    });
    assert_eq!(
        stop_in_capture,
        vec![(DispatchPhase::Capture, 1), (DispatchPhase::Capture, 2)]
    );

    // Stop at target node 5 -> prevents bubble phase.
    let stop_at_target = dispatch_capture_then_bubble(&stack, |phase, node| {
        phase == DispatchPhase::Target && node == 5
    });
    assert_eq!(
        stop_at_target,
        vec![
            (DispatchPhase::Capture, 1),
            (DispatchPhase::Capture, 2),
            (DispatchPhase::Capture, 3),
            (DispatchPhase::Capture, 4),
            (DispatchPhase::Target, 5),
        ]
    );

    // Stop during bubble at node 3 -> prevents bubbling to 2 and 1.
    let stop_in_bubble = dispatch_capture_then_bubble(&stack, |phase, node| {
        phase == DispatchPhase::Bubble && node == 3
    });
    assert_eq!(
        stop_in_bubble,
        vec![
            (DispatchPhase::Capture, 1),
            (DispatchPhase::Capture, 2),
            (DispatchPhase::Capture, 3),
            (DispatchPhase::Capture, 4),
            (DispatchPhase::Target, 5),
            (DispatchPhase::Bubble, 4),
            (DispatchPhase::Bubble, 3),
        ]
    );

    // 3. Cross-LayerTier & Cross-HitLayer isolation for ancestor hover bubbling.
    let tier_popup_z = u32::from(LayerTier::TransientPopup.base());
    router.set_regions(vec![
        HitRegion::ui(10, 1, bounds).with_ancestor_hover(true),
        HitRegion::ui(20, tier_popup_z, bounds),
    ]);
    router.refresh_at(probe);
    assert_eq!(router.hover(), Some(20));
    assert!(
        router.hovered_ancestors().is_empty(),
        "ancestor hover must not cross LayerTier boundary"
    );

    // 4. Unified routing pipeline arbitration & wheel boundary hard-stop.
    let modal_escape = InputRoutingPipeline::plan(
        &InputRoutingSnapshot {
            modal_trap_active: true,
            modal_absorbs_escape: true,
            focused_control_active: true,
            overlay_layer_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        },
        RoutedKeyKind::Escape,
    );
    assert_eq!(modal_escape.primary, InputRoutingStage::ModalTrap);
    assert_eq!(
        modal_escape.fallback_chain.as_slice(),
        &[InputRoutingStage::FocusedControl]
    );
    assert!(modal_escape.blocks_app_fallback);
    assert!(modal_escape.blocks_text_fallback);

    let occluded_wheel = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
        top_hit_has_wheel_policy: true,
        top_hit_occluded: true,
        overlay_blocks_wheel: true,
        ctrl_held: true,
        ctrl_wheel_zoom_enabled: true,
        has_vertical_delta: true,
        ..WheelRoutingSnapshot::default()
    });
    assert!(!occluded_wheel.allow_top_hit_policy);
    assert!(!occluded_wheel.allow_ui_scale_fallback);
    assert_eq!(occluded_wheel.primary, WheelRoutingStage::RouterWheelBubble);

    assert!(!WheelBoundaryPolicy::new(false, false).should_hard_stop());
    assert!(WheelBoundaryPolicy::new(true, false).should_hard_stop());
    assert!(WheelBoundaryPolicy::new(false, true).should_hard_stop());
}

#[derive(Clone, Debug, PartialEq)]
struct DeterminismTrace {
    picks: Vec<Option<u64>>,
    stacks: Vec<Vec<u64>>,
    hovers: Vec<Option<u64>>,
    ancestors: Vec<Vec<u64>>,
    cursors: Vec<CursorKind>,
    events: Vec<Vec<PointerEvent>>,
    last_wheels: Vec<Vec2>,
}

fn run_extreme_and_routing_scenario() -> DeterminismTrace {
    let regions = vec![
        // Negative coordinate region.
        HitRegion::ui(1, 1, rect(-1_000_000.0, -1_000_000.0, 500_000.0, 500_000.0))
            .with_cursor(CursorKind::Pointer)
            .with_ancestor_hover(true),
        // Huge finite coordinate region.
        HitRegion::ui(2, 2, rect(1.0e12, 1.0e12, 1.0e6, 1.0e6)).with_cursor(CursorKind::Grab),
        // Standard origin region with clip and policy flags.
        HitRegion::ui(3, 5, rect(0.0, 0.0, 120.0, 80.0))
            .with_clip(ClipRect::rounded(rect(0.0, 0.0, 120.0, 80.0), 12.0))
            .with_policy(HitPolicyFlags::CONSUME_WHEEL.union(HitPolicyFlags::PRE_DISPATCH_WHEEL))
            .with_cursor(CursorKind::Text),
        // Malformed / degenerate regions: zero width, zero height, negative size, NaN, ±Inf.
        HitRegion::ui(10, 99, rect(10.0, 10.0, 0.0, 50.0)),
        HitRegion::ui(11, 99, rect(10.0, 10.0, 50.0, 0.0)),
        HitRegion::ui(12, 99, rect(10.0, 10.0, -50.0, -50.0)),
        HitRegion::ui(13, 99, rect(f32::NAN, 0.0, 100.0, 100.0)),
        HitRegion::ui(14, 99, rect(0.0, 0.0, f32::INFINITY, 100.0)),
        HitRegion::ui(
            15,
            99,
            rect(
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::INFINITY,
            ),
        ),
        HitRegion::ui(16, 99, rect(0.0, 0.0, 120.0, 80.0)).with_shape(Shape::Rounded {
            radii: [f32::NAN, 4.0, 4.0, 4.0],
            corner_n: CORNER_N_ROUND,
        }),
        HitRegion::new(17, HitLayer::Canvas, 99, rect(0.0, 0.0, 100.0, 100.0)).with_shape(
            Shape::Bezier {
                quad: QuadSegment {
                    p0: Vec2::new(f32::NAN, 0.0),
                    p1: Vec2::new(50.0, 50.0),
                    p2: Vec2::new(100.0, 0.0),
                },
                half_width: 4.0,
            },
        ),
        HitRegion::ui(18, 99, rect(0.0, 0.0, 100.0, 100.0)).with_shape(Shape::Polygon(vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(f32::INFINITY, 0.0),
            Vec2::new(0.0, 100.0),
        ])),
    ];

    let probes = [
        Vec2::new(-750_000.0, -750_000.0),
        Vec2::new(1.0e12 + 250_000.0, 1.0e12 + 250_000.0),
        Vec2::new(40.0, 40.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(f32::NAN, 40.0),
        Vec2::new(40.0, f32::NAN),
        Vec2::new(f32::INFINITY, 40.0),
        Vec2::new(f32::NEG_INFINITY, 40.0),
        Vec2::new(f32::MAX * 0.25, -f32::MAX * 0.25),
    ];

    let mut router = Router::default();
    router.set_regions(regions.clone());

    let mut trace = DeterminismTrace {
        picks: Vec::new(),
        stacks: Vec::new(),
        hovers: Vec::new(),
        ancestors: Vec::new(),
        cursors: Vec::new(),
        events: Vec::new(),
        last_wheels: Vec::new(),
    };

    for &pt in &probes {
        trace.picks.push(pick(&regions, pt).map(|r| r.node));
        trace
            .stacks
            .push(pick_stack(&regions, pt).iter().map(|r| r.node).collect());
        let ev = router.pointer_move(pt).into_iter().collect();
        trace.events.push(ev);
        trace.hovers.push(router.hover());
        trace.ancestors.push(router.hovered_ancestors().to_vec());
        trace.cursors.push(router.cursor());
    }

    // Valid press on node 3, poisoned NaN move/refresh/wheel, then non-finite release must finish
    // cleanly with finite fallback position and never leave the button stuck.
    let down = router.pointer_down(Vec2::new(40.0, 40.0), 1.0);
    trace.events.push(down.into_iter().collect());
    assert_eq!(
        router.pointer_move(Vec2::new(f32::NAN, f32::INFINITY)),
        None
    );
    router.refresh_at(Vec2::new(f32::NEG_INFINITY, f32::NAN));
    router.set_last_position(Vec2::new(f32::NAN, 0.0));
    let bad_wheel = router.wheel(
        Vec2::new(f32::NAN, f32::INFINITY),
        Vec2::new(f32::NAN, 10.0),
    );
    assert!(bad_wheel.is_empty());
    assert_eq!(router.last_wheel(), Vec2::ZERO);
    trace.last_wheels.push(router.last_wheel());

    let up_events = router.pointer_up(Vec2::new(f32::NAN, f32::INFINITY), 1.1);
    assert!(!up_events.is_empty());
    assert!(
        up_events.iter().all(|e| match e {
            PointerEvent::Up { position, .. }
            | PointerEvent::DragEnd { position, .. }
            | PointerEvent::Click { position, .. }
            | PointerEvent::DoubleClick { position, .. } => position.is_finite(),
            _ => true,
        }),
        "sanitized release events must carry finite coordinates"
    );
    assert_eq!(router.pointer().capture(), None);
    trace.events.push(up_events);

    // Valid wheel on node 3 still works cleanly after malformed inputs.
    let ok_wheel = router.wheel(Vec2::new(0.0, -2.0), Vec2::new(40.0, 40.0));
    assert_eq!(ok_wheel.first().map(|r| r.node), Some(3));
    trace.last_wheels.push(router.last_wheel());

    trace
}

#[test]
fn w5_extreme_coordinates_zero_panic_sanitization_and_double_run_determinism() {
    // 1. Direct geometry helpers must never panic and must reject non-finite / zero-size inputs.
    let bad_points = [
        Vec2::new(f32::NAN, 0.0),
        Vec2::new(0.0, f32::NAN),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(f32::NEG_INFINITY, 50.0),
    ];
    let unit_rect = rect(0.0, 0.0, 100.0, 100.0);
    let tri = [
        Vec2::new(0.0, 0.0),
        Vec2::new(100.0, 0.0),
        Vec2::new(0.0, 100.0),
    ];

    for p in bad_points {
        assert!(!ClipRect::new(unit_rect).contains(p));
        assert!(!ClipRect::rounded(unit_rect, 10.0).contains(p));
        assert_eq!(rounded_rect_sdf(unit_rect, [10.0; 4], p), f32::INFINITY);
        assert_eq!(
            superellipse_rect_sdf(unit_rect, [10.0; 4], CORNER_N_ROUND, p),
            f32::INFINITY
        );
        assert!(!point_in_obb(unit_rect, Affine2::IDENTITY, p));
        assert!(!point_in_rotated_rect(unit_rect, 0.5, p));
        assert!(!point_in_polygon(&tri, p));
        assert_eq!(resize_edge(p, Vec2::new(800.0, 600.0), 6.0, 12.0), None);
    }

    // Zero-size SDF and non-finite resize parameters must be rejected.
    assert_eq!(
        rounded_rect_sdf(rect(10.0, 10.0, 0.0, 50.0), [4.0; 4], Vec2::new(10.0, 20.0)),
        f32::INFINITY
    );
    assert_eq!(
        resize_edge(
            Vec2::new(1.0, 1.0),
            Vec2::new(f32::INFINITY, 600.0),
            6.0,
            12.0
        ),
        None
    );
    assert_eq!(
        resize_edge(Vec2::new(1.0, 1.0), Vec2::new(800.0, 600.0), f32::NAN, 12.0),
        None
    );
    assert_eq!(
        resize_edge(Vec2::new(2.0, 2.0), Vec2::new(800.0, 600.0), 6.0, 12.0),
        Some(ResizeEdge::NorthWest)
    );

    // PointerState direct non-finite sanitization check.
    let mut ps = PointerState::new(PointerConfig::default());
    let down = ps.on_down(
        Some(7),
        Vec2::new(f32::NAN, f32::INFINITY),
        PointerButton::Left,
        f64::NAN,
    );
    assert!(matches!(
        down,
        Some(PointerEvent::Down { position, .. }) if position.is_finite()
    ));
    assert_eq!(ps.on_move(Vec2::new(f32::NEG_INFINITY, 1.0)), None);
    let up = ps.on_up(
        Vec2::new(f32::INFINITY, f32::NAN),
        PointerButton::Left,
        f64::INFINITY,
    );
    assert!(matches!(
        up.first(),
        Some(PointerEvent::Up { position, .. }) if position.is_finite()
    ));

    // 2. Double-run determinism: two independent executions must produce bit-identical traces.
    let run_a = run_extreme_and_routing_scenario();
    let run_b = run_extreme_and_routing_scenario();
    assert_eq!(
        run_a, run_b,
        "double-run hit-testing and event routing trace must be strictly deterministic"
    );

    // Sanity check key hits from the scenario:
    // probe 0 (-750k, -750k) -> node 1; probe 1 (1e12+500, 1e12+500) -> node 2;
    // probe 2 (40, 40) -> node 3; malformed probes 4..8 -> None without poisoning hover.
    assert_eq!(run_a.picks[0], Some(1));
    assert_eq!(run_a.picks[1], Some(2));
    assert_eq!(run_a.picks[2], Some(3));
    assert_eq!(run_a.picks[4], None);
    assert_eq!(run_a.picks[5], None);
    assert_eq!(run_a.picks[6], None);
    assert_eq!(run_a.picks[7], None);
    // Hover stays on last valid target (node 3) after malformed NaN/Inf pointer moves.
    assert_eq!(run_a.hovers[2], Some(3));
    assert_eq!(run_a.hovers[4], Some(3));
    assert_eq!(run_a.hovers[5], Some(3));
    assert_eq!(run_a.hovers[6], Some(3));
    assert_eq!(run_a.hovers[7], Some(3));
}
