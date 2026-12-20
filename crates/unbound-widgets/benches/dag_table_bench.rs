//! `DagTable` 20,000 提交规模布局与单帧渲染路径 Criterion 基准测试。
//!
//! 覆盖：
//! - `DagLayoutEngine::push_batch` 20,000 条多分支合并提交布局耗时；
//! - 连续滚动视口（40 可见行 × 多帧）下 `merge_passthrough_runs_into` 零循环分配游程合并耗时；
//! - 连续滚动视口（40 可见行 × 多帧）下 `emit_dag_table` 在实底（`Solid`）与透底（`transparent_background = true`）
//!   两种模式下的单帧平均与 P99 耗时（目标 `< 1.5ms`）。

use core::hint::black_box;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use unbound_math::Rect;
use unbound_widgets::{
    ColumnSpec, ControlState, DagInputNode, DagLayoutEngine, DagNodeId, DagPassthroughScratch,
    DagRowLayout, DagTableDesc, DagTableRow, DagTableState, RowEmphasis, ScrollPersistence,
    emit_dag_table, merge_passthrough_runs_into,
};

const TOTAL_COMMITS: usize = 20_000;
const VISIBLE_ROWS: usize = 40;
const SCROLL_FRAMES: usize = 200;

/// 生成包含定期分叉与双层合并的 20,000 条多分支 DAG 父边表（拓扑新→旧顺序，所有分支均闭合无悬空泳道）。
fn build_20k_parent_lists() -> Vec<Vec<DagNodeId>> {
    const BLOCK: usize = 20;
    let mut all_parents = Vec::with_capacity(TOTAL_COMMITS);
    let node_id = |idx: usize| DagNodeId(idx as u64 + 1);
    for i in 0..TOTAL_COMMITS {
        let base = (i / BLOCK) * BLOCK;
        let offset = i % BLOCK;
        let raw_targets: &[usize] = match offset {
            // 顶部双父合并：分出 main(base+1) 与 featA(base+2)
            0 => &[base + 1, base + 2],
            1 => &[base + 3],
            2 => &[base + 4],
            3 => &[base + 5],
            4 => &[base + 6],
            // featA 内部二次分叉：main(base+6), featA(base+7), featB(base+8)
            5 => &[base + 7, base + 8],
            6 => &[base + 9],
            7 => &[base + 10],
            8 => &[base + 11],
            9 => &[base + 12],
            10 | 11 => &[base + 13], // featB 合流回 featA
            12 => &[base + 14],
            13 => &[base + 15],
            14 | 15 => &[base + 16], // featA 合流回 main
            16 => &[base + 17],
            17 => &[base + 18],
            18 => &[base + 19],
            _ => &[base + BLOCK],
        };
        let parents = raw_targets
            .iter()
            .copied()
            .filter(|&t| t < TOTAL_COMMITS)
            .map(node_id)
            .collect();
        all_parents.push(parents);
    }
    all_parents
}

fn build_input_nodes(all_parents: &[Vec<DagNodeId>]) -> Vec<DagInputNode<'_>> {
    all_parents
        .iter()
        .enumerate()
        .map(|(i, parents)| DagInputNode::new(DagNodeId(i as u64 + 1), parents.as_slice()))
        .collect()
}

fn build_layout_rows() -> (Vec<DagRowLayout>, u16) {
    let all_parents = build_20k_parent_lists();
    let nodes = build_input_nodes(&all_parents);
    let mut engine = DagLayoutEngine::new();
    engine.push_batch(&nodes);
    let result = engine.into_result();
    (result.rows, result.max_lanes)
}

fn make_visible_slice<'a>(
    layouts: &'a [DagRowLayout],
    start: usize,
    count: usize,
) -> Vec<DagTableRow<'a>> {
    let end = (start + count).min(layouts.len());
    layouts[start..end]
        .iter()
        .enumerate()
        .map(|(offset, layout)| DagTableRow {
            index: start + offset,
            layout,
            emphasis: if (start + offset) % 7 == 0 {
                RowEmphasis::Bold
            } else {
                RowEmphasis::Normal
            },
            cell_glyphs: &[],
        })
        .collect()
}

fn percentile_99(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    let idx = ((samples.len() as f64) * 0.99).ceil() as usize;
    samples[idx.saturating_sub(1).min(samples.len() - 1)]
}

fn bench_dag_layout_20k_push_batch(c: &mut Criterion) {
    let all_parents = build_20k_parent_lists();
    let nodes = build_input_nodes(&all_parents);
    c.bench_function("dag_layout_push_batch_20k", |b| {
        b.iter(|| {
            let mut engine = DagLayoutEngine::new();
            engine.push_batch(black_box(&nodes));
            black_box(engine.rows().len())
        });
    });
}

