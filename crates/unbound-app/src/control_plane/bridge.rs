use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use unbound_a11y::{A11yNode, Semantics};
use unbound_input::{CommandId, CursorKind, TriggerPhase};
use unbound_math::Vec2;
use unbound_platform::{
    PlatformDragInterrupt, PlatformDragPayload, PlatformDragProbe, ProcessElevationLevel,
    ProcessIntegrityLevel, VirtualPlatformDnD,
};

use crate::clock::{ClockMode, TestClock};
use crate::gesture::{
    DragDiagnosticsSnapshot, DragModifiersSnapshot, SemanticAnchor, SemanticAnchorTarget,
    StagedGestureAction,
};
use crate::gesture_session::{GestureSessionManager, GestureStepOutcome, GestureTermination};
use crate::performance::TelemetryConsumer;
use crate::{AppEvent, AppKey, AppRuntime, Application, DirtyFlags, Modifiers};

use unbound_devtools::{DevToolsStrings, format_vram_resource_display_name, vram_category_label};
use unbound_gpu::VramBudgetAvailability;
use unbound_gpu::vram_inventory::{VramCategory, VramResourceKind, VramUnsampleableReason};
use unbound_widgets::MetricAvailability;

use super::protocol::{
    ActionOutcome, ClipboardOutcome, ClipboardRequest, ClockAdvanceOutcome, CommandInfo,
    CursorSnapshot, DevToolsNavigateRequest, DevToolsNavigateResponse, DevToolsPanelTarget,
    DndInjectOutcome, DndInjectSpec, DndIntegrityLevelSpec, DndInterruptSpec, DndPayloadSpec,
    GestureOutcome, HoverOutcome, HoverRequest, InspectJson, KeyOutcome, KeyRequest, NodeQuerySpec,
    NodeSnapshot, PerfDiffAction, PerfDiffRequest, PerfDiffResponse, PerfMemoryResponse,
    PerfRecordStartResponse, PerfRecordStopResponse, PerfSnapshotResponse, PerfTlsfSummary,
    PerfVramBudgetDto, PerfVramCategorySummaryDto, PerfVramResourceDto, PerfVramResourcesQuery,
    PerfVramResourcesResponse, PerfVramStagingBreakdownDto, PerfVramSubItemDto,
    PerformanceSubViewTarget, ReproStep, ResizeOutcome, ResizeRequest, ScreenshotResult,
    SemanticActionSpec, TreeSnapshot, WaitConditionSpec, encode_base64,
};

use super::render_handlers::{
    execute_render_capture, execute_render_capture_summary, execute_render_diff_captures,
    execute_render_has_capture, execute_render_inspect_event, execute_render_list_captures,
    execute_render_list_events, execute_render_pixel_history, execute_render_readback_target,
    execute_render_set_diagnostic_mode,
};
use super::render_protocol::{
    RenderCaptureApiRequest, RenderCaptureSummaryResponse, RenderDiffCapturesRequest,
    RenderDiffCapturesResponse, RenderErrorPayload, RenderInspectEventRequest,
    RenderInspectEventResponse, RenderListCapturesResponse, RenderListEventsRequest,
    RenderListEventsResponse, RenderPixelHistoryRequest, RenderPixelHistoryResponse,
    RenderReadbackTargetRequest, RenderReadbackTargetResponse, RenderSetDiagnosticModeRequest,
    RenderSetDiagnosticModeResponse,
};

pub const DEFAULT_BRIDGE_TIMEOUT: Duration = Duration::from_secs(10);

const MAX_SETTLE_FRAMES: u32 = 8;

pub(crate) enum BridgeCommand {
    QueryTree,
    FindNodes {
        query: NodeQuerySpec,
    },
    PerformAction {
        action: SemanticActionSpec,
        settle: bool,
        include_tree: bool,
    },
    WaitCondition {
        condition: WaitConditionSpec,
        timeout_ms: u64,
    },
    ListCommands,
    RunCommand {
        id: String,
        settle: bool,
    },
    CallExtension {
        method: String,
        params: serde_json::Value,
        settle: bool,
        invocation: crate::capability::InvocationContext,
        allow_any_namespace: bool,
    },
    Screenshot,
    Gesture {
        action: StagedGestureAction,
        allow_raw_coords: bool,
    },
    GestureStatus,
    DragStatus,
    DndInject {
        spec: DndInjectSpec,
    },
    ClockAdvance {
        ms: u64,
    },
    Hover {
        request: HoverRequest,
    },
    Cursor,
    Clipboard {
        request: ClipboardRequest,
    },
    Resize {
        request: ResizeRequest,
    },
    Key {
        request: KeyRequest,
    },
    Inspect,
    PerfSnapshot,
    PerfMemory {
        include_tlsf_buckets: Option<usize>,
    },
    PerfVramResources(PerfVramResourcesQuery),
    PerfRecordStart {
        label: Option<String>,
    },
    PerfRecordStop,
    PerfDiff(PerfDiffRequest),
    DevToolsNavigate(DevToolsNavigateRequest),
    RenderCapture {
        request: RenderCaptureApiRequest,
        test_injectors_enabled: bool,
        offscreen: bool,
    },
    RenderCaptureSummary {
        capture_id: u64,
    },
    RenderHasCapture {
        capture_id: u64,
    },
    RenderListCaptures,
    RenderListEvents(RenderListEventsRequest),
    RenderInspectEvent(RenderInspectEventRequest),
    RenderPixelHistory(RenderPixelHistoryRequest),
    RenderReadbackTarget(RenderReadbackTargetRequest),
    RenderDiffCaptures(RenderDiffCapturesRequest),
    RenderSetDiagnosticMode(RenderSetDiagnosticModeRequest),
}

pub(crate) enum BridgeResponse {
    Tree(TreeSnapshot),
    Nodes(Vec<NodeSnapshot>),
    Action(ActionOutcome),
    Waited {
        elapsed_ms: u64,
    },
    Commands(Vec<CommandInfo>),
    CommandRan {
        settled_frames: u32,
    },
    Extension {
        result: serde_json::Value,
        settled_frames: u32,
    },
    Screenshot(ScreenshotResult),
    Gesture(GestureOutcome),
    DragStatus(DragDiagnosticsSnapshot),
    DndInject(DndInjectOutcome),
    ClockAdvance(ClockAdvanceOutcome),
    Hover(HoverOutcome),
    Cursor(CursorSnapshot),
    Clipboard(ClipboardOutcome),
    Resize(ResizeOutcome),
    Key(KeyOutcome),
    Inspect(InspectJson),
    PerfSnapshot(PerfSnapshotResponse),
    PerfMemory(Box<PerfMemoryResponse>),
    PerfVramResources(Box<PerfVramResourcesResponse>),
    PerfRecordStart(PerfRecordStartResponse),
    PerfRecordStop(Box<PerfRecordStopResponse>),
    PerfDiff(Box<PerfDiffResponse>),
    DevToolsNavigate(DevToolsNavigateResponse),
    RenderCapturePending {
        rx: Receiver<Result<u64, crate::render_capture_store::RenderCaptureError>>,
        window_id: u64,
        timeout_ms: u64,
    },
    RenderCaptureSummary(Box<RenderCaptureSummaryResponse>),
    RenderHasCapture(bool),
    RenderListCaptures(Box<RenderListCapturesResponse>),
    RenderListEvents(Box<RenderListEventsResponse>),
    RenderInspectEvent(Box<RenderInspectEventResponse>),
    RenderPixelHistory(Box<RenderPixelHistoryResponse>),
    RenderReadbackTarget(Box<RenderReadbackTargetResponse>),
    RenderDiffCaptures(Box<RenderDiffCapturesResponse>),
    RenderSetDiagnosticMode(Box<RenderSetDiagnosticModeResponse>),
    RenderError(RenderErrorPayload),
    CapabilityError(crate::capability::CapabilityError),
    Error(String),
}

pub(crate) struct PendingBridgeItem {
    pub(crate) command: BridgeCommand,
    pub(crate) reply: Sender<BridgeResponse>,
}

#[derive(Clone)]
pub struct ControlBridge {
    tx: Sender<PendingBridgeItem>,
}

impl ControlBridge {
    #[must_use]
    pub fn new() -> (Self, ControlBridgeHandle) {
        Self::new_with_clock(1, ClockMode::Virtual)
    }

    #[must_use]
    pub(crate) fn new_with_clock(
        window_id: u64,
        clock_mode: ClockMode,
    ) -> (Self, ControlBridgeHandle) {
        let (tx, rx) = channel();
        let state = ControlBridgeWindowState {
            gestures: GestureSessionManager::new().with_window_id(window_id),
            clock: TestClock::new(clock_mode),
            virtual_dnd: VirtualPlatformDnD::new(),
        };
        (
            Self { tx },
            ControlBridgeHandle {
                rx,
                state: Mutex::new(state),
            },
        )
    }

    pub(crate) fn send_and_wait(
        &self,
        command: BridgeCommand,
        timeout: Duration,
    ) -> Result<BridgeResponse, String> {
        let (reply, wait) = channel();
        if self.tx.send(PendingBridgeItem { command, reply }).is_err() {
            return Err("target window UI thread is no longer running".to_owned());
        }
        wait.recv_timeout(timeout)
            .map_err(|_| format!("control plane request timed out after {timeout:?}"))
    }
}

struct ControlBridgeWindowState {
    gestures: GestureSessionManager,
    clock: TestClock,
    virtual_dnd: VirtualPlatformDnD,
}

pub struct ControlBridgeHandle {
    rx: Receiver<PendingBridgeItem>,
    state: Mutex<ControlBridgeWindowState>,
}

pub type ExtensionCallback<A> = Box<
    dyn FnMut(&mut AppRuntime<A>, &str, serde_json::Value) -> Result<serde_json::Value, String>
        + Send,
>;

pub type ScreenshotCallback<A> =
    Box<dyn FnMut(&mut AppRuntime<A>) -> Result<(u32, u32, Vec<u8>), String>>;

