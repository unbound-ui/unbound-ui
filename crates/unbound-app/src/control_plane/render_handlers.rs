//! UI 线程侧一等公民 `render_*` 渲染管线调试命令执行器（ADR-0116 / #1502）。
//!
//! 严格消费每窗独占的 [`crate::render_capture_store::RenderCaptureStore`]，
//! 与 F12 `Frame` 面板共享单一事实源，并遵守 ADR-0103 空闲零重绘与隐私/权限防线。

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Instant;

use unbound_gpu::capture::{
    FrameCaptureResult, PassEventKind, PassEventNode, PixelHistoryEntry, PixelHistoryKind,
    PixelRejectReason, RenderFrameCapture, RtAnchorKind,
};

use crate::render_capture_store::{
    DEFAULT_CAPTURE_TIMEOUT_MS, RenderCaptureRequest, StoredRenderCapture, WindowRenderability,
};
use crate::{AppRuntime, Application};

use super::bridge::{BridgeResponse, ReadbackPixels, ScopedHostHooks, encode_rgba_png};
use super::protocol::encode_base64;
use super::render_protocol::{
    ERR_CODE_EVENT_NOT_FOUND, ERR_CODE_PIXEL_OUT_OF_BOUNDS, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT,
    RENDER_LIST_EVENTS_MAX_LIMIT, RENDER_PIXEL_HISTORY_MAX_ENTRIES, RENDER_READBACK_INLINE_MAX_DIM,
    RenderCaptureApiRequest, RenderCaptureEntryDto, RenderCaptureSummaryResponse,
    RenderDiffCapturesRequest, RenderDiffCapturesResponse, RenderEpochDto, RenderErrorPayload,
    RenderEventPipelineDto, RenderEventSummaryDto, RenderExternalResourceDto,
    RenderIndirectCommandDto, RenderInspectEventRequest, RenderInspectEventResponse,
    RenderListCapturesResponse, RenderListEventsRequest, RenderListEventsResponse,
    RenderPassBriefDto, RenderPassDiffDto, RenderPixelHistoryEntryDto, RenderPixelHistoryRequest,
    RenderPixelHistoryResponse, RenderPrimitiveDto, RenderPrimitivePageDto, RenderReadbackFormat,
    RenderReadbackStatsDto, RenderReadbackTargetRequest, RenderReadbackTargetResponse,
    RenderRtSnapshotDto, RenderSetDiagnosticModeRequest, RenderSetDiagnosticModeResponse,
    capture_mode_str, compute_depth_f32_readback_stats, compute_rgba8_readback_stats,
    downsample_rgba8_to_max_dim, gpu_availability_str,
};

/// 格式化 [`PassEventKind`] 为稳定协议字符串。
#[must_use]
pub(crate) const fn pass_event_kind_str(kind: &PassEventKind) -> &'static str {
    match kind {
        PassEventKind::FrameRoot => "frame_root",
        PassEventKind::Upload => "upload",
        PassEventKind::Scatter => "scatter",
        PassEventKind::CustomViewport { .. } => "custom_viewport",
        PassEventKind::CustomViewportPreRender { .. } => "custom_viewport_pre_render",
        PassEventKind::CustomViewportRecordPass { .. } => "custom_viewport_record_pass",
        PassEventKind::Cull { .. } => "cull",
        PassEventKind::Sort { .. } => "sort",
        PassEventKind::Indirect { .. } => "indirect",
        PassEventKind::CanvasPass { .. } => "canvas_pass",
        PassEventKind::UiPass { .. } => "ui_pass",
        PassEventKind::BackdropBlur { .. } => "backdrop_blur",
        PassEventKind::BackdropComposite { .. } => "backdrop_composite",
        PassEventKind::PresentBlit => "present_blit",
    }
}

/// 格式化 [`RtAnchorKind`] 为稳定协议字符串。
#[must_use]
pub(crate) fn rt_anchor_kind_str(anchor: &RtAnchorKind) -> String {
    match anchor {
        RtAnchorKind::CustomViewportColor {
            viewport_id,
            debug_label,
        } => format!("custom_viewport_color:{}:{debug_label}", viewport_id.0),
        RtAnchorKind::CustomViewportDepth {
            viewport_id,
            debug_label,
        } => format!("custom_viewport_depth:{}:{debug_label}", viewport_id.0),
        RtAnchorKind::BackdropPreComposite { split_z } => {
            format!("backdrop_pre_composite:{split_z}")
        }
        RtAnchorKind::FinalColor => "final_color".to_owned(),
        RtAnchorKind::FinalDepth => "final_depth".to_owned(),
    }
}

/// 格式化 [`PixelRejectReason`] 为稳定协议字符串。
#[must_use]
const fn pixel_reject_reason_str(reason: PixelRejectReason) -> &'static str {
    match reason {
        PixelRejectReason::EarlyZ => "early_z",
        PixelRejectReason::Clipped => "clipped",
        PixelRejectReason::Culled => "culled",
        PixelRejectReason::ZeroAlpha => "zero_alpha",
        PixelRejectReason::Scissor => "scissor",
    }
}

/// 收集抓帧条目的顶层诊断告警列表。
#[must_use]
fn collect_capture_warnings(entry: &StoredRenderCapture) -> Vec<String> {
    let cap = &entry.result.capture;
    let mut warnings = Vec::new();
    if matches!(
        cap.gpu_timing_availability,
        unbound_gpu::capture::GpuMetricAvailability::Unavailable
    ) {
        warnings.push("gpu_timing_unavailable".to_owned());
    }
    if cap.timestamps_truncated {
        warnings.push("timestamps_truncated".to_owned());
    }
    if cap.rt_budget_truncated {
        warnings.push("rt_budget_truncated".to_owned());
    }
    if cap.viewport_resized_since_capture {
        warnings.push("viewport_resized_since_capture".to_owned());
    }
    if cap.used_swapchain_mirror {
        warnings.push("used_swapchain_mirror".to_owned());
    }
    if !cap.stale_resources.is_empty() {
        warnings.push(format!("stale_resources:{}", cap.stale_resources.len()));
    }
    warnings
}

