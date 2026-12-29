use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use serde_json::{Value, json};
use unbound_gpu::capture::{
    FrameCaptureResult, PassEventKind, PassEventNode, PixelHistoryEntry, PixelHistoryKind,
    PixelRejectReason, RenderFrameCapture, RtAnchorKind,
};
use unbound_theme::ThemeStore;

use crate::capability::{
    CapabilityError, CapabilityExposure, CapabilityResult, CapabilitySpec, ExecutionMode,
    InvocationContext,
};
use crate::control_plane_types::CommandRisk;
use crate::render_capture_store::{
    DEFAULT_CAPTURE_TIMEOUT_MS, RenderCaptureRequest, StoredRenderCapture, WindowRenderability,
};
use crate::{AppRuntime, Application};

use super::ControlPlaneGateway;
use super::bridge::{BridgeResponse, ReadbackPixels, ScopedHostHooks, encode_rgba_png};
use super::jobs::{CancellationToken, JobProgressReporter};
use super::protocol::encode_base64;
use super::render_protocol::{
    CAPABILITY_THEME_VERIFY_VISUAL, ERR_CODE_EVENT_NOT_FOUND, ERR_CODE_PIXEL_OUT_OF_BOUNDS,
    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, ERR_CODE_THEME_VERIFY_HEADLESS_UNAVAILABLE,
    ERR_CODE_THEME_VERIFY_L1_BLOCKED, GoldenBackdrop, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT,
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
    THEME_VERIFY_DEFAULT_MAX_DIM, THEME_VERIFY_MAX_DIM_LIMIT, ThemeVerifyBackdropMode,
    ThemeVerifyFrameDto, ThemeVerifyFrameStatsDto, ThemeVerifyOutputFormat, ThemeVerifyScope,
    ThemeVerifyVisualRequest, ThemeVerifyVisualResponse, capture_mode_str,
    compute_depth_f32_readback_stats, compute_rgba8_readback_stats, downsample_rgba8_to_limit,
    downsample_rgba8_to_max_dim, gpu_availability_str,
};
use super::server::AsyncCapabilityHandler;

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
            runtime.invalidate_paint();
        }
        return BridgeResponse::RenderCapturePending {
            rx,
            window_id,
            timeout_ms: outcome.effective_timeout_ms,
        };
    }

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

