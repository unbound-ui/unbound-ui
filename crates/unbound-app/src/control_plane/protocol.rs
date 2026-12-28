use serde::{Deserialize, Serialize};
use unbound_gpu::{TlsfBlockState, TlsfTopologySnapshot};
use unbound_widgets::{
    MetricAvailability, PerformanceDiffReport, PerformanceRecordingSummary, RamLedger,
    TelemetryMode, VramLedgerSnapshot,
};

use crate::clock::ClockMode;
use crate::gesture::{
    DragDiagnosticsSnapshot, DragModifiersSnapshot, SemanticAnchorTarget, StagedGestureAction,
};
use crate::gesture_session::GestureTermination;
use crate::testing::DesktopCompositeMetadata;

pub const TEST_INJECTORS_DISABLED_CODE: &str = "test_injectors_disabled_in_release";
pub const JSON_RPC_ERR_REVISION_CONFLICT: i32 = -32009;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityErrorPayload {
    pub code: String,
    pub error: String,
    pub json_rpc_code: i32,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    pub id: u64,
    pub role: String,
    pub label: String,
    pub description: String,
    pub value: String,
    pub bounds: [f32; 4],
    pub disabled: bool,
    pub selected: bool,
    pub expanded: Option<bool>,
    pub focusable: bool,
    pub level: u32,
    pub actions: Vec<String>,
    pub path: String,
    pub children: Vec<u64>,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSnapshot {
    pub root: u64,
    pub focus: u64,
    pub nodes: Vec<NodeSnapshot>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeQuerySpec {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub name_contains: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub focused_only: bool,
    #[serde(default)]
    pub within: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticActionSpec {
    Click { node: u64 },
    Focus { node: u64 },
    Toggle { node: u64 },
    SetText { node: u64, text: String },
    SelectOption { node: u64, option: String },
    SetValue { node: u64, value: f32 },
    Expand { node: u64, expanded: bool },
    ScrollIntoView { node: u64 },
    Scroll { node: u64, dx: f32, dy: f32 },
}

impl SemanticActionSpec {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Focus { .. } => "focus",
            Self::Toggle { .. } => "toggle",
            Self::SetText { .. } => "setText",
            Self::SelectOption { .. } => "selectOption",
            Self::SetValue { .. } => "setValue",
            Self::Expand { .. } => "expand",
            Self::ScrollIntoView { .. } => "scrollIntoView",
            Self::Scroll { .. } => "scroll",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WaitConditionSpec {
    NodeExists { query: NodeQuerySpec },
    NodeAbsent { query: NodeQuerySpec },
    NodeHasValue { node: u64, value: String },
    NodeFocused { node: u64 },
    Settled,
}

pub use crate::control_plane_types::{CommandRisk, ControlCommandSpec, CustomControlInfo};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    pub id: String,
    pub title: String,
    pub group: String,
    pub shortcut: Option<String>,
    pub context: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSummary {
    pub id: u64,
    pub title: String,
    pub is_main: bool,
    pub is_focused: bool,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowTarget {
    #[default]
    Main,
    Focused,
    Id(u64),
}

impl WindowTarget {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("main") {
            return Ok(Self::Main);
        }
        if trimmed.eq_ignore_ascii_case("focused") {
            return Ok(Self::Focused);
        }
        trimmed.parse::<u64>().map(Self::Id).map_err(|_| {
            format!("invalid window target `{trimmed}` (expected `main`, `focused`, or numeric id)")
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScreenshotScope {
    #[default]
    Window,
    Desktop,
}

impl ScreenshotScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Desktop => "desktop",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "window" => Ok(Self::Window),
            "desktop" => Ok(Self::Desktop),
            other => Err(format!(
                "invalid screenshot scope `{other}` (expected `window` or `desktop`)"
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotResult {
    pub window_id: u64,
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub base64: String,
}

impl ScreenshotResult {
    #[must_use]
    pub fn into_scoped(self) -> DesktopScreenshotResult {
        DesktopScreenshotResult {
            scope: ScreenshotScope::Window.as_str().to_owned(),
            window_id: self.window_id,
            width: self.width,
            height: self.height,
            format: self.format,
            base64: self.base64,
            desktop_metadata: None,
        }
    }
}

fn default_screenshot_scope() -> String {
    ScreenshotScope::Window.as_str().to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopScreenshotResult {
    #[serde(default = "default_screenshot_scope")]
    pub scope: String,
    pub window_id: u64,
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_metadata: Option<DesktopCompositeMetadata>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlStatus {
    pub pid: u32,
    pub app_name: String,
    #[serde(default)]
    pub addr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipc_endpoint: Option<String>,
    pub headless: bool,
    #[serde(default)]
    pub offscreen: bool,
    pub no_auth: bool,
    pub windows: Vec<WindowSummary>,
    pub uptime_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionOutcome {
    pub ok: bool,
    pub settled_frames: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<TreeSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureRequest {
    pub action: StagedGestureAction,
    #[serde(default)]
    pub allow_raw_coords: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureOutcome {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub action: String,
    pub pointer: [f32; 2],
    pub advanced_ms: u64,
    pub frames_stepped: usize,
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preempted_orphan: Option<GestureTermination>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_termination: Option<GestureTermination>,
    pub snapshot: DragDiagnosticsSnapshot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DndPayloadSpec {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DndIntegrityLevelSpec {
    Low,
    Medium,
    High,
    System,
}

impl DndIntegrityLevelSpec {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" | "med" => Ok(Self::Medium),
            "high" | "elevated" => Ok(Self::High),
            "system" => Ok(Self::System),
            _ => Err(format!(
                "invalid integrity level `{raw}` (expected `low`, `medium`, `high`, or `system`)"
            )),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DndInterruptSpec {
    AltTab,
    TargetSwitched,
    CaptureLost,
    RightClick,
    Lock,
}

const fn default_to_external_process() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DndInjectSpec {
    InjectEnter {
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default)]
        payload: DndPayloadSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    InjectMove {
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    InjectDrop {
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default)]
        payload: DndPayloadSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    InjectLeave,
    Interrupt {
        interrupt: DndInterruptSpec,
        #[serde(default = "default_to_external_process", alias = "toExternalProcess")]
        to_external_process: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            alias = "targetProcessId"
        )]
        target_process_id: Option<u32>,
    },
}

impl DndInjectSpec {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::InjectEnter { .. } => "inject-enter",
            Self::InjectMove { .. } => "inject-move",
            Self::InjectDrop { .. } => "inject-drop",
            Self::InjectLeave => "inject-leave",
            Self::Interrupt { .. } => "interrupt",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DndInjectOutcome {
    pub ok: bool,
    pub kind: String,
    pub process_integrity: String,
    pub occluded_by_external: bool,
    pub cursor_screen: [i32; 2],
    pub pending_drop_events: usize,
    pub pending_interrupts: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockAdvanceOutcome {
    pub ok: bool,
    pub mode: ClockMode,
    pub requested_ms: u64,
    pub steps: usize,
    pub frame_dt_secs: f32,
    pub total_secs: f64,
    pub now_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired_gesture: Option<GestureTermination>,
}

const fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSnapshot {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_id: Option<u16>,
    pub pointer: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hovered_node: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<SemanticAnchorTarget>,
    #[serde(default)]
    pub allow_raw_coords: bool,
    #[serde(default)]
    pub hold_ms: u64,
    #[serde(default = "default_true")]
    pub settle: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverOutcome {
    pub ok: bool,
    pub pointer: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hovered_node: Option<u64>,
    pub cursor: CursorSnapshot,
    pub settled_frames: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ClipboardRequest {
    #[serde(alias = "get")]
    Read,
    #[serde(alias = "set")]
    Write {
        text: String,
    },
    Clear,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardOutcome {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResizeRequest {
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<f32>,
    #[serde(default = "default_true")]
    pub settle: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResizeOutcome {
    pub ok: bool,
    pub logical_size: [f32; 2],
    pub physical_size: [u32; 2],
    pub scale_factor: f32,
    pub settled_frames: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRequest {
    pub key: String,
    #[serde(default)]
    pub modifiers: DragModifiersSnapshot,
    #[serde(default = "default_true")]
    pub settle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyOutcome {
    pub ok: bool,
    pub key: String,
    pub modifiers: DragModifiersSnapshot,
    pub settled_frames: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectDiagnostic {
    pub rule: String,
    pub node: u64,
    pub source: String,
    pub path: String,
    pub rect: [f32; 4],
    pub chain: Vec<u64>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectJson {
    pub window_id: u64,
    pub viewport: [f32; 2],
    pub physical_viewport: [f32; 2],
    pub scale_factor: f32,
    pub cursor: CursorSnapshot,
    pub tree: TreeSnapshot,
    pub layout_nodes: usize,
    pub clean: bool,
    pub elapsed_us: u64,
    pub diagnostics: Vec<InspectDiagnostic>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproStep {
    pub index: usize,
    pub kind: String,
    pub payload: serde_json::Value,
    pub window_id: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproBundle {
    pub app_name: String,
    pub steps: Vec<ReproStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfSnapshotResponse {
    pub telemetry_mode: TelemetryMode,
    pub is_recording: bool,
    pub fps: f32,
    pub fps_1_percent_low: f32,
    pub avg_work_ms: f32,
    pub p95_work_ms: f32,
    pub gpu_total_ms: Option<f32>,
    pub budget_ms: f32,
    pub dropped_frames: u32,
    pub visible_primitives: u32,
    pub recorded_draw_calls: u32,
    pub indirect_draw_runs: u32,
    pub ram_working_set_bytes: Option<u64>,
    pub vram_tracked_bytes: u64,
    pub vram_availability: MetricAvailability,
    pub ram_availability: MetricAvailability,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfTlsfBucket {
    pub allocated_ratio: f32,
    pub quarantined_ratio: f32,
    pub free_ratio: f32,
    pub dominant_state: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfTlsfSummary {
    pub generation: u64,
    pub capacity_bytes: u64,
    pub used_bytes: u64,
    pub quarantined_bytes: u64,
    pub free_bytes: u64,
    pub largest_free_bytes: u64,
    pub block_count: u32,
    pub free_block_count: u32,
    pub fragmentation_ratio: f32,
    pub buckets: Vec<PerfTlsfBucket>,
}

impl PerfTlsfSummary {
    #[must_use]
    pub fn from_topology(snap: &TlsfTopologySnapshot, bucket_count: usize) -> Self {
        let buckets = snap
            .project_buckets(bucket_count)
            .into_iter()
            .map(|cell| PerfTlsfBucket {
                allocated_ratio: cell.allocated_ratio,
                quarantined_ratio: cell.quarantined_ratio,
                free_ratio: cell.free_ratio,
                dominant_state: match cell.dominant_state {
                    TlsfBlockState::Allocated => "allocated".to_owned(),
                    TlsfBlockState::Quarantined => "quarantined".to_owned(),
                    TlsfBlockState::Free => "free".to_owned(),
                },
            })
            .collect();
        Self {
            generation: snap.generation,
            capacity_bytes: snap.capacity_bytes,
            used_bytes: snap.used_bytes,
            quarantined_bytes: snap.quarantined_bytes,
            free_bytes: snap.free_bytes,
            largest_free_bytes: snap.largest_free_bytes,
            block_count: snap.block_count,
            free_block_count: snap.free_block_count,
            fragmentation_ratio: snap.fragmentation_ratio,
            buckets,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfMemoryResponse {
    pub ram: RamLedger,
    pub vram: VramLedgerSnapshot,
    pub tlsf: Option<PerfTlsfSummary>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStartRequest {
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStartResponse {
    pub recording: bool,
    pub started_at_ms: f64,
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStopResponse {
    pub summary: Option<PerformanceRecordingSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PerfDiffAction {
    SaveBaseline { name: String },
    CompareBaseline { name: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfDiffRequest {
    #[serde(default)]
    pub baseline_name: String,
    #[serde(default)]
    pub save_current_as: Option<String>,
    #[serde(default)]
    pub action: Option<PerfDiffAction>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfDiffResponse {
    pub saved_baseline: Option<String>,
    pub report: Option<PerformanceDiffReport>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DevToolsPanelTarget {
    #[default]
    Elements,
    Console,
    Performance,
    Frame,
    Vram,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerformanceSubViewTarget {
    #[default]
    Timeline,
    #[serde(alias = "memory_vram", alias = "memory-vram")]
    MemoryVram,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevToolsNavigateRequest {
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub panel: Option<DevToolsPanelTarget>,
    #[serde(default)]
    pub perf_view: Option<PerformanceSubViewTarget>,
    #[serde(default)]
    pub highlight_node_key: Option<u64>,
    #[serde(default)]
    pub highlight_primitive: Option<u32>,
    #[serde(default)]
    pub capture_id: Option<u64>,
    #[serde(default)]
    pub event_id: Option<u32>,
    #[serde(default)]
    pub pixel: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevToolsNavigateResponse {
    pub open: bool,
    pub panel: DevToolsPanelTarget,
    pub perf_view: PerformanceSubViewTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEntryJson {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub source: String,
    pub level: String,
    pub target: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleQueryRequest {
    #[serde(default)]
    pub since_seq: Option<u64>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub min_level: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub include_ansi: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleQueryResponse {
    pub entries: Vec<ConsoleEntryJson>,
    pub stats: unbound_devtools::DevToolsConsoleStats,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramBudgetDto {
    pub tracked_total_bytes: u64,
    pub pipeline_internal_bytes: u64,
    pub driver_usage_bytes: Option<u64>,
    pub driver_budget_bytes: Option<u64>,
    pub uncategorized_delta_bytes: Option<u64>,
    pub is_software_rasterizer: bool,
    pub availability: MetricAvailability,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramStagingBreakdownDto {
    pub core_staging_bytes: u64,
    pub tile_atlas_staging_bytes: u64,
    pub bc7_atlas_staging_bytes: u64,
    pub video_staging_bytes: u64,
    pub atlas_staging_bytes: u64,
    pub deferred_staging_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramCategorySummaryDto {
    pub category: String,
    pub display_name: String,
    pub bytes: u64,
    pub resource_count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramSubItemDto {
    pub label: String,
    pub pixel_rect: [u32; 4],
    pub uv_rect: [f32; 4],
    pub bytes: u64,
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourceDto {
    pub id: u64,
    pub kind: String,
    pub category: String,
    pub debug_label: Option<String>,
    pub display_name: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub allocation_bytes: u64,
    pub estimated_bytes: u64,
    pub is_estimated_only: bool,
    pub bindless_slot: Option<u32>,
    pub layer_index: Option<u32>,
    pub occupancy_ratio: Option<f32>,
    pub sub_item_count: u32,
    pub previewable: bool,
    pub unsampleable_reason: Option<String>,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_items: Option<Vec<PerfVramSubItemDto>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourcesQuery {
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub include_sub_items: bool,
    #[serde(default)]
    pub resource_id: Option<u64>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourcesResponse {
    pub tracked_total_bytes: u64,
    pub pipeline_internal_bytes: u64,
    pub budget: PerfVramBudgetDto,
    pub staging_breakdown: PerfVramStagingBreakdownDto,
    pub categories: Vec<PerfVramCategorySummaryDto>,
    pub total_resources: usize,
    pub offset: usize,
    pub limit: usize,
    pub resources: Vec<PerfVramResourceDto>,
}

#[must_use]
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return Err("invalid base64 length".to_owned());
    }
    let decode_char = |c: u8| -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte `{}`", c as char)),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks_exact(4) {
        let a = decode_char(chunk[0])?;
        let b = decode_char(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = decode_char(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = decode_char(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        DevToolsNavigateRequest, DevToolsNavigateResponse, DevToolsPanelTarget, PerfDiffAction,
        PerfDiffRequest, PerfDiffResponse, PerfMemoryResponse, PerfRecordStartRequest,
        PerfRecordStartResponse, PerfRecordStopResponse, PerfSnapshotResponse, PerfTlsfSummary,
        PerfVramBudgetDto, PerfVramCategorySummaryDto, PerfVramResourceDto, PerfVramResourcesQuery,
        PerfVramResourcesResponse, PerfVramStagingBreakdownDto, PerfVramSubItemDto,
        PerformanceSubViewTarget,
    };
    use unbound_gpu::{TlsfBlockSegment, TlsfBlockState, TlsfTopologySnapshot};
    use unbound_widgets::{
        MetricAvailability, PerformanceDiffReport, PerformanceMetricDelta,
        PerformanceRecordingSummary, RamLedger, TelemetryMode, VramLedgerSnapshot,
    };

    #[test]
    fn perf_snapshot_and_memory_dtos_roundtrip_json() {
        let snap = PerfSnapshotResponse {
            telemetry_mode: TelemetryMode::Live,
            is_recording: false,
            fps: 59.8,
            fps_1_percent_low: 54.2,
            avg_work_ms: 4.5,
            p95_work_ms: 8.1,
            gpu_total_ms: Some(1.75),
            budget_ms: 16.67,
            dropped_frames: 1,
            visible_primitives: 320,
            recorded_draw_calls: 3,
            indirect_draw_runs: 2,
            ram_working_set_bytes: Some(128 * 1024 * 1024),
            vram_tracked_bytes: 32 * 1024 * 1024,
            vram_availability: MetricAvailability::Available,
            ram_availability: MetricAvailability::Available,
        };
        let encoded = serde_json::to_string(&snap).expect("serialize PerfSnapshotResponse");
        let decoded: PerfSnapshotResponse =
            serde_json::from_str(&encoded).expect("deserialize PerfSnapshotResponse");
        assert_eq!(decoded, snap);

        let topo = TlsfTopologySnapshot {
            generation: 7,
            capacity_bytes: 1024,
            used_bytes: 512,
            quarantined_bytes: 256,
            free_bytes: 256,
            largest_free_bytes: 256,
            block_count: 3,
            free_block_count: 1,
            fragmentation_ratio: 0.0,
            segments: vec![
                TlsfBlockSegment {
                    offset: 0,
                    size: 512,
                    state: TlsfBlockState::Allocated,
                },
                TlsfBlockSegment {
                    offset: 512,
                    size: 256,
                    state: TlsfBlockState::Quarantined,
                },
                TlsfBlockSegment {
                    offset: 768,
                    size: 256,
                    state: TlsfBlockState::Free,
                },
            ],
        };
        let summary = PerfTlsfSummary::from_topology(&topo, 4);
        assert_eq!(summary.buckets.len(), 4);
        assert_eq!(summary.buckets[0].dominant_state, "allocated");
        assert_eq!(summary.buckets[2].dominant_state, "quarantined");
        assert_eq!(summary.buckets[3].dominant_state, "free");

        let mem = PerfMemoryResponse {
            ram: RamLedger::default(),
            vram: VramLedgerSnapshot::default(),
            tlsf: Some(summary),
        };
        let mem_json = serde_json::to_string(&mem).expect("serialize PerfMemoryResponse");
        let mem_decoded: PerfMemoryResponse =
            serde_json::from_str(&mem_json).expect("deserialize PerfMemoryResponse");
        assert_eq!(mem_decoded, mem);
    }

    #[test]
    fn perf_recording_capture_diff_and_devtools_dtos_roundtrip_json() {
        let start_req = PerfRecordStartRequest {
            label: Some("scroll-bench".to_owned()),
        };
        let start_req_rt: PerfRecordStartRequest = serde_json::from_str(
            &serde_json::to_string(&start_req).expect("serialize PerfRecordStartRequest"),
        )
        .expect("deserialize PerfRecordStartRequest");
        assert_eq!(start_req_rt, start_req);

        let start_resp = PerfRecordStartResponse {
            recording: true,
            started_at_ms: 1234.5,
            label: Some("scroll-bench".to_owned()),
        };
        let start_resp_rt: PerfRecordStartResponse = serde_json::from_str(
            &serde_json::to_string(&start_resp).expect("serialize PerfRecordStartResponse"),
        )
        .expect("deserialize PerfRecordStartResponse");
        assert_eq!(start_resp_rt, start_resp);

        let stop_resp = PerfRecordStopResponse {
            summary: Some(PerformanceRecordingSummary {
                label: Some("scroll-bench".to_owned()),
                frame_count: 120,
                active_frame_count: 118,
                dropped_frame_count: 2,
                ..PerformanceRecordingSummary::default()
            }),
        };
        let stop_resp_rt: PerfRecordStopResponse = serde_json::from_str(
            &serde_json::to_string(&stop_resp).expect("serialize PerfRecordStopResponse"),
        )
        .expect("deserialize PerfRecordStopResponse");
        assert_eq!(stop_resp_rt, stop_resp);

        let diff_req = PerfDiffRequest {
            baseline_name: "before-opt".to_owned(),
            save_current_as: Some("after-opt".to_owned()),
            action: Some(PerfDiffAction::CompareBaseline {
                name: "before-opt".to_owned(),
            }),
        };
        let diff_req_rt: PerfDiffRequest = serde_json::from_str(
            &serde_json::to_string(&diff_req).expect("serialize PerfDiffRequest"),
        )
        .expect("deserialize PerfDiffRequest");
        assert_eq!(diff_req_rt, diff_req);

        let diff_resp = PerfDiffResponse {
            saved_baseline: Some("after-opt".to_owned()),
            report: Some(PerformanceDiffReport {
                baseline_name: "before-opt".to_owned(),
                fps: PerformanceMetricDelta::compute(60.0, 120.0),
                ..PerformanceDiffReport::default()
            }),
        };
        let diff_resp_rt: PerfDiffResponse = serde_json::from_str(
            &serde_json::to_string(&diff_resp).expect("serialize PerfDiffResponse"),
        )
        .expect("deserialize PerfDiffResponse");
        assert_eq!(diff_resp_rt, diff_resp);

        let nav_req = DevToolsNavigateRequest {
            open: Some(true),
            panel: Some(DevToolsPanelTarget::Frame),
            perf_view: Some(PerformanceSubViewTarget::MemoryVram),
            highlight_node_key: Some(99),
            highlight_primitive: Some(7),
            capture_id: Some(12),
            event_id: Some(3),
            pixel: Some([64, 48]),
        };
        let nav_req_rt: DevToolsNavigateRequest = serde_json::from_str(
            &serde_json::to_string(&nav_req).expect("serialize DevToolsNavigateRequest"),
        )
        .expect("deserialize DevToolsNavigateRequest");
        assert_eq!(nav_req_rt, nav_req);

        let nav_resp = DevToolsNavigateResponse {
            open: true,
            panel: DevToolsPanelTarget::Frame,
            perf_view: PerformanceSubViewTarget::Timeline,
            window_id: Some(1),
            capture_id: Some(12),
            event_id: Some(3),
            pixel: Some([64, 48]),
        };
        let nav_resp_rt: DevToolsNavigateResponse = serde_json::from_str(
            &serde_json::to_string(&nav_resp).expect("serialize DevToolsNavigateResponse"),
        )
        .expect("deserialize DevToolsNavigateResponse");
        assert_eq!(nav_resp_rt, nav_resp);

        let nav_vram = DevToolsNavigateRequest {
            open: Some(true),
            panel: Some(DevToolsPanelTarget::Vram),
            ..DevToolsNavigateRequest::default()
        };
        let nav_vram_json =
            serde_json::to_string(&nav_vram).expect("serialize DevToolsNavigateRequest vram");
        assert!(nav_vram_json.contains(r#""panel":"vram""#));
        let nav_vram_rt: DevToolsNavigateRequest =
            serde_json::from_str(&nav_vram_json).expect("deserialize DevToolsNavigateRequest vram");
        assert_eq!(nav_vram_rt, nav_vram);

        let vram_query = PerfVramResourcesQuery {
            category: Some("ExternalTexture".to_owned()),
            include_sub_items: true,
            resource_id: Some(42),
            offset: 10,
            limit: Some(50),
        };
        let vram_query_rt: PerfVramResourcesQuery = serde_json::from_str(
            &serde_json::to_string(&vram_query).expect("serialize PerfVramResourcesQuery"),
        )
        .expect("deserialize PerfVramResourcesQuery");
        assert_eq!(vram_query_rt, vram_query);

        let vram_resp = PerfVramResourcesResponse {
            tracked_total_bytes: 4096,
            pipeline_internal_bytes: 1024,
            budget: PerfVramBudgetDto {
                tracked_total_bytes: 4096,
                pipeline_internal_bytes: 1024,
                driver_usage_bytes: None,
                driver_budget_bytes: None,
                uncategorized_delta_bytes: None,
                is_software_rasterizer: true,
                availability: MetricAvailability::unavailable("software_rasterizer"),
            },
            staging_breakdown: PerfVramStagingBreakdownDto {
                core_staging_bytes: 256,
                deferred_staging_bytes: 128,
                total_bytes: 256,
                ..PerfVramStagingBreakdownDto::default()
            },
            categories: vec![PerfVramCategorySummaryDto {
                category: "ExternalTexture".to_owned(),
                display_name: "External Texture".to_owned(),
                bytes: 4096,
                resource_count: 1,
            }],
            total_resources: 1,
            offset: 0,
            limit: 200,
            resources: vec![PerfVramResourceDto {
                id: 7,
                kind: "ExternalTexture".to_owned(),
                category: "ExternalTexture".to_owned(),
                debug_label: Some("hero_albedo".to_owned()),
                display_name: "hero_albedo".to_owned(),
                format: "R8G8B8A8_UNORM".to_owned(),
                width: 32,
                height: 32,
                allocation_bytes: 4096,
                estimated_bytes: 4096,
                is_estimated_only: false,
                bindless_slot: Some(48),
                layer_index: None,
                occupancy_ratio: None,
                sub_item_count: 1,
                previewable: true,
                unsampleable_reason: None,
                generation: 1,
                sub_items: Some(vec![PerfVramSubItemDto {
                    label: "tile-0".to_owned(),
                    pixel_rect: [0, 0, 32, 32],
                    uv_rect: [0.0, 0.0, 1.0, 1.0],
                    bytes: 4096,
                    meta: "RGBA8".to_owned(),
                }]),
            }],
        };
        let vram_resp_rt: PerfVramResourcesResponse = serde_json::from_str(
            &serde_json::to_string(&vram_resp).expect("serialize PerfVramResourcesResponse"),
        )
        .expect("deserialize PerfVramResourcesResponse");
        assert_eq!(vram_resp_rt, vram_resp);

        assert_eq!(super::JSON_RPC_ERR_REVISION_CONFLICT, -32009);
        let cap_err = super::CapabilityErrorPayload {
            code: "revision_conflict".to_owned(),
            error: "stale revision".to_owned(),
            json_rpc_code: super::JSON_RPC_ERR_REVISION_CONFLICT,
            retryable: true,
            details: Some(serde_json::json!({ "expected": 1, "actual": 2 })),
        };
        let cap_err_rt: super::CapabilityErrorPayload = serde_json::from_str(
            &serde_json::to_string(&cap_err).expect("serialize CapabilityErrorPayload"),
        )
        .expect("deserialize CapabilityErrorPayload");
        assert_eq!(cap_err_rt, cap_err);
    }
}
