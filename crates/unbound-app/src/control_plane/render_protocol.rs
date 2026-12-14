//! 一等公民 `render_*` 两阶段渲染管线调试协议 DTO、边界常量与确定性工具函数（ADR-0116 / #1502）。
//!
//! 为 MCP、REST（`/render/*`）与 CLI（`ctl render <subcmd>`）三端提供 100% 对等的数据契约：
//! - 阶段一 `render_capture` 严格约束 `<= 8 KiB` 摘要输出；
//! - 阶段二 `render_list_events`（`<= 200`）、`render_inspect_event`（图元 `<= 50`）、
//!   `render_pixel_history`（`<= 128`）、`render_readback_target`（`inline_png` `maxDim <= 512`）、
//!   `render_diff_captures` 与 `render_set_diagnostic_mode`；
//! - 统一 5 类确定性错误码与结构化错误载荷。

use serde::{Deserialize, Serialize};
use unbound_gpu::capture::{
    CaptureMode, DiagnosticViewMode, DualLayerEpoch, GpuMetricAvailability,
};

/// 阶段一 `render_capture` 响应 JSON 体积硬上限（8 KiB）。
pub const RENDER_CAPTURE_SUMMARY_MAX_BYTES: usize = 8 * 1024;

/// `render_list_events` 单页最大返回事件条数。
pub const RENDER_LIST_EVENTS_MAX_LIMIT: usize = 200;

/// `render_inspect_event` 单页最大返回图元条数。
pub const RENDER_INSPECT_PRIMITIVES_MAX_LIMIT: usize = 50;

/// `render_pixel_history` 最大返回像素历史条数。
pub const RENDER_PIXEL_HISTORY_MAX_ENTRIES: usize = 128;

/// `render_readback_target` 在 `inline_png` 格式下的最大边长限制（像素）。
pub const RENDER_READBACK_INLINE_MAX_DIM: u32 = 512;

/// 机器可读错误码：目标窗口当前不可渲染。
pub const ERR_CODE_WINDOW_NOT_RENDERABLE: &str = "WINDOW_NOT_RENDERABLE";

/// 机器可读错误码：目标 `captureId` 已过期或被淘汰。
pub const ERR_CODE_CAPTURE_EXPIRED: &str = "CAPTURE_EXPIRED";

/// 机器可读错误码：目标 `captureId` 归属窗口与请求窗口不一致。
pub const ERR_CODE_CAPTURE_WINDOW_MISMATCH: &str = "CAPTURE_WINDOW_MISMATCH";

/// 机器可读错误码：在飞捕获因窗口 Resize / Swapchain 重建被中止。
pub const ERR_CODE_CAPTURE_ABORTED_RESIZE: &str = "CAPTURE_ABORTED_RESIZE";

/// 机器可读错误码：在飞捕获因 `DeviceLost` 或关窗被中止。
pub const ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST: &str = "CAPTURE_ABORTED_DEVICE_LOST";

/// 机器可读错误码：非 Debug 且未开启测试注入器时禁止 `includeDevtools: true`。
pub const ERR_CODE_INCLUDE_DEVTOOLS_FORBIDDEN: &str = "INCLUDE_DEVTOOLS_FORBIDDEN";

/// 机器可读错误码：跨设备 HTTP 模式下默认禁止 `png_path` 暴露本机绝对路径。
pub const ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE: &str =
    unbound_mcp::CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE;

/// 机器可读错误码：像素坐标超出宿主内容物理视口范围。
pub const ERR_CODE_PIXEL_OUT_OF_BOUNDS: &str = "PIXEL_OUT_OF_BOUNDS";

/// 机器可读错误码：未找到指定事件 ID。
pub const ERR_CODE_EVENT_NOT_FOUND: &str = "EVENT_NOT_FOUND";

/// 机器可读错误码：捕获等待超时。
pub const ERR_CODE_CAPTURE_TIMEOUT: &str = "CAPTURE_TIMEOUT";