pub(crate) fn execute_render_diff_captures<A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    request: RenderDiffCapturesRequest,
) -> BridgeResponse {
    let now = Instant::now();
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

pub(crate) fn execute_render_has_capture<A: Application>(
    runtime: &AppRuntime<A>,
    capture_id: u64,
) -> BridgeResponse {
    BridgeResponse::RenderHasCapture(runtime.render_captures().peek(capture_id).is_some())
}

#[derive(Clone, Debug)]
pub struct ThemeVerifyCapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

pub trait ThemeVerifyVisualBackend: Send + Sync {
    fn backdrop_mode(&self) -> ThemeVerifyBackdropMode;

    fn is_available(&self) -> bool {
        true
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }

    fn set_force_instant(&self, _enabled: bool) -> Result<(), String> {
        Ok(())
    }

    fn set_force_active_appearance(&self, _enabled: bool) -> Result<(), String> {
        Ok(())
    }

    fn capture_frame(
        &self,
        backdrop: Option<GoldenBackdrop>,
        scope: ThemeVerifyScope,
    ) -> Result<ThemeVerifyCapturedFrame, String>;
}

#[derive(Clone, Debug)]
pub struct HeadlessUnavailableVerifyBackend {
    reason: String,
}

impl Default for HeadlessUnavailableVerifyBackend {
    fn default() -> Self {
        Self {
            reason: "theme.verify_visual requires a GPU-backed offscreen or live window renderer; pure headless mode has no pixel readback".to_owned(),
        }
    }
}

impl HeadlessUnavailableVerifyBackend {
    #[must_use]
    pub fn with_reason(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl ThemeVerifyVisualBackend for HeadlessUnavailableVerifyBackend {
    fn backdrop_mode(&self) -> ThemeVerifyBackdropMode {
        ThemeVerifyBackdropMode::GoldenMatrix
    }

    fn is_available(&self) -> bool {
        false
    }

    fn unavailable_reason(&self) -> Option<String> {
        Some(self.reason.clone())
    }

    fn capture_frame(
        &self,
        _backdrop: Option<GoldenBackdrop>,
        _scope: ThemeVerifyScope,
    ) -> Result<ThemeVerifyCapturedFrame, String> {
        Err(self.reason.clone())
    }
}

pub type LiveWindowCaptureFn =
    Arc<dyn Fn(ThemeVerifyScope) -> Result<ThemeVerifyCapturedFrame, String> + Send + Sync>;

pub type LiveWindowBoolHookFn = Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>;

pub struct LiveWindowVerifyBackend {
    capture_fn: LiveWindowCaptureFn,
    force_instant_hook: Option<LiveWindowBoolHookFn>,
    force_active_hook: Option<LiveWindowBoolHookFn>,
}

impl LiveWindowVerifyBackend {
    #[must_use]
    pub fn new(capture_fn: LiveWindowCaptureFn) -> Self {
        Self {
            capture_fn,
            force_instant_hook: None,
            force_active_hook: None,
        }
    }

    #[must_use]
    pub fn with_force_instant_hook(mut self, hook: LiveWindowBoolHookFn) -> Self {
        self.force_instant_hook = Some(hook);
        self
    }

    #[must_use]
    pub fn with_force_active_appearance_hook(mut self, hook: LiveWindowBoolHookFn) -> Self {
        self.force_active_hook = Some(hook);
        self
    }
}

impl ThemeVerifyVisualBackend for LiveWindowVerifyBackend {
    fn backdrop_mode(&self) -> ThemeVerifyBackdropMode {
        ThemeVerifyBackdropMode::LiveDesktop
    }

    fn set_force_instant(&self, enabled: bool) -> Result<(), String> {
        if let Some(hook) = &self.force_instant_hook {
            hook(enabled)
        } else {
            Ok(())
        }
    }

    fn set_force_active_appearance(&self, enabled: bool) -> Result<(), String> {
        if let Some(hook) = &self.force_active_hook {
            hook(enabled)
        } else {
            Ok(())
        }
    }

    fn capture_frame(
        &self,
        _backdrop: Option<GoldenBackdrop>,
        scope: ThemeVerifyScope,
    ) -> Result<ThemeVerifyCapturedFrame, String> {
        (self.capture_fn)(scope)
    }
}

struct ThemeVerifyPreviewGuard<'a> {
    backend: &'a dyn ThemeVerifyVisualBackend,
    force_instant_enabled: bool,
    force_active_enabled: bool,
}

impl<'a> ThemeVerifyPreviewGuard<'a> {
    fn enter(backend: &'a dyn ThemeVerifyVisualBackend) -> Result<Self, CapabilityError> {
        backend.set_force_instant(true).map_err(|err| {
            CapabilityError::internal(format!("failed to enable force_instant: {err}"))
        })?;
        if let Err(err) = backend.set_force_active_appearance(true) {
            let _ = backend.set_force_instant(false);
            return Err(CapabilityError::internal(format!(
                "failed to enable force_active_appearance: {err}"
            )));
        }
        Ok(Self {
            backend,
            force_instant_enabled: true,
            force_active_enabled: true,
        })
    }
}

impl Drop for ThemeVerifyPreviewGuard<'_> {
    fn drop(&mut self) {
        if self.force_active_enabled {
            let _ = self.backend.set_force_active_appearance(false);
        }
        if self.force_instant_enabled {
            let _ = self.backend.set_force_instant(false);
        }
    }
}

#[must_use]
pub fn theme_verify_visual_capability_spec() -> CapabilitySpec {
    let mut spec = CapabilitySpec::new(
        CAPABILITY_THEME_VERIFY_VISUAL,
        "Run L1-gated visual theme verification across the Golden Backdrop Matrix or live desktop window, returning PNG captures and pixel statistics.",
        CommandRisk::ReadOnly,
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "backdrops": {
                    "type": "array",
                    "items": {
                        "type": "string",
                        "enum": ["dark_solid", "light_solid", "high_noise"]
                    }
                },
                "scope": {
                    "type": "string",
                    "enum": ["window", "desktop"],
                    "default": "window"
                },
                "max_dim": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": THEME_VERIFY_MAX_DIM_LIMIT,
                    "default": THEME_VERIFY_DEFAULT_MAX_DIM
                },
                "require_l1_pass": {
                    "type": "boolean",
                    "default": true
                },
                "output_format": {
                    "type": "string",
                    "enum": ["inline_png", "png_path", "stats_only"],
                    "default": "inline_png"
                },
                "output_dir": {
                    "type": "string"
                }
            }
        }),
    )
    .expect("static theme.verify_visual capability spec must be valid")
    .with_group("theme")
    .with_execution_mode(ExecutionMode::AsyncJob)
    .with_output_schema(json!({
        "type": "object",
        "required": [
            "revision",
            "l1_passed",
            "backdrop_mode",
            "scope",
            "force_instant_applied",
            "force_active_appearance_applied",
            "effective_max_dim",
            "frames"
        ],
        "properties": {
            "revision": { "type": "integer", "minimum": 0 },
            "l1_passed": { "type": "boolean" },
            "backdrop_mode": { "type": "string", "enum": ["golden_matrix", "live_desktop"] },
            "scope": { "type": "string", "enum": ["window", "desktop"] },
            "force_instant_applied": { "type": "boolean" },
            "force_active_appearance_applied": { "type": "boolean" },
            "effective_max_dim": { "type": "integer", "minimum": 1 },
            "frames": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["backdrop", "width", "height", "stats"],
                    "properties": {
                        "backdrop": { "type": "string" },
                        "width": { "type": "integer", "minimum": 0 },
                        "height": { "type": "integer", "minimum": 0 },
                        "png_base64": { "type": "string" },
                        "path": { "type": "string" },
                        "stats": {
                            "type": "object",
                            "required": ["mean", "non_zero_ratio", "sha256"],
                            "properties": {
                                "mean": {
                                    "type": "array",
                                    "items": { "type": "number" },
                                    "minItems": 4,
                                    "maxItems": 4
                                },
                                "non_zero_ratio": { "type": "number" },
                                "sha256": { "type": "string" }
                            }
                        }
                    }
                }
            }
        }
    }));
    spec.exposure = CapabilityExposure {
        mcp: true,
        cli: true,
        palette: false,
        host_ipc: true,
    };
    spec
}

