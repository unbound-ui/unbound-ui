use serde::{Deserialize, Serialize};
use unbound_gpu::capture::{
    CaptureMode, DiagnosticViewMode, DualLayerEpoch, GpuMetricAvailability,
};

pub const RENDER_CAPTURE_SUMMARY_MAX_BYTES: usize = 8 * 1024;

pub const RENDER_LIST_EVENTS_MAX_LIMIT: usize = 200;

pub const RENDER_INSPECT_PRIMITIVES_MAX_LIMIT: usize = 50;

pub const RENDER_PIXEL_HISTORY_MAX_ENTRIES: usize = 128;

pub const RENDER_READBACK_INLINE_MAX_DIM: u32 = 512;

pub const ERR_CODE_WINDOW_NOT_RENDERABLE: &str = "WINDOW_NOT_RENDERABLE";

pub const ERR_CODE_CAPTURE_EXPIRED: &str = "CAPTURE_EXPIRED";

pub const ERR_CODE_CAPTURE_WINDOW_MISMATCH: &str = "CAPTURE_WINDOW_MISMATCH";

pub const ERR_CODE_CAPTURE_ABORTED_RESIZE: &str = "CAPTURE_ABORTED_RESIZE";

pub const ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST: &str = "CAPTURE_ABORTED_DEVICE_LOST";

pub const ERR_CODE_INCLUDE_DEVTOOLS_FORBIDDEN: &str = "INCLUDE_DEVTOOLS_FORBIDDEN";

pub const ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE: &str =
    unbound_mcp::CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE;

pub const ERR_CODE_PIXEL_OUT_OF_BOUNDS: &str = "PIXEL_OUT_OF_BOUNDS";

pub const ERR_CODE_EVENT_NOT_FOUND: &str = "EVENT_NOT_FOUND";

pub const ERR_CODE_CAPTURE_TIMEOUT: &str = "CAPTURE_TIMEOUT";

pub const CAPABILITY_THEME_VERIFY_VISUAL: &str = "theme.verify_visual";

pub const ERR_CODE_THEME_VERIFY_L1_BLOCKED: &str = "THEME_VERIFY_L1_BLOCKED";

pub const ERR_CODE_THEME_VERIFY_HEADLESS_UNAVAILABLE: &str = "THEME_VERIFY_HEADLESS_UNAVAILABLE";

pub const THEME_VERIFY_DEFAULT_MAX_DIM: u32 = 1024;

pub const THEME_VERIFY_MAX_DIM_LIMIT: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoldenBackdrop {
    DarkSolid,
    LightSolid,
    HighNoise,
}