pub type ScopedScreenshotCallback<'s, A> =
    dyn FnMut(&mut AppRuntime<A>) -> Result<(u32, u32, Vec<u8>), String> + 's;

pub trait ScopedHostHooks<A: Application> {
    fn capture_screenshot(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let _ = runtime;
        Err("screenshot readback is not available on this window".to_owned())
    }

    fn collect_vram_inventory(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Option<unbound_gpu::GpuVramInventorySnapshot> {
        let _ = runtime;
        None
    }

    fn has_live_gpu_renderer(&self) -> bool {
        false
    }

    fn window_renderability(
        &self,
        runtime: &AppRuntime<A>,
    ) -> Option<crate::render_capture_store::WindowRenderability> {
        let _ = runtime;
        None
    }

    fn query_pixel_history(
        &mut self,
        capture: &unbound_gpu::capture::FrameCaptureResult,
        scene_x: u32,
        scene_y: u32,
        node_spans: &[unbound_gpu::NodePrimitiveSpan],
        custom_viewports: &[unbound_gpu::CustomViewportPlacement],
    ) -> Option<Result<Vec<unbound_gpu::capture::PixelHistoryEntry>, String>> {
        let _ = (capture, scene_x, scene_y, node_spans, custom_viewports);
        None
    }

    fn readback_captured_rt(
        &mut self,
        capture: &unbound_gpu::capture::FrameCaptureResult,
        snapshot_index: usize,
    ) -> Option<Result<ReadbackPixels, String>> {
        let _ = (capture, snapshot_index);
        None
    }

    fn set_live_diagnostic_mode(&mut self, mode: unbound_gpu::capture::DiagnosticViewMode) {
        let _ = mode;
    }
}

#[derive(Clone, Debug)]
pub enum ReadbackPixels {
    Rgba8 {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    DepthF32 {
        width: u32,
        height: u32,
        depths: Vec<f32>,
    },
}

struct ScreenshotHooksAdapter<'a, 's, A: Application> {
    screenshot: Option<&'a mut ScopedScreenshotCallback<'s, A>>,
}

impl<A: Application> ScopedHostHooks<A> for ScreenshotHooksAdapter<'_, '_, A> {
    fn capture_screenshot(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        match self.screenshot.as_deref_mut() {
            Some(cb) => cb(runtime),
            None => Err("screenshot readback is not available on this window".to_owned()),
        }
    }
}

pub trait FacadeControlHost {
    fn viewport_logical(&self) -> [f32; 2];

    fn viewport_physical(&self) -> [u32; 2];

    fn scale_factor(&self) -> f32;

    fn cursor_position(&self) -> [f32; 2];

    fn call_extension(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String>;

    fn call_capability(
        &mut self,
        method: &str,
        params: serde_json::Value,
        ctx: &crate::capability::InvocationContext,
    ) -> crate::capability::CapabilityResult {
        let _ = ctx;
        self.call_extension(method, params)
            .map_err(crate::capability::CapabilityError::invalid_input)
    }

    fn capture_screenshot(&mut self) -> Result<(u32, u32, Vec<u8>), String> {
        Err("screenshot readback is not available on this window".to_owned())
    }

    fn resize(&mut self, request: ResizeRequest) -> Result<ResizeOutcome, String> {
        let _ = request;
        Err("resize is not supported on this window".to_owned())
    }

    fn hover_raw(&mut self, x: f32, y: f32) {
        let _ = (x, y);
    }

    fn inject_key(&mut self, request: KeyRequest) -> Result<KeyOutcome, String> {
        let _ = request;
        Err("key injection is not supported on this window".to_owned())
    }
}

impl ControlBridgeHandle {
    pub fn drain<A: Application>(
        &self,
        runtime: &mut AppRuntime<A>,
        window_id: u64,
        extension: Option<&mut ExtensionCallback<A>>,
        screenshot: Option<&mut ScreenshotCallback<A>>,
        repro_sink: Option<&mut Vec<ReproStep>>,
    ) {
        match screenshot {
            Some(cb) => {
                let mut adapter = |rt: &mut AppRuntime<A>| cb(rt);
                self.drain_with_screenshot(
                    runtime,
                    window_id,
                    extension,
                    Some(&mut adapter),
                    repro_sink,
                );
            }
            None => {
                self.drain_with_screenshot(runtime, window_id, extension, None, repro_sink);
            }
        }
    }

    pub fn drain_with_screenshot<'s, A: Application>(
        &self,
        runtime: &mut AppRuntime<A>,
        window_id: u64,
        extension: Option<&mut ExtensionCallback<A>>,
        screenshot: Option<&mut ScopedScreenshotCallback<'s, A>>,
        repro_sink: Option<&mut Vec<ReproStep>>,
    ) {
        let mut adapter = ScreenshotHooksAdapter { screenshot };
        self.drain_with_hooks(
            runtime,
            window_id,
            extension,
            Some(&mut adapter),
            repro_sink,
        );
    }

    pub fn drain_with_hooks<'h, A: Application>(
        &self,
        runtime: &mut AppRuntime<A>,
        window_id: u64,
        mut extension: Option<&mut ExtensionCallback<A>>,
        mut hooks: Option<&mut (dyn ScopedHostHooks<A> + 'h)>,
        mut repro_sink: Option<&mut Vec<ReproStep>>,
    ) {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let ControlBridgeWindowState {
                gestures, clock, ..
            } = &mut *state;
            let _ = gestures.poll_lease(runtime, clock);
        }

        while let Ok(item) = self.rx.try_recv() {
            let is_resize = matches!(item.command, BridgeCommand::Resize { .. });
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let response = execute_bridge_command(
                runtime,
                window_id,
                &mut state,
                item.command,
                extension.as_deref_mut(),
                hooks.as_deref_mut(),
                repro_sink.as_deref_mut(),
            );
            let ControlBridgeWindowState {
                gestures, clock, ..
            } = &mut *state;
            let _ = gestures.poll_lease(runtime, clock);
            drop(state);
            let _ = item.reply.send(response);
            if is_resize {
                break;
            }
        }
    }

    pub fn drain_facade(
        &self,
        window_id: u64,
        host: &mut impl FacadeControlHost,
        mut repro_sink: Option<&mut Vec<ReproStep>>,
    ) -> usize {
        let mut drained = 0usize;
        while let Ok(item) = self.rx.try_recv() {
            drained += 1;
            let is_resize = matches!(item.command, BridgeCommand::Resize { .. });
            let response = execute_facade_bridge_command(
                host,
                window_id,
                item.command,
                repro_sink.as_deref_mut(),
            );
            let _ = item.reply.send(response);
            if is_resize {
                break;
            }
        }
        drained
    }

    pub fn preempt_physical_pointer_down<A: Application>(
        &self,
        runtime: &mut AppRuntime<A>,
    ) -> Option<GestureTermination> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ControlBridgeWindowState {
            gestures, clock, ..
        } = &mut *state;
        gestures.on_physical_pointer_down(runtime, clock)
    }

    pub fn preempt_physical_key_down<A: Application>(
        &self,
        key: AppKey,
        runtime: &mut AppRuntime<A>,
    ) -> Option<GestureTermination> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ControlBridgeWindowState {
            gestures, clock, ..
        } = &mut *state;
        gestures.on_physical_key_down(key, runtime, clock)
    }

    #[must_use]
    pub fn virtual_dnd(&self) -> VirtualPlatformDnD {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .virtual_dnd
            .clone()
    }

    #[must_use]
    pub fn has_active_gesture(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .is_active()
    }

    #[must_use]
    pub fn active_gesture_session_id(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .active_session()
            .map(|s| s.session_id().to_owned())
    }

    #[must_use]
    pub fn last_gesture_termination(&self) -> Option<GestureTermination> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .last_termination()
            .cloned()
    }

    pub fn set_gesture_lease_timeout_ms(&self, timeout_ms: u64) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .set_lease_timeout_ms(timeout_ms);
    }

    pub fn set_clock_mode(&self, mode: ClockMode) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.clock = TestClock::new(mode);
    }

    #[must_use]
    pub fn clock_now_ms(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clock
            .now_ms()
    }
}