#[derive(Clone)]
pub struct ThemeVerifyVisualService {
    store: ThemeStore,
    backend: Arc<dyn ThemeVerifyVisualBackend>,
    cross_device_http: Arc<AtomicBool>,
}

impl ThemeVerifyVisualService {
    #[must_use]
    pub fn new(store: ThemeStore, backend: Arc<dyn ThemeVerifyVisualBackend>) -> Self {
        Self {
            store,
            backend,
            cross_device_http: Arc::new(AtomicBool::new(false)),
        }
    }

    #[must_use]
    pub fn with_cross_device_http(self, enabled: bool) -> Self {
        self.cross_device_http.store(enabled, Ordering::Relaxed);
        self
    }

    pub fn set_cross_device_http(&self, enabled: bool) {
        self.cross_device_http.store(enabled, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cross_device_http(&self) -> bool {
        self.cross_device_http.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn async_handler(&self) -> AsyncCapabilityHandler {
        let service = self.clone();
        Arc::new(
            move |ctx: &InvocationContext,
                  params: Value,
                  cancel: CancellationToken,
                  progress: JobProgressReporter| {
                execute_theme_verify_visual(
                    &service.store,
                    service.backend.as_ref(),
                    service.is_cross_device_http(),
                    ctx,
                    params,
                    cancel,
                    progress,
                )
            },
        )
    }

    pub fn register_into_gateway(
        &self,
        gateway: &ControlPlaneGateway,
    ) -> Result<(), CapabilityError> {
        let store = self.store.clone();
        let backend = self.backend.clone();
        let service_flag = self.cross_device_http.clone();
        let gateway_state = gateway.gateway_state();
        let handler: AsyncCapabilityHandler = Arc::new(
            move |ctx: &InvocationContext,
                  params: Value,
                  cancel: CancellationToken,
                  progress: JobProgressReporter| {
                let cross_device = service_flag.load(Ordering::Relaxed)
                    || gateway_state.cross_device_http.load(Ordering::Relaxed);
                execute_theme_verify_visual(
                    &store,
                    backend.as_ref(),
                    cross_device,
                    ctx,
                    params,
                    cancel,
                    progress,
                )
            },
        );
        gateway.register_async_capability(theme_verify_visual_capability_spec(), handler)
    }
}

pub fn register_theme_verify_visual_capability(
    gateway: &ControlPlaneGateway,
    store: ThemeStore,
    backend: Arc<dyn ThemeVerifyVisualBackend>,
) -> Result<(), CapabilityError> {
    ThemeVerifyVisualService::new(store, backend).register_into_gateway(gateway)
}

fn check_cancelled(cancel: &CancellationToken) -> Result<(), CapabilityError> {
    if cancel.is_cancelled() {
        return Err(CapabilityError::internal(
            "theme.verify_visual job cancelled",
        ));
    }
    Ok(())
}

pub fn execute_theme_verify_visual(
    store: &ThemeStore,
    backend: &dyn ThemeVerifyVisualBackend,
    cross_device_http: bool,
    ctx: &InvocationContext,
    params: Value,
    cancel: CancellationToken,
    progress: JobProgressReporter,
) -> CapabilityResult {
    let request: ThemeVerifyVisualRequest = match params {
        Value::Null => ThemeVerifyVisualRequest::default(),
        other => serde_json::from_value(other).map_err(|err| {
            CapabilityError::invalid_input(format!(
                "invalid params for '{CAPABILITY_THEME_VERIFY_VISUAL}': {err}"
            ))
        })?,
    };

    if request.max_dim == 0 {
        return Err(CapabilityError::invalid_input(
            "max_dim must be greater than 0",
        ));
    }

    if cross_device_http && request.output_format == ThemeVerifyOutputFormat::PngPath {
        return Err(CapabilityError::permission_denied(
            format!(
                "{ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE}: png_path output is disabled over CrossDeviceHttp; use inline_png or stats_only"
            ),
            None,
        ));
    }

    if request.output_format == ThemeVerifyOutputFormat::PngPath {
        let dir = request.output_dir.as_deref().unwrap_or("").trim();
        if dir.is_empty() {
            return Err(CapabilityError::invalid_input(
                "output_dir is required when output_format is png_path",
            ));
        }
    }

    progress.report(
        0.05,
        Some("l1_gate".to_owned()),
        Some("evaluating L1 theme diagnostics".to_owned()),
    );
    check_cancelled(&cancel)?;

    let snapshot = store
        .snapshot()
        .map_err(|err| CapabilityError::internal(format!("theme store snapshot failed: {err}")))?;
    let current_revision = snapshot.revision.raw();
    if let Some(expected) = ctx.expected_revision()
        && expected != current_revision
    {
        return Err(CapabilityError::revision_conflict(
            format!("theme revision conflict: expected {expected}, current {current_revision}"),
            Some(expected),
            Some(current_revision),
        ));
    }

    let diagnostics = store
        .validate_current()
        .map_err(|err| CapabilityError::internal(format!("theme L1 validation failed: {err}")))?;
    let l1_passed = !diagnostics.has_errors();
    if request.require_l1_pass && !l1_passed {
        return Err(CapabilityError::invalid_input_with_details(
            "theme.verify_visual refused capture because L1 diagnostics reported blocking errors",
            json!({
                "code": ERR_CODE_THEME_VERIFY_L1_BLOCKED,
                "revision": current_revision,
                "l1_passed": false,
                "error_count": diagnostics.error_count(),
                "warning_count": diagnostics.warning_count(),
                "diagnostics": diagnostics,
            }),
        ));
    }

    if !backend.is_available() {
        let reason = backend.unavailable_reason().unwrap_or_else(|| {
            "visual verification backend is unavailable in headless mode".to_owned()
        });
        return Err(CapabilityError::invalid_input_with_details(
            reason.clone(),
            json!({
                "code": ERR_CODE_THEME_VERIFY_HEADLESS_UNAVAILABLE,
                "revision": current_revision,
                "l1_passed": l1_passed,
                "headless": true,
                "hint": "Enable offscreen Vulkan (--offscreen) or attach a live GPU window to run theme.verify_visual.",
                "reason": reason,
            }),
        ));
    }

    let backdrop_mode = backend.backdrop_mode();
    let capture_plan: Vec<(Option<GoldenBackdrop>, String)> = match backdrop_mode {
        ThemeVerifyBackdropMode::GoldenMatrix => {
            if request.backdrops.is_empty() {
                return Err(CapabilityError::invalid_input(
                    "backdrops must contain at least one GoldenBackdrop entry",
                ));
            }
            request
                .backdrops
                .iter()
                .map(|b| (Some(*b), b.as_str().to_owned()))
                .collect()
        }
        ThemeVerifyBackdropMode::LiveDesktop => {
            vec![(
                None,
                ThemeVerifyBackdropMode::LiveDesktop.as_str().to_owned(),
            )]
        }
    };

    let effective_max_dim = if cross_device_http {
        request.max_dim.min(RENDER_READBACK_INLINE_MAX_DIM)
    } else {
        request.max_dim.min(THEME_VERIFY_MAX_DIM_LIMIT)
    };

    check_cancelled(&cancel)?;
    let _preview_guard = ThemeVerifyPreviewGuard::enter(backend)?;

    let total = capture_plan.len().max(1);
    let mut frames = Vec::with_capacity(capture_plan.len());

    for (idx, (backdrop_opt, backdrop_label)) in capture_plan.into_iter().enumerate() {
        check_cancelled(&cancel)?;
        let frac = 0.1 + 0.85 * (idx as f32 / total as f32);
        progress.report(
            frac,
            Some(format!("capture:{backdrop_label}")),
            Some(format!(
                "capturing backdrop {backdrop_label} ({}/{})",
                idx + 1,
                total
            )),
        );

        let raw_frame = backend
            .capture_frame(backdrop_opt, request.scope)
            .map_err(|err| {
                CapabilityError::internal(format!(
                    "failed to capture frame for backdrop '{backdrop_label}': {err}"
                ))
            })?;

        let expected_len = (raw_frame.width as usize)
            .saturating_mul(raw_frame.height as usize)
            .saturating_mul(4);
        if raw_frame.rgba8.len() != expected_len {
            return Err(CapabilityError::internal(format!(
                "captured RGBA8 buffer length mismatch for '{backdrop_label}': expected {expected_len}, got {}",
                raw_frame.rgba8.len()
            )));
        }

        let (out_w, out_h, out_rgba) = downsample_rgba8_to_limit(
            raw_frame.width,
            raw_frame.height,
            &raw_frame.rgba8,
            effective_max_dim,
        );
        let full_stats = compute_rgba8_readback_stats(out_w, out_h, &out_rgba);
        let stats = ThemeVerifyFrameStatsDto {
            mean: full_stats.mean,
            non_zero_ratio: full_stats.non_zero_ratio,
            sha256: full_stats.sha256,
        };

        let (png_base64, path) = match request.output_format {
            ThemeVerifyOutputFormat::InlinePng => {
                let png = encode_rgba_png(out_w, out_h, &out_rgba).map_err(|err| {
                    CapabilityError::internal(format!(
                        "failed to encode PNG for '{backdrop_label}': {err}"
                    ))
                })?;
                (Some(encode_base64(&png)), None)
            }
            ThemeVerifyOutputFormat::PngPath => {
                let png = encode_rgba_png(out_w, out_h, &out_rgba).map_err(|err| {
                    CapabilityError::internal(format!(
                        "failed to encode PNG for '{backdrop_label}': {err}"
                    ))
                })?;
                let dir = PathBuf::from(request.output_dir.as_deref().unwrap_or(""));
                std::fs::create_dir_all(&dir).map_err(|err| {
                    CapabilityError::internal(format!(
                        "failed to create output_dir '{}': {err}",
                        dir.display()
                    ))
                })?;
                let file_path = dir.join(format!(
                    "theme_verify_r{current_revision}_{backdrop_label}.png"
                ));
                std::fs::write(&file_path, &png).map_err(|err| {
                    CapabilityError::internal(format!(
                        "failed to write PNG '{}': {err}",
                        file_path.display()
                    ))
                })?;
                (None, Some(file_path.to_string_lossy().into_owned()))
            }
            ThemeVerifyOutputFormat::StatsOnly => (None, None),
        };

        frames.push(ThemeVerifyFrameDto {
            backdrop: backdrop_label,
            width: out_w,
            height: out_h,
            png_base64,
            path,
            stats,
        });
    }

    progress.report(
        1.0,
        Some("completed".to_owned()),
        Some(format!("captured {} frame(s)", frames.len())),
    );

    let response = ThemeVerifyVisualResponse {
        revision: current_revision,
        l1_passed,
        backdrop_mode,
        scope: request.scope,
        force_instant_applied: true,
        force_active_appearance_applied: true,
        effective_max_dim,
        frames,
    };

    serde_json::to_value(response).map_err(|err| {
        CapabilityError::internal(format!(
            "failed to serialize theme.verify_visual response: {err}"
        ))
    })
}

#[cfg(test)]
mod theme_verify_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::json;
    use unbound_theme::{ThemeKind, ThemeStore};

    use crate::capability::{
        CAPABILITY_THEME_PATCH, CapabilityError, InvocationActor, InvocationContext,
        ThemeCapabilityService,
    };
    use crate::control_plane::jobs::{JobManager, JobState};

    use super::*;

    fn invalid_input_details(err: &CapabilityError) -> &serde_json::Value {
        match err {
            CapabilityError::InvalidInput {
                details: Some(details),
                ..
            } => details,
            other => panic!("expected InvalidInput with details, got {other:?}"),
        }
    }

    struct FakeOffscreenBackend {
        width: u32,
        height: u32,
        capture_calls: AtomicUsize,
        force_instant_log: Mutex<Vec<bool>>,
        force_active_log: Mutex<Vec<bool>>,
    }

    impl FakeOffscreenBackend {
        fn new(width: u32, height: u32) -> Self {
            Self {
                width,
                height,
                capture_calls: AtomicUsize::new(0),
                force_instant_log: Mutex::new(Vec::new()),
                force_active_log: Mutex::new(Vec::new()),
            }
        }
    }

    impl ThemeVerifyVisualBackend for FakeOffscreenBackend {
        fn backdrop_mode(&self) -> ThemeVerifyBackdropMode {
            ThemeVerifyBackdropMode::GoldenMatrix
        }

        fn set_force_instant(&self, enabled: bool) -> Result<(), String> {
            self.force_instant_log.lock().unwrap().push(enabled);
            Ok(())
        }

        fn set_force_active_appearance(&self, enabled: bool) -> Result<(), String> {
            self.force_active_log.lock().unwrap().push(enabled);
            Ok(())
        }

        fn capture_frame(
            &self,
            backdrop: Option<GoldenBackdrop>,
            _scope: ThemeVerifyScope,
        ) -> Result<ThemeVerifyCapturedFrame, String> {
            self.capture_calls.fetch_add(1, Ordering::SeqCst);
            let px = match backdrop {
                Some(GoldenBackdrop::DarkSolid) => [0x12, 0x12, 0x16, 0xFF],
                Some(GoldenBackdrop::LightSolid) => [0xF4, 0xF5, 0xF7, 0xFF],
                Some(GoldenBackdrop::HighNoise) => [0x80, 0x20, 0xE0, 0xFF],
                None => [0x40, 0x40, 0x40, 0xFF],
            };
            let mut rgba8 = Vec::with_capacity((self.width * self.height * 4) as usize);
            for _ in 0..(self.width * self.height) {
                rgba8.extend_from_slice(&px);
            }
            Ok(ThemeVerifyCapturedFrame {
                width: self.width,
                height: self.height,
                rgba8,
            })
        }
    }

    #[test]
    fn theme_verify_visual_blocks_when_l1_has_errors() {
        let store = ThemeStore::safe_default(ThemeKind::Light);
        let theme_service = ThemeCapabilityService::new(store.clone());
        let patch_ctx = InvocationContext::new(InvocationActor::Agent, "req-patch-l1-err");
        let _ = theme_service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &patch_ctx,
                json!({
                    "expected_revision": 0,
                    "overlays": {
                        "surface_style": "Acrylic",
                        "surface_opacity": 0.35
                    },
                    "palette_overrides": {
                        "TEXT_PRIMARY": [0.95, 0.95, 0.95, 1.0]
                    }
                }),
            )
            .expect("apply blocking patch");
        assert!(store.validate_current().unwrap().has_errors());

        let backend = Arc::new(FakeOffscreenBackend::new(64, 64));
        let service = ThemeVerifyVisualService::new(store, backend.clone());
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-l1-block");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, json!({}), cancel, progress)
            })
            .expect("submit job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("wait job");
        assert_eq!(snap.state, JobState::Failed);
        let err = snap.error.expect("l1 error");
        let details = invalid_input_details(&err);
        assert_eq!(details["code"], ERR_CODE_THEME_VERIFY_L1_BLOCKED);
        assert_eq!(backend.capture_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn theme_verify_visual_runs_golden_matrix_and_restores_preview_flags() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let backend = Arc::new(FakeOffscreenBackend::new(128, 64));
        let service = ThemeVerifyVisualService::new(store, backend.clone());
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-golden");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, json!({}), cancel, progress)
            })
            .expect("submit job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("wait job");
        assert_eq!(snap.state, JobState::Succeeded);
        let resp: ThemeVerifyVisualResponse =
            serde_json::from_value(snap.result.expect("result")).expect("parse response");
        assert!(resp.l1_passed);
        assert_eq!(resp.backdrop_mode, ThemeVerifyBackdropMode::GoldenMatrix);
        assert!(resp.force_instant_applied);
        assert!(resp.force_active_appearance_applied);
        assert_eq!(resp.frames.len(), 3);
        assert_eq!(resp.frames[0].backdrop, "dark_solid");
        assert_eq!(resp.frames[1].backdrop, "light_solid");
        assert_eq!(resp.frames[2].backdrop, "high_noise");
        for frame in &resp.frames {
            assert!(frame.png_base64.as_ref().is_some_and(|s| !s.is_empty()));
            assert_eq!(frame.stats.sha256.len(), 64);
            assert!(frame.stats.non_zero_ratio > 0.99);
        }
        assert_ne!(resp.frames[0].stats.sha256, resp.frames[1].stats.sha256);
        assert_eq!(
            *backend.force_instant_log.lock().unwrap(),
            vec![true, false]
        );
        assert_eq!(*backend.force_active_log.lock().unwrap(), vec![true, false]);
    }