/// 结构化渲染调试错误载荷（用于 MCP `isError` 文本与 REST JSON 错误响应）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderErrorPayload {
    /// 稳定机器可读错误码（如 `CAPTURE_EXPIRED`）。
    pub code: String,
    /// 人类与 Agent 可读的英文错误说明（始终以 `<CODE>: ` 为前缀）。
    pub error: String,
    /// 可选关联窗口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<u64>,
    /// 可选关联抓帧 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_id: Option<u64>,
    /// 当错误为 `CAPTURE_EXPIRED` 时附带的当前存活 `captureId` 列表（严禁静默回退）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_capture_ids: Option<Vec<u64>>,
    /// 当错误为 `CAPTURE_WINDOW_MISMATCH` 时附带的实际归属窗口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_window_id: Option<u64>,
    /// 当错误为 `CAPTURE_WINDOW_MISMATCH` 时附带的请求目标窗口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_window_id: Option<u64>,
}

impl RenderErrorPayload {
    /// 构造通用结构化错误载荷。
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

    /// 构造 `CAPTURE_EXPIRED` 错误并附带当前存活 `captureIds`。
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

    /// 构造 `CAPTURE_WINDOW_MISMATCH` 错误。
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

    /// 由 [`crate::render_capture_store::RenderCaptureError`] 转换为结构化协议载荷。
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

    /// 映射为合理的 HTTP 状态码。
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

/// 双层代次令牌 DTO。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEpochDto {
    /// 设备级强作废代次。
    pub device_epoch: u64,
    /// 表面级软降级代次（Resize / Swapchain 重建）。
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

/// 协议层捕获模式枚举。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderCaptureModeTarget {
    /// 纯计时模式（仅 GPU 时间戳与 256B Indirect 回读，严禁 RT 拷贝）。
    #[serde(alias = "timingOnly", alias = "timing-only")]
    TimingOnly,
    /// 深度检查模式（锚点 RT 截存 + 冻结场景快照）。
    #[default]
    Inspect,
}

impl RenderCaptureModeTarget {
    /// 转换为 `unbound-gpu` 的 [`CaptureMode`]。
    #[must_use]
    pub const fn to_gpu_mode(self) -> CaptureMode {
        match self {
            Self::TimingOnly => CaptureMode::TimingOnly,
            Self::Inspect => CaptureMode::Inspect,
        }
    }

    /// 转换为稳定协议字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TimingOnly => "timing_only",
            Self::Inspect => "inspect",
        }
    }
}

/// 将 `CaptureMode` 格式化为协议字符串。
#[must_use]
pub const fn capture_mode_str(mode: CaptureMode) -> &'static str {
    match mode {
        CaptureMode::Off => "off",
        CaptureMode::TimingOnly => "timing_only",
        CaptureMode::Inspect => "inspect",
    }
}

/// 将 `GpuMetricAvailability` 格式化为协议字符串。
#[must_use]
pub const fn gpu_availability_str(avail: GpuMetricAvailability) -> &'static str {
    match avail {
        GpuMetricAvailability::Available => "available",
        GpuMetricAvailability::Unavailable => "unavailable",
    }
}

/// 阶段一 `render_capture` 请求（`POST /render/capture` / MCP `render_capture` / `ctl render capture`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureApiRequest {
    /// 采集模式（`inspect` 默认，或 `timing_only`）。
    #[serde(default)]
    pub mode: RenderCaptureModeTarget,
    /// 是否包含 DevTools / F9 叠层（默认 `false`，仅 Debug 或 `test_injectors_enabled()` 允许 `true`）。
    #[serde(default)]
    pub include_devtools: bool,
    /// 超时毫秒数（默认 3000，硬上限 5000）。
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// 阶段一摘要中的顶层 Pass 简表项（严格控制体量以守住 `<= 8 KiB` 预算）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPassBriefDto {
    /// 录制序事件 ID。
    pub event_id: u32,
    /// 事件名称。
    pub name: String,
    /// 事件分类标识。
    pub kind: String,
    /// GPU 实测耗时（毫秒）。
    pub gpu_ms: Option<f32>,
    /// 关联图元数。
    pub primitive_count: u32,
    /// 真实异步回读 Indirect 绘制批次数（若有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indirect_draw_count: Option<u32>,
}