fn execute_facade_bridge_command(
    host: &mut impl FacadeControlHost,
    window_id: u64,
    command: BridgeCommand,
    repro_sink: Option<&mut Vec<ReproStep>>,
) -> BridgeResponse {
    match command {
        BridgeCommand::QueryTree => BridgeResponse::Tree(TreeSnapshot {
            root: 0,
            focus: 0,
            nodes: Vec::new(),
        }),
        BridgeCommand::FindNodes { .. } => BridgeResponse::Nodes(Vec::new()),
        BridgeCommand::WaitCondition {
            condition: WaitConditionSpec::Settled,
            ..
        } => BridgeResponse::Waited { elapsed_ms: 0 },
        BridgeCommand::ListCommands => BridgeResponse::Commands(Vec::new()),
        BridgeCommand::RunCommand { id, settle } => {
            if !id.starts_with("app.") {
                return BridgeResponse::Error(format!("unknown command `{id}`"));
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "command".to_owned(),
                    payload: serde_json::json!({ "id": id }),
                    window_id,
                });
            }
            match host.call_extension(&id, serde_json::Value::Null) {
                Ok(_) => BridgeResponse::CommandRan {
                    settled_frames: u32::from(settle),
                },
                Err(err) => BridgeResponse::Error(err),
            }
        }
        BridgeCommand::CallExtension {
            method,
            params,
            settle,
            invocation,
            allow_any_namespace,
        } => {
            if !allow_any_namespace && !method.starts_with("app.") {
                return BridgeResponse::Error(format!(
                    "extension method `{method}` must start with `app.`"
                ));
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "ext".to_owned(),
                    payload: serde_json::json!({ "method": method, "params": params }),
                    window_id,
                });
            }
            match host.call_capability(&method, params, &invocation) {
                Ok(result) => BridgeResponse::Extension {
                    result,
                    settled_frames: u32::from(settle),
                },
                Err(err) => BridgeResponse::CapabilityError(err),
            }
        }
        BridgeCommand::Screenshot => match host.capture_screenshot() {
            Ok((width, height, rgba)) => match encode_rgba_png(width, height, &rgba) {
                Ok(png_bytes) => BridgeResponse::Screenshot(ScreenshotResult {
                    window_id,
                    width,
                    height,
                    format: "png".to_owned(),
                    base64: encode_base64(&png_bytes),
                }),
                Err(err) => BridgeResponse::Error(err),
            },
            Err(err) => BridgeResponse::Error(err),
        },
        BridgeCommand::Resize { request } => {
            if request.width == 0 || request.height == 0 {
                return BridgeResponse::Error("resize dimensions must be >= 1".to_owned());
            }
            if let Some(sf) = request.scale_factor {
                if !sf.is_finite() || !(0.25..=8.0).contains(&sf) {
                    return BridgeResponse::Error(format!(
                        "invalid scaleFactor `{sf}` (must be finite and within 0.25..=8.0)"
                    ));
                }
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "resize".to_owned(),
                    payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            match host.resize(request) {
                Ok(outcome) => BridgeResponse::Resize(outcome),
                Err(err) => BridgeResponse::Error(err),
            }
        }
        BridgeCommand::Hover { request } => match request.target {
            Some(SemanticAnchorTarget::RawWindowPoint { x, y, .. }) => {
                if !request.allow_raw_coords {
                    return BridgeResponse::Error(
                        "raw window coordinates require explicit `allowRawCoords: true`".to_owned(),
                    );
                }
                if !x.is_finite() || !y.is_finite() {
                    return BridgeResponse::Error("hover position must be finite".to_owned());
                }
                if let Some(sink) = repro_sink {
                    let idx = sink.len();
                    sink.push(ReproStep {
                        index: idx,
                        kind: "hover".to_owned(),
                        payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                        window_id,
                    });
                }
                host.hover_raw(x, y);
                let pointer = host.cursor_position();
                BridgeResponse::Hover(HoverOutcome {
                    ok: true,
                    pointer,
                    hovered_node: None,
                    cursor: CursorSnapshot {
                        kind: "default".to_owned(),
                        custom_id: None,
                        pointer,
                        hovered_node: None,
                    },
                    settled_frames: u32::from(request.settle),
                })
            }
            _ => BridgeResponse::Error(
                "facade hover requires `target` with `RawWindowPoint` and `allowRawCoords: true`"
                    .to_owned(),
            ),
        },
        BridgeCommand::Cursor => BridgeResponse::Cursor(CursorSnapshot {
            kind: "default".to_owned(),
            custom_id: None,
            pointer: host.cursor_position(),
            hovered_node: None,
        }),
        BridgeCommand::Key { request } => {
            if let Err(err) = crate::gesture::parse_gesture_key(&request.key) {
                return BridgeResponse::Error(err);
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "key".to_owned(),
                    payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            match host.inject_key(request) {
                Ok(outcome) => BridgeResponse::Key(outcome),
                Err(err) => BridgeResponse::Error(err),
            }
        }
        BridgeCommand::Inspect => {
            let vp = host.viewport_logical();
            let phys = host.viewport_physical();
            let cursor = host.cursor_position();
            BridgeResponse::Inspect(InspectJson {
                window_id,
                viewport: vp,
                physical_viewport: [phys[0] as f32, phys[1] as f32],
                scale_factor: host.scale_factor(),
                cursor: CursorSnapshot {
                    kind: "default".to_owned(),
                    custom_id: None,
                    pointer: cursor,
                    hovered_node: None,
                },
                tree: TreeSnapshot {
                    root: 0,
                    focus: 0,
                    nodes: Vec::new(),
                },
                layout_nodes: 0,
                clean: true,
                elapsed_us: 0,
                diagnostics: Vec::new(),
            })
        }
        _ => BridgeResponse::Error(
            "command is not supported on unbound-ui facade host; use app.* commands or app.control.*"
                .to_owned(),
        ),
    }
}