/// 将 [`PassEventNode`] 转换为协议摘要 DTO。
#[must_use]
fn event_to_summary_dto(ev: &PassEventNode) -> RenderEventSummaryDto {
    RenderEventSummaryDto {
        event_id: ev.event_id,
        parent_id: ev.parent_id,
        name: ev.name.clone(),
        kind: pass_event_kind_str(&ev.kind).to_owned(),
        gpu_ms: ev.gpu_ms,
        primitive_start: ev.primitive_start,
        primitive_count: ev.primitive_count,
        indirect_draw_count: ev.indirect.as_ref().map(|i| i.draw_count),
        visible_primitives: ev.indirect.as_ref().map(|i| i.visible_primitives),
        rt_snapshot_count: ev.rt_snapshot_indices.len(),
    }
}

/// 从已落库条目构建严格满足 `<= 8 KiB` 预算的阶段一摘要响应。
#[must_use]
pub(crate) fn build_capture_summary(
    window_id: u64,
    entry: &StoredRenderCapture,
) -> RenderCaptureSummaryResponse {
    let cap = &entry.result.capture;
    let warnings = collect_capture_warnings(entry);
    let top_passes: Vec<RenderPassBriefDto> = cap
        .events
        .iter()
        .filter(|ev| ev.parent_id.is_none() || ev.parent_id == Some(0))
        .take(16)
        .map(|ev| RenderPassBriefDto {
            event_id: ev.event_id,
            name: ev.name.clone(),
            kind: pass_event_kind_str(&ev.kind).to_owned(),
            gpu_ms: ev.gpu_ms,
            primitive_count: ev.primitive_count,
            indirect_draw_count: ev.indirect.as_ref().map(|i| i.draw_count),
        })
        .collect();

    let mut summary = RenderCaptureSummaryResponse {
        window_id,
        capture_id: entry.capture_id,
        schema_version: cap.schema_version,
        mode: capture_mode_str(cap.mode).to_owned(),
        frame_index: cap.frame_index,
        viewport_extent: [cap.viewport_extent.0, cap.viewport_extent.1],
        gpu_timing_availability: gpu_availability_str(cap.gpu_timing_availability).to_owned(),
        total_gpu_ms: cap.total_gpu_ms,
        total_events: cap.events.len(),
        total_indirect_draws: cap.total_indirect_draw_count(),
        rt_snapshot_count: cap.rt_snapshots.len(),
        rt_snapshot_bytes: cap.rt_snapshot_bytes,
        include_devtools: entry.include_devtools,
        epoch: RenderEpochDto::from(cap.epoch),
        warnings,
        top_passes,
    };
    summary.enforce_size_budget();
    summary
}

/// 解析窗口当前可渲染性（优先使用宿主钩子，未提供时从 `AppRuntime` 推导）。
fn resolve_renderability<A: Application>(
    runtime: &AppRuntime<A>,
    hooks: Option<&dyn ScopedHostHooks<A>>,
    offscreen: bool,
) -> WindowRenderability {
    if let Some(h) = hooks
        && let Some(r) = h.window_renderability(runtime)
    {
        return r;
    }
    let vp = runtime.full_viewport();
    let scale = runtime.ctx.effective_scale().max(1.0);
    let phys_w = (vp.x.max(0.0) * scale).round() as u32;
    let phys_h = (vp.y.max(0.0) * scale).round() as u32;
    WindowRenderability {
        minimized: false,
        physical_extent: (phys_w, phys_h),
        suspended: false,
        offscreen,
    }
}