/// 阶段一 `render_capture` 响应（强制 `<= 8 KiB`，严禁内联全量事件树、图元或 Base64）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureSummaryResponse {
    /// 执行捕获的宿主窗口 ID。
    pub window_id: u64,
    /// 进程内全局单调递增抓帧 ID。
    pub capture_id: u64,
    /// 捕获领域模型版本号（当前为 `1`）。
    pub schema_version: u32,
    /// 实际生效的捕获模式（`timing_only` / `inspect`）。
    pub mode: String,
    /// 渲染帧序号。
    pub frame_index: u64,
    /// 物理视口尺寸 `[width, height]`。
    pub viewport_extent: [u32; 2],
    /// GPU 计时可用性（`available` / `unavailable`）。
    pub gpu_timing_availability: String,
    /// 整帧 GPU 实测总耗时（毫秒）。
    pub total_gpu_ms: Option<f32>,
    /// 事件树总节点数。
    pub total_events: usize,
    /// 汇总的真实 Indirect 绘制批次数。
    pub total_indirect_draws: Option<u32>,
    /// 截存锚点 RT 数量。
    pub rt_snapshot_count: usize,
    /// 截存锚点 RT 总字节数。
    pub rt_snapshot_bytes: u64,
    /// 是否包含 DevTools 叠层。
    pub include_devtools: bool,
    /// 抓帧时刻双层代次令牌。
    pub epoch: RenderEpochDto,
    /// 顶层诊断告警列表。
    pub warnings: Vec<String>,
    /// 压缩后的顶层 Pass 摘要（不展开全量事件明细）。
    pub top_passes: Vec<RenderPassBriefDto>,
}

impl RenderCaptureSummaryResponse {
    /// 裁剪可选摘要条目以确保序列化 JSON 体积严格 `<= RENDER_CAPTURE_SUMMARY_MAX_BYTES`（8 KiB）。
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

/// `render_list_captures` 中的单条存活抓帧摘要。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCaptureEntryDto {
    /// 抓帧 ID。
    pub capture_id: u64,
    /// 捕获模式（`timing_only` / `inspect`）。
    pub mode: String,
    /// 帧序号。
    pub frame_index: u64,
    /// 物理视口尺寸 `[width, height]`。
    pub viewport_extent: [u32; 2],
    /// GPU 计时可用性。
    pub gpu_timing_availability: String,
    /// 截存 RT 显存字节数。
    pub rt_snapshot_bytes: u64,
    /// 事件数。
    pub event_count: usize,
    /// 是否被 F12 面板 `pin`。
    pub pinned: bool,
    /// 抓帧后视口是否发生过 Resize。
    pub viewport_resized_since_capture: bool,
    /// 是否包含 DevTools 叠层。
    pub include_devtools: bool,
    /// 剩余 TTL 秒数。
    pub ttl_remaining_secs: u64,
    /// 抓帧时的双层代次。
    pub epoch: RenderEpochDto,
}

/// `render_list_captures` 响应（`GET /render/captures` / MCP `render_list_captures` / `ctl render list`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListCapturesResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 窗口当前双层代次。
    pub epoch: RenderEpochDto,
    /// 当前存活条目占用总显存字节数。
    pub total_bytes: u64,
    /// 单窗显存硬顶（128 MiB）。
    pub max_bytes: u64,
    /// 单窗槽位上限（4）。
    pub max_captures: usize,
    /// 当前存活抓帧条目列表。
    pub captures: Vec<RenderCaptureEntryDto>,
}

/// `render_list_events` 请求（`POST /render/events` / `GET /render/events` / MCP `render_list_events`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListEventsRequest {
    /// 目标抓帧 ID。
    pub capture_id: u64,
    /// 分页起始偏移（默认 `0`）。
    #[serde(default)]
    pub offset: usize,
    /// 每页返回上限（默认 `100`，硬钳位 `<= 200`）。
    #[serde(default)]
    pub limit: Option<usize>,
    /// 可选事件类型过滤（例如 `ui_pass`、`cull`、`backdrop_blur`）。
    #[serde(default)]
    pub kind: Option<String>,
    /// 可选父事件 ID 过滤。
    #[serde(default)]
    pub parent_id: Option<u32>,
}

/// 事件树单条摘要 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEventSummaryDto {
    /// 录制序事件 ID。
    pub event_id: u32,
    /// 父事件 ID。
    pub parent_id: Option<u32>,
    /// 人类可读事件名称。
    pub name: String,
    /// 规范化事件类型标签。
    pub kind: String,
    /// GPU 实测耗时（毫秒）。
    pub gpu_ms: Option<f32>,
    /// 起始图元索引。
    pub primitive_start: u32,
    /// 图元数量。
    pub primitive_count: u32,
    /// Indirect 真实绘制批次数。
    pub indirect_draw_count: Option<u32>,
    /// GPU 剔除后可见图元数。
    pub visible_primitives: Option<u32>,
    /// 关联的锚点 RT 快照数。
    pub rt_snapshot_count: usize,
}

