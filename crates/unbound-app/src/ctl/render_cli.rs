//! `ctl render <subcmd>` 渲染管线调试子命令集（#1502 / 三端对等协议）。
//!
//! 覆盖 8 个一等公民渲染调试入口：
//! `capture` / `list` / `events` / `inspect` / `pixel` / `readback` / `diff` / `diag`。

use serde_json::{Value, json};

use crate::control_plane::{
    RenderCaptureSummaryResponse, RenderDiffCapturesResponse, RenderInspectEventResponse,
    RenderListCapturesResponse, RenderListEventsResponse, RenderPixelHistoryResponse,
    RenderReadbackTargetResponse, RenderSetDiagnosticModeResponse,
};

use super::{CtlCallError, CtlConnectionOptions, ResolvedEndpoint, http_call};

/// 解析并执行 `ctl render <subcmd> [flags...]`。
pub(super) fn execute_render_subcommand(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    tail: &[String],
) -> Result<(), CtlCallError> {
    let sub = tail.first().map(String::as_str).unwrap_or("");
    let flags = tail.get(1..).unwrap_or(&[]);
    match sub {
        "capture" => run_capture(endpoint, opts, flags),
        "list" | "captures" => run_list(endpoint, opts),
        "events" => run_events(endpoint, opts, flags),
        "inspect" | "event" => run_inspect(endpoint, opts, flags),
        "pixel" | "pixel-history" => run_pixel(endpoint, opts, flags),
        "readback" | "readback-target" => run_readback(endpoint, opts, flags),
        "diff" => run_diff(endpoint, opts, flags),
        "diag" | "diagnostic-mode" => run_diag(endpoint, opts, flags),
        _ => Err(CtlCallError::from(
            "usage: ctl render <capture|list|events|inspect|pixel|readback|diff|diag> [flags...]"
                .to_owned(),
        )),
    }
}

fn attach_window(body: &mut Value, opts: &CtlConnectionOptions) {
    if let Some(ref w) = opts.window {
        body["window"] = json!(w);
    }
}

fn require_flag_value<'a>(flags: &'a [String], idx: usize, name: &str) -> Result<&'a str, String> {
    flags
        .get(idx + 1)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value after `{name}`"))
}

fn run_capture(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_capture_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/capture", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderCaptureSummaryResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render capture response: {e}"))?;
        println!(
            "capture_id={} window={} mode={} gpu={} viewport={}x{} events={} rts={} gpu_ms={:.3} warnings={}",
            resp.capture_id,
            resp.window_id,
            resp.mode,
            resp.gpu_timing_availability,
            resp.viewport_extent[0],
            resp.viewport_extent[1],
            resp.total_events,
            resp.rt_snapshot_count,
            resp.total_gpu_ms.unwrap_or(0.0),
            resp.warnings.join(","),
        );
    }
    Ok(())
}

fn run_list(endpoint: &ResolvedEndpoint, opts: &CtlConnectionOptions) -> Result<(), CtlCallError> {
    let path = match opts.window.as_deref() {
        Some(w) => format!("/render/captures?window={w}"),
        None => "/render/captures".to_owned(),
    };
    let val = http_call(endpoint, "GET", &path, None)?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderListCapturesResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render list captures response: {e}"))?;
        println!(
            "window={} captures={} total_bytes={} max_captures={}",
            resp.window_id,
            resp.captures.len(),
            resp.total_bytes,
            resp.max_captures,
        );
        for item in &resp.captures {
            println!(
                "  #{} mode={} frame={} {}x{} events={} rt_bytes={} pinned={} gpu={}",
                item.capture_id,
                item.mode,
                item.frame_index,
                item.viewport_extent[0],
                item.viewport_extent[1],
                item.event_count,
                item.rt_snapshot_bytes,
                item.pinned,
                item.gpu_timing_availability,
            );
        }
    }
    Ok(())
}

fn run_events(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_events_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/events", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderListEventsResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render events response: {e}"))?;
        println!(
            "capture_id={} total={} offset={} limit={} returned={}",
            resp.capture_id,
            resp.total_events,
            resp.offset,
            resp.limit,
            resp.events.len(),
        );
        for ev in &resp.events {
            println!(
                "  event=#{} kind={} name={} prims={} indirect={} gpu_ms={:.3}",
                ev.event_id,
                ev.kind,
                ev.name,
                ev.primitive_count,
                ev.indirect_draw_count.unwrap_or(0),
                ev.gpu_ms.unwrap_or(0.0),
            );
        }
    }
    Ok(())
}

fn run_inspect(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_inspect_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/event", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderInspectEventResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render inspect response: {e}"))?;
        println!(
            "capture_id={} event=#{} kind={} name={} prims={} indirect={} rts={} warnings={}",
            resp.capture_id,
            resp.event.event_id,
            resp.event.kind,
            resp.event.name,
            resp.event.primitive_count,
            resp.pipeline.indirect_commands.len(),
            resp.resources.len(),
            resp.warnings.join(","),
        );
    }
    Ok(())
}