/// 执行阶段一 `render_capture`（遵守 ADR-0103：绝不修改 `TelemetryMode` 或阻塞 UI 主线程）。
pub(crate) fn execute_render_capture<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderCaptureApiRequest,
    test_injectors_enabled: bool,
    offscreen: bool,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + '_)>,
) -> BridgeResponse {
    let hooks_ref: Option<&dyn ScopedHostHooks<A>> = hooks.as_deref();
    let renderability = resolve_renderability(runtime, hooks_ref, offscreen);
    let has_live_gpu = hooks_ref.is_some_and(ScopedHostHooks::has_live_gpu_renderer);

    let cap_req = RenderCaptureRequest {
        mode: request.mode.to_gpu_mode(),
        include_devtools: request.include_devtools,
        timeout_ms: request.timeout_ms.unwrap_or(DEFAULT_CAPTURE_TIMEOUT_MS),
    };
    let now = Instant::now();
    let (tx, rx) = mpsc::channel();
    let outcome = match runtime.render_captures_mut().request_capture(
        cap_req,
        renderability,
        test_injectors_enabled,
        now,
        Some(tx),
    ) {
        Ok(o) => o,
        Err(err) => {
            return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                Some(window_id),
                &err,
            ));
        }
    };

    if has_live_gpu {
        if outcome.needs_redraw {
            // 仅触发一次性单帧重绘唤醒，严禁修改 TelemetryMode 或置 keep_animating（ADR-0103）。
            runtime.invalidate_paint();
        }
        return BridgeResponse::RenderCapturePending {
            rx,
            window_id,
            timeout_ms: outcome.effective_timeout_ms,
        };
    }

    // 无 GPU（L2 无头环境）诚实降级：立即落库 `GpuMetricAvailability::Unavailable` 快照，
    // 并填充单条 CPU 侧 UI Pass 事件节点（`gpu_ms: None`）以支持无头端到端事件检视。
    let host_offset = runtime.last_host_offset();
    let host_prim_count = runtime.host_primitive_count();
    let extent = (
        renderability.physical_extent.0.max(1),
        renderability.physical_extent.1.max(1),
    );
    let epoch = runtime.render_captures().epoch();
    let frame_index = epoch.surface_epoch;
    let mut capture = RenderFrameCapture::unavailable(cap_req.mode, frame_index, epoch, extent);
    capture.events.push(PassEventNode {
        event_id: 0,
        parent_id: None,
        name: "UiPass (Headless)".to_owned(),
        kind: PassEventKind::UiPass {
            pass_index: 0,
            min_z: 0,
            max_z: 0,
        },
        start_mark: None,
        end_mark: None,
        gpu_ms: None,
        primitive_start: 0,
        primitive_count: u32::try_from(host_prim_count).unwrap_or(u32::MAX),
        indirect: None,
        rt_snapshot_indices: Vec::new(),
    });
    let result = FrameCaptureResult {
        capture,
        rt_textures: Vec::new(),
    };
    let node_spans = crate::render_capture_store::snapshot_node_spans(
        &runtime.scene().node_spans,
        host_prim_count,
    );
    let custom_viewports =
        crate::render_capture_store::snapshot_custom_viewports(runtime.last_custom_viewports());
    let _ = runtime.render_captures_mut().begin_capturing(now);
    let Some(capture_id) = runtime
        .render_captures_mut()
        .finish_capturing_immediately_with_metadata(
            result,
            host_prim_count,
            [host_offset.x, host_offset.y],
            node_spans,
            custom_viewports,
            now,
            None,
        )
    else {
        return BridgeResponse::RenderError(RenderErrorPayload::new(
            "CAPTURE_INTERNAL_ERROR",
            "failed to complete headless render capture",
        ));
    };

    execute_render_capture_summary(runtime, window_id, capture_id)
}

/// 按 `capture_id` 读取已落库抓帧的 `<= 8 KiB` 阶段一摘要。
pub(crate) fn execute_render_capture_summary<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    capture_id: u64,
) -> BridgeResponse {
    match runtime
        .render_captures_mut()
        .get_and_touch(capture_id, Instant::now(), None)
    {
        Ok(entry) => {
            BridgeResponse::RenderCaptureSummary(Box::new(build_capture_summary(window_id, entry)))
        }
        Err(err) => {
            BridgeResponse::RenderError(RenderErrorPayload::from_store_error(Some(window_id), &err))
        }
    }
}

/// 执行 `render_list_captures`（列举当前窗口所有存活抓帧条目及显存/TTL/Epoch 状态）。
pub(crate) fn execute_render_list_captures<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
) -> BridgeResponse {
    let now = Instant::now();
    let store = runtime.render_captures_mut();
    let summaries = store.list_captures(now, None);
    let epoch = RenderEpochDto::from(store.epoch());
    let total_bytes = store.total_bytes();
    let captures = summaries
        .into_iter()
        .map(|s| RenderCaptureEntryDto {
            capture_id: s.capture_id,
            mode: capture_mode_str(s.mode).to_owned(),
            frame_index: s.frame_index,
            viewport_extent: [s.viewport_extent.0, s.viewport_extent.1],
            gpu_timing_availability: gpu_availability_str(s.gpu_timing_availability).to_owned(),
            rt_snapshot_bytes: s.rt_snapshot_bytes,
            event_count: s.event_count,
            pinned: s.pinned,
            viewport_resized_since_capture: s.viewport_resized_since_capture,
            include_devtools: s.include_devtools,
            ttl_remaining_secs: s.ttl_remaining_secs,
            epoch: RenderEpochDto::from(s.epoch),
        })
        .collect();
    BridgeResponse::RenderListCaptures(Box::new(RenderListCapturesResponse {
        window_id,
        epoch,
        total_bytes,
        max_bytes: crate::render_capture_store::MAX_BYTES,
        max_captures: crate::render_capture_store::MAX_CAPTURES,
        captures,
    }))
}

/// 执行 `render_list_events`（分页查询事件树，单页硬上限 `200` 条）。
pub(crate) fn execute_render_list_events<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderListEventsRequest,
) -> BridgeResponse {
    let entry =
        match runtime
            .render_captures_mut()
            .get_and_touch(request.capture_id, Instant::now(), None)
        {
            Ok(e) => e,
            Err(err) => {
                return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                    Some(window_id),
                    &err,
                ));
            }
        };

    let kind_filter = request
        .kind
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let filtered: Vec<&PassEventNode> = entry
        .result
        .capture
        .events
        .iter()
        .filter(|ev| {
            if let Some(pid) = request.parent_id
                && ev.parent_id != Some(pid)
            {
                return false;
            }
            if let Some(ref kf) = kind_filter
                && pass_event_kind_str(&ev.kind) != kf.as_str()
            {
                return false;
            }
            true
        })
        .collect();

    let total_events = filtered.len();
    let limit = request
        .limit
        .unwrap_or(100)
        .clamp(1, RENDER_LIST_EVENTS_MAX_LIMIT);
    let offset = request.offset.min(total_events);
    let end = offset.saturating_add(limit).min(total_events);
    let events = filtered[offset..end]
        .iter()
        .map(|ev| event_to_summary_dto(ev))
        .collect();

    BridgeResponse::RenderListEvents(Box::new(RenderListEventsResponse {
        window_id,
        capture_id: request.capture_id,
        total_events,
        offset,
        limit,
        has_more: end < total_events,
        timestamps_truncated: entry.result.capture.timestamps_truncated,
        events,
    }))
}