fn execute_bridge_command<'h, A: Application>(
    runtime: &mut AppRuntime<A>,
    window_id: u64,
    state: &mut ControlBridgeWindowState,
    command: BridgeCommand,
    extension: Option<&mut ExtensionCallback<A>>,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + 'h)>,
    repro_sink: Option<&mut Vec<ReproStep>>,
) -> BridgeResponse {
    match command {
        BridgeCommand::QueryTree => {
            if !state.gestures.is_active() {
                settle_runtime(runtime, false);
            }
            BridgeResponse::Tree(snapshot_tree(runtime.semantics()))
        }
        BridgeCommand::FindNodes { query } => {
            if !state.gestures.is_active() {
                settle_runtime(runtime, false);
            }
            let tree = snapshot_tree(runtime.semantics());
            let matched = filter_nodes(&tree, &query);
            BridgeResponse::Nodes(matched)
        }
        BridgeCommand::PerformAction {
            action,
            settle,
            include_tree,
        } => {
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: format!("action:{}", action.name()),
                    payload: serde_json::to_value(&action).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            if let Err(err) = perform_semantic_action(runtime, &action) {
                return BridgeResponse::Error(err);
            }
            let settled_frames = if settle {
                settle_runtime(runtime, true)
            } else {
                0
            };
            let tree = include_tree.then(|| snapshot_tree(runtime.semantics()));
            BridgeResponse::Action(ActionOutcome {
                ok: true,
                settled_frames,
                tree,
            })
        }
        BridgeCommand::WaitCondition {
            condition,
            timeout_ms,
        } => {
            let start = Instant::now();
            let timeout = Duration::from_millis(timeout_ms.max(50));
            loop {
                let settled = settle_runtime(runtime, false);
                if check_wait_condition(runtime.semantics(), &condition, settled) {
                    return BridgeResponse::Waited {
                        elapsed_ms: start.elapsed().as_millis() as u64,
                    };
                }
                if start.elapsed() >= timeout {
                    return BridgeResponse::Error(format!(
                        "wait condition timed out after {timeout_ms}ms"
                    ));
                }
                std::thread::sleep(Duration::from_millis(16));
                let _ = runtime.tick(1.0 / 60.0);
                let _ = runtime.step_logic_frame(0.0);
            }
        }
        BridgeCommand::ListCommands => {
            let mut list = Vec::new();
            for binding in runtime.effective_bindings() {
                list.push(CommandInfo {
                    id: binding.command_id.0,
                    title: binding.title,
                    group: binding.group,
                    shortcut: binding.sequence.map(|s| s.display_label()),
                    context: binding.context,
                    source: match binding.source {
                        unbound_input::CommandSource::Builtin => "builtin".to_owned(),
                        unbound_input::CommandSource::Host => "host".to_owned(),
                    },
                });
            }
            BridgeResponse::Commands(list)
        }
        BridgeCommand::RunCommand { id, settle } => {
            let cmd_id = CommandId::new(id.as_str());
            let Some(meta) = runtime.command_registry().get(&cmd_id).cloned() else {
                return BridgeResponse::Error(format!("unknown command `{id}`"));
            };
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "command".to_owned(),
                    payload: serde_json::json!({ "id": id }),
                    window_id,
                });
            }
            let target = runtime
                .shortcut_context_stack
                .resolve_target_for_context(meta.context.as_deref());
            let _ = runtime.dispatch(AppEvent::Command {
                id: cmd_id,
                target,
                phase: TriggerPhase::Press,
            });
            let settled_frames = if settle {
                settle_runtime(runtime, true)
            } else {
                0
            };
            BridgeResponse::CommandRan { settled_frames }
        }
        BridgeCommand::CallExtension {
            method,
            params,
            settle,
            invocation,
            allow_any_namespace,
        } => {
            if !allow_any_namespace && !method.starts_with("app.") {
                return BridgeResponse::Error(format!(
                    "extension method `{method}` must start with `app.`"
                ));
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "ext".to_owned(),
                    payload: serde_json::json!({ "method": method, "params": params }),
                    window_id,
                });
            }
            let outcome = if crate::is_builtin_lifecycle_capability(&method) {
                runtime.dispatch_capability(&method, params, &invocation)
            } else if let Some(handler) = extension {
                handler(runtime, &method, params)
                    .map_err(crate::capability::CapabilityError::invalid_input)
            } else {
                runtime.dispatch_capability(&method, params, &invocation)
            };
            match outcome {
                Ok(result) => {
                    let settled_frames = if settle {
                        settle_runtime(runtime, true)
                    } else {
                        0
                    };
                    BridgeResponse::Extension {
                        result,
                        settled_frames,
                    }
                }
                Err(err) => BridgeResponse::CapabilityError(err),
            }
        }
        BridgeCommand::Screenshot => {
            if !state.gestures.is_active() {
                settle_runtime(runtime, false);
            }
            let Some(host_hooks) = hooks else {
                return BridgeResponse::Error(
                    "screenshot readback is not available on this window".to_owned(),
                );
            };
            match host_hooks.capture_screenshot(runtime) {
                Ok((width, height, rgba)) => match encode_rgba_png(width, height, &rgba) {
                    Ok(png_bytes) => BridgeResponse::Screenshot(ScreenshotResult {
                        window_id,
                        width,
                        height,
                        format: "png".to_owned(),
                        base64: encode_base64(&png_bytes),
                    }),
                    Err(err) => BridgeResponse::Error(err),
                },
                Err(err) => BridgeResponse::Error(err),
            }
        }
        BridgeCommand::Gesture {
            action,
            allow_raw_coords,
        } => {
            if action_uses_raw_window_point(&action) && !allow_raw_coords {
                return BridgeResponse::Error(
                    "raw window coordinates require explicit `allowRawCoords: true`".to_owned(),
                );
            }
            let is_readonly = matches!(action, StagedGestureAction::Status);
            let repro_payload = if !is_readonly && repro_sink.is_some() {
                Some(serde_json::to_value(&action).unwrap_or(serde_json::Value::Null))
            } else {
                None
            };
            let ControlBridgeWindowState {
                gestures,
                clock,
                virtual_dnd,
            } = state;
            match gestures.execute(action, runtime, clock) {
                Ok(mut step) => {
                    if let (Some(sink), Some(payload)) = (repro_sink, repro_payload) {
                        let idx = sink.len();
                        sink.push(ReproStep {
                            index: idx,
                            kind: "gesture".to_owned(),
                            payload,
                            window_id,
                        });
                    }
                    step.snapshot.occluded_by_external = virtual_dnd.is_occluded_by_external();
                    BridgeResponse::Gesture(step_outcome_to_protocol(
                        step,
                        gestures.is_active(),
                        gestures.last_termination().cloned(),
                    ))
                }
                Err(err) => BridgeResponse::Error(err.to_string()),
            }
        }
        BridgeCommand::GestureStatus => {
            let mut step = state.gestures.status(runtime);
            step.snapshot.occluded_by_external = state.virtual_dnd.is_occluded_by_external();
            BridgeResponse::Gesture(step_outcome_to_protocol(
                step,
                state.gestures.is_active(),
                state.gestures.last_termination().cloned(),
            ))
        }
        BridgeCommand::DragStatus => {
            let mut snapshot = state.gestures.drag_snapshot(runtime);
            snapshot.occluded_by_external = state.virtual_dnd.is_occluded_by_external();
            BridgeResponse::DragStatus(snapshot)
        }
        BridgeCommand::DndInject { spec } => {
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                let kind = match spec {
                    DndInjectSpec::Interrupt { .. } => "dnd_interrupt",
                    DndInjectSpec::InjectEnter { .. }
                    | DndInjectSpec::InjectMove { .. }
                    | DndInjectSpec::InjectDrop { .. }
                    | DndInjectSpec::InjectLeave => "dnd_inject",
                };
                sink.push(ReproStep {
                    index: idx,
                    kind: kind.to_owned(),
                    payload: serde_json::to_value(&spec).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            let outcome = execute_dnd_inject(&state.virtual_dnd, window_id, &spec);
            BridgeResponse::DndInject(outcome)
        }
        BridgeCommand::ClockAdvance { ms } => {
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "clock_advance".to_owned(),
                    payload: serde_json::json!({ "ms": ms }),
                    window_id,
                });
            }
            let ControlBridgeWindowState {
                gestures, clock, ..
            } = state;
            let report = clock.advance_ms_with(ms, |dt| {
                let _ = runtime.tick(dt);
                let _ = runtime.step_logic_frame(0.0);
            });
            let expired_gesture = gestures.poll_lease(runtime, clock);
            BridgeResponse::ClockAdvance(ClockAdvanceOutcome {
                ok: true,
                mode: clock.mode(),
                requested_ms: report.requested_ms,
                steps: report.steps,
                frame_dt_secs: report.frame_dt_secs,
                total_secs: report.total_secs,
                now_ms: report.now_ms,
                expired_gesture,
            })
        }
        BridgeCommand::Hover { request } => {
            let resolved_target = match (request.target.clone(), request.node) {
                (Some(t), _) => t,
                (None, Some(node)) => SemanticAnchorTarget::Node {
                    node,
                    anchor: SemanticAnchor::Center,
                    offset_dp: [0.0, 0.0],
                    window: None,
                },
                (None, None) => {
                    return BridgeResponse::Error(
                        "hover requires either `node` or `target`".to_owned(),
                    );
                }
            };
            if matches!(resolved_target, SemanticAnchorTarget::RawWindowPoint { .. })
                && !request.allow_raw_coords
            {
                return BridgeResponse::Error(
                    "raw window coordinates require explicit `allowRawCoords: true`".to_owned(),
                );
            }
            if !state.gestures.is_active() {
                settle_runtime(runtime, false);
            }
            let pos = match state.gestures.resolve_target(&resolved_target, runtime) {
                Ok(p) => p,
                Err(err) => return BridgeResponse::Error(err.to_string()),
            };
            if !pos.x.is_finite() || !pos.y.is_finite() {
                return BridgeResponse::Error("hover position must be finite".to_owned());
            }
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "hover".to_owned(),
                    payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            let _ = runtime.pointer_move(pos);
            if request.hold_ms > 0 {
                let _ = state.clock.advance_ms_with(request.hold_ms, |dt| {
                    let _ = runtime.tick(dt);
                    let _ = runtime.step_logic_frame(0.0);
                });
            }
            let settled_frames = if request.settle && !state.gestures.is_active() {
                settle_runtime(runtime, true)
            } else {
                0
            };
            BridgeResponse::Hover(HoverOutcome {
                ok: true,
                pointer: [pos.x, pos.y],
                hovered_node: runtime.context().hovered,
                cursor: snapshot_cursor(runtime),
                settled_frames,
            })
        }
        BridgeCommand::Cursor => BridgeResponse::Cursor(snapshot_cursor(runtime)),
        BridgeCommand::Clipboard { request } => match request {
            ClipboardRequest::Read => match runtime.try_clipboard_get() {
                Ok(text) => BridgeResponse::Clipboard(ClipboardOutcome { ok: true, text }),
                Err(err) => BridgeResponse::Error(err),
            },
            ClipboardRequest::Write { text } => {
                if let Some(sink) = repro_sink {
                    let idx = sink.len();
                    sink.push(ReproStep {
                        index: idx,
                        kind: "clipboard_write".to_owned(),
                        payload: serde_json::json!({ "op": "write", "text": text }),
                        window_id,
                    });
                }
                match runtime.try_clipboard_set(&text) {
                    Ok(()) => BridgeResponse::Clipboard(ClipboardOutcome {
                        ok: true,
                        text: runtime.clipboard_get(),
                    }),
                    Err(err) => BridgeResponse::Error(err),
                }
            }
            ClipboardRequest::Clear => {
                if let Some(sink) = repro_sink {
                    let idx = sink.len();
                    sink.push(ReproStep {
                        index: idx,
                        kind: "clipboard_clear".to_owned(),
                        payload: serde_json::json!({ "op": "clear" }),
                        window_id,
                    });
                }
                match runtime.try_clipboard_clear() {
                    Ok(()) => BridgeResponse::Clipboard(ClipboardOutcome {
                        ok: true,
                        text: None,
                    }),
                    Err(err) => BridgeResponse::Error(err),
                }
            }
        },
        BridgeCommand::Resize { request } => {
            if request.width == 0 || request.height == 0 {
                return BridgeResponse::Error("resize dimensions must be >= 1".to_owned());
            }
            if let Some(sf) = request.scale_factor {
                if !sf.is_finite() || !(0.25..=8.0).contains(&sf) {
                    return BridgeResponse::Error(format!(
                        "invalid scaleFactor `{sf}` (must be finite and within 0.25..=8.0)"
                    ));
                }
            }
            let sf = request
                .scale_factor
                .unwrap_or(runtime.context().os_scale)
                .clamp(0.5, 8.0);
            let phys_w = ((request.width as f32) * sf).round().max(1.0) as u32;
            let phys_h = ((request.height as f32) * sf).round().max(1.0) as u32;
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "resize".to_owned(),
                    payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            let _ = runtime.sync_physical_viewport(Vec2::new(phys_w as f32, phys_h as f32), sf);
            let settled_frames = if request.settle && !state.gestures.is_active() {
                settle_runtime(runtime, true)
            } else {
                0
            };
            let logical = runtime.context().viewport;
            BridgeResponse::Resize(ResizeOutcome {
                ok: true,
                logical_size: [logical.x, logical.y],
                physical_size: [phys_w, phys_h],
                scale_factor: runtime.context().os_scale,
                settled_frames,
            })
        }
        BridgeCommand::Key { request } => {
            let app_key = match crate::gesture::parse_gesture_key(&request.key) {
                Ok(key) => key,
                Err(err) => return BridgeResponse::Error(err),
            };
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "key".to_owned(),
                    payload: serde_json::to_value(&request).unwrap_or(serde_json::Value::Null),
                    window_id,
                });
            }
            let modifiers = request.modifiers.to_modifiers();
            let _ = runtime.key(app_key, true, modifiers);
            let _ = runtime.key(app_key, false, modifiers);
            let settled_frames = if request.settle && !state.gestures.is_active() {
                settle_runtime(runtime, true)
            } else {
                0
            };
            BridgeResponse::Key(KeyOutcome {
                ok: true,
                key: request.key,
                modifiers: request.modifiers,
                settled_frames,
            })
        }
        BridgeCommand::Inspect => {
            if !state.gestures.is_active() {
                settle_runtime(runtime, false);
            }
            let (_frame, report) = runtime.inspect_geometry();
            let layout_nodes = report.nodes;
            let elapsed_us = report.elapsed_us() as u64;
            let tree = snapshot_tree(runtime.semantics());
            let mut diagnostics = AppRuntime::<A>::convert_geometry_diagnostics(&report);
            diagnostics.extend(runtime.inspect_a11y_gaps());
            diagnostics.sort_by(|a, b| a.rule.cmp(&b.rule).then_with(|| a.node.cmp(&b.node)));
            let clean = diagnostics.is_empty();
            let vp = runtime.context().viewport;
            let phys = runtime.context().physical_viewport();
            BridgeResponse::Inspect(InspectJson {
                window_id,
                viewport: [vp.x, vp.y],
                physical_viewport: [phys.x, phys.y],
                scale_factor: runtime.context().os_scale,
                cursor: snapshot_cursor(runtime),
                tree,
                layout_nodes,
                clean,
                elapsed_us,
                diagnostics,
            })
        }
        BridgeCommand::PerfSnapshot => {
            let perf = runtime.performance();
            let snap = perf.snapshot();
            let ram = perf.latest_ram_ledger();
            let vram = perf.latest_vram_ledger();
            let dropped_frames = u32::try_from(
                snap.history
                    .iter()
                    .filter(|s| !s.is_idle_wake && s.work_ms > snap.budget_ms)
                    .count(),
            )
            .unwrap_or(u32::MAX);
            let indirect_draw_runs = runtime
                .render_captures()
                .latest_indirect_draw_count()
                .unwrap_or(0);
            BridgeResponse::PerfSnapshot(PerfSnapshotResponse {
                telemetry_mode: perf.mode(),
                is_recording: perf.is_recording(),
                fps: snap.fps,
                fps_1_percent_low: snap.fps_1_percent_low,
                avg_work_ms: snap.frame_ms_avg,
                p95_work_ms: snap.frame_ms_p95,
                gpu_total_ms: snap.gpu.map(|g| g.total_ms),
                budget_ms: snap.budget_ms,
                dropped_frames,
                visible_primitives: snap.visible_primitives,
                recorded_draw_calls: snap.draw_calls,
                indirect_draw_runs,
                ram_working_set_bytes: ram.working_set_bytes,
                vram_tracked_bytes: vram.tracked_total_bytes(),
                vram_availability: vram.availability.clone(),
                ram_availability: ram.process_availability.clone(),
            })
        }
        BridgeCommand::PerfMemory {
            include_tlsf_buckets,
        } => {
            let bucket_count = include_tlsf_buckets.unwrap_or(64).min(1024);
            let ram = if runtime
                .performance()
                .latest_ram_ledger()
                .process_availability
                .is_available()
            {
                runtime.performance().latest_ram_ledger().clone()
            } else {
                runtime.collect_ram_ledger()
            };
            let cached_vram = runtime.performance().latest_vram_ledger().clone();
            let vram = if cached_vram.tracked_total_bytes() > 0 {
                cached_vram
            } else if let Some(snapshot) = hooks.and_then(|h| h.collect_vram_inventory(runtime)) {
                let budget = snapshot.budget;
                let telemetry = unbound_gpu::GpuVramTelemetry {
                    device_local_total_bytes: budget.driver_budget_bytes.unwrap_or(0),
                    budget_bytes: budget.driver_budget_bytes.unwrap_or(0),
                    usage_bytes: budget
                        .driver_usage_bytes
                        .unwrap_or(budget.tracked_total_bytes),
                    supports_memory_budget_ext: budget.availability
                        == VramBudgetAvailability::Available,
                    max_image_dimension_2d: 0,
                    is_software_rasterizer: budget.is_software_rasterizer,
                    availability: budget.availability,
                };
                unbound_widgets::VramLedgerSnapshot::from_gpu(snapshot.ledger, telemetry)
            } else {
                cached_vram
            };
            let tlsf = runtime
                .performance()
                .latest_tlsf_topology()
                .map(|topo| PerfTlsfSummary::from_topology(topo, bucket_count));
            if tlsf.is_none() {
                runtime.performance_mut().request_tlsf_topology();
            }
            BridgeResponse::PerfMemory(Box::new(PerfMemoryResponse { ram, vram, tlsf }))
        }
        BridgeCommand::PerfVramResources(query) => {
            execute_perf_vram_resources(runtime, hooks, query)
        }
        BridgeCommand::PerfRecordStart { label } => {
            let now_ms = state.clock.now_ms() as f64;
            let perf = runtime.performance_mut();
            perf.start_recording(label.clone(), now_ms);
            BridgeResponse::PerfRecordStart(PerfRecordStartResponse {
                recording: perf.is_recording(),
                started_at_ms: now_ms,
                label,
            })
        }
        BridgeCommand::PerfRecordStop => {
            let now_ms = state.clock.now_ms() as f64;
            let summary = runtime.performance_mut().stop_recording(now_ms);
            BridgeResponse::PerfRecordStop(Box::new(PerfRecordStopResponse { summary }))
        }

        BridgeCommand::PerfDiff(request) => {
            let mut saved_baseline = None;
            let mut report = None;
            if let Some(action) = request.action {
                match action {
                    PerfDiffAction::SaveBaseline { name } => {
                        if name.trim().is_empty() {
                            return BridgeResponse::Error(
                                "baseline name must not be empty".to_owned(),
                            );
                        }
                        runtime.performance_mut().save_baseline(name.clone());
                        saved_baseline = Some(name);
                    }
                    PerfDiffAction::CompareBaseline { name } => {
                        if name.trim().is_empty() {
                            return BridgeResponse::Error(
                                "baseline name must not be empty".to_owned(),
                            );
                        }
                        report = runtime.performance().diff_against_baseline(&name);
                        if let Some(save_name) =
                            request.save_current_as.filter(|s| !s.trim().is_empty())
                        {
                            runtime.performance_mut().save_baseline(save_name.clone());
                            saved_baseline = Some(save_name);
                        }
                    }
                }
            } else {
                let has_baseline = !request.baseline_name.trim().is_empty();
                let save_name = request.save_current_as.filter(|s| !s.trim().is_empty());
                if !has_baseline && save_name.is_none() {
                    return BridgeResponse::Error(
                        "perf diff requires `action`, `baselineName`, or `saveCurrentAs`"
                            .to_owned(),
                    );
                }
                if has_baseline {
                    report = runtime
                        .performance()
                        .diff_against_baseline(&request.baseline_name);
                }
                if let Some(name) = save_name {
                    runtime.performance_mut().save_baseline(name.clone());
                    saved_baseline = Some(name);
                }
            }
            BridgeResponse::PerfDiff(Box::new(PerfDiffResponse {
                saved_baseline,
                report,
            }))
        }
        BridgeCommand::DevToolsNavigate(request) => {
            if let Some(cid) = request.capture_id
                && runtime.render_captures().peek(cid).is_none()
            {
                return BridgeResponse::RenderError(RenderErrorPayload::capture_expired(
                    Some(window_id),
                    cid,
                    runtime.render_captures().active_capture_ids(),
                ));
            }
            if let Some(want_open) = request.open
                && runtime.inspector().is_open() != want_open
            {
                let _ = runtime.toggle_devtools();
            }
            if let Some(node_key) = request.highlight_node_key {
                let viewport = runtime.full_viewport();
                runtime
                    .inspector_mut()
                    .select_node_and_expand(node_key, viewport);
                runtime.invalidate_paint();
            }
            let (panel, perf_view, capture_id, event_id, pixel) = apply_devtools_navigate_targets(
                runtime,
                request.panel,
                request.perf_view,
                request.highlight_primitive,
                request.capture_id,
                request.event_id,
                request.pixel,
            );
            BridgeResponse::DevToolsNavigate(DevToolsNavigateResponse {
                window_id: Some(window_id),
                open: runtime.inspector().is_open(),
                panel,
                perf_view,
                capture_id,
                event_id,
                pixel,
            })
        }
        BridgeCommand::RenderCapture {
            request,
            test_injectors_enabled,
            offscreen,
        } => execute_render_capture(
            runtime,
            window_id,
            request,
            test_injectors_enabled,
            offscreen,
            hooks,
        ),
        BridgeCommand::RenderCaptureSummary { capture_id } => {
            execute_render_capture_summary(runtime, window_id, capture_id)
        }
        BridgeCommand::RenderHasCapture { capture_id } => {
            execute_render_has_capture(runtime, capture_id)
        }
        BridgeCommand::RenderListCaptures => execute_render_list_captures(runtime, window_id),
        BridgeCommand::RenderListEvents(request) => {
            execute_render_list_events(runtime, window_id, request)
        }
        BridgeCommand::RenderInspectEvent(request) => {
            execute_render_inspect_event(runtime, window_id, request)
        }
        BridgeCommand::RenderPixelHistory(request) => {
            execute_render_pixel_history(runtime, window_id, request, hooks)
        }
        BridgeCommand::RenderReadbackTarget(request) => {
            execute_render_readback_target(runtime, window_id, request, hooks)
        }
        BridgeCommand::RenderDiffCaptures(request) => {
            execute_render_diff_captures(runtime, window_id, request)
        }
        BridgeCommand::RenderSetDiagnosticMode(request) => {
            execute_render_set_diagnostic_mode(runtime, window_id, request, hooks)
        }
    }
}