fn run_pixel(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_pixel_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/pixel-history", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderPixelHistoryResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render pixel history response: {e}"))?;
        println!(
            "capture_id={} host=({},{}) scene=({},{}) total={} returned={} truncated={}",
            resp.capture_id,
            resp.host_pixel[0],
            resp.host_pixel[1],
            resp.scene_pixel[0],
            resp.scene_pixel[1],
            resp.total_entries,
            resp.entries.len(),
            resp.truncated,
        );
    }
    Ok(())
}

fn run_readback(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_readback_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/readback-target", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderReadbackTargetResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render readback response: {e}"))?;
        println!(
            "capture_id={} depth={} format={:?} {}x{} non_zero={:.4} nan_inf={} sha256={} path={}",
            resp.capture_id,
            resp.stats.is_depth,
            resp.format,
            resp.stats.width,
            resp.stats.height,
            resp.stats.non_zero_ratio,
            resp.stats.nan_inf_count,
            resp.stats.sha256,
            resp.png_path.as_deref().unwrap_or("-"),
        );
    }
    Ok(())
}

fn run_diff(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_diff_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/diff", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderDiffCapturesResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render diff response: {e}"))?;
        println!(
            "diff base=#{} target=#{} delta_events={} delta_prims={} delta_indirect={} delta_gpu_ms={:.3}",
            resp.base_capture_id,
            resp.target_capture_id,
            resp.delta_event_count,
            resp.delta_total_primitives,
            resp.delta_indirect_draws.unwrap_or(0),
            resp.delta_total_gpu_ms.unwrap_or(0.0),
        );
    }
    Ok(())
}

fn run_diag(
    endpoint: &ResolvedEndpoint,
    opts: &CtlConnectionOptions,
    flags: &[String],
) -> Result<(), CtlCallError> {
    let mut body = parse_render_diag_args(flags).map_err(CtlCallError::from)?;
    attach_window(&mut body, opts);
    let val = http_call(endpoint, "POST", "/render/diagnostic-mode", Some(&body))?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
    } else {
        let resp: RenderSetDiagnosticModeResponse = serde_json::from_value(val)
            .map_err(|e| format!("invalid render diagnostic mode response: {e}"))?;
        println!(
            "window={} mode={} surface={}",
            resp.window_id, resp.mode, resp.surface
        );
    }
    Ok(())
}

/// 解析 `ctl render capture` 参数为 JSON 请求体。
pub fn parse_render_capture_args(flags: &[String]) -> Result<Value, String> {
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--mode" => {
                let raw = require_flag_value(flags, idx, "--mode")?;
                body["mode"] = json!(raw);
                idx += 2;
            }
            "--include-devtools" => {
                body["includeDevtools"] = json!(true);
                idx += 1;
            }
            "--timeout-ms" => {
                let raw = require_flag_value(flags, idx, "--timeout-ms")?;
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid `--timeout-ms` value `{raw}`"))?;
                body["timeoutMs"] = json!(ms);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render capture` flag `{other}`")),
        }
    }
    Ok(body)
}

/// 解析 `ctl render events` 参数为 JSON 请求体。
pub fn parse_render_events_args(flags: &[String]) -> Result<Value, String> {
    let mut capture_id: Option<u64> = None;
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--capture" | "--capture-id" => {
                let raw = require_flag_value(flags, idx, "--capture")?;
                capture_id = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--capture` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--kind" | "--pass-kind" => {
                let raw = require_flag_value(flags, idx, "--kind")?;
                body["kind"] = json!(raw);
                idx += 2;
            }
            "--parent-id" => {
                let raw = require_flag_value(flags, idx, "--parent-id")?;
                let v = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--parent-id` value `{raw}`"))?;
                body["parentId"] = json!(v);
                idx += 2;
            }
            "--offset" => {
                let raw = require_flag_value(flags, idx, "--offset")?;
                let v = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--offset` value `{raw}`"))?;
                body["offset"] = json!(v);
                idx += 2;
            }
            "--limit" => {
                let raw = require_flag_value(flags, idx, "--limit")?;
                let v = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--limit` value `{raw}`"))?;
                body["limit"] = json!(v);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render events` flag `{other}`")),
        }
    }
    let cid = capture_id.ok_or_else(|| "missing required `--capture <id>`".to_owned())?;
    body["captureId"] = json!(cid);
    Ok(body)
}

/// 解析 `ctl render inspect` 参数为 JSON 请求体。
pub fn parse_render_inspect_args(flags: &[String]) -> Result<Value, String> {
    let mut capture_id: Option<u64> = None;
    let mut event_id: Option<u32> = None;
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--capture" | "--capture-id" => {
                let raw = require_flag_value(flags, idx, "--capture")?;
                capture_id = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--capture` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--event" | "--event-id" => {
                let raw = require_flag_value(flags, idx, "--event")?;
                event_id = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid `--event` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--primitives" | "--include-primitives" => {
                body["includePrimitives"] = json!(true);
                idx += 1;
            }
            "--primitive-offset" => {
                let raw = require_flag_value(flags, idx, "--primitive-offset")?;
                let v = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--primitive-offset` value `{raw}`"))?;
                body["primitiveOffset"] = json!(v);
                idx += 2;
            }
            "--primitive-limit" => {
                let raw = require_flag_value(flags, idx, "--primitive-limit")?;
                let v = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--primitive-limit` value `{raw}`"))?;
                body["primitiveLimit"] = json!(v);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render inspect` flag `{other}`")),
        }
    }
    let cid = capture_id.ok_or_else(|| "missing required `--capture <id>`".to_owned())?;
    let eid = event_id.ok_or_else(|| "missing required `--event <id>`".to_owned())?;
    body["captureId"] = json!(cid);
    body["eventId"] = json!(eid);
    Ok(body)
}