/// 执行 `render_inspect_event`（管线/绑定/资源/告警与可选图元分页，单页硬上限 `50` 条）。
pub(crate) fn execute_render_inspect_event<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderInspectEventRequest,
) -> BridgeResponse {
    let entry =
        match runtime
            .render_captures_mut()
            .get_and_touch(request.capture_id, Instant::now(), None)
        {
            Ok(e) => e,
            Err(err) => {
                return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                    Some(window_id),
                    &err,
                ));
            }
        };

    let Some(ev) = entry
        .result
        .capture
        .events
        .iter()
        .find(|e| e.event_id == request.event_id)
    else {
        let mut payload = RenderErrorPayload::new(
            ERR_CODE_EVENT_NOT_FOUND,
            format!(
                "event_id={} not found in capture_id={}",
                request.event_id, request.capture_id
            ),
        );
        payload.window_id = Some(window_id);
        payload.capture_id = Some(request.capture_id);
        return BridgeResponse::RenderError(payload);
    };

    let (pass_index, min_z, max_z, split_z, viewport_id) = match &ev.kind {
        PassEventKind::Cull { pass_index }
        | PassEventKind::Sort { pass_index }
        | PassEventKind::Indirect { pass_index }
        | PassEventKind::CanvasPass { pass_index } => (Some(*pass_index), None, None, None, None),
        PassEventKind::UiPass {
            pass_index,
            min_z,
            max_z,
        } => (Some(*pass_index), Some(*min_z), Some(*max_z), None, None),
        PassEventKind::BackdropBlur { split_z } | PassEventKind::BackdropComposite { split_z } => {
            (None, None, None, Some(*split_z), None)
        }
        PassEventKind::CustomViewport { viewport_id, .. }
        | PassEventKind::CustomViewportPreRender { viewport_id }
        | PassEventKind::CustomViewportRecordPass { viewport_id } => {
            (None, None, None, None, Some(viewport_id.0))
        }
        PassEventKind::FrameRoot
        | PassEventKind::Upload
        | PassEventKind::Scatter
        | PassEventKind::PresentBlit => (None, None, None, None, None),
    };

    let indirect_commands = ev
        .indirect
        .as_ref()
        .map(|ind| {
            ind.commands
                .iter()
                .map(|c| RenderIndirectCommandDto {
                    vertex_count: c.vertex_count,
                    instance_count: c.instance_count,
                    first_vertex: c.first_vertex,
                    first_instance: c.first_instance,
                })
                .collect()
        })
        .unwrap_or_default();

    let pipeline = RenderEventPipelineDto {
        kind: pass_event_kind_str(&ev.kind).to_owned(),
        start_mark: ev.start_mark,
        end_mark: ev.end_mark,
        pass_index,
        min_z,
        max_z,
        split_z,
        viewport_id,
        indirect_draw_count: ev.indirect.as_ref().map(|i| i.draw_count),
        visible_primitives: ev.indirect.as_ref().map(|i| i.visible_primitives),
        indirect_commands,
    };

    let resources: Vec<RenderRtSnapshotDto> = ev
        .rt_snapshot_indices
        .iter()
        .filter_map(|&idx| {
            entry
                .result
                .capture
                .rt_snapshots
                .get(idx)
                .map(|meta| RenderRtSnapshotDto {
                    snapshot_index: idx,
                    anchor: rt_anchor_kind_str(&meta.anchor),
                    event_id: meta.event_id,
                    width: meta.width,
                    height: meta.height,
                    format: format!("{:?}", meta.format),
                    is_depth: meta.is_depth,
                    allocation_bytes: meta.allocation_bytes,
                })
        })
        .collect();

    let external_resources: Vec<RenderExternalResourceDto> = entry
        .result
        .capture
        .frozen_scene
        .as_ref()
        .map(|fs| {
            fs.external_resources
                .iter()
                .map(|r| RenderExternalResourceDto {
                    slot: r.slot,
                    label: r.label.clone(),
                    generation: r.generation,
                    content_generation: r.content_generation,
                })
                .collect()
        })
        .unwrap_or_default();

    let primitives = if request.include_primitives {
        let limit = request
            .primitive_limit
            .unwrap_or(RENDER_INSPECT_PRIMITIVES_MAX_LIMIT)
            .clamp(1, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT);
        let frozen_prims = entry
            .result
            .capture
            .frozen_scene
            .as_ref()
            .map(|fs| fs.primitives.as_slice())
            .unwrap_or(&[]);
        let start_idx = (ev.primitive_start as usize).min(frozen_prims.len());
        let end_range = start_idx
            .saturating_add(ev.primitive_count as usize)
            .min(frozen_prims.len());
        let event_slice = &frozen_prims[start_idx..end_range];
        let total = event_slice.len();
        let offset = request.primitive_offset.min(total);
        let page_end = offset.saturating_add(limit).min(total);
        let items = event_slice[offset..page_end]
            .iter()
            .enumerate()
            .map(|(i, p)| RenderPrimitiveDto {
                index: (start_idx + offset + i) as u32,
                prim_type: p.prim_type() as u8,
                blend_mode: p.blend_mode() as u8,
                local_pos: p.local_pos,
                local_size: p.size,
                clip_index: p.clip_idx,
                transform_index: p.transform_index(),
                z_index: p.z_and_opacity >> 16,
            })
            .collect();
        Some(RenderPrimitivePageDto {
            offset,
            limit,
            total,
            has_more: page_end < total,
            items,
        })
    } else {
        None
    };

    BridgeResponse::RenderInspectEvent(Box::new(RenderInspectEventResponse {
        window_id,
        capture_id: request.capture_id,
        event: event_to_summary_dto(ev),
        pipeline,
        resources,
        external_resources,
        warnings: collect_capture_warnings(entry),
        primitives,
    }))
}