/// `render_list_events` 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderListEventsResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 抓帧 ID。
    pub capture_id: u64,
    /// 过滤后的事件总数。
    pub total_events: usize,
    /// 本页偏移。
    pub offset: usize,
    /// 本页生效上限（恒 `<= 200`）。
    pub limit: usize,
    /// 是否存在更多页。
    pub has_more: bool,
    /// 本帧时间戳是否曾触发 128 槽安全截断。
    pub timestamps_truncated: bool,
    /// 本页事件列表。
    pub events: Vec<RenderEventSummaryDto>,
}

/// `render_inspect_event` 请求（`POST /render/inspect` / `GET /render/inspect` / MCP `render_inspect_event`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInspectEventRequest {
    /// 目标抓帧 ID。
    pub capture_id: u64,
    /// 目标事件 ID。
    pub event_id: u32,
    /// 是否附带分页图元明细（默认 `false`）。
    #[serde(default)]
    pub include_primitives: bool,
    /// 图元分页偏移（默认 `0`）。
    #[serde(default)]
    pub primitive_offset: usize,
    /// 图元分页上限（默认 `50`，硬钳位 `<= 50`）。
    #[serde(default)]
    pub primitive_limit: Option<usize>,
}

/// Indirect 命令摘要 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderIndirectCommandDto {
    /// 顶点数。
    pub vertex_count: u32,
    /// 实例数。
    pub instance_count: u32,
    /// 起始顶点。
    pub first_vertex: u32,
    /// 起始实例。
    pub first_instance: u32,
}

/// 事件管线与绑定状态详情 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderEventPipelineDto {
    /// 事件分类标签。
    pub kind: String,
    /// 起始时间戳查询槽位。
    pub start_mark: Option<u32>,
    /// 结束时间戳查询槽位。
    pub end_mark: Option<u32>,
    /// 可选 Pass 序号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_index: Option<u32>,
    /// 可选 Z 区间下界。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_z: Option<u32>,
    /// 可选 Z 区间上界。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_z: Option<u32>,
    /// 可选毛玻璃切分层级。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_z: Option<u16>,
    /// 可选自定义视口 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport_id: Option<u64>,
    /// 可选 Indirect 绘制批次总数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indirect_draw_count: Option<u32>,
    /// 可选 GPU 剔除后可见图元数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_primitives: Option<u32>,
    /// 异步回读的前 `<= 16` 条 Indirect 命令参数。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indirect_commands: Vec<RenderIndirectCommandDto>,
}

/// 锚点 RT 资源元信息 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRtSnapshotDto {
    /// 在 `rt_snapshots` 中的索引。
    pub snapshot_index: usize,
    /// 锚点类型标签。
    pub anchor: String,
    /// 关联事件 ID。
    pub event_id: u32,
    /// 物理宽度。
    pub width: u32,
    /// 物理高度。
    pub height: u32,
    /// Vulkan 格式描述。
    pub format: String,
    /// 是否深度附件。
    pub is_depth: bool,
    /// 分配显存字节数。
    pub allocation_bytes: u64,
}

/// 外部资源弱代次快照 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderExternalResourceDto {
    /// Bindless 槽位。
    pub slot: u32,
    /// 调试标签。
    pub label: String,
    /// 绑定代次。
    pub generation: u64,
    /// 内容代次。
    pub content_generation: u64,
}

/// 单个图元实例摘要 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPrimitiveDto {
    /// 在 `SceneUpload::primitives` 中的索引。
    pub index: u32,
    /// 图元类型编码。
    pub prim_type: u8,
    /// 混合模式编码。
    pub blend_mode: u8,
    /// 局部坐标 `[x, y]`。
    pub local_pos: [f32; 2],
    /// 局部尺寸 `[w, h]`。
    pub local_size: [f32; 2],
    /// 裁剪节点索引。
    pub clip_index: u32,
    /// 变换索引。
    pub transform_index: u32,
    /// Z 深度值。
    pub z_index: u32,
}