    #[test]
    fn theme_verify_visual_headless_returns_structured_unavailable() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let backend = Arc::new(HeadlessUnavailableVerifyBackend::default());
        let service = ThemeVerifyVisualService::new(store, backend);
        let handler = service.async_handler();
        let jm = JobManager::with_defaults();
        let ctx = InvocationContext::new(InvocationActor::Agent, "req-headless");
        let handle = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                handler(&ctx, json!({}), cancel, progress)
            })
            .expect("submit job");
        let snap = jm
            .wait_for_completion(&handle.job_id, Duration::from_secs(5))
            .expect("wait job");
        assert_eq!(snap.state, JobState::Failed);
        let err = snap.error.expect("err");
        let details = invalid_input_details(&err);
        assert_eq!(details["code"], ERR_CODE_THEME_VERIFY_HEADLESS_UNAVAILABLE);
        assert_eq!(details["headless"], true);
    }

    #[test]
    fn theme_verify_visual_live_desktop_and_cross_device_http_policy() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let live_backend = Arc::new(LiveWindowVerifyBackend::new(Arc::new(|_scope| {
            Ok(ThemeVerifyCapturedFrame {
                width: 1024,
                height: 768,
                rgba8: vec![0x77; 1024 * 768 * 4],
            })
        })));
        let service =
            ThemeVerifyVisualService::new(store, live_backend).with_cross_device_http(true);
        let jm = JobManager::with_defaults();

        let h_png_path = service.async_handler();
        let ctx1 = InvocationContext::new(InvocationActor::Agent, "req-xdev-path");
        let job1 = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                h_png_path(
                    &ctx1,
                    json!({ "output_format": "png_path", "output_dir": "/tmp/out" }),
                    cancel,
                    progress,
                )
            })
            .expect("submit job1");
        let snap1 = jm
            .wait_for_completion(&job1.job_id, Duration::from_secs(5))
            .expect("wait job1");
        assert_eq!(snap1.state, JobState::Failed);
        let err1 = snap1.error.expect("err1");
        assert!(
            err1.message()
                .contains(ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE)
        );

        let h_inline = service.async_handler();
        let ctx2 = InvocationContext::new(InvocationActor::Agent, "req-xdev-inline");
        let job2 = jm
            .submit(CAPABILITY_THEME_VERIFY_VISUAL, move |cancel, progress| {
                h_inline(
                    &ctx2,
                    json!({ "max_dim": 1024, "output_format": "inline_png" }),
                    cancel,
                    progress,
                )
            })
            .expect("submit job2");
        let snap2 = jm
            .wait_for_completion(&job2.job_id, Duration::from_secs(5))
            .expect("wait job2");
        assert_eq!(snap2.state, JobState::Succeeded);
        let resp: ThemeVerifyVisualResponse =
            serde_json::from_value(snap2.result.expect("result")).expect("parse response");
        assert_eq!(resp.backdrop_mode, ThemeVerifyBackdropMode::LiveDesktop);
        assert_eq!(resp.effective_max_dim, RENDER_READBACK_INLINE_MAX_DIM);
        assert_eq!(resp.frames.len(), 1);
        assert_eq!(resp.frames[0].backdrop, "live_desktop");
        assert!(resp.frames[0].width <= RENDER_READBACK_INLINE_MAX_DIM);
        assert!(resp.frames[0].height <= RENDER_READBACK_INLINE_MAX_DIM);
    }
}