/// 将 [`PixelHistoryEntry`] 转换为协议 DTO。
#[must_use]
fn pixel_entry_to_dto(entry: &PixelHistoryEntry) -> RenderPixelHistoryEntryDto {
    match &entry.kind {
        PixelHistoryKind::UiPrimitive {
            primitive_index,
            node_id,
            passed,
            reject_reason,
            ..
        } => RenderPixelHistoryEntryDto {
            event_id: entry.event_id,
            kind: "ui_primitive".to_owned(),
            before_rgba: entry.before_rgba,
            after_rgba: entry.after_rgba,
            primitive_index: Some(*primitive_index),
            node_id: *node_id,
            passed: Some(*passed),
            reject_reason: reject_reason.map(|r| pixel_reject_reason_str(r).to_owned()),
            split_z: None,
            viewport_id: None,
            debug_label: None,
        },
        PixelHistoryKind::BackdropComposite { split_z, .. } => RenderPixelHistoryEntryDto {
            event_id: entry.event_id,
            kind: "backdrop_composite".to_owned(),
            before_rgba: entry.before_rgba,
            after_rgba: entry.after_rgba,
            primitive_index: None,
            node_id: None,
            passed: None,
            reject_reason: None,
            split_z: Some(*split_z),
            viewport_id: None,
            debug_label: None,
        },
        PixelHistoryKind::CustomViewportOpaque {
            viewport_id,
            debug_label,
            ..
        } => RenderPixelHistoryEntryDto {
            event_id: entry.event_id,
            kind: "custom_viewport_opaque".to_owned(),
            before_rgba: entry.before_rgba,
            after_rgba: entry.after_rgba,
            primitive_index: None,
            node_id: None,
            passed: None,
            reject_reason: None,
            split_z: None,
            viewport_id: Some(viewport_id.0),
            debug_label: Some(debug_label.clone()),
        },
    }
}

/// 执行 `render_pixel_history`（宿主内容物理像素坐标系，自动扣除 `last_host_offset`，硬上限 `128` 条）。
pub(crate) fn execute_render_pixel_history<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderPixelHistoryRequest,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + '_)>,
) -> BridgeResponse {
    let scale = runtime.ctx.effective_scale().max(1.0);
    let entry =
        match runtime
            .render_captures_mut()
            .get_and_touch(request.capture_id, Instant::now(), None)
        {
            Ok(e) => e,
            Err(err) => {
                return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                    Some(window_id),
                    &err,
                ));
            }
        };

    let (vw, vh) = entry.result.capture.viewport_extent;
    let offset_px_x = (entry.host_offset[0].max(0.0) * scale).round() as u32;
    let offset_px_y = (entry.host_offset[1].max(0.0) * scale).round() as u32;
    let host_w = vw.saturating_sub(offset_px_x);
    let host_h = vh.saturating_sub(offset_px_y);

    if request.x >= host_w || request.y >= host_h {
        let mut payload = RenderErrorPayload::new(
            ERR_CODE_PIXEL_OUT_OF_BOUNDS,
            format!(
                "host pixel ({}, {}) is outside host content extent {}x{} (offset={}x{}, full={}x{})",
                request.x, request.y, host_w, host_h, offset_px_x, offset_px_y, vw, vh
            ),
        );
        payload.window_id = Some(window_id);
        payload.capture_id = Some(request.capture_id);
        return BridgeResponse::RenderError(payload);
    }

    let scene_x = request.x.saturating_add(offset_px_x);
    let scene_y = request.y.saturating_add(offset_px_y);

    let raw_entries: Vec<PixelHistoryEntry> = if let Some(gpu_entries) = hooks.and_then(|h| {
        h.query_pixel_history(
            &entry.result,
            scene_x,
            scene_y,
            &entry.node_spans,
            &entry.custom_viewports,
        )
    }) {
        match gpu_entries {
            Ok(list) => list,
            Err(err) => {
                return BridgeResponse::RenderError(RenderErrorPayload::new(
                    "PIXEL_HISTORY_FAILED",
                    err,
                ));
            }
        }
    } else if let Some(frozen) = entry.result.capture.frozen_scene.as_ref() {
        // 无 GPU 路径下按冻结场景图元 AABB 确定性粗筛命中列表（便于 L2 无头端到端验证）。
        let logical_x = (scene_x as f32 + 0.5) / scale;
        let logical_y = (scene_y as f32 + 0.5) / scale;
        let fallback_event_id = entry
            .result
            .capture
            .events
            .iter()
            .find(|ev| matches!(ev.kind, PassEventKind::UiPass { .. }))
            .map_or(0, |ev| ev.event_id);
        frozen
            .primitives
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                logical_x >= p.local_pos[0]
                    && logical_x <= p.local_pos[0] + p.size[0]
                    && logical_y >= p.local_pos[1]
                    && logical_y <= p.local_pos[1] + p.size[1]
            })
            .map(|(idx, p)| PixelHistoryEntry {
                event_id: fallback_event_id,
                kind: PixelHistoryKind::UiPrimitive {
                    primitive_index: idx as u32,
                    node_id: None,
                    prim_type: p.prim_type() as u8,
                    blend_mode: p.blend_mode() as u8,
                    passed: true,
                    reject_reason: None,
                },
                before_rgba: [0.0, 0.0, 0.0, 0.0],
                after_rgba: [1.0, 1.0, 1.0, 1.0],
            })
            .collect()
    } else {
        Vec::new()
    };

    let limit = request
        .limit
        .unwrap_or(RENDER_PIXEL_HISTORY_MAX_ENTRIES)
        .clamp(1, RENDER_PIXEL_HISTORY_MAX_ENTRIES);
    let total_entries = raw_entries.len();
    let truncated = total_entries > limit;
    let entries = raw_entries
        .iter()
        .take(limit)
        .map(pixel_entry_to_dto)
        .collect();

    BridgeResponse::RenderPixelHistory(Box::new(RenderPixelHistoryResponse {
        window_id,
        capture_id: request.capture_id,
        host_pixel: [request.x, request.y],
        scene_pixel: [scene_x, scene_y],
        host_offset_px: [offset_px_x, offset_px_y],
        host_viewport_extent: [host_w, host_h],
        viewport_extent: [vw, vh],
        total_entries,
        truncated,
        entries,
    }))
}