fn apply_devtools_navigate_targets<A: Application>(
    runtime: &mut AppRuntime<A>,
    panel: Option<DevToolsPanelTarget>,
    perf_view: Option<PerformanceSubViewTarget>,
    highlight_primitive: Option<u32>,
    capture_id: Option<u64>,
    event_id: Option<u32>,
    pixel: Option<[u32; 2]>,
) -> (
    DevToolsPanelTarget,
    PerformanceSubViewTarget,
    Option<u64>,
    Option<u32>,
    Option<[u32; 2]>,
) {
    let mut frame_changed = false;
    {
        let state = runtime.devtools_state_mut();
        if let Some(target_panel) = panel {
            state.active_panel = match target_panel {
                DevToolsPanelTarget::Elements => unbound_devtools::DevToolsPanel::Elements,
                DevToolsPanelTarget::Console => unbound_devtools::DevToolsPanel::Console,
                DevToolsPanelTarget::Performance => unbound_devtools::DevToolsPanel::Performance,
                DevToolsPanelTarget::Frame => unbound_devtools::DevToolsPanel::Frame,
                DevToolsPanelTarget::Vram => unbound_devtools::DevToolsPanel::Vram,
            };
        }
        if let Some(target_view) = perf_view {
            state.active_perf_view = match target_view {
                PerformanceSubViewTarget::Timeline => {
                    unbound_devtools::PerformanceSubView::Timeline
                }
                PerformanceSubViewTarget::MemoryVram => {
                    unbound_devtools::PerformanceSubView::MemoryVram
                }
            };
        }
        if let Some(prim_idx) = highlight_primitive {
            state.selected_capture_primitive = Some(prim_idx);
        }
        if let Some(cid) = capture_id {
            state.frame.selected_capture_id = Some(cid);
            frame_changed = true;
        }
        if let Some(eid) = event_id {
            state.frame.selected_event_id = Some(eid);
            frame_changed = true;
        }
        if let Some(px) = pixel {
            state.frame.selected_pixel = Some(px);
            frame_changed = true;
        }
    }
    if frame_changed {
        runtime.invalidate_paint();
    }
    let (
        resolved_panel,
        resolved_perf_view,
        resolved_capture_id,
        resolved_event_id,
        resolved_pixel,
    ) = {
        let state = runtime.devtools_state();
        let panel_out = match state.active_panel {
            unbound_devtools::DevToolsPanel::Elements => DevToolsPanelTarget::Elements,
            unbound_devtools::DevToolsPanel::Console => DevToolsPanelTarget::Console,
            unbound_devtools::DevToolsPanel::Performance => DevToolsPanelTarget::Performance,
            unbound_devtools::DevToolsPanel::Frame => DevToolsPanelTarget::Frame,
            unbound_devtools::DevToolsPanel::Vram => DevToolsPanelTarget::Vram,
        };
        let view_out = match state.active_perf_view {
            unbound_devtools::PerformanceSubView::Timeline => PerformanceSubViewTarget::Timeline,
            unbound_devtools::PerformanceSubView::MemoryVram => {
                PerformanceSubViewTarget::MemoryVram
            }
        };
        (
            panel_out,
            view_out,
            state.frame.selected_capture_id,
            state.frame.selected_event_id,
            state.frame.selected_pixel,
        )
    };
    let perf_active =
        runtime.inspector().is_open() && matches!(resolved_panel, DevToolsPanelTarget::Performance);
    runtime
        .performance_mut()
        .set_consumer_active(TelemetryConsumer::DevToolsPerf, perf_active);
    runtime.sync_devtools_console_subscriber();
    if matches!(resolved_panel, DevToolsPanelTarget::Vram) {
        runtime.inspector_mut().request_vram_refresh();
    }
    runtime.invalidate_paint();
    (
        resolved_panel,
        resolved_perf_view,
        resolved_capture_id,
        resolved_event_id,
        resolved_pixel,
    )
}