/// 图元分页块（单页硬上限 `50` 条）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPrimitivePageDto {
    /// 当前页偏移。
    pub offset: usize,
    /// 当前页生效上限（恒 `<= 50`）。
    pub limit: usize,
    /// 关联图元总数。
    pub total: usize,
    /// 是否存在更多图元。
    pub has_more: bool,
    /// 本页图元列表。
    pub items: Vec<RenderPrimitiveDto>,
}

/// `render_inspect_event` 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInspectEventResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 抓帧 ID。
    pub capture_id: u64,
    /// 事件基本信息。
    pub event: RenderEventSummaryDto,
    /// 管线与绑定状态。
    pub pipeline: RenderEventPipelineDto,
    /// 关联锚点 RT 资源列表。
    pub resources: Vec<RenderRtSnapshotDto>,
    /// 冻结场景外部资源绑定摘要。
    pub external_resources: Vec<RenderExternalResourceDto>,
    /// 合并的诊断告警块。
    pub warnings: Vec<String>,
    /// 按需分页返回的图元明细（`includePrimitives = true` 时填充，单页 `<= 50`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitives: Option<RenderPrimitivePageDto>,
}

/// `render_pixel_history` 请求（宿主内容物理像素坐标系，自动扣除 `last_host_offset`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryRequest {
    /// 目标抓帧 ID。
    pub capture_id: u64,
    /// 宿主内容物理像素 X 坐标。
    pub x: u32,
    /// 宿主内容物理像素 Y 坐标。
    pub y: u32,
    /// 可选返回条数上限（默认 `128`，硬钳位 `<= 128`）。
    #[serde(default)]
    pub limit: Option<usize>,
}

/// 单条像素历史 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryEntryDto {
    /// 所属事件 ID。
    pub event_id: u32,
    /// 命中分类（`ui_primitive` / `backdrop_composite` / `custom_viewport_opaque`）。
    pub kind: String,
    /// 绘制前 RGBA。
    pub before_rgba: [f32; 4],
    /// 绘制后 RGBA。
    pub after_rgba: [f32; 4],
    /// 可选图元索引（`ui_primitive`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitive_index: Option<u32>,
    /// 可选节点 ID（`ui_primitive`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<u64>,
    /// 可选是否通过测试（`ui_primitive`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<bool>,
    /// 可选剔除原因（`early_z` / `clipped` / `culled` / `zero_alpha` / `scissor`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_reason: Option<String>,
    /// 可选后景切分层级（`backdrop_composite`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_z: Option<u16>,
    /// 可选自定义视口 ID（`custom_viewport_opaque`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport_id: Option<u64>,
    /// 可选自定义视口标签（`custom_viewport_opaque`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug_label: Option<String>,
}

/// `render_pixel_history` 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPixelHistoryResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 抓帧 ID。
    pub capture_id: u64,
    /// 调用方传入的宿主内容物理像素坐标 `[x, y]`。
    pub host_pixel: [u32; 2],
    /// 叠加 `host_offset` 后映射到完整场景 RT 的物理像素坐标 `[x, y]`。
    pub scene_pixel: [u32; 2],
    /// 抓帧时刻扣除的宿主物理偏移 `[ox, oy]`。
    pub host_offset_px: [u32; 2],
    /// 宿主内容物理视口尺寸 `[w, h]`。
    pub host_viewport_extent: [u32; 2],
    /// 完整渲染目标物理视口尺寸 `[w, h]`。
    pub viewport_extent: [u32; 2],
    /// 实际命中的总条目数（截断前）。
    pub total_entries: usize,
    /// 是否触达 `128` 硬上限而发生截断。
    pub truncated: bool,
    /// 本次像素历史条目列表（恒 `<= 128`）。
    pub entries: Vec<RenderPixelHistoryEntryDto>,
}

/// `render_readback_target` 输出格式枚举。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderReadbackFormat {
    /// 默认格式：将 PNG 写入服务端用户私有目录并返回路径与像素统计（`CrossDeviceHttp` 模式默认禁用）。
    #[default]
    #[serde(alias = "pngPath", alias = "png-path")]
    PngPath,
    /// 内联 Base64 PNG（边长硬钳位 `maxDim <= 512`）。
    #[serde(alias = "inlinePng", alias = "inline-png")]
    InlinePng,
    /// 仅返回像素统计值与 SHA-256，不落盘也不编码 PNG。
    #[serde(alias = "statsOnly", alias = "stats-only")]
    StatsOnly,
}

