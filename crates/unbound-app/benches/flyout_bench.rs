//! `Flyout` 单帧自适应落位、`split_z` 合批与 `AvoidanceSession` 10 节点防震荡微基准。

use core::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use unbound_anim::MotionPolicy;
use unbound_app::{AvoidanceSession, FlyoutBatchInput, assign_non_overlapping_flyout_tiers};
use unbound_math::{Rect, Vec2};
use unbound_widgets::Placement;
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, AvoidanceShrinkAxes, ExclusionZone,
    OverflowPolicy,
};
use unbound_widgets::overlay::{OverlayKind, place_adaptive_popup};

fn build_session_items() -> (AvoidanceLayoutConfig, Vec<AvoidanceItem>) {
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let config = AvoidanceLayoutConfig::new(viewport);
    let mut items = Vec::with_capacity(10);
    for idx in 0..10u64 {
        let col = (idx % 5) as f32;
        let row = (idx / 5) as f32;
        let item = AvoidanceItem::movable(
            100 + idx,
            AvoidanceLayerId::POPUP,
            100 - (idx as i32) * 5,
            Rect::new(80.0 + col * 180.0, 90.0 + row * 220.0, 240.0, 190.0),
        )
        .with_min_size(Vec2::new(160.0, 120.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(140.0, 88.0)])
        .with_overflow_policy(if idx >= 8 {
            OverflowPolicy::Suspend
        } else {
            OverflowPolicy::OverlapFallback
        });
        items.push(item);
    }
    (config, items)
}

fn bench_avoidance_session_10_nodes(c: &mut Criterion) {
    let (config, items) = build_session_items();
    let mut session = AvoidanceSession::default();
    session.register_exclusion_zone(
        ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(6.0),
    );
    session.register_exclusion_zone(
        ExclusionZone::new(Rect::new(340.0, 656.0, 600.0, 52.0)).with_gap(8.0),
    );

    let mut now_ms = 0u64;
    c.bench_function("avoidance_session_10_nodes_solve", |b| {
        b.iter(|| {
            now_ms = now_ms.wrapping_add(16);
            session.solve(
                black_box(&items),
                black_box(&config),
                now_ms,
                0.016,
                MotionPolicy::normal(),
            )
        });
    });
}

fn bench_single_flyout_placement_and_batching(c: &mut Criterion) {
    let mut session = AvoidanceSession::default();
    session.register_exclusion_zone(
        ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(6.0),
    );
    session.register_exclusion_zone(
        ExclusionZone::new(Rect::new(340.0, 656.0, 600.0, 52.0)).with_gap(8.0),
    );
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let anchor = Rect::new(220.0, 580.0, 120.0, 32.0);
    let preferred = Vec2::new(320.0, 420.0);
    let min_size = Vec2::new(200.0, 120.0);

    c.bench_function("flyout_single_adaptive_placement", |b| {
        b.iter(|| {
            let safe_vp = session.compute_safe_viewport(black_box(viewport), 8.0);
            place_adaptive_popup(
                black_box(anchor),
                black_box(preferred),
                black_box(min_size),
                safe_vp,
                Placement::BottomStart,
                8.0,
            )
        });
    });

    let batch_inputs = vec![
        FlyoutBatchInput {
            key: 1,
            bounds: Rect::new(24.0, 64.0, 240.0, 180.0),
            kind: OverlayKind::Popover,
            parent_overlay: None,
            anchor_effective_z: None,
        },
        FlyoutBatchInput {
            key: 2,
            bounds: Rect::new(300.0, 64.0, 240.0, 180.0),
            kind: OverlayKind::Popover,
            parent_overlay: None,
            anchor_effective_z: None,
        },
        FlyoutBatchInput {
            key: 3,
            bounds: Rect::new(580.0, 64.0, 240.0, 180.0),
            kind: OverlayKind::Menu,
            parent_overlay: None,
            anchor_effective_z: None,
        },
        FlyoutBatchInput {
            key: 4,
            bounds: Rect::new(860.0, 64.0, 240.0, 180.0),
            kind: OverlayKind::Popover,
            parent_overlay: None,
            anchor_effective_z: None,
        },
        FlyoutBatchInput {
            key: 5,
            bounds: Rect::new(140.0, 120.0, 240.0, 180.0),
            kind: OverlayKind::Popover,
            parent_overlay: Some(1),
            anchor_effective_z: None,
        },
        FlyoutBatchInput {
            key: 6,
            bounds: Rect::new(420.0, 140.0, 240.0, 180.0),
            kind: OverlayKind::Menu,
            parent_overlay: Some(2),
            anchor_effective_z: None,
        },
    ];

    c.bench_function("flyout_split_z_tier_batching", |b| {
        b.iter(|| assign_non_overlapping_flyout_tiers(black_box(&batch_inputs)));
    });
}

criterion_group!(
    flyout_benches,
    bench_avoidance_session_10_nodes,
    bench_single_flyout_placement_and_batching
);
criterion_main!(flyout_benches);
