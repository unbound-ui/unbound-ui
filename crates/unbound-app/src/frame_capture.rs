//! 内嵌单帧渲染解剖（Frame Capture）纯 CPU 构建器。
//!
//! 仅消费宿主冻结后的图元切片（已排除 F9 浮层、DevTools 面板与受控徽章），
//! 零 GPU 读回、零驱动阻塞地生成 [`FrameCaptureSnapshot`]，包含：
//! - 按图层聚合的 [`CapturedPass`] 摘要；
//! - 受上限截断保护（防 OOM）的 [`CapturedPrimitive`] 明细与源码位置反解；
//! - 纯 CPU 瓦片网格过度绘制热力图 [`OverdrawSummary`]；
//! - 基于 [`GpuMemoryLedger`] 的 [`CapturedResourcePreview`] 显存资源分类预览。

use rustc_hash::FxHashMap;
use unbound_gpu::{FrameStats, FrameTiming, GpuMemoryLedger, GpuPrimitiveInstance, PrimType};
use unbound_world::UiWorld;

pub use unbound_widgets::{
    CapturedPass, CapturedPrimitive, CapturedResourcePreview, DEFAULT_MAX_CAPTURED_PRIMITIVES,
    DEFAULT_OVERDRAW_GRID_COLS, DEFAULT_OVERDRAW_GRID_ROWS, FrameCaptureSnapshot, OverdrawSummary,
};

/// 单帧渲染解剖的纯 CPU 构造输入。
#[derive(Copy, Clone, Debug)]
pub struct FrameCaptureInput<'a> {
    /// 捕获时的帧序号。
    pub frame_id: u64,
    /// 逻辑视口尺寸 `[width, height]`。
    pub viewport: [f32; 2],
    /// 宿主冻结后的图元切片（不含 F9/DevTools 诊断覆盖层）。
    pub primitives: &'a [GpuPrimitiveInstance],
    /// 头部属于 `PassLayer::Canvas` 的图元数量。
    pub canvas_primitive_count: usize,
    /// 控件节点键到图元索引半开区间 `[start, end)` 的映射表。
    pub node_spans: &'a FxHashMap<u64, (u32, u32)>,
    /// 世界树只读引用，用于反解节点源码位置（`"file:line:col"`）。
    pub world: &'a UiWorld,
    /// 本帧 CPU 总工作耗时（毫秒）。
    pub cpu_total_ms: f32,
    /// 可选非阻塞 GPU 分阶段耗时。
    pub gpu_timing: Option<FrameTiming>,
    /// 本帧 GPU 渲染统计。
    pub gpu_stats: FrameStats,
    /// 本帧是否走增量补丁上传路径。
    pub incremental_upload: bool,
    /// 渲染器显存分类账。
    pub memory_ledger: GpuMemoryLedger,
    /// 图元明细截断上限（`0` 时回退至 [`DEFAULT_MAX_CAPTURED_PRIMITIVES`]）。
    pub max_primitives: usize,
}

/// 将 [`PrimType`] 转换为稳定英文类型名。
#[must_use]
pub const fn prim_type_name(prim_type: PrimType) -> &'static str {
    match prim_type {
        PrimType::RoundedRect => "RoundedRect",
        PrimType::Image => "Image",
        PrimType::Glyph => "Glyph",
        PrimType::GlyphColor => "GlyphColor",
        PrimType::Curve => "Curve",
        PrimType::Stroke => "Stroke",
        PrimType::Shadow => "Shadow",
        PrimType::Line => "Line",
        PrimType::ProceduralGrid => "ProceduralGrid",
        PrimType::Triangle => "Triangle",
        PrimType::Arc => "Arc",
        PrimType::ConcaveCorner => "ConcaveCorner",
    }
}

/// 按图元位置与深度分类为逻辑渲染图层名称。
#[must_use]
pub const fn classify_primitive_layer(
    index: usize,
    canvas_primitive_count: usize,
    depth_u16: u16,
) -> &'static str {
    if index < canvas_primitive_count {
        return "Canvas";
    }
    if depth_u16 < 1000 {
        "Ui"
    } else if depth_u16 < 60_000 {
        "Overlay"
    } else if depth_u16 < 65_000 {
        "Modal"
    } else {
        "Debug"
    }
}