/// `render_readback_target` 请求（严禁客户端传入输出路径）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackTargetRequest {
    /// 目标抓帧 ID。
    pub capture_id: u64,
    /// 可选关联事件 ID（未指定时默认选取最终 Color 锚点）。
    #[serde(default)]
    pub event_id: Option<u32>,
    /// 可选显式锚点 RT 快照下标。
    #[serde(default)]
    pub snapshot_index: Option<usize>,
    /// 可选附件类型过滤（`color` 默认，或 `depth`）。
    #[serde(default)]
    pub target: Option<String>,
    /// 输出格式（默认 `png_path`）。
    #[serde(default)]
    pub format: RenderReadbackFormat,
    /// `inline_png` 最大边长（默认 `512`，硬钳位 `1..=512`）。
    #[serde(default)]
    pub max_dim: Option<u32>,
}

/// 目标像素读回统计摘要 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackStatsDto {
    /// 源目标物理宽度。
    pub width: u32,
    /// 源目标物理高度。
    pub height: u32,
    /// 是否深度附件。
    pub is_depth: bool,
    /// 各通道最小值 `[r, g, b, a]`（深度附件重复填入 `[d, d, d, 1.0]`）。
    pub min: [f32; 4],
    /// 各通道最大值 `[r, g, b, a]`。
    pub max: [f32; 4],
    /// 各通道均值 `[r, g, b, a]`。
    pub mean: [f32; 4],
    /// 非零像素占比（`0.0..=1.0`）。
    pub non_zero_ratio: f64,
    /// `NaN` 或 `Inf` 通道样本计数。
    pub nan_inf_count: u64,
    /// 原始像素字节流 SHA-256 小写十六进制摘要。
    pub sha256: String,
}

/// `render_readback_target` 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderReadbackTargetResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 抓帧 ID。
    pub capture_id: u64,
    /// 命中的事件 ID（若可定位）。
    pub event_id: Option<u32>,
    /// 命中的锚点 RT 快照下标（若存在）。
    pub snapshot_index: Option<usize>,
    /// 实际输出格式。
    pub format: RenderReadbackFormat,
    /// 像素统计值与 SHA-256 摘要。
    pub stats: RenderReadbackStatsDto,
    /// `png_path` 模式下服务端私有目录内生成的 PNG 路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub png_path: Option<String>,
    /// `inline_png` 模式下的 Base64 PNG 字符串（`maxDim <= 512`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_png_base64: Option<String>,
    /// `inline_png` 实际输出宽度（`<= 512`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_width: Option<u32>,
    /// `inline_png` 实际输出高度（`<= 512`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_height: Option<u32>,
}

/// `render_diff_captures` 请求（双 `captureId` 管线结构、耗时、图元与 Indirect 对比）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDiffCapturesRequest {
    /// 基线抓帧 ID。
    #[serde(alias = "a", alias = "base")]
    pub base_capture_id: u64,
    /// 目标抓帧 ID。
    #[serde(alias = "b", alias = "target")]
    pub target_capture_id: u64,
}

/// 单个 Pass 的结构与指标增量对比项。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPassDiffDto {
    /// Pass 名称。
    pub name: String,
    /// Pass 分类标签。
    pub kind: String,
    /// 基线耗时（毫秒）。
    pub base_gpu_ms: Option<f32>,
    /// 目标耗时（毫秒）。
    pub target_gpu_ms: Option<f32>,
    /// 耗时差值（`target - base`）。
    pub delta_gpu_ms: Option<f32>,
    /// 基线图元数。
    pub base_primitives: u64,
    /// 目标图元数。
    pub target_primitives: u64,
    /// 图元数差值。
    pub delta_primitives: i64,
    /// 基线 Indirect 实发批次数。
    pub base_indirect_draws: Option<u32>,
    /// 目标 Indirect 实发批次数。
    pub target_indirect_draws: Option<u32>,
    /// Indirect 批次数差值。
    pub delta_indirect_draws: Option<i64>,
}