/// 将 `D32_SFLOAT` 深度数组线性映射为灰度 RGBA8 以便编码为可视化 PNG。
pub(crate) fn depth_f32_to_grayscale_rgba8(depths: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(depths.len().saturating_mul(4));
    for &d in depths {
        let v = if d.is_finite() {
            (d.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        };
        out.extend_from_slice(&[v, v, v, 255]);
    }
    out
}

/// 执行 `render_readback_target`（默认 `png_path` 写私有目录 + 统计，`inline_png` 限 `maxDim <= 512`）。
pub(crate) fn execute_render_readback_target<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderReadbackTargetRequest,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + '_)>,
) -> BridgeResponse {
    let want_depth = request
        .target
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("depth"));

    let (resolved_event_id, resolved_snap_idx, fallback_extent, pixels) = {
        let entry = match runtime.render_captures_mut().get_and_touch(
            request.capture_id,
            Instant::now(),
            None,
        ) {
            Ok(e) => e,
            Err(err) => {
                return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                    Some(window_id),
                    &err,
                ));
            }
        };

        let snaps = &entry.result.capture.rt_snapshots;
        let snap_idx = if let Some(idx) = request.snapshot_index {
            if idx < snaps.len() { Some(idx) } else { None }
        } else if let Some(eid) = request.event_id {
            snaps
                .iter()
                .position(|s| s.event_id == eid && s.is_depth == want_depth)
                .or_else(|| snaps.iter().position(|s| s.event_id == eid))
        } else {
            snaps
                .iter()
                .position(|s| {
                    s.is_depth == want_depth
                        && matches!(
                            s.anchor,
                            RtAnchorKind::FinalColor | RtAnchorKind::FinalDepth
                        )
                })
                .or_else(|| snaps.iter().position(|s| s.is_depth == want_depth))
        };

        let resolved_event_id = snap_idx
            .and_then(|i| snaps.get(i).map(|s| s.event_id))
            .or(request.event_id);
        let fallback_extent = entry.result.capture.viewport_extent;

        let pixels = if let Some(idx) = snap_idx
            && let Some(res) = hooks.and_then(|h| h.readback_captured_rt(&entry.result, idx))
        {
            match res {
                Ok(p) => Some(p),
                Err(err) => {
                    return BridgeResponse::RenderError(RenderErrorPayload::new(
                        "READBACK_FAILED",
                        err,
                    ));
                }
            }
        } else {
            None
        };
        (resolved_event_id, snap_idx, fallback_extent, pixels)
    };

    let pixels = match pixels {
        Some(p) => p,
        None => {
            let w = fallback_extent.0.max(1);
            let h = fallback_extent.1.max(1);
            if want_depth {
                let count = (w as usize).saturating_mul(h as usize);
                ReadbackPixels::DepthF32 {
                    width: w,
                    height: h,
                    depths: vec![0.0f32; count],
                }
            } else {
                let count = (w as usize).saturating_mul(h as usize).saturating_mul(4);
                ReadbackPixels::Rgba8 {
                    width: w,
                    height: h,
                    rgba: vec![0u8; count],
                }
            }
        }
    };

    let (stats, width, height, rgba_for_png): (RenderReadbackStatsDto, u32, u32, Vec<u8>) =
        match pixels {
            ReadbackPixels::Rgba8 {
                width,
                height,
                rgba,
            } => {
                let st = compute_rgba8_readback_stats(width, height, &rgba);
                (st, width, height, rgba)
            }
            ReadbackPixels::DepthF32 {
                width,
                height,
                depths,
            } => {
                let st = compute_depth_f32_readback_stats(width, height, &depths);
                let rgba = if request.format == RenderReadbackFormat::StatsOnly {
                    Vec::new()
                } else {
                    depth_f32_to_grayscale_rgba8(&depths)
                };
                (st, width, height, rgba)
            }
        };

    match request.format {
        RenderReadbackFormat::StatsOnly => {
            BridgeResponse::RenderReadbackTarget(Box::new(RenderReadbackTargetResponse {
                window_id,
                capture_id: request.capture_id,
                event_id: resolved_event_id,
                snapshot_index: resolved_snap_idx,
                format: RenderReadbackFormat::StatsOnly,
                stats,
                png_path: None,
                inline_png_base64: None,
                inline_width: None,
                inline_height: None,
            }))
        }
        RenderReadbackFormat::PngPath => {
            let png_bytes = match encode_rgba_png(width, height, &rgba_for_png) {
                Ok(b) => b,
                Err(err) => {
                    return BridgeResponse::RenderError(RenderErrorPayload::new(
                        "READBACK_ENCODE_FAILED",
                        err,
                    ));
                }
            };
            let snap_tag = resolved_snap_idx
                .map(|i| format!("snap-{i}"))
                .unwrap_or_else(|| {
                    if want_depth {
                        "depth".to_owned()
                    } else {
                        "color".to_owned()
                    }
                });
            // 文件名完全由服务端生成，严禁接受任何客户端路径输入。
            let file_name = format!("capture-{}-{snap_tag}.png", request.capture_id);
            let path = match runtime
                .render_captures_mut()
                .write_private_export_for_capture(
                    request.capture_id,
                    &file_name,
                    &png_bytes,
                    Instant::now(),
                    None,
                ) {
                Ok(p) => p,
                Err(err) => {
                    return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
                        Some(window_id),
                        &err,
                    ));
                }
            };
            BridgeResponse::RenderReadbackTarget(Box::new(RenderReadbackTargetResponse {
                window_id,
                capture_id: request.capture_id,
                event_id: resolved_event_id,
                snapshot_index: resolved_snap_idx,
                format: RenderReadbackFormat::PngPath,
                stats,
                png_path: Some(path.display().to_string()),
                inline_png_base64: None,
                inline_width: None,
                inline_height: None,
            }))
        }
        RenderReadbackFormat::InlinePng => {
            let max_dim = request
                .max_dim
                .unwrap_or(RENDER_READBACK_INLINE_MAX_DIM)
                .clamp(1, RENDER_READBACK_INLINE_MAX_DIM);
            let (dw, dh, downsampled) =
                downsample_rgba8_to_max_dim(width, height, &rgba_for_png, max_dim);
            let png_bytes = match encode_rgba_png(dw, dh, &downsampled) {
                Ok(b) => b,
                Err(err) => {
                    return BridgeResponse::RenderError(RenderErrorPayload::new(
                        "READBACK_ENCODE_FAILED",
                        err,
                    ));
                }
            };
            BridgeResponse::RenderReadbackTarget(Box::new(RenderReadbackTargetResponse {
                window_id,
                capture_id: request.capture_id,
                event_id: resolved_event_id,
                snapshot_index: resolved_snap_idx,
                format: RenderReadbackFormat::InlinePng,
                stats,
                png_path: None,
                inline_png_base64: Some(encode_base64(&png_bytes)),
                inline_width: Some(dw),
                inline_height: Some(dh),
            }))
        }
    }
}