/// 判断图元包围盒在给定视口下是否被裁剪或零面积剔除。
#[must_use]
fn is_primitive_culled(bounds: [f32; 4], viewport: [f32; 2]) -> bool {
    let [x, y, w, h] = bounds;
    let [vw, vh] = viewport;
    if !x.is_finite()
        || !y.is_finite()
        || !w.is_finite()
        || !h.is_finite()
        || !vw.is_finite()
        || !vh.is_finite()
    {
        return true;
    }
    if w <= 0.0 || h <= 0.0 || vw <= 0.0 || vh <= 0.0 {
        return true;
    }
    (x + w) <= 0.0 || (y + h) <= 0.0 || x >= vw || y >= vh
}

/// 将单个可见矩形包围盒叠加到 CPU 过度绘制瓦片网格中。
fn accumulate_overdraw_rect(
    cells: &mut [u16],
    cols: u32,
    rows: u32,
    viewport: [f32; 2],
    bounds: [f32; 4],
) {
    if cols == 0 || rows == 0 || is_primitive_culled(bounds, viewport) {
        return;
    }
    let [x, y, w, h] = bounds;
    let [vw, vh] = viewport;
    let x0 = x.clamp(0.0, vw);
    let y0 = y.clamp(0.0, vh);
    let x1 = (x + w).clamp(0.0, vw);
    let y1 = (y + h).clamp(0.0, vh);
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    let col_scale = cols as f32 / vw;
    let row_scale = rows as f32 / vh;
    let c0 = ((x0 * col_scale).floor() as i64).clamp(0, i64::from(cols) - 1) as u32;
    let r0 = ((y0 * row_scale).floor() as i64).clamp(0, i64::from(rows) - 1) as u32;
    // 右/下边界贴齐网格线时不越界多算一格。
    let c1 =
        (((x1 * col_scale).ceil() as i64) - 1).clamp(i64::from(c0), i64::from(cols) - 1) as u32;
    let r1 =
        (((y1 * row_scale).ceil() as i64) - 1).clamp(i64::from(r0), i64::from(rows) - 1) as u32;

    let cols_usize = cols as usize;
    for row in r0..=r1 {
        let row_base = (row as usize).saturating_mul(cols_usize);
        for col in c0..=c1 {
            if let Some(cell) = cells.get_mut(row_base.saturating_add(col as usize)) {
                *cell = cell.saturating_add(1);
            }
        }
    }
}

/// 根据已累加完成的瓦片网格统计生成 [`OverdrawSummary`]。
fn finalize_overdraw_summary(cells: Vec<u16>, grid_cols: u32, grid_rows: u32) -> OverdrawSummary {
    let total_cells = cells.len();
    if total_cells == 0 || grid_cols == 0 || grid_rows == 0 {
        return OverdrawSummary {
            grid_cols,
            grid_rows,
            avg_overdraw: 0.0,
            max_overdraw: 0,
            hotspot_cell: [0, 0],
            cells,
        };
    }

    let mut sum = 0u64;
    let mut max_val = 0u32;
    let mut hotspot = [0u32, 0u32];
    let cols_usize = grid_cols as usize;
    for (idx, &count) in cells.iter().enumerate() {
        let v = u32::from(count);
        sum = sum.saturating_add(u64::from(v));
        if v > max_val {
            max_val = v;
            let row = (idx / cols_usize) as u32;
            let col = (idx % cols_usize) as u32;
            hotspot = [col, row];
        }
    }

    OverdrawSummary {
        grid_cols,
        grid_rows,
        avg_overdraw: (sum as f64 / total_cells as f64) as f32,
        max_overdraw: max_val,
        hotspot_cell: hotspot,
        cells,
    }
}

/// 纯 CPU 基于未剔除图元包围盒叠加统计过度绘制热力图（零 GPU 读回）。
#[must_use]
pub fn compute_overdraw_summary(
    primitives: &[CapturedPrimitive],
    viewport: [f32; 2],
    grid_cols: u32,
    grid_rows: u32,
) -> OverdrawSummary {
    let cols = grid_cols.max(1);
    let rows = grid_rows.max(1);
    let cell_count = (cols as usize).saturating_mul(rows as usize);
    let mut cells = vec![0u16; cell_count];

    for prim in primitives {
        if prim.culled {
            continue;
        }
        accumulate_overdraw_rect(&mut cells, cols, rows, viewport, prim.bounds);
    }

    finalize_overdraw_summary(cells, cols, rows)
}