/// `render_diff_captures` 响应。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDiffCapturesResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 基线抓帧 ID。
    #[serde(alias = "a", alias = "base")]
    pub base_capture_id: u64,
    /// 目标抓帧 ID。
    #[serde(alias = "b", alias = "target")]
    pub target_capture_id: u64,
    /// 基线整帧 GPU 耗时（毫秒）。
    pub base_total_gpu_ms: Option<f32>,
    /// 目标整帧 GPU 耗时（毫秒）。
    pub target_total_gpu_ms: Option<f32>,
    /// 整帧 GPU 耗时增量。
    pub delta_total_gpu_ms: Option<f32>,
    /// 基线事件节点数。
    pub base_event_count: usize,
    /// 目标事件节点数。
    pub target_event_count: usize,
    /// 事件节点数增量。
    pub delta_event_count: i64,
    /// 基线图元总数。
    pub base_total_primitives: u64,
    /// 目标图元总数。
    pub target_total_primitives: u64,
    /// 图元总数增量。
    pub delta_total_primitives: i64,
    /// 基线 Indirect 实发总数。
    pub base_indirect_draws: Option<u32>,
    /// 目标 Indirect 实发总数。
    pub target_indirect_draws: Option<u32>,
    /// Indirect 实发总数增量。
    pub delta_indirect_draws: Option<i64>,
    /// 基线截存 RT 总字节数。
    pub base_rt_snapshot_bytes: u64,
    /// 目标截存 RT 总字节数。
    pub target_rt_snapshot_bytes: u64,
    /// 截存 RT 字节数增量。
    pub delta_rt_snapshot_bytes: i64,
    /// 仅在目标帧新增的 Pass 名称列表。
    pub added_passes: Vec<String>,
    /// 仅在基线帧存在、目标帧移除的 Pass 名称列表。
    pub removed_passes: Vec<String>,
    /// 按名称对齐的 Pass 级详细增量列表。
    pub pass_diffs: Vec<RenderPassDiffDto>,
}

/// 协议层诊断视图模式枚举（对应 6 种懒编译诊断视图）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderDiagnosticModeTarget {
    /// 常规渲染（零额外开销）。
    #[default]
    Normal,
    /// Overdraw 加法片元热度图。
    Overdraw,
    /// 片元线框描边。
    Wireframe,
    /// 裁剪边界可视化。
    #[serde(alias = "clipBounds", alias = "clip-bounds")]
    ClipBounds,
    /// 不透明核可视化。
    #[serde(alias = "opaqueCore", alias = "opaque-core")]
    OpaqueCore,
    /// 单 Pass 隔离视图。
    #[serde(alias = "passIsolation", alias = "pass-isolation")]
    PassIsolation,
}

impl RenderDiagnosticModeTarget {
    /// 转换为 `unbound-gpu` 的 [`DiagnosticViewMode`]。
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

    /// 转换为稳定协议字符串。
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

/// `render_set_diagnostic_mode` 请求（`POST /render/diagnostic-mode` / MCP `render_set_diagnostic_mode` / `ctl render diag`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSetDiagnosticModeRequest {
    /// 目标诊断视图模式。
    #[serde(default)]
    pub mode: RenderDiagnosticModeTarget,
    /// 当 `mode == pass_isolation` 时指定的目标 Pass 序号（默认 `0`）。
    #[serde(default)]
    pub pass_index: Option<u32>,
    /// 作用面（`live_viewport` 默认，或 `frozen_canvas`）。
    #[serde(default)]
    pub surface: Option<String>,
}

/// `render_set_diagnostic_mode` 响应。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSetDiagnosticModeResponse {
    /// 宿主窗口 ID。
    pub window_id: u64,
    /// 生效的诊断视图模式。
    pub mode: String,
    /// 若为 `pass_isolation` 时的 Pass 序号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_index: Option<u32>,
    /// 生效的作用面（`live_viewport` / `frozen_canvas`）。
    pub surface: String,
}

/// 对 RGBA8 像素缓冲区计算 `min`/`max`/`mean`/`nonZeroRatio`/`nanInfCount`/`sha256` 统计。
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

/// 对 `D32_SFLOAT` 深度数组计算统计指标与 SHA-256（同时检测 `NaN`/`Inf`）。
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

/// 将 RGBA8 图像按比例等比缩放至最大边长 `<= max_dim.clamp(1, 512)`（供 `inline_png` 边界控制）。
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

/// 零外部依赖的纯 Rust FIPS 180-4 SHA-256 计算器，返回 64 位小写十六进制摘要。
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
        let rgba = vec![
            0, 0, 0, 0, // zero pixel
            255, 128, 0, 255, // non-zero pixel
        ];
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
}
