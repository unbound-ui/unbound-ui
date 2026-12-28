use std::collections::HashSet;
use std::sync::Weak;

use serde_json::{Value, json};
use unbound_mcp::{
    JsonRpcError, McpCapabilityTier, McpContent, McpToolSpec, ToolAnnotations, ToolCallResult,
    ToolProvider,
};

use crate::capability::{CapabilityError, CapabilitySpec, InvocationActor};
use crate::gesture::StagedGestureAction;

use super::bridge::BridgeCommand;
use super::protocol::{
    ClipboardRequest, CommandRisk, ConsoleEntryJson, ConsoleQueryRequest, ConsoleQueryResponse,
    ControlStatus, DevToolsNavigateRequest, DndInjectSpec, HoverRequest, KeyRequest, NodeQuerySpec,
    PerfDiffRequest, PerfRecordStartRequest, PerfVramResourcesQuery, ReproBundle, ResizeRequest,
    SemanticActionSpec, TEST_INJECTORS_DISABLED_CODE, WaitConditionSpec, WindowTarget,
};
use super::render_protocol::{
    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, RenderCaptureApiRequest, RenderDiffCapturesRequest,
    RenderErrorPayload, RenderInspectEventRequest, RenderListEventsRequest,
    RenderPixelHistoryRequest, RenderReadbackFormat, RenderReadbackTargetRequest,
    RenderSetDiagnosticModeRequest,
};
use super::server::{
    GatewayState, capability_error_payload, execute_capability_on_window, execute_on_window,
    execute_screenshot, extract_optional_window_target, extract_screenshot_scope,
    extract_window_target, list_commands_with_custom, try_call_gateway_extension,
    try_invoke_gateway_capability, try_invoke_gateway_capability_spec,
};

#[must_use]
pub const fn command_risk_to_mcp_tier(risk: CommandRisk) -> McpCapabilityTier {
    match risk {
        CommandRisk::ReadOnly => McpCapabilityTier::ReadOnly,
        CommandRisk::Mutating => McpCapabilityTier::Write,
        CommandRisk::Destructive => McpCapabilityTier::Admin,
    }
}

#[must_use]
pub fn capability_spec_to_mcp_tool(mcp_name: String, spec: &CapabilitySpec) -> McpToolSpec {
    let input_schema = if spec.input_schema.is_object() {
        spec.input_schema.clone()
    } else {
        json!({ "type": "object", "properties": {} })
    };
    let mut tool = McpToolSpec::new(
        mcp_name,
        format!("[risk: {}] {}", spec.risk.as_str(), spec.description),
        input_schema,
        command_risk_to_mcp_tier(spec.risk),
    )
    .with_annotations(ToolAnnotations {
        read_only_hint: Some(spec.risk == CommandRisk::ReadOnly),
        destructive_hint: Some(spec.risk == CommandRisk::Destructive),
        ..Default::default()
    });
    if let Some(namespace) = spec.namespace() {
        tool = tool.with_namespace(namespace);
    }
    if let Some(ref group) = spec.group {
        tool = tool.with_group(group.clone());
    }
    tool
}

#[derive(Clone)]
pub struct UiControlToolProvider {
    state: Weak<GatewayState>,
}

impl UiControlToolProvider {
    #[must_use]
    pub(crate) fn new(state: Weak<GatewayState>) -> Self {
        Self { state }
    }
}

impl ToolProvider for UiControlToolProvider {
    fn provider_id(&self) -> &str {
        "unbound-app.ui-control"
    }

    fn namespace(&self) -> Option<&str> {
        Some("ui")
    }

    fn group(&self) -> Option<&str> {
        Some("control-plane")
    }

    fn list_tools(&self) -> Vec<McpToolSpec> {
        let mut specs = builtin_ui_control_specs();
        let builtin_names: HashSet<String> = specs.iter().map(|s| s.name.clone()).collect();
        if let Some(state) = self.state.upgrade() {
            for (mcp_name, cap_spec) in state.mcp_capability_entries() {
                if builtin_names.contains(&mcp_name) {
                    continue;
                }
                specs.push(capability_spec_to_mcp_tool(mcp_name, &cap_spec));
            }
        }
        specs
    }

    fn resolve_tool_alias(&self, name: &str) -> Option<String> {
        let state = self.state.upgrade()?;
        state.resolve_mcp_tool_alias(name)
    }

    fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolCallResult, JsonRpcError> {
        let state = self.state.upgrade().ok_or_else(|| {
            JsonRpcError::internal_error("control plane gateway state has been dropped")
        })?;
        call_ui_control_tool(&state, name, arguments)
    }
}