/// 解析节点在 [`UiWorld`] 中的声明源码位置（`"file:line:col"`）。
fn resolve_node_source_location(world: &UiWorld, node_key: u64) -> Option<String> {
    let id = world.find_key(node_key)?;
    let data = world.get(id)?;
    let file = data.source.file();
    if file.is_empty() {
        return None;
    }
    Some(format!(
        "{}:{}:{}",
        file,
        data.source.line(),
        data.source.column()
    ))
}

/// 从 [`GpuMemoryLedger`] 构建非零显存资源分类预览条目。
fn build_resource_previews(ledger: GpuMemoryLedger) -> Vec<CapturedResourcePreview> {
    let entries: [(&str, &str, u64); 12] = [
        ("persistent_pool", "pool", ledger.persistent_pool_bytes),
        ("transient_ring", "pool", ledger.transient_ring_bytes),
        ("staging", "staging", ledger.staging_bytes),
        ("glyph_atlas", "atlas", ledger.glyph_atlas_bytes),
        ("image_atlas", "atlas", ledger.image_atlas_bytes),
        ("tile_atlas", "atlas", ledger.tile_atlas_bytes),
        ("bc7_atlas", "atlas", ledger.bc7_atlas_bytes),
        ("external_texture", "texture", ledger.external_texture_bytes),
        ("custom_viewport", "surface", ledger.custom_viewport_bytes),
        ("backdrop_blur", "surface", ledger.backdrop_blur_bytes),
        ("video_surface", "surface", ledger.video_surface_bytes),
        ("swapchain", "surface", ledger.swapchain_bytes),
    ];

    let mut out = Vec::new();
    for (name, category, bytes) in entries {
        if bytes > 0 {
            out.push(CapturedResourcePreview {
                name: name.to_owned(),
                category: category.to_owned(),
                width: 0,
                height: 0,
                bytes,
            });
        }
    }
    out
}