fn execute_perf_vram_resources<'h, A: Application>(
    runtime: &mut AppRuntime<A>,
    hooks: Option<&mut (dyn ScopedHostHooks<A> + 'h)>,
    query: PerfVramResourcesQuery,
) -> BridgeResponse {
    let category_filter = match query
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match parse_vram_category_query(raw) {
            Some(cat) => Some(cat),
            None => {
                return BridgeResponse::Error(format!("unknown vram category `{raw}`"));
            }
        },
        None => None,
    };

    let limit = query.limit.unwrap_or(200).min(1000);
    let strings = DevToolsStrings::for_locale(runtime.devtools_state().locale);
    let snapshot_opt = hooks
        .and_then(|h| h.collect_vram_inventory(runtime))
        .or_else(|| runtime.inspector().vram_inventory().cloned());

    let Some(snapshot) = snapshot_opt else {
        let ledger_snap = runtime.performance().latest_vram_ledger();
        let cats_bytes =
            unbound_gpu::GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger_snap.ledger);
        let categories = VramCategory::ALL
            .iter()
            .map(|&cat| PerfVramCategorySummaryDto {
                category: vram_category_key(cat).to_owned(),
                display_name: vram_category_label(cat, &strings).to_owned(),
                bytes: cats_bytes[cat.index()],
                resource_count: 0,
            })
            .collect();
        let tracked_total_bytes = ledger_snap.tracked_total_bytes();
        let availability = if ledger_snap.availability.is_available() {
            MetricAvailability::unavailable("renderer_unavailable")
        } else {
            ledger_snap.availability.clone()
        };
        return BridgeResponse::PerfVramResources(Box::new(PerfVramResourcesResponse {
            tracked_total_bytes,
            pipeline_internal_bytes: 0,
            budget: PerfVramBudgetDto {
                tracked_total_bytes,
                pipeline_internal_bytes: 0,
                driver_usage_bytes: None,
                driver_budget_bytes: None,
                uncategorized_delta_bytes: None,
                is_software_rasterizer: ledger_snap.is_software_rasterizer,
                availability,
            },
            staging_breakdown: PerfVramStagingBreakdownDto::default(),
            categories,
            total_resources: 0,
            offset: query.offset,
            limit,
            resources: Vec::new(),
        }));
    };

    let mut category_counts = [0u32; 12];
    for res in &snapshot.resources {
        let idx = res.category.index();
        category_counts[idx] = category_counts[idx].saturating_add(1);
    }
    let categories = VramCategory::ALL
        .iter()
        .map(|&cat| PerfVramCategorySummaryDto {
            category: vram_category_key(cat).to_owned(),
            display_name: vram_category_label(cat, &strings).to_owned(),
            bytes: snapshot.bytes_for(cat),
            resource_count: category_counts[cat.index()],
        })
        .collect();

    let availability = match snapshot.budget.availability {
        VramBudgetAvailability::Available => MetricAvailability::Available,
        VramBudgetAvailability::ExtensionUnsupported => {
            MetricAvailability::unavailable("extension_unsupported")
        }
        VramBudgetAvailability::SoftwareRasterizer => {
            MetricAvailability::unavailable("software_rasterizer")
        }
    };
    let budget = PerfVramBudgetDto {
        tracked_total_bytes: snapshot.budget.tracked_total_bytes,
        pipeline_internal_bytes: snapshot.budget.pipeline_internal_bytes,
        driver_usage_bytes: snapshot.budget.driver_usage_bytes,
        driver_budget_bytes: snapshot.budget.driver_budget_bytes,
        uncategorized_delta_bytes: snapshot.budget.uncategorized_delta_bytes,
        is_software_rasterizer: snapshot.budget.is_software_rasterizer,
        availability,
    };
    let staging_breakdown = PerfVramStagingBreakdownDto {
        core_staging_bytes: snapshot.staging_breakdown.core_staging_bytes,
        tile_atlas_staging_bytes: snapshot.staging_breakdown.tile_atlas_staging_bytes,
        bc7_atlas_staging_bytes: snapshot.staging_breakdown.bc7_atlas_staging_bytes,
        video_staging_bytes: snapshot.staging_breakdown.video_staging_bytes,
        atlas_staging_bytes: snapshot.staging_breakdown.atlas_staging_bytes,
        deferred_staging_bytes: snapshot.staging_breakdown.deferred_staging_bytes,
        total_bytes: snapshot.staging_breakdown.total_bytes(),
    };

    let filtered: Vec<&unbound_gpu::vram_inventory::VramResourceSummary> = snapshot
        .resources
        .iter()
        .filter(|res| category_filter.is_none_or(|cat| res.category == cat))
        .filter(|res| query.resource_id.is_none_or(|id| res.id == id))
        .collect();
    let total_resources = filtered.len();
    let want_sub_items = query.include_sub_items || query.resource_id.is_some();

    let resources = filtered
        .into_iter()
        .skip(query.offset)
        .take(limit)
        .map(|res| {
            let sub_items = if want_sub_items {
                Some(
                    runtime
                        .collect_vram_sub_items_l2(res)
                        .into_iter()
                        .map(|item| PerfVramSubItemDto {
                            label: item.label,
                            pixel_rect: [
                                item.pixel_rect.x,
                                item.pixel_rect.y,
                                item.pixel_rect.width,
                                item.pixel_rect.height,
                            ],
                            uv_rect: item.uv_rect,
                            bytes: item.bytes,
                            meta: item.meta,
                        })
                        .collect(),
                )
            } else {
                None
            };
            PerfVramResourceDto {
                id: res.id,
                kind: vram_resource_kind_key(res.kind).to_owned(),
                category: vram_category_key(res.category).to_owned(),
                debug_label: res.debug_label.clone(),
                display_name: format_vram_resource_display_name(res, &strings),
                format: res.format.clone(),
                width: res.width,
                height: res.height,
                allocation_bytes: res.allocation_bytes,
                estimated_bytes: res.estimated_bytes,
                is_estimated_only: res.is_estimated_only,
                bindless_slot: res.bindless_slot,
                layer_index: res.layer_index,
                occupancy_ratio: res.occupancy_ratio,
                sub_item_count: res.sub_item_count,
                previewable: res.previewable,
                unsampleable_reason: res
                    .unsampleable_reason
                    .map(|r| vram_unsampleable_reason_key(r).to_owned()),
                generation: res.generation,
                sub_items,
            }
        })
        .collect();

    BridgeResponse::PerfVramResources(Box::new(PerfVramResourcesResponse {
        tracked_total_bytes: snapshot.budget.tracked_total_bytes,
        pipeline_internal_bytes: snapshot.pipeline_internal_bytes,
        budget,
        staging_breakdown,
        categories,
        total_resources,
        offset: query.offset,
        limit,
        resources,
    }))
}

fn parse_vram_category_query(raw: &str) -> Option<VramCategory> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "glyphatlas" | "glyph_atlas" | "glyph-atlas" => Some(VramCategory::GlyphAtlas),
        "imageatlas" | "image_atlas" | "image-atlas" => Some(VramCategory::ImageAtlas),
        "tileatlas" | "tile_atlas" | "tile-atlas" => Some(VramCategory::TileAtlas),
        "bc7atlas" | "bc7_atlas" | "bc7-atlas" => Some(VramCategory::Bc7Atlas),
        "externaltexture" | "external_texture" | "external-texture" => {
            Some(VramCategory::ExternalTexture)
        }
        "videosurface" | "video_surface" | "video-surface" => Some(VramCategory::VideoSurface),
        "customviewport" | "custom_viewport" | "custom-viewport" => {
            Some(VramCategory::CustomViewport)
        }
        "backdropblur" | "backdrop_blur" | "backdrop-blur" => Some(VramCategory::BackdropBlur),
        "swapchain" => Some(VramCategory::Swapchain),
        "persistentpool" | "persistent_pool" | "persistent-pool" => {
            Some(VramCategory::PersistentPool)
        }
        "transientring" | "transient_ring" | "transient-ring" => Some(VramCategory::TransientRing),
        "staging" => Some(VramCategory::Staging),
        _ => None,
    }
}