fn ui_spec(name: &str, description: &str, input_schema: Value) -> McpToolSpec {
    McpToolSpec::new(
        name,
        description,
        input_schema,
        McpCapabilityTier::UiControl,
    )
}

fn ui_spec_annotated(
    name: &str,
    description: &str,
    input_schema: Value,
    read_only_hint: bool,
    destructive_hint: bool,
) -> McpToolSpec {
    McpToolSpec::new(
        name,
        description,
        input_schema,
        McpCapabilityTier::UiControl,
    )
    .with_annotations(ToolAnnotations {
        read_only_hint: Some(read_only_hint),
        destructive_hint: Some(destructive_hint),
        ..Default::default()
    })
}

fn builtin_ui_control_specs() -> Vec<McpToolSpec> {
    vec![
        ui_spec(
            "status",
            "Get control plane status and active window list",
            json!({ "type": "object", "properties": {} }),
        ),
        ui_spec(
            "list_windows",
            "List all windows in the running application",
            json!({ "type": "object", "properties": {} }),
        ),
        ui_spec(
            "get_tree",
            "Read the settled semantic accessibility tree for a window",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string", "description": "main, focused, or numeric window id" }
                }
            }),
        ),
        ui_spec(
            "find_nodes",
            "Find semantic nodes matching role, label, or value filters",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "role": { "type": "string" },
                    "name": { "type": "string" },
                    "nameContains": { "type": "string" },
                    "value": { "type": "string" }
                }
            }),
        ),
        ui_spec(
            "perform_action",
            "Execute a semantic action (click, focus, toggle, setText, setValue, expand, scroll) on a node id",
            json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "window": { "type": "string" },
                    "settle": { "type": "boolean" },
                    "action": { "type": "object" }
                }
            }),
        ),
        ui_spec(
            "wait_condition",
            "Wait for a semantic or settle condition",
            json!({
                "type": "object",
                "required": ["condition"],
                "properties": {
                    "window": { "type": "string" },
                    "timeoutMs": { "type": "integer" },
                    "condition": { "type": "object" }
                }
            }),
        ),
        ui_spec(
            "list_commands",
            "List registered CommandRegistry commands and active shortcuts",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
        ),
        ui_spec(
            "run_command",
            "Execute a CommandRegistry command by id",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "window": { "type": "string" },
                    "id": { "type": "string" },
                    "settle": { "type": "boolean" }
                }
            }),
        ),
        ui_spec(
            "call_extension",
            "Call a host-registered app.* extension handler",
            json!({
                "type": "object",
                "required": ["method"],
                "properties": {
                    "window": { "type": "string" },
                    "method": { "type": "string" },
                    "params": {}
                }
            }),
        ),
        ui_spec(
            "screenshot",
            "Capture a PNG frame readback of the target window or Z-ordered virtual desktop composite (preserves transient preview when a gesture is active)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string", "description": "main, focused, or numeric window id" },
                    "desktop": { "type": "boolean", "description": "Capture Z-ordered virtual desktop composite PNG with window bounds metadata" },
                    "scope": { "type": "string", "enum": ["window", "desktop"], "description": "Screenshot scope: single window or virtual desktop composite" }
                }
            }),
        ),
        ui_spec(
            "gesture",
            "Execute a staged stateful gesture step (begin, move, hover, modifier, key, wheel, status, commit, cancel)",
            json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "window": { "type": "string" },
                    "allowRawCoords": { "type": "boolean" },
                    "action": { "type": "object" }
                }
            }),
        ),
        McpToolSpec::new(
            "dnd_inject",
            "Inject virtual platform drag-and-drop events or system interrupts (headless/test mode only)",
            json!({
                "type": "object",
                "required": ["dnd"],
                "properties": {
                    "window": { "type": "string" },
                    "dnd": { "type": "object" }
                }
            }),
            McpCapabilityTier::Admin,
        ),
        McpToolSpec::new(
            "clock_advance",
            "Deterministically advance the virtual test clock by fixed frame steps (headless/test mode only)",
            json!({
                "type": "object",
                "required": ["ms"],
                "properties": {
                    "window": { "type": "string" },
                    "ms": { "type": "integer" }
                }
            }),
            McpCapabilityTier::Admin,
        ),
        ui_spec(
            "drag_status",
            "Read the read-only DragDiagnosticsSnapshot without settling or ending any active gesture",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
        ),
        ui_spec(
            "hover",
            "Move the pointer without pressing any mouse button to inspect hover state and cursor changes",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string", "description": "main, focused, or numeric window id" },
                    "node": { "type": "integer", "description": "Semantic node id to hover at center" },
                    "target": { "type": "object", "description": "SemanticAnchorTarget (node, outsideWindow, or rawWindowPoint)" },
                    "allowRawCoords": { "type": "boolean" },
                    "holdMs": { "type": "integer" },
                    "settle": { "type": "boolean" }
                }
            }),
        ),
        ui_spec(
            "cursor",
            "Read the current logical cursor kind, pointer coordinates, and hovered node without settling",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
        ),
        ui_spec(
            "clipboard",
            "Read, write, or clear the runtime clipboard (uses in-memory clipboard in headless/test mode)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "op": { "type": "string", "enum": ["read", "get", "write", "set", "clear"] },
                    "text": { "type": "string" }
                }
            }),
        ),
        ui_spec(
            "resize",
            "Dynamically resize the logical viewport and optional DPI scale factor",
            json!({
                "type": "object",
                "required": ["width", "height"],
                "properties": {
                    "window": { "type": "string" },
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "scaleFactor": { "type": "number" },
                    "settle": { "type": "boolean" }
                }
            }),
        ),
        ui_spec(
            "key",
            "Inject a standalone keyboard key press and release (e.g. PageDown, Escape, Tab, Enter, a, F5) with optional modifiers without starting a gesture session",
            json!({
                "type": "object",
                "required": ["key"],
                "properties": {
                    "window": { "type": "string" },
                    "key": { "type": "string", "description": "Key name such as PageDown, Escape, Tab, Enter, Space, ArrowDown, F5, or single character" },
                    "modifiers": {
                        "type": "object",
                        "properties": {
                            "shift": { "type": "boolean" },
                            "ctrl": { "type": "boolean" },
                            "alt": { "type": "boolean" },
                            "meta": { "type": "boolean" }
                        }
                    },
                    "settle": { "type": "boolean" }
                }
            }),
        ),
        ui_spec(
            "inspect",
            "Run the 7 pure headless layout geometry rules on the current frame and return InspectJson with diagnostics and active semantic nodes",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
        ),
        ui_spec_annotated(
            "perf_snapshot",
            "Read a read-only performance telemetry snapshot (FPS, work time, GPU timing, RAM/VRAM availability) without triggering settle or redraw",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "perf_memory",
            "Read cross-platform RAM ledger, GPU VRAM ledger, and on-demand TLSF pool topology bucket projection without triggering settle or redraw",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "includeTlsfBuckets": { "type": "integer", "minimum": 0, "maximum": 1024 }
                }
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "perf_vram_resources",
            "Read-only L1/L2 GPU VRAM resource inventory, 12-category breakdown, staging breakdown, and hardware budget availability without triggering settle or redraw",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "category": { "type": "string" },
                    "includeSubItems": { "type": "boolean" },
                    "resourceId": { "type": "integer", "minimum": 0 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 0, "maximum": 1000 }
                }
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "perf_record_start",
            "Start a non-blocking two-stage performance recording session and activate the ControlPlane telemetry consumer",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "label": { "type": "string" }
                }
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "perf_record_stop",
            "Stop the active performance recording session and return the structured PerformanceRecordingSummary",
            json!({
                "type": "object",
                "properties": { "window": { "type": "string" } }
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "perf_diff",
            "Save a named performance baseline or compute a deterministic PerformanceDiffReport against a saved baseline",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "baselineName": { "type": "string" },
                    "saveCurrentAs": { "type": "string" },
                    "action": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": ["saveBaseline", "compareBaseline"] },
                            "name": { "type": "string" }
                        },
                        "required": ["kind", "name"]
                    }
                }
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "devtools_navigate",
            "Control DevTools open state, top-level panel (including Frame), performance sub-view, and optional node, primitive, or Frame capture/event/pixel linking",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "open": { "type": "boolean" },
                    "panel": { "type": "string", "enum": ["elements", "console", "performance", "frame", "vram"] },
                    "perfView": { "type": "string", "enum": ["timeline", "memoryVram"] },
                    "highlightNodeKey": { "type": "integer" },
                    "highlightPrimitive": { "type": "integer" },
                    "captureId": { "type": "integer", "minimum": 1 },
                    "eventId": { "type": "integer", "minimum": 0 },
                    "pixel": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0 },
                        "minItems": 2,
                        "maxItems": 2
                    }
                }
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "render_capture",
            "Trigger a single-frame GPU render pipeline capture and return a compact summary (<= 8 KiB) with captureId, pass overview, and warnings without inlining event details or Base64 pixels",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "mode": { "type": "string", "enum": ["inspect", "timing_only"] },
                    "includeDevtools": { "type": "boolean" },
                    "timeoutMs": { "type": "integer", "minimum": 1, "maximum": 5000 }
                }
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "render_list_captures",
            "List active render captures stored in the target window's RenderCaptureStore with size, age, pin status, and GPU availability",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" }
                }
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "render_list_events",
            "List Pass/Event summaries for a render capture with optional passKind/label filters and pagination (limit capped at 200)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "captureId": { "type": "integer", "minimum": 1 },
                    "kind": { "type": "string" },
                    "parentId": { "type": "integer", "minimum": 0 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                },
                "required": ["captureId"]
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "render_inspect_event",
            "Inspect a single Pass/Event in a render capture including pipeline state, descriptor bindings, external resources, warnings, and optional paginated primitives (limit capped at 50)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "captureId": { "type": "integer", "minimum": 1 },
                    "eventId": { "type": "integer", "minimum": 0 },
                    "includePrimitives": { "type": "boolean" },
                    "primitiveOffset": { "type": "integer", "minimum": 0 },
                    "primitiveLimit": { "type": "integer", "minimum": 1, "maximum": 50 }
                },
                "required": ["captureId", "eventId"]
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "render_pixel_history",
            "Query pixel history at host-content physical coordinates (x, y) deducting docked DevTools offset (maxEntries capped at 128)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "captureId": { "type": "integer", "minimum": 1 },
                    "x": { "type": "integer", "minimum": 0 },
                    "y": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 128 }
                },
                "required": ["captureId", "x", "y"]
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "render_readback_target",
            "Read back statistical metrics (min/max/mean/nonZeroRatio/nanInfCount/sha256) of a captured render target; defaults to server-generated private png_path (disabled in CrossDeviceHttp) or bounded inline_png (maxDim <= 512)",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "captureId": { "type": "integer", "minimum": 1 },
                    "eventId": { "type": "integer", "minimum": 0 },
                    "target": { "type": "string", "enum": ["color", "depth"] },
                    "format": { "type": "string", "enum": ["png_path", "stats_only", "inline_png"] },
                    "maxDim": { "type": "integer", "minimum": 1, "maximum": 512 }
                },
                "required": ["captureId"]
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "render_diff_captures",
            "Diff two render captures from the same window across pass structure, GPU/CPU timing, primitive counts, and Indirect draw counts",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "baseCaptureId": { "type": "integer", "minimum": 1 },
                    "targetCaptureId": { "type": "integer", "minimum": 1 }
                },
                "required": ["baseCaptureId", "targetCaptureId"]
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "render_set_diagnostic_mode",
            "Switch render diagnostic visualization mode (normal, overdraw, clip_bounds, wireframe, opaque_core, pass_isolation) on the live viewport or frozen canvas",
            json!({
                "type": "object",
                "properties": {
                    "window": { "type": "string" },
                    "mode": { "type": "string", "enum": ["normal", "overdraw", "wireframe", "clip_bounds", "opaque_core", "pass_isolation"] },
                    "passIndex": { "type": "integer", "minimum": 0 },
                    "surface": { "type": "string", "enum": ["live_viewport", "frozen_canvas"] }
                },
                "required": ["mode"]
            }),
            false,
            false,
        ),
        ui_spec_annotated(
            "console_read",
            "Read captured console logs (stdout, stderr, log, tracing) non-blockingly without disturbing idle rendering",
            json!({
                "type": "object",
                "properties": {
                    "sinceSeq": { "type": "integer" },
                    "limit": { "type": "integer" },
                    "minLevel": { "type": "string", "enum": ["trace", "debug", "info", "warn", "error"] },
                    "source": { "type": "string", "enum": ["stdout", "stderr", "log", "tracing"] },
                    "search": { "type": "string" },
                    "includeAnsi": { "type": "boolean" }
                }
            }),
            true,
            false,
        ),
        ui_spec_annotated(
            "console_clear",
            "Clear the in-memory captured console log ring buffer",
            json!({ "type": "object", "properties": {} }),
            false,
            false,
        ),
        ui_spec(
            "export_repro",
            "Export recorded control plane actions as a minimal reproduction bundle",
            json!({ "type": "object", "properties": {} }),
        ),
    ]
}

