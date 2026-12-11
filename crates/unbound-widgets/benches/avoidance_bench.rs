//! 四级渐进避让内核（`LayeredAvoidanceSolver`）Criterion 微基准。
//!
//! 覆盖 10 节点混合固定锚点、可移动浮层、弹性压缩、降级形态与跨层排除区求解，
//! 目标单帧求解耗时严格低于 `50µs`。

use core::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, AvoidanceShrinkAxes, ExclusionZone,
    LayeredAvoidanceSolver, OverflowPolicy,
};

fn build_ten_node_scene() -> (AvoidanceLayoutConfig, Vec<AvoidanceItem>) {
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let config = AvoidanceLayoutConfig::new(viewport).with_exclusion_zones([
        ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 40.0)).with_gap(6.0),
        ExclusionZone::new(Rect::new(340.0, 656.0, 600.0, 52.0)).with_gap(8.0),
    ]);

    let items = vec![
        AvoidanceItem::fixed(
            1,
            AvoidanceLayerId::CHROME,
            100,
            Rect::new(16.0, 56.0, 220.0, 180.0),
        ),
        AvoidanceItem::fixed(
            2,
            AvoidanceLayerId::CHROME,
            95,
            Rect::new(1044.0, 56.0, 220.0, 180.0),
        ),
        AvoidanceItem::movable(
            3,
            AvoidanceLayerId::POPUP,
            90,
            Rect::new(120.0, 120.0, 260.0, 200.0),
        )
        .with_min_size(Vec2::new(180.0, 120.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(160.0, 96.0)]),
        AvoidanceItem::movable(
            4,
            AvoidanceLayerId::POPUP,
            85,
            Rect::new(180.0, 140.0, 280.0, 220.0),
        )
        .with_min_size(Vec2::new(180.0, 140.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(160.0, 100.0)]),
        AvoidanceItem::movable(
            5,
            AvoidanceLayerId::POPUP,
            80,
            Rect::new(420.0, 160.0, 260.0, 240.0),
        )
        .with_min_size(Vec2::new(180.0, 140.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Vertical)
        .with_degraded_variants([Vec2::new(180.0, 96.0)]),
        AvoidanceItem::movable(
            6,
            AvoidanceLayerId::POPUP,
            75,
            Rect::new(500.0, 200.0, 280.0, 240.0),
        )
        .with_min_size(Vec2::new(180.0, 140.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(160.0, 100.0)])
        .with_overflow_policy(OverflowPolicy::Suspend),
        AvoidanceItem::movable(
            7,
            AvoidanceLayerId::POPUP,
            70,
            Rect::new(760.0, 140.0, 260.0, 220.0),
        )
        .with_min_size(Vec2::new(160.0, 120.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(140.0, 88.0)]),
        AvoidanceItem::movable(
            8,
            AvoidanceLayerId::POPUP,
            65,
            Rect::new(820.0, 180.0, 260.0, 220.0),
        )
        .with_min_size(Vec2::new(160.0, 120.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Horizontal)
        .with_degraded_variants([Vec2::new(140.0, 96.0)])
        .with_overflow_policy(OverflowPolicy::Suspend),
        AvoidanceItem::movable(
            9,
            AvoidanceLayerId::POPUP,
            60,
            Rect::new(460.0, 480.0, 260.0, 180.0),
        )
        .with_min_size(Vec2::new(180.0, 110.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(150.0, 80.0)]),
        AvoidanceItem::movable(
            10,
            AvoidanceLayerId::POPUP,
            55,
            Rect::new(520.0, 500.0, 260.0, 180.0),
        )
        .with_min_size(Vec2::new(180.0, 110.0))
        .with_shrink_axes(AvoidanceShrinkAxes::Both)
        .with_degraded_variants([Vec2::new(150.0, 80.0)])
        .with_overflow_policy(OverflowPolicy::OverlapFallback),
    ];

    (config, items)
}

fn bench_avoidance_10_nodes_four_level(c: &mut Criterion) {
    let (config, items) = build_ten_node_scene();
    c.bench_function("avoidance_10_nodes_four_level_solve", |b| {
        b.iter(|| LayeredAvoidanceSolver::solve(black_box(&config), black_box(&items)));
    });
}

criterion_group!(avoidance_benches, bench_avoidance_10_nodes_four_level);
criterion_main!(avoidance_benches);