/// 确定性构建单帧渲染解剖快照 [`FrameCaptureSnapshot`]。
///
/// 即使宿主图元数超过 `max_primitives` 触发明细截断（`truncated = true`），
/// 剔除统计、Pass 聚合与过度绘制热力图依然基于完整宿主图元切片精确计算。
#[must_use]
pub fn capture_frame_snapshot(input: FrameCaptureInput<'_>) -> FrameCaptureSnapshot {
    let max_primitives = if input.max_primitives == 0 {
        DEFAULT_MAX_CAPTURED_PRIMITIVES
    } else {
        input.max_primitives
    };

    // 预排序节点区间表（按 start 升序、区间长度升序，以便优先归属最内层控件）。
    let mut sorted_spans: Vec<(u32, u32, u64)> = input
        .node_spans
        .iter()
        .filter(|(_, (start, end))| end > start)
        .map(|(&key, &(start, end))| (start, end, key))
        .collect();
    sorted_spans.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| (a.1 - a.0).cmp(&(b.1 - b.0)))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut source_cache: FxHashMap<u64, Option<String>> = FxHashMap::default();
    let cols = DEFAULT_OVERDRAW_GRID_COLS;
    let rows = DEFAULT_OVERDRAW_GRID_ROWS;
    let mut overdraw_cells = vec![0u16; (cols as usize).saturating_mul(rows as usize)];

    let mut layer_counts: [u32; 5] = [0; 5];
    let layer_order: [&str; 5] = ["Canvas", "Ui", "Overlay", "Modal", "Debug"];

    let total_primitives = u32::try_from(input.primitives.len()).unwrap_or(u32::MAX);
    let truncated = input.primitives.len() > max_primitives;
    let mut captured_primitives = Vec::with_capacity(input.primitives.len().min(max_primitives));
    let mut visible_primitives = 0u32;
    let mut culled_primitives = 0u32;

    for (idx, prim) in input.primitives.iter().enumerate() {
        let bounds = [
            prim.local_pos[0],
            prim.local_pos[1],
            prim.size[0],
            prim.size[1],
        ];
        let culled = is_primitive_culled(bounds, input.viewport);
        if culled {
            culled_primitives = culled_primitives.saturating_add(1);
        } else {
            visible_primitives = visible_primitives.saturating_add(1);
            accumulate_overdraw_rect(&mut overdraw_cells, cols, rows, input.viewport, bounds);
        }

        let layer = classify_primitive_layer(idx, input.canvas_primitive_count, prim.depth_u16());
        let layer_slot = match layer {
            "Canvas" => 0,
            "Ui" => 1,
            "Overlay" => 2,
            "Modal" => 3,
            _ => 4,
        };
        layer_counts[layer_slot] = layer_counts[layer_slot].saturating_add(1);

        if captured_primitives.len() < max_primitives {
            let idx_u32 = u32::try_from(idx).unwrap_or(u32::MAX);
            let node_key = find_owner_node_key(&sorted_spans, idx_u32);
            let source_location = node_key.and_then(|key| {
                source_cache
                    .entry(key)
                    .or_insert_with(|| resolve_node_source_location(input.world, key))
                    .clone()
            });
            captured_primitives.push(CapturedPrimitive {
                index: idx_u32,
                prim_type: prim_type_name(prim.prim_type()).to_owned(),
                layer: layer.to_owned(),
                bounds,
                node_key,
                source_location,
                culled,
            });
        }
    }

    let recorded_draw_calls = if input.gpu_stats.recorded_draw_calls > 0 {
        input.gpu_stats.recorded_draw_calls
    } else {
        input.gpu_stats.draw_calls
    };
    let indirect_draw_runs = input.gpu_stats.indirect_draw_runs;
    let gpu_total_ms = input.gpu_timing.map(|t| t.total_ms.max(0.0));
    let gpu_graphics_ms = input.gpu_timing.map(|t| t.stage_durations_ms().4.max(0.0));

    let non_empty_pass_count = layer_counts.iter().filter(|&&c| c > 0).count() as u32;
    let mut passes = Vec::new();
    for (slot, &count) in layer_counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let share = if total_primitives > 0 {
            count as f32 / total_primitives as f32
        } else {
            0.0
        };
        let pass_draws = if non_empty_pass_count > 0 && recorded_draw_calls > 0 {
            ((recorded_draw_calls as f32 * share).round() as u32).max(1)
        } else {
            0
        };
        passes.push(CapturedPass {
            name: layer_order[slot].to_owned(),
            layer: layer_order[slot].to_owned(),
            primitive_count: count,
            draw_calls: pass_draws,
            gpu_ms: gpu_graphics_ms.map(|ms| ms * share),
        });
    }

    let overdraw = finalize_overdraw_summary(overdraw_cells, cols, rows);
    let resources = build_resource_previews(input.memory_ledger);

    FrameCaptureSnapshot {
        frame_id: input.frame_id,
        viewport: input.viewport,
        cpu_total_ms: input.cpu_total_ms.max(0.0),
        gpu_total_ms,
        incremental_upload: input.incremental_upload,
        total_primitives,
        visible_primitives,
        culled_primitives,
        recorded_draw_calls,
        indirect_draw_runs,
        passes,
        primitives: captured_primitives,
        truncated,
        overdraw,
        resources,
    }
}