impl GoldenBackdrop {
    pub const ALL: [Self; 3] = [Self::DarkSolid, Self::LightSolid, Self::HighNoise];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DarkSolid => "dark_solid",
            Self::LightSolid => "light_solid",
            Self::HighNoise => "high_noise",
        }
    }

    #[must_use]
    pub const fn solid_rgba8(self) -> Option<[u8; 4]> {
        match self {
            Self::DarkSolid => Some([0x12, 0x12, 0x16, 0xFF]),
            Self::LightSolid => Some([0xF4, 0xF5, 0xF7, 0xFF]),
            Self::HighNoise => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVerifyBackdropMode {
    GoldenMatrix,
    LiveDesktop,
}

impl ThemeVerifyBackdropMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoldenMatrix => "golden_matrix",
            Self::LiveDesktop => "live_desktop",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVerifyScope {
    #[default]
    Window,
    Desktop,
}

impl ThemeVerifyScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Desktop => "desktop",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeVerifyOutputFormat {
    #[default]
    InlinePng,
    PngPath,
    StatsOnly,
}

fn default_theme_verify_backdrops() -> Vec<GoldenBackdrop> {
    GoldenBackdrop::ALL.to_vec()
}

const fn default_theme_verify_max_dim() -> u32 {
    THEME_VERIFY_DEFAULT_MAX_DIM
}

const fn default_require_l1_pass() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeVerifyVisualRequest {
    #[serde(default = "default_theme_verify_backdrops")]
    pub backdrops: Vec<GoldenBackdrop>,
    #[serde(default)]
    pub scope: ThemeVerifyScope,
    #[serde(default = "default_theme_verify_max_dim")]
    pub max_dim: u32,
    #[serde(default = "default_require_l1_pass")]
    pub require_l1_pass: bool,
    #[serde(default)]
    pub output_format: ThemeVerifyOutputFormat,
    #[serde(default)]
    pub output_dir: Option<String>,
}

impl Default for ThemeVerifyVisualRequest {
    fn default() -> Self {
        Self {
            backdrops: default_theme_verify_backdrops(),
            scope: ThemeVerifyScope::Window,
            max_dim: default_theme_verify_max_dim(),
            require_l1_pass: default_require_l1_pass(),
            output_format: ThemeVerifyOutputFormat::InlinePng,
            output_dir: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeVerifyFrameStatsDto {
    pub mean: [f32; 4],
    pub non_zero_ratio: f64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeVerifyFrameDto {
    pub backdrop: String,
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub png_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub stats: ThemeVerifyFrameStatsDto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeVerifyVisualResponse {
    pub revision: u64,
    pub l1_passed: bool,
    pub backdrop_mode: ThemeVerifyBackdropMode,
    pub scope: ThemeVerifyScope,
    pub force_instant_applied: bool,
    pub force_active_appearance_applied: bool,
    pub effective_max_dim: u32,
    pub frames: Vec<ThemeVerifyFrameDto>,
}

#[must_use]
pub fn downsample_rgba8_to_limit(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_dim: u32,
) -> (u32, u32, Vec<u8>) {
    let clamped_max = max_dim.clamp(1, THEME_VERIFY_MAX_DIM_LIMIT);
    if width == 0 || height == 0 {
        return (0, 0, Vec::new());
    }
    if width <= clamped_max && height <= clamped_max {
        return (width, height, rgba.to_vec());
    }
    let scale = (f64::from(clamped_max) / f64::from(width.max(height))).min(1.0);
    let out_w = ((f64::from(width) * scale).round() as u32).clamp(1, clamped_max);
    let out_h = ((f64::from(height) * scale).round() as u32).clamp(1, clamped_max);
    let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    for y in 0..out_h {
        let src_y = ((u64::from(y) * u64::from(height)) / u64::from(out_h))
            .min(u64::from(height.saturating_sub(1))) as usize;
        for x in 0..out_w {
            let src_x = ((u64::from(x) * u64::from(width)) / u64::from(out_w))
                .min(u64::from(width.saturating_sub(1))) as usize;
            let src_i = (src_y * (width as usize) + src_x) * 4;
            let dst_i = ((y as usize) * (out_w as usize) + (x as usize)) * 4;
            if let Some(px) = rgba.get(src_i..src_i + 4) {
                out[dst_i..dst_i + 4].copy_from_slice(px);
            }
        }
    }
    (out_w, out_h, out)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderErrorPayload {
    pub code: String,
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_capture_ids: Option<Vec<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_window_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_window_id: Option<u64>,
}

impl RenderErrorPayload {
    #[must_use]
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        let code = code.into();
        let detail = detail.into();
        let error = if detail.starts_with(&code) {
            detail
        } else {
            format!("{code}: {detail}")
        };
        Self {
            code,
            error,
            window_id: None,
            capture_id: None,
            active_capture_ids: None,
            expected_window_id: None,
            requested_window_id: None,
        }
    }

    #[must_use]
    pub fn capture_expired(
        window_id: Option<u64>,
        capture_id: u64,
        active_capture_ids: Vec<u64>,
    ) -> Self {
        let mut payload = Self::new(
            ERR_CODE_CAPTURE_EXPIRED,
            format!(
                "capture_id={capture_id} is expired or not found (activeCaptureIds={active_capture_ids:?})"
            ),
        );
        payload.window_id = window_id;
        payload.capture_id = Some(capture_id);
        payload.active_capture_ids = Some(active_capture_ids);
        payload
    }

    #[must_use]
    pub fn capture_window_mismatch(
        capture_id: u64,
        expected_window_id: u64,
        requested_window_id: u64,
    ) -> Self {
        let mut payload = Self::new(
            ERR_CODE_CAPTURE_WINDOW_MISMATCH,
            format!(
                "capture_id={capture_id} belongs to window {expected_window_id}, not window {requested_window_id}"
            ),
        );
        payload.capture_id = Some(capture_id);
        payload.expected_window_id = Some(expected_window_id);
        payload.requested_window_id = Some(requested_window_id);
        payload
    }

    #[must_use]
    pub fn from_store_error(
        window_id: Option<u64>,
        err: &crate::render_capture_store::RenderCaptureError,
    ) -> Self {
        use crate::render_capture_store::RenderCaptureError;
        match err {
            RenderCaptureError::CaptureExpired {
                capture_id,
                active_capture_ids,
            } => Self::capture_expired(window_id, *capture_id, active_capture_ids.clone()),
            RenderCaptureError::CaptureWindowMismatch {
                capture_id,
                expected_window,
                actual_window,
            } => {
                let mut payload = Self::new(err.code(), err.to_string());
                payload.capture_id = Some(*capture_id);
                payload.expected_window_id = expected_window.parse::<u64>().ok();
                payload.requested_window_id = actual_window.parse::<u64>().ok();
                payload
            }
            _ => {
                let mut payload = Self::new(err.code(), err.to_string());
                payload.window_id = window_id;
                payload
            }
        }
    }

    #[must_use]
    pub fn http_status(&self) -> (u16, &'static str) {
        match self.code.as_str() {
            ERR_CODE_INCLUDE_DEVTOOLS_FORBIDDEN | ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE => {
                (403, "Forbidden")
            }
            ERR_CODE_CAPTURE_EXPIRED | ERR_CODE_EVENT_NOT_FOUND => (404, "Not Found"),
            ERR_CODE_CAPTURE_WINDOW_MISMATCH
            | ERR_CODE_CAPTURE_ABORTED_RESIZE
            | ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST
            | ERR_CODE_WINDOW_NOT_RENDERABLE => (409, "Conflict"),
            ERR_CODE_CAPTURE_TIMEOUT => (504, "Gateway Timeout"),
            _ => (400, "Bad Request"),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEpochDto {
    pub device_epoch: u64,
    pub surface_epoch: u64,
}

impl From<DualLayerEpoch> for RenderEpochDto {
    fn from(value: DualLayerEpoch) -> Self {
        Self {
            device_epoch: value.device_epoch,
            surface_epoch: value.surface_epoch,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderCaptureModeTarget {
    #[serde(alias = "timingOnly", alias = "timing-only")]
    TimingOnly,
    #[default]
    Inspect,
}

impl RenderCaptureModeTarget {
    #[must_use]
    pub const fn to_gpu_mode(self) -> CaptureMode {
        match self {
            Self::TimingOnly => CaptureMode::TimingOnly,
            Self::Inspect => CaptureMode::Inspect,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TimingOnly => "timing_only",
            Self::Inspect => "inspect",
        }
    }
}

#[must_use]
pub const fn capture_mode_str(mode: CaptureMode) -> &'static str {
    match mode {
        CaptureMode::Off => "off",
        CaptureMode::TimingOnly => "timing_only",
        CaptureMode::Inspect => "inspect",
    }
}

#[must_use]
pub const fn gpu_availability_str(avail: GpuMetricAvailability) -> &'static str {
    match avail {
        GpuMetricAvailability::Available => "available",
        GpuMetricAvailability::Unavailable => "unavailable",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureApiRequest {
    #[serde(default)]
    pub mode: RenderCaptureModeTarget,
    #[serde(default)]
    pub include_devtools: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPassBriefDto {
    pub event_id: u32,
    pub name: String,
    pub kind: String,
    pub gpu_ms: Option<f32>,
    pub primitive_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indirect_draw_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureSummaryResponse {
    pub window_id: u64,
    pub capture_id: u64,
    pub schema_version: u32,
    pub mode: String,
    pub frame_index: u64,
    pub viewport_extent: [u32; 2],
    pub gpu_timing_availability: String,
    pub total_gpu_ms: Option<f32>,
    pub total_events: usize,
    pub total_indirect_draws: Option<u32>,
    pub rt_snapshot_count: usize,
    pub rt_snapshot_bytes: u64,
    pub include_devtools: bool,
    pub epoch: RenderEpochDto,
    pub warnings: Vec<String>,
    pub top_passes: Vec<RenderPassBriefDto>,
}

impl RenderCaptureSummaryResponse {
    pub fn enforce_size_budget(&mut self) {
        while serde_json::to_vec(self)
            .map(|v| v.len())
            .unwrap_or(usize::MAX)
            > RENDER_CAPTURE_SUMMARY_MAX_BYTES
        {
            if !self.top_passes.is_empty() {
                self.top_passes.pop();
            } else if self.warnings.len() > 1 {
                self.warnings.pop();
            } else {
                break;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureEntryDto {
    pub capture_id: u64,
    pub mode: String,
    pub frame_index: u64,
    pub viewport_extent: [u32; 2],
    pub gpu_timing_availability: String,
    pub rt_snapshot_bytes: u64,
    pub event_count: usize,
    pub pinned: bool,
    pub viewport_resized_since_capture: bool,
    pub include_devtools: bool,
    pub ttl_remaining_secs: u64,
    pub epoch: RenderEpochDto,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListCapturesResponse {
    pub window_id: u64,
    pub epoch: RenderEpochDto,
    pub total_bytes: u64,
    pub max_bytes: u64,
    pub max_captures: usize,
    pub captures: Vec<RenderCaptureEntryDto>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListEventsRequest {
    pub capture_id: u64,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub parent_id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEventSummaryDto {
    pub event_id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub kind: String,
    pub gpu_ms: Option<f32>,
    pub primitive_start: u32,
    pub primitive_count: u32,
    pub indirect_draw_count: Option<u32>,
    pub visible_primitives: Option<u32>,
    pub rt_snapshot_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListEventsResponse {
    pub window_id: u64,
    pub capture_id: u64,
    pub total_events: usize,
    pub offset: usize,
    pub limit: usize,
    pub has_more: bool,
    pub timestamps_truncated: bool,
    pub events: Vec<RenderEventSummaryDto>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInspectEventRequest {
    pub capture_id: u64,
    pub event_id: u32,
    #[serde(default)]
    pub include_primitives: bool,
    #[serde(default)]
    pub primitive_offset: usize,
    #[serde(default)]
    pub primitive_limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderIndirectCommandDto {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEventPipelineDto {
    pub kind: String,
    pub start_mark: Option<u32>,
    pub end_mark: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_z: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_z: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_z: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indirect_draw_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_primitives: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indirect_commands: Vec<RenderIndirectCommandDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRtSnapshotDto {
    pub snapshot_index: usize,
    pub anchor: String,
    pub event_id: u32,
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub is_depth: bool,
    pub allocation_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderExternalResourceDto {
    pub slot: u32,
    pub label: String,
    pub generation: u64,
    pub content_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPrimitiveDto {
    pub index: u32,
    pub prim_type: u8,
    pub blend_mode: u8,
    pub local_pos: [f32; 2],
    pub local_size: [f32; 2],
    pub clip_index: u32,
    pub transform_index: u32,
    pub z_index: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPrimitivePageDto {
    pub offset: usize,
    pub limit: usize,
    pub total: usize,
    pub has_more: bool,
    pub items: Vec<RenderPrimitiveDto>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInspectEventResponse {
    pub window_id: u64,
    pub capture_id: u64,
    pub event: RenderEventSummaryDto,
    pub pipeline: RenderEventPipelineDto,
    pub resources: Vec<RenderRtSnapshotDto>,
    pub external_resources: Vec<RenderExternalResourceDto>,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitives: Option<RenderPrimitivePageDto>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryRequest {
    pub capture_id: u64,
    pub x: u32,
    pub y: u32,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryEntryDto {
    pub event_id: u32,
    pub kind: String,
    pub before_rgba: [f32; 4],
    pub after_rgba: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitive_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_z: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryResponse {
    pub window_id: u64,
    pub capture_id: u64,
    pub host_pixel: [u32; 2],
    pub scene_pixel: [u32; 2],
    pub host_offset_px: [u32; 2],
    pub host_viewport_extent: [u32; 2],
    pub viewport_extent: [u32; 2],
    pub total_entries: usize,
    pub truncated: bool,
    pub entries: Vec<RenderPixelHistoryEntryDto>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderReadbackFormat {
    #[default]
    #[serde(alias = "pngPath", alias = "png-path")]
    PngPath,
    #[serde(alias = "inlinePng", alias = "inline-png")]
    InlinePng,
    #[serde(alias = "statsOnly", alias = "stats-only")]
    StatsOnly,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackTargetRequest {
    pub capture_id: u64,
    #[serde(default)]
    pub event_id: Option<u32>,
    #[serde(default)]
    pub snapshot_index: Option<usize>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub format: RenderReadbackFormat,
    #[serde(default)]
    pub max_dim: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackStatsDto {
    pub width: u32,
    pub height: u32,
    pub is_depth: bool,
    pub min: [f32; 4],
    pub max: [f32; 4],
    pub mean: [f32; 4],
    pub non_zero_ratio: f64,
    pub nan_inf_count: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackTargetResponse {
    pub window_id: u64,
    pub capture_id: u64,
    pub event_id: Option<u32>,
    pub snapshot_index: Option<usize>,
    pub format: RenderReadbackFormat,
    pub stats: RenderReadbackStatsDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_png_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_height: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDiffCapturesRequest {
    #[serde(alias = "a", alias = "base")]
    pub base_capture_id: u64,
    #[serde(alias = "b", alias = "target")]
    pub target_capture_id: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPassDiffDto {
    pub name: String,
    pub kind: String,
    pub base_gpu_ms: Option<f32>,
    pub target_gpu_ms: Option<f32>,
    pub delta_gpu_ms: Option<f32>,
    pub base_primitives: u64,
    pub target_primitives: u64,
    pub delta_primitives: i64,
    pub base_indirect_draws: Option<u32>,
    pub target_indirect_draws: Option<u32>,
    pub delta_indirect_draws: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDiffCapturesResponse {
    pub window_id: u64,
    #[serde(alias = "a", alias = "base")]
    pub base_capture_id: u64,
    #[serde(alias = "b", alias = "target")]
    pub target_capture_id: u64,
    pub base_total_gpu_ms: Option<f32>,
    pub target_total_gpu_ms: Option<f32>,
    pub delta_total_gpu_ms: Option<f32>,
    pub base_event_count: usize,
    pub target_event_count: usize,
    pub delta_event_count: i64,
    pub base_total_primitives: u64,
    pub target_total_primitives: u64,
    pub delta_total_primitives: i64,
    pub base_indirect_draws: Option<u32>,
    pub target_indirect_draws: Option<u32>,
    pub delta_indirect_draws: Option<i64>,
    pub base_rt_snapshot_bytes: u64,
    pub target_rt_snapshot_bytes: u64,
    pub delta_rt_snapshot_bytes: i64,
    pub added_passes: Vec<String>,
    pub removed_passes: Vec<String>,
    pub pass_diffs: Vec<RenderPassDiffDto>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderDiagnosticModeTarget {
    #[default]
    Normal,
    Overdraw,
    Wireframe,
    #[serde(alias = "clipBounds", alias = "clip-bounds")]
    ClipBounds,
    #[serde(alias = "opaqueCore", alias = "opaque-core")]
    OpaqueCore,
    #[serde(alias = "passIsolation", alias = "pass-isolation")]
    PassIsolation,
}

impl RenderDiagnosticModeTarget {
    #[must_use]
    pub const fn to_gpu_mode(self, pass_index: Option<u32>) -> DiagnosticViewMode {
        match self {
            Self::Normal => DiagnosticViewMode::Normal,
            Self::Overdraw => DiagnosticViewMode::Overdraw,
            Self::Wireframe => DiagnosticViewMode::Wireframe,
            Self::ClipBounds => DiagnosticViewMode::ClipBounds,
            Self::OpaqueCore => DiagnosticViewMode::OpaqueCore,
            Self::PassIsolation => DiagnosticViewMode::PassIsolation {
                pass_index: match pass_index {
                    Some(idx) => idx,
                    None => 0,
                },
            },
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Overdraw => "overdraw",
            Self::Wireframe => "wireframe",
            Self::ClipBounds => "clip_bounds",
            Self::OpaqueCore => "opaque_core",
            Self::PassIsolation => "pass_isolation",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSetDiagnosticModeRequest {
    #[serde(default)]
    pub mode: RenderDiagnosticModeTarget,
    #[serde(default)]
    pub pass_index: Option<u32>,
    #[serde(default)]
    pub surface: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSetDiagnosticModeResponse {
    pub window_id: u64,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_index: Option<u32>,
    pub surface: String,
}

#[must_use]
pub fn compute_rgba8_readback_stats(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> RenderReadbackStatsDto {
    let sha256 = sha256_hex(rgba);
    let pixel_count = rgba.len() / 4;
    if pixel_count == 0 {
        return RenderReadbackStatsDto {
            width,
            height,
            is_depth: false,
            min: [0.0; 4],
            max: [0.0; 4],
            mean: [0.0; 4],
            non_zero_ratio: 0.0,
            nan_inf_count: 0,
            sha256,
        };
    }

    let mut min = [f32::INFINITY; 4];
    let mut max = [f32::NEG_INFINITY; 4];
    let mut sum = [0.0f64; 4];
    let mut non_zero: u64 = 0;

    for px in rgba.chunks_exact(4) {
        if px[0] != 0 || px[1] != 0 || px[2] != 0 || px[3] != 0 {
            non_zero += 1;
        }
        for c in 0..4 {
            let v = f32::from(px[c]) / 255.0;
            if v < min[c] {
                min[c] = v;
            }
            if v > max[c] {
                max[c] = v;
            }
            sum[c] += f64::from(v);
        }
    }

    let denom = pixel_count as f64;
    RenderReadbackStatsDto {
        width,
        height,
        is_depth: false,
        min,
        max,
        mean: [
            (sum[0] / denom) as f32,
            (sum[1] / denom) as f32,
            (sum[2] / denom) as f32,
            (sum[3] / denom) as f32,
        ],
        non_zero_ratio: non_zero as f64 / denom,
        nan_inf_count: 0,
        sha256,
    }
}

#[must_use]
pub fn compute_depth_f32_readback_stats(
    width: u32,
    height: u32,
    depths: &[f32],
) -> RenderReadbackStatsDto {
    let mut raw_bytes = Vec::with_capacity(depths.len().saturating_mul(4));
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut sum_v = 0.0f64;
    let mut finite_count: u64 = 0;
    let mut non_zero: u64 = 0;
    let mut nan_inf_count: u64 = 0;

    for &d in depths {
        raw_bytes.extend_from_slice(&d.to_le_bytes());
        if !d.is_finite() {
            nan_inf_count += 1;
            continue;
        }
        finite_count += 1;
        if d != 0.0 {
            non_zero += 1;
        }
        if d < min_v {
            min_v = d;
        }
        if d > max_v {
            max_v = d;
        }
        sum_v += f64::from(d);
    }

    let sha256 = sha256_hex(&raw_bytes);
    if finite_count == 0 {
        return RenderReadbackStatsDto {
            width,
            height,
            is_depth: true,
            min: [0.0, 0.0, 0.0, 1.0],
            max: [0.0, 0.0, 0.0, 1.0],
            mean: [0.0, 0.0, 0.0, 1.0],
            non_zero_ratio: 0.0,
            nan_inf_count,
            sha256,
        };
    }

    let mean_v = (sum_v / finite_count as f64) as f32;
    let total = depths.len().max(1) as f64;
    RenderReadbackStatsDto {
        width,
        height,
        is_depth: true,
        min: [min_v, min_v, min_v, 1.0],
        max: [max_v, max_v, max_v, 1.0],
        mean: [mean_v, mean_v, mean_v, 1.0],
        non_zero_ratio: non_zero as f64 / total,
        nan_inf_count,
        sha256,
    }
}

#[must_use]
pub fn downsample_rgba8_to_max_dim(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_dim: u32,
) -> (u32, u32, Vec<u8>) {
    let clamped_max = max_dim.clamp(1, RENDER_READBACK_INLINE_MAX_DIM);
    if width == 0
        || height == 0
        || rgba.len()
            < (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4)
    {
        return (width.min(clamped_max), height.min(clamped_max), Vec::new());
    }
    let max_side = width.max(height);
    if max_side <= clamped_max {
        return (width, height, rgba.to_vec());
    }
    let scale = f64::from(clamped_max) / f64::from(max_side);
    let dst_w = ((f64::from(width) * scale).round() as u32).clamp(1, clamped_max);
    let dst_h = ((f64::from(height) * scale).round() as u32).clamp(1, clamped_max);
    let mut out = vec![
        0u8;
        (dst_w as usize)
            .saturating_mul(dst_h as usize)
            .saturating_mul(4)
    ];
    for y in 0..dst_h {
        let src_y = (u64::from(y) * u64::from(height) / u64::from(dst_h)) as u32;
        for x in 0..dst_w {
            let src_x = (u64::from(x) * u64::from(width) / u64::from(dst_w)) as u32;
            let src_idx = ((src_y as usize) * (width as usize) + (src_x as usize)) * 4;
            let dst_idx = ((y as usize) * (dst_w as usize) + (x as usize)) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&rgba[src_idx..src_idx + 4]);
        }
    }
    (dst_w, dst_h, out)
}

#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::{
        RENDER_CAPTURE_SUMMARY_MAX_BYTES, RENDER_READBACK_INLINE_MAX_DIM,
        RenderCaptureSummaryResponse, RenderEpochDto, RenderPassBriefDto,
        compute_depth_f32_readback_stats, compute_rgba8_readback_stats,
        downsample_rgba8_to_max_dim, sha256_hex,
    };

    #[test]
    fn sha256_matches_nist_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn readback_stats_and_downsample_enforce_bounds() {
        let rgba = vec![0, 0, 0, 0, 255, 128, 0, 255];
        let stats = compute_rgba8_readback_stats(2, 1, &rgba);
        assert_eq!(stats.non_zero_ratio, 0.5);
        assert_eq!(stats.nan_inf_count, 0);
        assert_eq!(stats.sha256.len(), 64);

        let depths = [0.0f32, 0.5, f32::NAN, f32::INFINITY];
        let dstats = compute_depth_f32_readback_stats(2, 2, &depths);
        assert_eq!(dstats.nan_inf_count, 2);
        assert!((dstats.max[0] - 0.5).abs() < 1e-6);

        let large = vec![255u8; 1024 * 512 * 4];
        let (dw, dh, out) = downsample_rgba8_to_max_dim(1024, 512, &large, 2048);
        assert!(dw <= RENDER_READBACK_INLINE_MAX_DIM);
        assert!(dh <= RENDER_READBACK_INLINE_MAX_DIM);
        assert_eq!((dw, dh), (512, 256));
        assert_eq!(out.len(), (dw * dh * 4) as usize);
    }

    #[test]
    fn capture_summary_budget_trims_to_8kib() {
        let mut summary = RenderCaptureSummaryResponse {
            window_id: 1,
            capture_id: 42,
            schema_version: 1,
            mode: "inspect".to_owned(),
            frame_index: 10,
            viewport_extent: [1920, 1080],
            gpu_timing_availability: "available".to_owned(),
            total_gpu_ms: Some(1.25),
            total_events: 500,
            total_indirect_draws: Some(8),
            rt_snapshot_count: 2,
            rt_snapshot_bytes: 16 * 1024 * 1024,
            include_devtools: false,
            epoch: RenderEpochDto {
                device_epoch: 0,
                surface_epoch: 0,
            },
            warnings: vec!["timestamps_truncated".to_owned()],
            top_passes: (0..200)
                .map(|i| RenderPassBriefDto {
                    event_id: i,
                    name: format!("very-long-render-pass-name-{i:04}"),
                    kind: "ui_pass".to_owned(),
                    gpu_ms: Some(0.1),
                    primitive_count: 100,
                    indirect_draw_count: Some(1),
                })
                .collect(),
        };
        summary.enforce_size_budget();
        let bytes = serde_json::to_vec(&summary).expect("serialize summary");
        assert!(bytes.len() <= RENDER_CAPTURE_SUMMARY_MAX_BYTES);
    }

    #[test]
    fn theme_verify_visual_request_defaults_and_golden_backdrops() {
        let parsed: super::ThemeVerifyVisualRequest =
            serde_json::from_str("{}").expect("default theme verify request");
        assert_eq!(parsed.backdrops, super::GoldenBackdrop::ALL.to_vec());
        assert_eq!(parsed.scope, super::ThemeVerifyScope::Window);
        assert_eq!(parsed.max_dim, super::THEME_VERIFY_DEFAULT_MAX_DIM);
        assert!(parsed.require_l1_pass);
        assert_eq!(
            parsed.output_format,
            super::ThemeVerifyOutputFormat::InlinePng
        );
        assert_eq!(
            super::GoldenBackdrop::DarkSolid.solid_rgba8(),
            Some([0x12, 0x12, 0x16, 0xFF])
        );
        assert_eq!(
            super::GoldenBackdrop::LightSolid.solid_rgba8(),
            Some([0xF4, 0xF5, 0xF7, 0xFF])
        );
        assert_eq!(super::GoldenBackdrop::HighNoise.solid_rgba8(), None);

        let rgba = vec![200u8; 1600 * 800 * 4];
        let (w, h, out) = super::downsample_rgba8_to_limit(1600, 800, &rgba, 1024);
        assert_eq!((w, h), (1024, 512));
        assert_eq!(out.len(), (w * h * 4) as usize);
    }
}