/// 聚合单帧内按 `(name, kind)` 分组的 Pass 统计，用于 `render_diff_captures`。
#[derive(Default)]
struct PassAgg {
    kind: String,
    gpu_ms: Option<f32>,
    primitives: u64,
    indirect_draws: Option<u32>,
}

fn aggregate_passes(events: &[PassEventNode]) -> BTreeMap<String, PassAgg> {
    let mut map: BTreeMap<String, PassAgg> = BTreeMap::new();
    for ev in events {
        let entry = map.entry(ev.name.clone()).or_insert_with(|| PassAgg {
            kind: pass_event_kind_str(&ev.kind).to_owned(),
            ..PassAgg::default()
        });
        entry.primitives = entry
            .primitives
            .saturating_add(u64::from(ev.primitive_count));
        if let Some(ms) = ev.gpu_ms {
            entry.gpu_ms = Some(entry.gpu_ms.unwrap_or(0.0) + ms);
        }
        if let Some(ind) = ev.indirect.as_ref() {
            entry.indirect_draws = Some(
                entry
                    .indirect_draws
                    .unwrap_or(0)
                    .saturating_add(ind.draw_count),
            );
        }
    }
    map
}

/// 执行 `render_diff_captures`（对比两 `captureId` 的管线结构、耗时、图元与 Indirect 实发数）。
pub(crate) fn execute_render_diff_captures<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderDiffCapturesRequest,
) -> BridgeResponse {
    let now = Instant::now();
    // 先校验并续租两个 captureId（若任一过期立即返回 CAPTURE_EXPIRED + activeCaptureIds）。
    if let Err(err) =
        runtime
            .render_captures_mut()
            .get_and_touch(request.base_capture_id, now, None)
    {
        return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
            Some(window_id),
            &err,
        ));
    }
    if let Err(err) =
        runtime
            .render_captures_mut()
            .get_and_touch(request.target_capture_id, now, None)
    {
        return BridgeResponse::RenderError(RenderErrorPayload::from_store_error(
            Some(window_id),
            &err,
        ));
    }

    let store = runtime.render_captures();
    let Some(base) = store.peek(request.base_capture_id) else {
        return BridgeResponse::RenderError(RenderErrorPayload::capture_expired(
            Some(window_id),
            request.base_capture_id,
            store.active_capture_ids(),
        ));
    };
    let Some(target) = store.peek(request.target_capture_id) else {
        return BridgeResponse::RenderError(RenderErrorPayload::capture_expired(
            Some(window_id),
            request.target_capture_id,
            store.active_capture_ids(),
        ));
    };

    let base_cap = &base.result.capture;
    let target_cap = &target.result.capture;

    let base_total_primitives: u64 = base_cap
        .events
        .iter()
        .map(|e| u64::from(e.primitive_count))
        .sum();
    let target_total_primitives: u64 = target_cap
        .events
        .iter()
        .map(|e| u64::from(e.primitive_count))
        .sum();
    let base_indirect = base_cap.total_indirect_draw_count();
    let target_indirect = target_cap.total_indirect_draw_count();
    let delta_indirect = match (base_indirect, target_indirect) {
        (Some(b), Some(t)) => Some(i64::from(t) - i64::from(b)),
        _ => None,
    };
    let delta_total_gpu_ms = match (base_cap.total_gpu_ms, target_cap.total_gpu_ms) {
        (Some(b), Some(t)) => Some(t - b),
        _ => None,
    };

    let base_passes = aggregate_passes(&base_cap.events);
    let target_passes = aggregate_passes(&target_cap.events);

    let mut added_passes = Vec::new();
    let mut removed_passes = Vec::new();
    let mut pass_diffs = Vec::new();

    for (name, b) in &base_passes {
        if let Some(t) = target_passes.get(name) {
            pass_diffs.push(RenderPassDiffDto {
                name: name.clone(),
                kind: t.kind.clone(),
                base_gpu_ms: b.gpu_ms,
                target_gpu_ms: t.gpu_ms,
                delta_gpu_ms: match (b.gpu_ms, t.gpu_ms) {
                    (Some(bv), Some(tv)) => Some(tv - bv),
                    _ => None,
                },
                base_primitives: b.primitives,
                target_primitives: t.primitives,
                delta_primitives: t.primitives as i64 - b.primitives as i64,
                base_indirect_draws: b.indirect_draws,
                target_indirect_draws: t.indirect_draws,
                delta_indirect_draws: match (b.indirect_draws, t.indirect_draws) {
                    (Some(bv), Some(tv)) => Some(i64::from(tv) - i64::from(bv)),
                    _ => None,
                },
            });
        } else {
            removed_passes.push(name.clone());
            pass_diffs.push(RenderPassDiffDto {
                name: name.clone(),
                kind: b.kind.clone(),
                base_gpu_ms: b.gpu_ms,
                target_gpu_ms: None,
                delta_gpu_ms: b.gpu_ms.map(|v| -v),
                base_primitives: b.primitives,
                target_primitives: 0,
                delta_primitives: -(b.primitives as i64),
                base_indirect_draws: b.indirect_draws,
                target_indirect_draws: None,
                delta_indirect_draws: b.indirect_draws.map(|v| -i64::from(v)),
            });
        }
    }
    for (name, t) in &target_passes {
        if !base_passes.contains_key(name) {
            added_passes.push(name.clone());
            pass_diffs.push(RenderPassDiffDto {
                name: name.clone(),
                kind: t.kind.clone(),
                base_gpu_ms: None,
                target_gpu_ms: t.gpu_ms,
                delta_gpu_ms: t.gpu_ms,
                base_primitives: 0,
                target_primitives: t.primitives,
                delta_primitives: t.primitives as i64,
                base_indirect_draws: None,
                target_indirect_draws: t.indirect_draws,
                delta_indirect_draws: t.indirect_draws.map(i64::from),
            });
        }
    }

    BridgeResponse::RenderDiffCaptures(Box::new(RenderDiffCapturesResponse {
        window_id,
        base_capture_id: request.base_capture_id,
        target_capture_id: request.target_capture_id,
        base_total_gpu_ms: base_cap.total_gpu_ms,
        target_total_gpu_ms: target_cap.total_gpu_ms,
        delta_total_gpu_ms,
        base_event_count: base_cap.events.len(),
        target_event_count: target_cap.events.len(),
        delta_event_count: target_cap.events.len() as i64 - base_cap.events.len() as i64,
        base_total_primitives,
        target_total_primitives,
        delta_total_primitives: target_total_primitives as i64 - base_total_primitives as i64,
        base_indirect_draws: base_indirect,
        target_indirect_draws: target_indirect,
        delta_indirect_draws: delta_indirect,
        base_rt_snapshot_bytes: base_cap.rt_snapshot_bytes,
        target_rt_snapshot_bytes: target_cap.rt_snapshot_bytes,
        delta_rt_snapshot_bytes: target_cap.rt_snapshot_bytes as i64
            - base_cap.rt_snapshot_bytes as i64,
        added_passes,
        removed_passes,
        pass_diffs,
    }))
}