/// 在已按 `(start, len)` 排序的区间表中查找覆盖 `index` 的最内层控件键。
fn find_owner_node_key(sorted_spans: &[(u32, u32, u64)], index: u32) -> Option<u64> {
    let upper = sorted_spans.partition_point(|&(start, _, _)| start <= index);
    let mut best: Option<(u32, u64)> = None;
    for &(start, end, key) in &sorted_spans[..upper] {
        if index < end {
            let len = end.saturating_sub(start);
            if best.is_none_or(|(best_len, _)| len < best_len) {
                best = Some((len, key));
            }
        }
    }
    best.map(|(_, key)| key)
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashMap;
    use unbound_gpu::{FrameStats, GpuMemoryLedger, GpuPrimitiveInstance};
    use unbound_world::UiWorld;

    use super::{
        CapturedPrimitive, FrameCaptureInput, capture_frame_snapshot, compute_overdraw_summary,
    };

    fn rect_prim(x: f32, y: f32, w: f32, h: f32) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            local_pos: [x, y],
            size: [w, h],
            ..Default::default()
        }
    }

    #[test]
    fn overdraw_summary_accumulates_overlapping_tiles_deterministically() {
        let prims = vec![
            CapturedPrimitive {
                index: 0,
                prim_type: "RoundedRect".to_owned(),
                layer: "Ui".to_owned(),
                bounds: [0.0, 0.0, 100.0, 100.0],
                node_key: None,
                source_location: None,
                culled: false,
            },
            CapturedPrimitive {
                index: 1,
                prim_type: "RoundedRect".to_owned(),
                layer: "Ui".to_owned(),
                bounds: [0.0, 0.0, 50.0, 50.0],
                node_key: None,
                source_location: None,
                culled: false,
            },
            // 被剔除的图元不得计入过度绘制。
            CapturedPrimitive {
                index: 2,
                prim_type: "RoundedRect".to_owned(),
                layer: "Ui".to_owned(),
                bounds: [0.0, 0.0, 100.0, 100.0],
                node_key: None,
                source_location: None,
                culled: true,
            },
        ];

        let summary = compute_overdraw_summary(&prims, [100.0, 100.0], 2, 2);
        assert_eq!(summary.grid_cols, 2);
        assert_eq!(summary.grid_rows, 2);
        assert_eq!(summary.cells, vec![2, 1, 1, 1]);
        assert_eq!(summary.max_overdraw, 2);
        assert_eq!(summary.hotspot_cell, [0, 0]);
        assert!((summary.avg_overdraw - 1.25).abs() < 1e-5);
    }

    #[test]
    fn capture_frame_snapshot_respects_truncation_limit_and_culling_counts() {
        let mut primitives = Vec::with_capacity(20);
        // 12 个视口内可见图元
        for i in 0..12 {
            primitives.push(rect_prim((i * 10) as f32, 10.0, 40.0, 40.0));
        }
        // 5 个视口外被剔除图元 + 3 个零面积剔除图元
        for _ in 0..5 {
            primitives.push(rect_prim(2000.0, 2000.0, 50.0, 50.0));
        }
        for _ in 0..3 {
            primitives.push(rect_prim(10.0, 10.0, 0.0, 20.0));
        }

        let world = UiWorld::new();
        let node_spans = FxHashMap::default();
        let ledger = GpuMemoryLedger {
            persistent_pool_bytes: 1024 * 1024,
            glyph_atlas_bytes: 512 * 1024,
            ..GpuMemoryLedger::default()
        };

        let snap = capture_frame_snapshot(FrameCaptureInput {
            frame_id: 42,
            viewport: [1280.0, 720.0],
            primitives: &primitives,
            canvas_primitive_count: 2,
            node_spans: &node_spans,
            world: &world,
            cpu_total_ms: 3.5,
            gpu_timing: None,
            gpu_stats: FrameStats {
                submitted: 20,
                visible: 12,
                draw_calls: 3,
                recorded_draw_calls: 3,
                indirect_draw_runs: 1,
                ..FrameStats::default()
            },
            incremental_upload: true,
            memory_ledger: ledger,
            max_primitives: 8,
        });

        assert_eq!(snap.frame_id, 42);
        assert_eq!(snap.total_primitives, 20);
        assert_eq!(snap.visible_primitives, 12);
        assert_eq!(snap.culled_primitives, 8);
        assert!(snap.truncated);
        assert_eq!(snap.primitives.len(), 8);
        assert_eq!(snap.recorded_draw_calls, 3);
        assert_eq!(snap.indirect_draw_runs, 1);
        assert_eq!(snap.passes.len(), 2);
        assert_eq!(snap.passes[0].layer, "Canvas");
        assert_eq!(snap.passes[0].primitive_count, 2);
        assert_eq!(snap.passes[1].layer, "Ui");
        assert_eq!(snap.passes[1].primitive_count, 18);
        assert_eq!(snap.resources.len(), 2);
        assert!(snap.overdraw.max_overdraw >= 1);
    }
}