const fn vram_category_key(cat: VramCategory) -> &'static str {
    match cat {
        VramCategory::GlyphAtlas => "GlyphAtlas",
        VramCategory::ImageAtlas => "ImageAtlas",
        VramCategory::TileAtlas => "TileAtlas",
        VramCategory::Bc7Atlas => "Bc7Atlas",
        VramCategory::ExternalTexture => "ExternalTexture",
        VramCategory::VideoSurface => "VideoSurface",
        VramCategory::CustomViewport => "CustomViewport",
        VramCategory::BackdropBlur => "BackdropBlur",
        VramCategory::Swapchain => "Swapchain",
        VramCategory::PersistentPool => "PersistentPool",
        VramCategory::TransientRing => "TransientRing",
        VramCategory::Staging => "Staging",
    }
}

const fn vram_resource_kind_key(kind: VramResourceKind) -> &'static str {
    match kind {
        VramResourceKind::GlyphAtlasPage => "GlyphAtlasPage",
        VramResourceKind::ImageAtlasPage => "ImageAtlasPage",
        VramResourceKind::TileAtlasPage => "TileAtlasPage",
        VramResourceKind::Bc7AtlasPage => "Bc7AtlasPage",
        VramResourceKind::Bc7ExternalImage => "Bc7ExternalImage",
        VramResourceKind::ExternalTexture => "ExternalTexture",
        VramResourceKind::ExternalBlurTexture => "ExternalBlurTexture",
        VramResourceKind::VideoSurface => "VideoSurface",
        VramResourceKind::CustomViewport => "CustomViewport",
        VramResourceKind::BackdropBlurTarget => "BackdropBlurTarget",
        VramResourceKind::BackdropScratch => "BackdropScratch",
        VramResourceKind::Swapchain => "Swapchain",
        VramResourceKind::PersistentPool => "PersistentPool",
        VramResourceKind::TransientRing => "TransientRing",
        VramResourceKind::StagingBuffer => "StagingBuffer",
    }
}

const fn vram_unsampleable_reason_key(reason: VramUnsampleableReason) -> &'static str {
    match reason {
        VramUnsampleableReason::DepthOrMsaaNoSampledUsage => "depth_or_msaa_no_sampled_usage",
        VramUnsampleableReason::SwapchainPresentOnly => "swapchain_present_only",
        VramUnsampleableReason::BackdropScratchActiveTarget => "backdrop_scratch_active_target",
        VramUnsampleableReason::BlurTargetGeneralLayout => "blur_target_general_layout",
        VramUnsampleableReason::VideoYuvPlanarSource => "video_yuv_planar_source",
        VramUnsampleableReason::NonTextureBuffer => "non_texture_buffer",
    }
}
#[must_use]
pub const fn cursor_kind_name(kind: CursorKind) -> (&'static str, Option<u16>) {
    match kind {
        CursorKind::Default => ("default", None),
        CursorKind::Pointer => ("pointer", None),
        CursorKind::Text => ("text", None),
        CursorKind::Grab => ("grab", None),
        CursorKind::Grabbing => ("grabbing", None),
        CursorKind::Crosshair => ("crosshair", None),
        CursorKind::Move => ("move", None),
        CursorKind::ResizeNorthSouth => ("resize-ns", None),
        CursorKind::ResizeEastWest => ("resize-ew", None),
        CursorKind::ResizeNorthWestSouthEast => ("resize-nwse", None),
        CursorKind::ResizeNorthEastSouthWest => ("resize-nesw", None),
        CursorKind::NotAllowed => ("not-allowed", None),
        CursorKind::Hidden => ("hidden", None),
        CursorKind::Custom(id) => ("custom", Some(id)),
    }
}

#[must_use]
pub fn snapshot_cursor<A: Application>(runtime: &AppRuntime<A>) -> CursorSnapshot {
    let (kind, custom_id) = cursor_kind_name(runtime.cursor());
    let ptr = runtime.context().pointer;
    CursorSnapshot {
        kind: kind.to_owned(),
        custom_id,
        pointer: [ptr.x, ptr.y],
        hovered_node: runtime.context().hovered,
    }
}

fn action_uses_raw_window_point(action: &StagedGestureAction) -> bool {
    matches!(
        action,
        StagedGestureAction::Begin {
            target: SemanticAnchorTarget::RawWindowPoint { .. },
            ..
        } | StagedGestureAction::Move {
            target: SemanticAnchorTarget::RawWindowPoint { .. },
            ..
        }
    )
}

fn step_outcome_to_protocol(
    step: GestureStepOutcome,
    active: bool,
    last_termination: Option<GestureTermination>,
) -> GestureOutcome {
    GestureOutcome {
        ok: true,
        session_id: step.session_id,
        action: step.action.to_owned(),
        pointer: [step.pointer.x, step.pointer.y],
        advanced_ms: step.advanced_ms,
        frames_stepped: step.frames_stepped,
        active,
        preempted_orphan: step.preempted_orphan,
        last_termination,
        snapshot: step.snapshot,
    }
}

fn execute_dnd_inject(
    dnd: &VirtualPlatformDnD,
    window_id: u64,
    spec: &DndInjectSpec,
) -> DndInjectOutcome {
    let target_hwnd = window_id as isize;
    let apply_common = |x: i32,
                        y: i32,
                        integrity: Option<DndIntegrityLevelSpec>,
                        occluded: Option<bool>,
                        modifiers: DragModifiersSnapshot| {
        if let Some(il) = integrity {
            let (elevation, level) = match il {
                DndIntegrityLevelSpec::Low => {
                    (ProcessElevationLevel::Standard, ProcessIntegrityLevel::Low)
                }
                DndIntegrityLevelSpec::Medium => (
                    ProcessElevationLevel::Standard,
                    ProcessIntegrityLevel::Medium,
                ),
                DndIntegrityLevelSpec::High => {
                    (ProcessElevationLevel::Elevated, ProcessIntegrityLevel::High)
                }
                DndIntegrityLevelSpec::System => (
                    ProcessElevationLevel::Elevated,
                    ProcessIntegrityLevel::System,
                ),
            };
            dnd.set_process_privilege(elevation, level);
        }
        if let Some(occ) = occluded {
            dnd.set_occluded_by_external(occ);
        }
        dnd.set_cursor_screen((x, y));
        dnd.set_modifiers(drag_modifiers_to_platform(modifiers));
    };

    match spec {
        DndInjectSpec::InjectEnter {
            x,
            y,
            payload,
            integrity,
            occluded,
            modifiers,
        } => {
            apply_common(*x, *y, *integrity, *occluded, *modifiers);
            let plat_mods = drag_modifiers_to_platform(*modifiers);
            dnd.inject_external_enter(
                target_hwnd,
                (*x, *y),
                plat_mods,
                payload_spec_to_platform(payload),
            );
        }
        DndInjectSpec::InjectMove {
            x,
            y,
            integrity,
            occluded,
            modifiers,
        } => {
            apply_common(*x, *y, *integrity, *occluded, *modifiers);
            let plat_mods = drag_modifiers_to_platform(*modifiers);
            dnd.inject_external_move(target_hwnd, (*x, *y), plat_mods);
        }
        DndInjectSpec::InjectDrop {
            x,
            y,
            payload,
            integrity,
            occluded,
            modifiers,
        } => {
            apply_common(*x, *y, *integrity, *occluded, *modifiers);
            let plat_mods = drag_modifiers_to_platform(*modifiers);
            dnd.inject_external_drop(
                target_hwnd,
                (*x, *y),
                plat_mods,
                payload_spec_to_platform(payload),
            );
        }
        DndInjectSpec::InjectLeave => {
            dnd.inject_external_leave(target_hwnd);
        }
        DndInjectSpec::Interrupt {
            interrupt,
            to_external_process,
            target_process_id,
        } => {
            let plat_interrupt = match interrupt {
                DndInterruptSpec::AltTab => PlatformDragInterrupt::AltTab {
                    to_external_process: *to_external_process,
                },
                DndInterruptSpec::TargetSwitched => PlatformDragInterrupt::TargetProcessSwitched {
                    to_external_process: *to_external_process,
                    target_process_id: *target_process_id,
                },
                DndInterruptSpec::CaptureLost => PlatformDragInterrupt::CaptureChanged,
                DndInterruptSpec::RightClick => PlatformDragInterrupt::RightClickCancel,
                DndInterruptSpec::Lock => PlatformDragInterrupt::SessionLocked,
            };
            dnd.inject_interrupt(plat_interrupt);
        }
    }

    let cursor = dnd.cursor_screen();
    let integrity_name = match dnd.current_process_integrity() {
        ProcessIntegrityLevel::Low => "low",
        ProcessIntegrityLevel::Medium => "medium",
        ProcessIntegrityLevel::High => "high",
        ProcessIntegrityLevel::System => "system",
        ProcessIntegrityLevel::Unknown => "unknown",
    };

    DndInjectOutcome {
        ok: true,
        kind: spec.name().to_owned(),
        process_integrity: integrity_name.to_owned(),
        occluded_by_external: dnd.is_occluded_by_external(),
        cursor_screen: [cursor.0, cursor.1],
        pending_drop_events: dnd.pending_external_drop_event_count(),
        pending_interrupts: dnd.pending_interrupt_count(),
    }
}

fn payload_spec_to_platform(spec: &DndPayloadSpec) -> PlatformDragPayload {
    let mut payload = PlatformDragPayload {
        files: spec.files.iter().map(PathBuf::from).collect(),
        text: spec.text.clone(),
        url: spec.url.clone(),
        ..PlatformDragPayload::default()
    };
    if payload.text.is_none() {
        if let Some(ref url) = payload.url {
            payload.text = Some(url.clone());
        }
    }
    payload
}

fn drag_modifiers_to_platform(m: DragModifiersSnapshot) -> unbound_platform::window::Modifiers {
    unbound_platform::window::Modifiers {
        shift: m.shift,
        control: m.ctrl,
        alt: m.alt,
        meta: m.meta,
    }
}