/// 执行 `render_set_diagnostic_mode`（切换窗口实时主视口或冻结画布诊断视图模式）。
pub(crate) fn execute_render_set_diagnostic_mode<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderSetDiagnosticModeRequest,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + '_)>,
) -> BridgeResponse {
    let gpu_mode = request.mode.to_gpu_mode(request.pass_index);
    let surface = match request.surface.as_deref() {
        Some(s)
            if s.eq_ignore_ascii_case("frozen_canvas")
                || s.eq_ignore_ascii_case("frozenCanvas") =>
        {
            "frozen_canvas"
        }
        _ => "live_viewport",
    };

    runtime.devtools_state_mut().frame.texture.diagnostic_mode = gpu_mode;
    if surface == "live_viewport" {
        runtime
            .devtools_state_mut()
            .frame
            .texture
            .diagnostic_surface = unbound_gpu::DiagnosticSurface::LiveViewport;
        let mcp_override =
            (gpu_mode != unbound_gpu::DiagnosticViewMode::Normal).then_some(gpu_mode);
        runtime.set_mcp_live_diagnostic_mode(mcp_override);
        if let Some(h) = hooks {
            h.set_live_diagnostic_mode(gpu_mode);
        }
    } else {
        runtime
            .devtools_state_mut()
            .frame
            .texture
            .diagnostic_surface = unbound_gpu::DiagnosticSurface::FrozenCanvas;
        runtime.set_mcp_live_diagnostic_mode(None);
        if let Some(h) = hooks {
            h.set_live_diagnostic_mode(unbound_gpu::DiagnosticViewMode::Normal);
        }
    }
    runtime.invalidate_paint();

    let pass_index = matches!(
        request.mode,
        super::render_protocol::RenderDiagnosticModeTarget::PassIsolation
    )
    .then_some(request.pass_index.unwrap_or(0));

    BridgeResponse::RenderSetDiagnosticMode(Box::new(RenderSetDiagnosticModeResponse {
        window_id,
        mode: request.mode.as_str().to_owned(),
        pass_index,
        surface: surface.to_owned(),
    }))
}

/// 查询指定窗口 `RenderCaptureStore` 是否持有给定 `capture_id`（只读，用于多窗路由校验）。
pub(crate) fn execute_render_has_capture<A: Application>(
    runtime: &AppRuntime<A>,
    capture_id: u64,
) -> BridgeResponse {
    BridgeResponse::RenderHasCapture(runtime.render_captures().peek(capture_id).is_some())
}
