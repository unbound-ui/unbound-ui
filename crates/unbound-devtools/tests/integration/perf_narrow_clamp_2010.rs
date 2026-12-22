//! 工单 #2010：DevTools Performance 面板在极窄视口/卡片宽度下的防崩溃回归测试。

use unbound_devtools::{
    DevToolsDockSide, DevToolsPanel, DevToolsSnapshot, DevToolsState, PerformanceSubView,
    emit_devtools_panel,
};
use unbound_gpu::{
    GpuMemoryLedger, GpuVramInventorySnapshot, TransientRingInventoryInfo, VramBudgetAvailability,
    VramBudgetSummary, VramStagingBreakdown,
};
use unbound_math::Vec2;

fn make_perf_snapshot(viewport: Vec2) -> DevToolsSnapshot {
    DevToolsSnapshot {
        viewport,
        vram_inventory: Some(GpuVramInventorySnapshot {
            ledger: GpuMemoryLedger::default(),
            category_bytes: [0_u64; 12],
            pipeline_internal_bytes: 64 * 1024,
            staging_breakdown: VramStagingBreakdown::default(),
            budget: VramBudgetSummary {
                tracked_total_bytes: 1024 * 1024,
                pipeline_internal_bytes: 64 * 1024,
                suballocator_slack_bytes: 0,
                driver_usage_bytes: Some(2 * 1024 * 1024),
                driver_budget_bytes: Some(512 * 1024 * 1024),
                uncategorized_delta_bytes: Some(1024 * 1024),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo::default(),
            resources: Vec::new(),
        }),
        ..Default::default()
    }
}

#[test]
fn performance_memory_vram_card_survives_narrow_viewports() {
    for (w, h) in [
        (64.0_f32, 64.0_f32),
        (96.0, 180.0),
        (128.0, 240.0),
        (160.0, 120.0),
    ] {
        let snap = make_perf_snapshot(Vec2::new(w, h));
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.active_panel = DevToolsPanel::Performance;
        state.active_perf_view = PerformanceSubView::MemoryVram;

        let emitted = emit_devtools_panel(&snap, &state);
        for hit in &emitted.output.sub_hits {
            assert!(
                hit.bounds.origin.x.is_finite()
                    && hit.bounds.origin.y.is_finite()
                    && hit.bounds.size.x.is_finite()
                    && hit.bounds.size.y.is_finite(),
                "viewport=({w}x{h}): non-finite hit bounds {:?}",
                hit.bounds
            );
        }
    }
}