fn call_ui_control_tool(
    state: &GatewayState,
    name: &str,
    args: Value,
) -> Result<ToolCallResult, JsonRpcError> {
    let target = extract_window_target(&args, None).map_err(JsonRpcError::invalid_params)?;
    match name {
        "status" => {
            let status = ControlStatus {
                pid: std::process::id(),
                app_name: state.app_name.clone(),
                addr: state.addr.map(|a| a.to_string()).unwrap_or_default(),
                ipc_endpoint: state.ipc_endpoint.clone(),
                headless: state.headless,
                offscreen: state.offscreen,
                no_auth: state.token.is_none(),
                windows: state.windows_snapshot(),
                uptime_ms: state.started_at.elapsed().as_millis() as u64,
            };
            let val = serde_json::to_value(status).unwrap_or(Value::Null);
            Ok(ToolCallResult::json(&val))
        }
        "list_windows" => {
            let val = serde_json::to_value(state.windows_snapshot()).unwrap_or(Value::Null);
            Ok(ToolCallResult::json(&val))
        }
        "get_tree" => mcp_window_call(state, &target, BridgeCommand::QueryTree),
        "find_nodes" => {
            let query: NodeQuerySpec = serde_json::from_value(args)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid query: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::FindNodes { query })
        }
        "perform_action" => {
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            let action_val = args.get("action").cloned().unwrap_or(args);
            let action: SemanticActionSpec = serde_json::from_value(action_val)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid action: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerformAction {
                    action,
                    settle,
                    include_tree: true,
                },
            )
        }
        "wait_condition" => {
            let timeout_ms = args
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(5000);
            let cond_val = args.get("condition").cloned().unwrap_or(args);
            let condition: WaitConditionSpec = serde_json::from_value(cond_val)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid condition: {e}")))?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::WaitCondition {
                    condition,
                    timeout_ms,
                },
            )
        }
        "list_commands" => Ok(ToolCallResult::from_json_result(list_commands_with_custom(
            state, &target,
        ))),
        "run_command" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| JsonRpcError::invalid_params("missing `id`"))?;
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
            let expected_revision = extract_expected_revision(&args, &params)?;
            if let Some(outcome) = try_invoke_gateway_capability(
                state,
                &id,
                InvocationActor::Agent,
                expected_revision,
                &params,
            ) {
                return Ok(mcp_capability_result(outcome));
            }
            if let Some(spec) = state.resolve_capability(&id) {
                let ctx = state.next_invocation_context(InvocationActor::Agent, expected_revision);
                let outcome = execute_capability_on_window(
                    state, &target, spec.name, params, settle, ctx, true,
                );
                return Ok(mcp_capability_result(outcome));
            }
            mcp_window_call(state, &target, BridgeCommand::RunCommand { id, settle })
        }
        "call_extension" => {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| JsonRpcError::invalid_params("missing `method`"))?;
            let params = args.get("params").cloned().unwrap_or(Value::Null);
            let settle = args.get("settle").and_then(Value::as_bool).unwrap_or(true);
            let expected_revision = extract_expected_revision(&args, &params)?;
            if let Some(outcome) = try_invoke_gateway_capability(
                state,
                &method,
                InvocationActor::Agent,
                expected_revision,
                &params,
            ) {
                return Ok(mcp_capability_result(outcome));
            }
            if let Some(outcome) = try_call_gateway_extension(state, &method, &params) {
                return Ok(ToolCallResult::from_json_result(outcome));
            }
            let resolved_spec = state.resolve_capability(&method);
            let canonical_method = resolved_spec
                .as_ref()
                .map_or(method, |spec| spec.name.clone());
            let allow_any_namespace = resolved_spec.is_some();
            let ctx = state.next_invocation_context(InvocationActor::Agent, expected_revision);
            let outcome = execute_capability_on_window(
                state,
                &target,
                canonical_method,
                params,
                settle,
                ctx,
                allow_any_namespace,
            );
            Ok(mcp_capability_result(outcome))
        }
        "screenshot" => {
            let scope =
                extract_screenshot_scope(&args, "").map_err(JsonRpcError::invalid_params)?;
            let shot = execute_screenshot(state, &target, scope)
                .map_err(|e| JsonRpcError::new(-32000, e))?;
            let mut content = vec![McpContent::Image {
                data: shot.base64,
                mime_type: "image/png".to_owned(),
            }];
            if let Some(ref meta) = shot.desktop_metadata {
                let text = serde_json::to_string_pretty(meta).unwrap_or_default();
                content.push(McpContent::Text { text });
            }
            Ok(ToolCallResult {
                content,
                is_error: None,
            })
        }
        "gesture" => {
            let allow_raw_coords = args
                .get("allowRawCoords")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let action_val = args.get("action").cloned().unwrap_or(args);
            let action: StagedGestureAction = serde_json::from_value(action_val).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid gesture action: {e}"))
            })?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::Gesture {
                    action,
                    allow_raw_coords,
                },
            )
        }
        "dnd_inject" => {
            if !state.test_injectors_enabled() {
                return Err(JsonRpcError::new(
                    -32003,
                    format!(
                        "{TEST_INJECTORS_DISABLED_CODE}: dnd_inject is disabled in release GUI mode"
                    ),
                ));
            }
            let dnd_val = args.get("dnd").cloned().unwrap_or(args);
            let spec: DndInjectSpec = serde_json::from_value(dnd_val)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid dnd payload: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::DndInject { spec })
        }
        "clock_advance" => {
            if !state.test_injectors_enabled() {
                return Err(JsonRpcError::new(
                    -32003,
                    format!(
                        "{TEST_INJECTORS_DISABLED_CODE}: clock_advance is disabled in release GUI mode"
                    ),
                ));
            }
            let ms = args
                .get("ms")
                .and_then(Value::as_u64)
                .ok_or_else(|| JsonRpcError::invalid_params("missing integer `ms`"))?;
            mcp_window_call(state, &target, BridgeCommand::ClockAdvance { ms })
        }
        "drag_status" => mcp_window_call(state, &target, BridgeCommand::DragStatus),
        "hover" => {
            let request: HoverRequest = serde_json::from_value(args)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid hover request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Hover { request })
        }
        "cursor" => mcp_window_call(state, &target, BridgeCommand::Cursor),
        "clipboard" => {
            let request = parse_clipboard_request(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid clipboard request: {e}"))
            })?;
            mcp_window_call(state, &target, BridgeCommand::Clipboard { request })
        }
        "resize" => {
            let request: ResizeRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid resize request: {e}"))
            })?;
            mcp_window_call(state, &target, BridgeCommand::Resize { request })
        }
        "key" => {
            let request: KeyRequest = serde_json::from_value(args)
                .map_err(|e| JsonRpcError::invalid_params(format!("invalid key request: {e}")))?;
            mcp_window_call(state, &target, BridgeCommand::Key { request })
        }
        "inspect" => mcp_window_call(state, &target, BridgeCommand::Inspect),
        "perf_snapshot" => mcp_window_call(state, &target, BridgeCommand::PerfSnapshot),
        "perf_memory" => {
            let include_tlsf_buckets = match args
                .get("includeTlsfBuckets")
                .or_else(|| args.get("buckets"))
            {
                None | Some(Value::Null) => None,
                Some(raw) => Some(
                    raw.as_u64()
                        .and_then(|v| usize::try_from(v).ok())
                        .ok_or_else(|| {
                            JsonRpcError::invalid_params(
                                "invalid `includeTlsfBuckets`: expected non-negative integer",
                            )
                        })?,
                ),
            };
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerfMemory {
                    include_tlsf_buckets,
                },
            )
        }
        "perf_vram_resources" => {
            let query: PerfVramResourcesQuery = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid perf vram resources query: {e}"))
            })?;
            mcp_window_call(state, &target, BridgeCommand::PerfVramResources(query))
        }
        "perf_record_start" => {
            let request: PerfRecordStartRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid perf record start request: {e}"))
            })?;
            mcp_window_call(
                state,
                &target,
                BridgeCommand::PerfRecordStart {
                    label: request.label,
                },
            )
        }
        "perf_record_stop" => mcp_window_call(state, &target, BridgeCommand::PerfRecordStop),
        "perf_diff" => {
            let request: PerfDiffRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid perf diff request: {e}"))
            })?;
            mcp_window_call(state, &target, BridgeCommand::PerfDiff(request))
        }
        "console_read" => {
            let request: ConsoleQueryRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid console read request: {e}"))
            })?;
            let min_level = request
                .min_level
                .as_deref()
                .and_then(crate::console_capture::ConsoleLevel::from_str_loose);
            let source = request
                .source
                .as_deref()
                .and_then(crate::console_capture::ConsoleSource::from_str_loose);
            let (raw_entries, stats) = crate::console_capture::ConsoleLogStore::global()
                .query_entries(
                    request.since_seq,
                    request.limit,
                    min_level,
                    source,
                    request.search.as_deref(),
                );
            let entries = raw_entries
                .into_iter()
                .map(|e| ConsoleEntryJson {
                    seq: e.seq,
                    timestamp_ms: e.timestamp_ms,
                    source: e.source.as_str().to_owned(),
                    level: e.level.as_str().to_owned(),
                    target: e.target.clone(),
                    text: if request.include_ansi {
                        e.raw_text.clone()
                    } else {
                        e.plain_text.clone()
                    },
                })
                .collect();
            let resp = ConsoleQueryResponse { entries, stats };
            let val = serde_json::to_value(resp).unwrap_or(Value::Null);
            Ok(ToolCallResult::json(&val))
        }
        "console_clear" => {
            crate::console_capture::ConsoleLogStore::global().clear();
            Ok(ToolCallResult::json(&json!({ "cleared": true })))
        }
        "devtools_navigate" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: DevToolsNavigateRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid devtools navigate request: {e}"))
            })?;
            let entry = if let Some(cid) = request.capture_id {
                match state.resolve_capture_window(explicit_window.as_ref(), cid) {
                    Ok(e) => e,
                    Err(err) => return Ok(mcp_render_error(&err)),
                }
            } else {
                let win_target = explicit_window.unwrap_or(WindowTarget::Main);
                match state.resolve_render_window(&win_target) {
                    Ok(e) => e,
                    Err(err) => return Ok(ToolCallResult::error(err)),
                }
            };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::DevToolsNavigate(request),
            )))
        }
        "render_capture" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderCaptureApiRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid render capture request: {e}"))
            })?;
            let win_target = explicit_window.unwrap_or(WindowTarget::Focused);
            let entry = match state.resolve_render_window(&win_target) {
                Ok(e) => e,
                Err(err) => return Ok(ToolCallResult::error(err)),
            };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderCapture {
                    request,
                    test_injectors_enabled: state.test_injectors_enabled(),
                    offscreen: state.offscreen,
                },
            )))
        }
        "render_list_captures" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let win_target = explicit_window.unwrap_or(WindowTarget::Focused);
            let entry = match state.resolve_render_window(&win_target) {
                Ok(e) => e,
                Err(err) => return Ok(ToolCallResult::error(err)),
            };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderListCaptures,
            )))
        }
        "render_list_events" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderListEventsRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid render list events request: {e}"))
            })?;
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => return Ok(mcp_render_error(&err)),
                };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderListEvents(request),
            )))
        }
        "render_inspect_event" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderInspectEventRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid render inspect event request: {e}"))
            })?;
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => return Ok(mcp_render_error(&err)),
                };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderInspectEvent(request),
            )))
        }
        "render_pixel_history" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderPixelHistoryRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid render pixel history request: {e}"))
            })?;
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => return Ok(mcp_render_error(&err)),
                };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderPixelHistory(request),
            )))
        }
        "render_readback_target" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderReadbackTargetRequest =
                serde_json::from_value(args).map_err(|e| {
                    JsonRpcError::invalid_params(format!(
                        "invalid render readback target request: {e}"
                    ))
                })?;
            if state.is_cross_device_http() && request.format == RenderReadbackFormat::PngPath {
                return Ok(mcp_render_error(&RenderErrorPayload::new(
                    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE,
                    "render_readback_target format `png_path` is disabled in CrossDeviceHttp mode; use `stats_only` or `inline_png`",
                )));
            }
            let entry =
                match state.resolve_capture_window(explicit_window.as_ref(), request.capture_id) {
                    Ok(e) => e,
                    Err(err) => return Ok(mcp_render_error(&err)),
                };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderReadbackTarget(request),
            )))
        }
        "render_diff_captures" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderDiffCapturesRequest = serde_json::from_value(args).map_err(|e| {
                JsonRpcError::invalid_params(format!("invalid render diff captures request: {e}"))
            })?;
            let entry = match state.resolve_diff_window(
                explicit_window.as_ref(),
                request.base_capture_id,
                request.target_capture_id,
            ) {
                Ok(e) => e,
                Err(err) => return Ok(mcp_render_error(&err)),
            };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderDiffCaptures(request),
            )))
        }
        "render_set_diagnostic_mode" => {
            let explicit_window = extract_optional_window_target(&args, None)
                .map_err(JsonRpcError::invalid_params)?;
            let request: RenderSetDiagnosticModeRequest =
                serde_json::from_value(args).map_err(|e| {
                    JsonRpcError::invalid_params(format!(
                        "invalid render diagnostic mode request: {e}"
                    ))
                })?;
            let win_target = explicit_window.unwrap_or(WindowTarget::Focused);
            let entry = match state.resolve_render_window(&win_target) {
                Ok(e) => e,
                Err(err) => return Ok(ToolCallResult::error(err)),
            };
            Ok(mcp_render_result(state.execute_render_command(
                &entry,
                BridgeCommand::RenderSetDiagnosticMode(request),
            )))
        }
        "export_repro" => {
            let steps = state
                .repro_steps
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let bundle = ReproBundle {
                app_name: state.app_name.clone(),
                steps,
            };
            let val = serde_json::to_value(bundle).unwrap_or(Value::Null);
            Ok(ToolCallResult::json(&val))
        }
        other => {
            if let Some(spec) = state.resolve_capability_for_mcp(other) {
                let has_settle_prop = schema_declares_property(&spec.input_schema, "settle");
                let has_window_prop = schema_declares_property(&spec.input_schema, "window");
                let has_params_prop = schema_declares_property(&spec.input_schema, "params");
                let has_expected_rev_prop =
                    schema_declares_property(&spec.input_schema, "expectedRevision")
                        || schema_declares_property(&spec.input_schema, "expected_revision");
                let settle = if has_settle_prop {
                    true
                } else {
                    args.get("settle").and_then(Value::as_bool).unwrap_or(true)
                };
                let is_envelope_only = args.as_object().is_some_and(|map| {
                    map.contains_key("params")
                        && map.keys().all(|k| {
                            k == "params"
                                || k == "window"
                                || k == "settle"
                                || k == "expectedRevision"
                                || k == "expected_revision"
                        })
                });
                let envelope_params = if !has_params_prop && is_envelope_only {
                    args.get("params").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                };
                let expected_revision = extract_expected_revision(&args, &envelope_params)?;
                let params = if !has_params_prop && is_envelope_only {
                    envelope_params
                } else {
                    let mut obj = args;
                    if let Some(map) = obj.as_object_mut() {
                        if !has_window_prop {
                            map.remove("window");
                        }
                        if !has_settle_prop {
                            map.remove("settle");
                        }
                        if !has_expected_rev_prop {
                            map.remove("expectedRevision");
                            map.remove("expected_revision");
                        }
                    }
                    obj
                };
                let ctx = state.next_invocation_context(InvocationActor::Agent, expected_revision);
                if let Some(outcome) =
                    try_invoke_gateway_capability_spec(state, &spec, &ctx, &params)
                {
                    return Ok(mcp_capability_result(outcome));
                }
                let outcome = execute_capability_on_window(
                    state, &target, spec.name, params, settle, ctx, true,
                );
                Ok(mcp_capability_result(outcome))
            } else {
                Err(JsonRpcError::method_not_found(format!(
                    "unknown tool `{other}`"
                )))
            }
        }
    }
}