pub fn settle_runtime<A: Application>(
    runtime: &mut AppRuntime<A>,
    force_at_least_one: bool,
) -> u32 {
    let mut frames = 0u32;
    let dt = 1.0 / 60.0;
    if force_at_least_one {
        let _ = runtime.tick(dt);
        let report = runtime.step_logic_frame(0.0);
        frames += 1;
        if report.dirty == DirtyFlags::NONE {
            return frames;
        }
    }
    while frames < MAX_SETTLE_FRAMES {
        let dirty = runtime.tick(dt);
        let report = runtime.step_logic_frame(0.0);
        frames += 1;
        if dirty == DirtyFlags::NONE && report.dirty == DirtyFlags::NONE {
            break;
        }
    }
    frames
}

pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("cannot encode empty screenshot".to_owned());
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(format!(
            "screenshot buffer length mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header error: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("png write error: {e}"))?;
    }
    Ok(out)
}

#[must_use]
pub fn snapshot_tree(semantics: &Semantics) -> TreeSnapshot {
    let root = semantics.root();
    let mut visited = FxHashSet::default();
    let mut order = Vec::new();
    collect_preorder(semantics, root, &mut visited, &mut order);

    let nodes = order
        .into_iter()
        .filter_map(|id| {
            let node = semantics.get(id)?;
            Some(node_to_snapshot(semantics, id, node))
        })
        .collect();

    TreeSnapshot {
        root,
        focus: semantics.focus(),
        nodes,
    }
}

fn collect_preorder(
    semantics: &Semantics,
    id: u64,
    visited: &mut FxHashSet<u64>,
    out: &mut Vec<u64>,
) {
    if !visited.insert(id) {
        return;
    }
    out.push(id);
    for &child in semantics.children_of(id) {
        collect_preorder(semantics, child, visited, out);
    }
}

fn node_to_snapshot(semantics: &Semantics, id: u64, node: &A11yNode) -> NodeSnapshot {
    NodeSnapshot {
        id,
        role: format!("{:?}", node.role),
        label: node.label.clone(),
        description: node.description.clone(),
        value: node.value.clone(),
        bounds: [
            node.bounds.origin.x,
            node.bounds.origin.y,
            node.bounds.origin.x + node.bounds.size.x,
            node.bounds.origin.y + node.bounds.size.y,
        ],
        disabled: node.disabled,
        selected: node.selected,
        expanded: node.expanded,
        focusable: node.focusable,
        level: node.level,
        actions: node.actions.iter().map(|a| a.name().to_owned()).collect(),
        path: semantics.path(id),
        children: semantics.children_of(id).to_vec(),
        z_index: node.z_index,
        tags: node.tags.clone(),
    }
}

#[must_use]
pub fn filter_nodes(tree: &TreeSnapshot, query: &NodeQuerySpec) -> Vec<NodeSnapshot> {
    let allowed_set: Option<FxHashSet<u64>> = query.within.map(|ancestor| {
        let mut set = FxHashSet::default();
        collect_snapshot_descendants(tree, ancestor, &mut set);
        set
    });

    tree.nodes
        .iter()
        .filter(|node| {
            if let Some(ref set) = allowed_set {
                if !set.contains(&node.id) {
                    return false;
                }
            }
            if query.focused_only && node.id != tree.focus {
                return false;
            }
            if let Some(ref role) = query.role {
                if !node.role.eq_ignore_ascii_case(role) {
                    return false;
                }
            }
            if let Some(ref name) = query.name {
                if node.label != *name {
                    return false;
                }
            }
            if let Some(ref substr) = query.name_contains {
                if !node
                    .label
                    .to_ascii_lowercase()
                    .contains(&substr.to_ascii_lowercase())
                {
                    return false;
                }
            }
            if let Some(ref val) = query.value {
                if node.value != *val {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

fn collect_snapshot_descendants(tree: &TreeSnapshot, id: u64, set: &mut FxHashSet<u64>) {
    if !set.insert(id) {
        return;
    }
    if let Some(node) = tree.nodes.iter().find(|n| n.id == id) {
        for &child in &node.children {
            collect_snapshot_descendants(tree, child, set);
        }
    }
}

fn check_wait_condition(
    semantics: &Semantics,
    condition: &WaitConditionSpec,
    settled_frames: u32,
) -> bool {
    match condition {
        WaitConditionSpec::NodeExists { query } => {
            let tree = snapshot_tree(semantics);
            !filter_nodes(&tree, query).is_empty()
        }
        WaitConditionSpec::NodeAbsent { query } => {
            let tree = snapshot_tree(semantics);
            filter_nodes(&tree, query).is_empty()
        }
        WaitConditionSpec::NodeHasValue { node, value } => {
            semantics.get(*node).is_some_and(|n| n.value == *value)
        }
        WaitConditionSpec::NodeFocused { node } => semantics.focus() == *node,
        WaitConditionSpec::Settled => settled_frames < MAX_SETTLE_FRAMES,
    }
}

fn perform_semantic_action<A: Application>(
    runtime: &mut AppRuntime<A>,
    action: &SemanticActionSpec,
) -> Result<(), String> {
    match action {
        SemanticActionSpec::Click { node } => {
            let center = require_enabled_center(runtime.semantics(), *node)?;
            click_point(runtime, center);
            Ok(())
        }
        SemanticActionSpec::Focus { node } => {
            let n = runtime
                .semantics()
                .get(*node)
                .ok_or_else(|| format!("node {node} not found in semantic tree"))?;
            if n.disabled {
                return Err(format!("node {node} is disabled"));
            }
            runtime.focus_node(Some(*node));
            Ok(())
        }
        SemanticActionSpec::Toggle { node } => {
            let center = require_enabled_center(runtime.semantics(), *node)?;
            click_point(runtime, center);
            Ok(())
        }
        SemanticActionSpec::SetText { node, text } => {
            let center = require_enabled_center(runtime.semantics(), *node)?;
            click_point(runtime, center);
            runtime.focus_node(Some(*node));
            let select_all = Modifiers {
                ctrl: true,
                ..Modifiers::default()
            };
            let _ = runtime.key(AppKey::Character('a'), true, select_all);
            let _ = runtime.key(AppKey::Character('a'), false, select_all);
            let _ = runtime.key(AppKey::Backspace, true, Modifiers::default());
            let _ = runtime.key(AppKey::Backspace, false, Modifiers::default());
            if !text.is_empty() {
                let _ = runtime.text(text.clone());
            }
            Ok(())
        }
        SemanticActionSpec::SelectOption { node, option } => {
            let tree = snapshot_tree(runtime.semantics());
            if let Some(opt_node) = tree
                .nodes
                .iter()
                .find(|n| n.label == *option && !n.disabled)
            {
                let center = Vec2::new(
                    (opt_node.bounds[0] + opt_node.bounds[2]) * 0.5,
                    (opt_node.bounds[1] + opt_node.bounds[3]) * 0.5,
                );
                click_point(runtime, center);
                return Ok(());
            }
            let center = require_enabled_center(runtime.semantics(), *node)?;
            click_point(runtime, center);
            let _ = runtime.tick(1.0 / 60.0);
            let _ = runtime.step_logic_frame(0.0);
            let tree = snapshot_tree(runtime.semantics());
            let opt_node = tree
                .nodes
                .iter()
                .find(|n| n.label == *option && !n.disabled)
                .ok_or_else(|| format!("option `{option}` not found after opening node {node}"))?;
            let opt_center = Vec2::new(
                (opt_node.bounds[0] + opt_node.bounds[2]) * 0.5,
                (opt_node.bounds[1] + opt_node.bounds[3]) * 0.5,
            );
            click_point(runtime, opt_center);
            Ok(())
        }
        SemanticActionSpec::SetValue { node, value } => {
            let n = runtime
                .semantics()
                .get(*node)
                .ok_or_else(|| format!("node {node} not found in semantic tree"))?
                .clone();
            if n.disabled {
                return Err(format!("node {node} is disabled"));
            }
            let center = n.bounds.center();
            click_point(runtime, center);
            let _ = runtime.text(format!("{value}"));
            Ok(())
        }
        SemanticActionSpec::Expand { node, expanded } => {
            let n = runtime
                .semantics()
                .get(*node)
                .ok_or_else(|| format!("node {node} not found in semantic tree"))?
                .clone();
            if n.disabled {
                return Err(format!("node {node} is disabled"));
            }
            if n.expanded != Some(*expanded) {
                click_point(runtime, n.bounds.center());
            }
            Ok(())
        }
        SemanticActionSpec::ScrollIntoView { node } => {
            let n = runtime
                .semantics()
                .get(*node)
                .ok_or_else(|| format!("node {node} not found in semantic tree"))?;
            if n.disabled {
                return Err(format!("node {node} is disabled"));
            }
            let _ = runtime.a11y(*node, unbound_a11y::A11yAction::ScrollIntoView, None);
            Ok(())
        }
        SemanticActionSpec::Scroll { node, dx, dy } => {
            let center = require_enabled_center(runtime.semantics(), *node)?;
            let _ = runtime.pointer_move(center);
            let _ = runtime.wheel(center, Vec2::new(*dx, *dy));
            Ok(())
        }
    }
}

fn require_enabled_center(semantics: &Semantics, node_id: u64) -> Result<Vec2, String> {
    let node = semantics
        .get(node_id)
        .ok_or_else(|| format!("node {node_id} not found in semantic tree"))?;
    if node.disabled {
        return Err(format!("node {node_id} is disabled"));
    }
    if node.bounds.width() <= 0.0 || node.bounds.height() <= 0.0 {
        return Err(format!("node {node_id} has zero-area bounds"));
    }
    Ok(node.bounds.center())
}

fn click_point<A: Application>(runtime: &mut AppRuntime<A>, pos: Vec2) {
    let _ = runtime.pointer_move(pos);
    let _ = runtime.pointer_down(pos, unbound_input::PointerButton::Left);
    let _ = runtime.pointer_up(pos, unbound_input::PointerButton::Left);
}