fn bench_dag_table_scroll_window(c: &mut Criterion) {
    let (layouts, max_lanes) = build_layout_rows();
    let solid_desc = DagTableDesc::new(
        Rect::new(0.0, 0.0, 1280.0, 32.0 + VISIBLE_ROWS as f32 * 32.0),
        vec![
            ColumnSpec::new("Summary", 520.0),
            ColumnSpec::new("Author", 180.0),
            ColumnSpec::new("Date", 160.0),
        ],
        ScrollPersistence::Ephemeral,
    );
    let transparent_desc = solid_desc.clone().with_transparent_background(true);
    let stride = (layouts.len().saturating_sub(VISIBLE_ROWS)) / SCROLL_FRAMES.max(1);
    let windows: Vec<(DagTableState, Vec<DagTableRow<'_>>)> = (0..SCROLL_FRAMES)
        .map(|frame| {
            let start = (frame * stride).min(layouts.len().saturating_sub(VISIBLE_ROWS));
            let mut state = DagTableState::new();
            let _ = state.jump_to_offset_f64(&solid_desc, layouts.len(), (start as f64) * 32.0);
            let rows = make_visible_slice(&layouts, start, VISIBLE_ROWS);
            (state, rows)
        })
        .collect();

    // 1. 游程合并零分配复用基准
    c.bench_function("dag_table_merge_passthrough_runs_into_40rows", |b| {
        let mut scratch = DagPassthroughScratch::new();
        let mut runs = Vec::with_capacity(64);
        let mut frame_idx = 0usize;
        b.iter(|| {
            let (_, rows) = &windows[frame_idx % windows.len()];
            frame_idx = frame_idx.wrapping_add(1);
            merge_passthrough_runs_into(black_box(rows), &mut scratch, &mut runs);
            black_box(runs.len())
        });
    });

    // 2. emit_dag_table 实底模式连续滚动基准
    c.bench_function("dag_table_emit_solid_40rows", |b| {
        let mut frame_idx = 0usize;
        b.iter(|| {
            let (state, rows) = &windows[frame_idx % windows.len()];
            frame_idx = frame_idx.wrapping_add(1);
            black_box(emit_dag_table(
                1001,
                black_box(&solid_desc),
                black_box(state),
                layouts.len(),
                max_lanes,
                black_box(rows),
                &[],
                ControlState::default(),
            ))
        });
    });

    // 3. emit_dag_table 透底模式连续滚动基准
    c.bench_function("dag_table_emit_transparent_40rows", |b| {
        let mut frame_idx = 0usize;
        b.iter(|| {
            let (state, rows) = &windows[frame_idx % windows.len()];
            frame_idx = frame_idx.wrapping_add(1);
            black_box(emit_dag_table(
                1002,
                black_box(&transparent_desc),
                black_box(state),
                layouts.len(),
                max_lanes,
                black_box(rows),
                &[],
                ControlState::default(),
            ))
        });
    });

    // 输出单次 200 帧连续滚动的平均 / P99 实测报告（便于 CI / PR 归档）。
    let mut solid_samples = Vec::with_capacity(SCROLL_FRAMES);
    let mut trans_samples = Vec::with_capacity(SCROLL_FRAMES);
    let mut merge_samples = Vec::with_capacity(SCROLL_FRAMES);
    let mut scratch = DagPassthroughScratch::new();
    let mut runs = Vec::with_capacity(64);
    for (state, rows) in &windows {
        let t0 = Instant::now();
        merge_passthrough_runs_into(rows, &mut scratch, &mut runs);
        merge_samples.push(t0.elapsed());
        black_box(runs.len());

        let t1 = Instant::now();
        black_box(emit_dag_table(
            1001,
            &solid_desc,
            state,
            layouts.len(),
            max_lanes,
            rows,
            &[],
            ControlState::default(),
        ));
        solid_samples.push(t1.elapsed());

        let t2 = Instant::now();
        black_box(emit_dag_table(
            1002,
            &transparent_desc,
            state,
            layouts.len(),
            max_lanes,
            rows,
            &[],
            ControlState::default(),
        ));
        trans_samples.push(t2.elapsed());
    }

    let avg = |samples: &[Duration]| -> Duration {
        let total: Duration = samples.iter().copied().sum();
        total / (samples.len().max(1) as u32)
    };
    eprintln!(
        "[dag_table_bench] 20k commits / {} visible rows / {} frames:\n  merge_passthrough_runs_into: avg={:?} p99={:?}\n  emit_dag_table (solid):       avg={:?} p99={:?}\n  emit_dag_table (transparent): avg={:?} p99={:?}",
        VISIBLE_ROWS,
        SCROLL_FRAMES,
        avg(&merge_samples),
        percentile_99(merge_samples),
        avg(&solid_samples),
        percentile_99(solid_samples),
        avg(&trans_samples),
        percentile_99(trans_samples),
    );
}

criterion_group!(
    dag_table_benches,
    bench_dag_layout_20k_push_batch,
    bench_dag_table_scroll_window
);
criterion_main!(dag_table_benches);