/// 解析 `ctl render pixel` 参数为 JSON 请求体。
pub fn parse_render_pixel_args(flags: &[String]) -> Result<Value, String> {
    let mut capture_id: Option<u64> = None;
    let mut x: Option<u32> = None;
    let mut y: Option<u32> = None;
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--capture" | "--capture-id" => {
                let raw = require_flag_value(flags, idx, "--capture")?;
                capture_id = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--capture` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--x" => {
                let raw = require_flag_value(flags, idx, "--x")?;
                x = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid `--x` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--y" => {
                let raw = require_flag_value(flags, idx, "--y")?;
                y = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid `--y` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--limit" | "--max-entries" => {
                let raw = require_flag_value(flags, idx, "--limit")?;
                let v = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid `--limit` value `{raw}`"))?;
                body["limit"] = json!(v);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render pixel` flag `{other}`")),
        }
    }
    body["captureId"] =
        json!(capture_id.ok_or_else(|| "missing required `--capture <id>`".to_owned())?);
    body["x"] = json!(x.ok_or_else(|| "missing required `--x <px>`".to_owned())?);
    body["y"] = json!(y.ok_or_else(|| "missing required `--y <py>`".to_owned())?);
    Ok(body)
}

/// 解析 `ctl render readback` 参数为 JSON 请求体（禁止客户端自定义落盘路径）。
pub fn parse_render_readback_args(flags: &[String]) -> Result<Value, String> {
    let mut capture_id: Option<u64> = None;
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--capture" | "--capture-id" => {
                let raw = require_flag_value(flags, idx, "--capture")?;
                capture_id = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--capture` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--event" | "--event-id" => {
                let raw = require_flag_value(flags, idx, "--event")?;
                let eid = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--event` value `{raw}`"))?;
                body["eventId"] = json!(eid);
                idx += 2;
            }
            "--target" => {
                let raw = require_flag_value(flags, idx, "--target")?;
                body["target"] = json!(raw);
                idx += 2;
            }
            "--format" => {
                let raw = require_flag_value(flags, idx, "--format")?;
                body["format"] = json!(raw);
                idx += 2;
            }
            "--max-dim" => {
                let raw = require_flag_value(flags, idx, "--max-dim")?;
                let dim = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--max-dim` value `{raw}`"))?;
                body["maxDim"] = json!(dim);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render readback` flag `{other}`")),
        }
    }
    body["captureId"] =
        json!(capture_id.ok_or_else(|| "missing required `--capture <id>`".to_owned())?);
    Ok(body)
}

/// 解析 `ctl render diff` 参数为 JSON 请求体。
pub fn parse_render_diff_args(flags: &[String]) -> Result<Value, String> {
    let mut a: Option<u64> = None;
    let mut b: Option<u64> = None;
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--a" | "--base" => {
                let raw = require_flag_value(flags, idx, "--a")?;
                a = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--a` value `{raw}`"))?,
                );
                idx += 2;
            }
            "--b" | "--target" => {
                let raw = require_flag_value(flags, idx, "--b")?;
                b = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("invalid `--b` value `{raw}`"))?,
                );
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render diff` flag `{other}`")),
        }
    }
    Ok(json!({
        "baseCaptureId": a.ok_or_else(|| "missing required `--a <capture_id>`".to_owned())?,
        "targetCaptureId": b.ok_or_else(|| "missing required `--b <capture_id>`".to_owned())?,
    }))
}

/// 解析 `ctl render diag` 参数为 JSON 请求体。
pub fn parse_render_diag_args(flags: &[String]) -> Result<Value, String> {
    let mut mode: Option<String> = None;
    let mut body = json!({});
    let mut idx = 0;
    while idx < flags.len() {
        match flags[idx].as_str() {
            "--mode" => {
                mode = Some(require_flag_value(flags, idx, "--mode")?.to_owned());
                idx += 2;
            }
            "--pass-index" => {
                let raw = require_flag_value(flags, idx, "--pass-index")?;
                let v = raw
                    .parse::<u32>()
                    .map_err(|_| format!("invalid `--pass-index` value `{raw}`"))?;
                body["passIndex"] = json!(v);
                idx += 2;
            }
            "--surface" => {
                let raw = require_flag_value(flags, idx, "--surface")?;
                body["surface"] = json!(raw);
                idx += 2;
            }
            other => return Err(format!("unknown `ctl render diag` flag `{other}`")),
        }
    }
    body["mode"] = json!(mode.ok_or_else(|| "missing required `--mode <mode>`".to_owned())?);
    Ok(body)
}