fn extract_expected_revision(args: &Value, params: &Value) -> Result<Option<u64>, JsonRpcError> {
    let raw = args
        .get("expectedRevision")
        .or_else(|| args.get("expected_revision"))
        .filter(|v| !v.is_null())
        .or_else(|| {
            params
                .get("expectedRevision")
                .or_else(|| params.get("expected_revision"))
                .filter(|v| !v.is_null())
        });
    match raw {
        None => Ok(None),
        Some(val) => val.as_u64().map(Some).ok_or_else(|| {
            JsonRpcError::invalid_params(
                "invalid `expectedRevision`: expected non-negative integer",
            )
        }),
    }
}

fn schema_declares_property(schema: &Value, key: &str) -> bool {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .is_some_and(|props| props.contains_key(key))
}

fn mcp_window_call(
    state: &GatewayState,
    target: &WindowTarget,
    command: BridgeCommand,
) -> Result<ToolCallResult, JsonRpcError> {
    Ok(ToolCallResult::from_json_result(execute_on_window(
        state, target, command,
    )))
}

pub(crate) fn parse_clipboard_request(body: Value) -> Result<ClipboardRequest, String> {
    if body.get("op").is_none() {
        if let Some(text) = body.get("text").and_then(Value::as_str) {
            return Ok(ClipboardRequest::Write {
                text: text.to_owned(),
            });
        }
        return Ok(ClipboardRequest::Read);
    }
    serde_json::from_value(body).map_err(|e| e.to_string())
}

fn mcp_render_error(err: &RenderErrorPayload) -> ToolCallResult {
    let text = serde_json::to_string_pretty(err)
        .unwrap_or_else(|_| format!("{}: {}", err.code, err.error));
    ToolCallResult::error(text)
}

fn mcp_render_result(result: Result<Value, Box<RenderErrorPayload>>) -> ToolCallResult {
    match result {
        Ok(val) => ToolCallResult::json(&val),
        Err(err) => mcp_render_error(&err),
    }
}

fn mcp_capability_error(err: &CapabilityError) -> ToolCallResult {
    let payload = capability_error_payload(err);
    let text = serde_json::to_string_pretty(&payload)
        .unwrap_or_else(|_| format!("{}: {}", err.code(), err.message()));
    ToolCallResult::error(text)
}

fn mcp_capability_result(result: Result<Value, CapabilityError>) -> ToolCallResult {
    match result {
        Ok(val) => ToolCallResult::json(&val),
        Err(err) => mcp_capability_error(&err),
    }
}
