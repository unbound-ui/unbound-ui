//! 控制面网关与自托管客户端共享的纯值协议类型。
//!
//! 所有跨线程、跨进程与 MCP 载荷均使用本模块定义的可序列化数据结构，
//! 严格遵守 ADR-0047 与 ADR-0052 寻址边界与「禁止第二套语义」原则。

use serde::{Deserialize, Serialize};
use unbound_gpu::{TlsfBlockState, TlsfTopologySnapshot};
use unbound_widgets::{
    FrameCaptureSnapshot, MetricAvailability, PerformanceDiffReport, PerformanceRecordingSummary,
    RamLedger, TelemetryMode, VramLedgerSnapshot,
};

use crate::clock::ClockMode;
use crate::gesture::{
    DragDiagnosticsSnapshot, DragModifiersSnapshot, SemanticAnchorTarget, StagedGestureAction,
};
use crate::gesture_session::GestureTermination;
use crate::testing::DesktopCompositeMetadata;

/// Release 常规 GUI 模式下拒绝测试注入接口时返回的稳定英文错误码。
pub const TEST_INJECTORS_DISABLED_CODE: &str = "test_injectors_disabled_in_release";

/// 节点语义快照。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeSnapshot {
    /// 节点唯一标识。
    pub id: u64,
    /// 语义角色名称（如 `Button`、`TextInput`）。
    pub role: String,
    /// 可读名称。
    pub label: String,
    /// 补充说明。
    pub description: String,
    /// 当前值。
    pub value: String,
    /// 屏幕矩形 `[left, top, right, bottom]`（仅供诊断与只读检查）。
    pub bounds: [f32; 4],
    /// 是否禁用。
    pub disabled: bool,
    /// 是否选中。
    pub selected: bool,
    /// 展开状态。
    pub expanded: Option<bool>,
    /// 是否可聚焦。
    pub focusable: bool,
    /// 层级。
    pub level: u32,
    /// 支持的无障碍动作名列表。
    pub actions: Vec<String>,
    /// 自根节点起的语义路径。
    pub path: String,
    /// 直接子节点标识列表。
    pub children: Vec<u64>,
    /// 逻辑叠放/绘制 Z 序（默认 `0`）。
    #[serde(default)]
    pub z_index: i32,
    /// 领域无关诊断标签列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// 语义树快照。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSnapshot {
    /// 根节点标识。
    pub root: u64,
    /// 当前焦点节点标识（0 表示无焦点）。
    pub focus: u64,
    /// 深度优先前序排列的节点列表。
    pub nodes: Vec<NodeSnapshot>,
}

/// 语义节点查询条件。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeQuerySpec {
    /// 按角色精确匹配（忽略大小写）。
    #[serde(default)]
    pub role: Option<String>,
    /// 按名称精确匹配。
    #[serde(default)]
    pub name: Option<String>,
    /// 按名称子串匹配（忽略大小写）。
    #[serde(default)]
    pub name_contains: Option<String>,
    /// 按当前值精确匹配。
    #[serde(default)]
    pub value: Option<String>,
    /// 仅匹配当前焦点节点。
    #[serde(default)]
    pub focused_only: bool,
    /// 限定在指定祖先节点子树内查找。
    #[serde(default)]
    pub within: Option<u64>,
}

/// 语义动作（仅接受节点标识，不接受外部坐标）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SemanticActionSpec {
    /// 点击节点。
    Click {
        /// 目标节点标识。
        node: u64,
    },
    /// 聚焦节点。
    Focus {
        /// 目标节点标识。
        node: u64,
    },
    /// 切换开关或复选状态。
    Toggle {
        /// 目标节点标识。
        node: u64,
    },
    /// 设置文本内容。
    SetText {
        /// 目标节点标识。
        node: u64,
        /// 目标文本。
        text: String,
    },
    /// 选中下拉选项。
    SelectOption {
        /// 目标节点标识。
        node: u64,
        /// 选项文本。
        option: String,
    },
    /// 设置数值滑块或数值输入的值。
    SetValue {
        /// 目标节点标识。
        node: u64,
        /// 目标数值。
        value: f32,
    },
    /// 展开或收起节点。
    Expand {
        /// 目标节点标识。
        node: u64,
        /// 目标展开态。
        expanded: bool,
    },
    /// 滚动至节点可见。
    ScrollIntoView {
        /// 目标节点标识。
        node: u64,
    },
    /// 在指定节点上滚动。
    Scroll {
        /// 目标节点标识。
        node: u64,
        /// 水平滚动增量。
        dx: f32,
        /// 垂直滚动增量。
        dy: f32,
    },
}

impl SemanticActionSpec {
    /// 返回动作名称。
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

/// 条件等待描述。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WaitConditionSpec {
    /// 等待满足查询条件的节点出现。
    NodeExists {
        /// 查询条件。
        query: NodeQuerySpec,
    },
    /// 等待满足查询条件的节点消失。
    NodeAbsent {
        /// 查询条件。
        query: NodeQuerySpec,
    },
    /// 等待指定节点的值等于目标值。
    NodeHasValue {
        /// 节点标识。
        node: u64,
        /// 期望值。
        value: String,
    },
    /// 等待指定节点获得焦点。
    NodeFocused {
        /// 节点标识。
        node: u64,
    },
    /// 等待运行时帧稳定。
    Settled,
}

pub use crate::control_plane_types::{CommandRisk, ControlCommandSpec, CustomControlInfo};

/// `CommandRegistry` 命令条目信息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    /// 命令唯一 ID。
    pub id: String,
    /// 命令显示标题。
    pub title: String,
    /// 命令所属分组。
    pub group: String,
    /// 当前生效的快捷键文案。
    pub shortcut: Option<String>,
    /// 快捷键上下文。
    pub context: Option<String>,
    /// 命令来源（`builtin` / `host`）。
    pub source: String,
}

/// 窗口摘要信息。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSummary {
    /// 窗口 ID。
    pub id: u64,
    /// 窗口标题。
    pub title: String,
    /// 是否为主窗口。
    pub is_main: bool,
    /// 是否当前聚焦。
    pub is_focused: bool,
    /// 物理像素宽度。
    pub width: u32,
    /// 物理像素高度。
    pub height: u32,
}

/// 窗口路由目标。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowTarget {
    /// 路由至主窗口。
    #[default]
    Main,
    /// 路由至当前聚焦窗口。
    Focused,
    /// 按显式窗口 ID 路由。
    Id(u64),
}

impl WindowTarget {
    /// 从字符串解析窗口路由目标（支持 `"main"`、`"focused"` 或十进制窗口 ID）。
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

/// 控制面截屏范围（单窗口或虚拟桌面全景合成）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScreenshotScope {
    /// 单窗口帧回读截屏。
    #[default]
    Window,
    /// 虚拟桌面多窗 Z 序全景合成截屏。
    Desktop,
}

impl ScreenshotScope {
    /// 返回稳定英文协议范围名（`"window"` 或 `"desktop"`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Desktop => "desktop",
        }
    }

    /// 从字符串解析截屏范围（支持 `"window"` 或 `"desktop"`）。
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

/// 帧回读截图结果。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotResult {
    /// 截图所属窗口 ID。
    pub window_id: u64,
    /// 像素宽度。
    pub width: u32,
    /// 像素高度。
    pub height: u32,
    /// 编码格式（固定为 `png`）。
    pub format: String,
    /// Base64 编码的 PNG 字节流。
    pub base64: String,
}

impl ScreenshotResult {
    /// 包装为带 `"window"` 范围标记的扩展截屏结果。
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

/// 扩展帧回读截屏结果（兼容单窗截屏与 `--desktop` 虚拟桌面 Z 序合成图）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopScreenshotResult {
    /// 截屏范围（`"window"` 或 `"desktop"`）。
    #[serde(default = "default_screenshot_scope")]
    pub scope: String,
    /// 截图所属窗口 ID（`desktop` 合成模式下为 `0` 或主窗 ID）。
    pub window_id: u64,
    /// 像素宽度。
    pub width: u32,
    /// 像素高度。
    pub height: u32,
    /// 编码格式（固定为 `png`）。
    pub format: String,
    /// Base64 编码的 PNG 字节流。
    pub base64: String,
    /// 虚拟桌面全景合成元数据（仅 `desktop` 范围下返回，含画布尺寸与各窗口外框/角色/用途/可见性/Z 序）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_metadata: Option<DesktopCompositeMetadata>,
}

/// 控制面运行状态摘要。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlStatus {
    /// 宿主进程 PID。
    pub pid: u32,
    /// 应用名称。
    pub app_name: String,
    /// 回环 TCP 监听地址（纯本地 IPC 模式下为空串）。
    #[serde(default)]
    pub addr: String,
    /// 本地无端口 IPC 端点（Unix `.sock` 路径或 Windows `\\.\pipe\...`；纯 TCP 模式下为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipc_endpoint: Option<String>,
    /// 是否以无头后台模式运行。
    pub headless: bool,
    /// 是否启用无窗离屏 Vulkan 渲染模式。
    #[serde(default)]
    pub offscreen: bool,
    /// 是否显式关闭了本地令牌鉴权。
    pub no_auth: bool,
    /// 当前存活窗口列表。
    pub windows: Vec<WindowSummary>,
    /// 启动以来的运行时长（毫秒）。
    pub uptime_ms: u64,
}

/// 动作执行回执。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 稳定化推进帧数。
    pub settled_frames: u32,
    /// 若请求了快照，附带稳定后的语义树。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<TreeSnapshot>,
}

/// 控制面分阶段手势请求载荷（`POST /gesture`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureRequest {
    /// 要执行的分阶段手势动作。
    pub action: StagedGestureAction,
    /// 若动作目标为 `RawWindowPoint`，必须显式设为 `true` 才允许执行。
    #[serde(default)]
    pub allow_raw_coords: bool,
}

/// 控制面分阶段手势执行回执（`POST /gesture` 与 `GET /gesture/status`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 本步关联的活跃或刚结束手势会话 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// 本步动作名称。
    pub action: String,
    /// 本步结束时的窗口局部指针位置 `[x, y]`。
    pub pointer: [f32; 2],
    /// 本步推进的虚拟/逻辑毫秒数。
    pub advanced_ms: u64,
    /// 本步推进的帧数。
    pub frames_stepped: usize,
    /// 当前手势会话是否仍处于活跃态。
    pub active: bool,
    /// 若本步开启新会话前自动回滚了旧孤儿会话，附带其终止记录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preempted_orphan: Option<GestureTermination>,
    /// 最近一次取消/超时/抢占终止记录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_termination: Option<GestureTermination>,
    /// 本步结束时的只读拖拽诊断快照。
    pub snapshot: DragDiagnosticsSnapshot,
}

/// 虚拟平台拖拽载荷描述（`POST /dnd`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DndPayloadSpec {
    /// 本地文件路径列表。
    #[serde(default)]
    pub files: Vec<String>,
    /// 纯文本内容。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// URL 地址。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// 虚拟进程强制完整性级别描述（`POST /dnd`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DndIntegrityLevelSpec {
    /// 低完整性级别。
    Low,
    /// 中完整性级别（标准桌面进程）。
    Medium,
    /// 高完整性级别（管理员提权进程）。
    High,
    /// 系统完整性级别。
    System,
}

impl DndIntegrityLevelSpec {
    /// 解析字符串完整性级别名。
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

/// 虚拟系统级拖拽中断类型（`POST /dnd`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DndInterruptSpec {
    /// `Alt+Tab` 切窗中断。
    AltTab,
    /// 前台活动目标进程切换。
    TargetSwitched,
    /// 系统发送 `WM_CAPTURECHANGED` 失去捕获。
    CaptureLost,
    /// 拖拽期间右键取消。
    RightClick,
    /// 系统会话锁屏（`WTS_SESSION_LOCK`）。
    Lock,
}

const fn default_to_external_process() -> bool {
    true
}

/// 虚拟平台拖拽注入请求载荷（`POST /dnd`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DndInjectSpec {
    /// 注入外部拖入进入事件。
    InjectEnter {
        /// 屏幕物理 X 坐标。
        #[serde(default)]
        x: i32,
        /// 屏幕物理 Y 坐标。
        #[serde(default)]
        y: i32,
        /// 多形态拖拽载荷。
        #[serde(default)]
        payload: DndPayloadSpec,
        /// 可选设置虚拟进程完整性级别。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        /// 可选设置第三方外部遮挡窗开关。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        /// 可选修饰键状态。
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    /// 注入外部拖入移动事件。
    InjectMove {
        /// 屏幕物理 X 坐标。
        #[serde(default)]
        x: i32,
        /// 屏幕物理 Y 坐标。
        #[serde(default)]
        y: i32,
        /// 可选设置虚拟进程完整性级别。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        /// 可选设置第三方外部遮挡窗开关。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        /// 可选修饰键状态。
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    /// 注入外部拖入释放投递事件。
    InjectDrop {
        /// 屏幕物理 X 坐标。
        #[serde(default)]
        x: i32,
        /// 屏幕物理 Y 坐标。
        #[serde(default)]
        y: i32,
        /// 多形态拖拽载荷。
        #[serde(default)]
        payload: DndPayloadSpec,
        /// 可选设置虚拟进程完整性级别。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integrity: Option<DndIntegrityLevelSpec>,
        /// 可选设置第三方外部遮挡窗开关。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occluded: Option<bool>,
        /// 可选修饰键状态。
        #[serde(default)]
        modifiers: DragModifiersSnapshot,
    },
    /// 注入外部拖入离开事件。
    InjectLeave,
    /// 注入系统级拖拽异常中断事件。
    Interrupt {
        /// 中断类型。
        interrupt: DndInterruptSpec,
        /// 对 `AltTab` / `TargetSwitched` 指示切往目标是否为外部进程（默认 `true`）。
        #[serde(default = "default_to_external_process", alias = "toExternalProcess")]
        to_external_process: bool,
        /// 可选目标进程 ID。
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            alias = "targetProcessId"
        )]
        target_process_id: Option<u32>,
    },
}

impl DndInjectSpec {
    /// 返回稳定短名称，用于日志与复现记录。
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

/// 虚拟平台拖拽注入执行回执（`POST /dnd`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DndInjectOutcome {
    /// 是否注入成功。
    pub ok: bool,
    /// 注入动作名称。
    pub kind: String,
    /// 当前模拟进程完整性级别名称。
    pub process_integrity: String,
    /// 当前第三方外部遮挡窗开关状态。
    pub occluded_by_external: bool,
    /// 当前模拟全局光标屏幕坐标 `[x, y]`。
    pub cursor_screen: [i32; 2],
    /// 当前队列中待消费的外部拖入事件数。
    pub pending_drop_events: usize,
    /// 当前队列中待消费的系统中断事件数。
    pub pending_interrupts: usize,
}

/// 确定性虚拟时钟推进回执（`POST /clock/advance`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockAdvanceOutcome {
    /// 是否推进成功。
    pub ok: bool,
    /// 当前窗口时钟模式。
    pub mode: ClockMode,
    /// 请求推进的毫秒数。
    pub requested_ms: u64,
    /// 实际拆分的固定帧步进次数。
    pub steps: usize,
    /// 本次基准帧步长（秒）。
    pub frame_dt_secs: f32,
    /// 本次累计推进的秒数。
    pub total_secs: f64,
    /// 推进完成后的时钟毫秒时间戳。
    pub now_ms: u64,
    /// 若推进时钟触发活跃手势租约超时自动回滚，附带终止记录。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired_gesture: Option<GestureTermination>,
}

const fn default_true() -> bool {
    true
}

/// 当前帧解析出的逻辑指针光标快照（`GET /cursor` 与 `ui.cursor`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSnapshot {
    /// 逻辑光标枚举名称（如 `"default"`、`"pointer"`、`"text"`、`"grab"`、`"grabbing"`、`"custom"`）。
    pub kind: String,
    /// 当 `kind == "custom"` 时返回自定义光标 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_id: Option<u16>,
    /// 当前窗口逻辑指针坐标 `[x, y]`。
    pub pointer: [f32; 2],
    /// 当前指针悬停命中的节点键（若无则为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hovered_node: Option<u64>,
}

/// 无按键自由指针悬停请求（`POST /hover` 与 `ui.hover`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverRequest {
    /// 快捷语义节点 ID（未提供 `target` 时默认悬停于该节点中心）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u64>,
    /// 语义锚点或窗口坐标目标（`RawWindowPoint` 需显式设置 `allow_raw_coords: true`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<SemanticAnchorTarget>,
    /// 是否显式允许 `RawWindowPoint` 原始窗口坐标。
    #[serde(default)]
    pub allow_raw_coords: bool,
    /// 可选悬停保持毫秒数（大于 0 时通过确定性时钟推进虚拟帧，便于触发延迟悬停状态）。
    #[serde(default)]
    pub hold_ms: u64,
    /// 悬停后是否执行 `settle` 帧稳定化（默认 `true`）。
    #[serde(default = "default_true")]
    pub settle: bool,
}

/// 无按键自由指针悬停回执（`POST /hover`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 最终悬停逻辑指针坐标 `[x, y]`。
    pub pointer: [f32; 2],
    /// 当前指针悬停命中的节点键。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hovered_node: Option<u64>,
    /// 悬停后解析出的光标快照。
    pub cursor: CursorSnapshot,
    /// 稳定化推进帧数。
    pub settled_frames: u32,
}

/// 运行时无头内存剪贴板操作请求（`GET/POST /clipboard` 与 `ui.clipboard`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ClipboardRequest {
    /// 读取当前剪贴板文本（兼容 `"read"` 与 `"get"`）。
    #[serde(alias = "get")]
    Read,
    /// 写入剪贴板文本（兼容 `"write"` 与 `"set"`）。
    #[serde(alias = "set")]
    Write {
        /// 要写入的 UTF-8 文本。
        text: String,
    },
    /// 清空剪贴板。
    Clear,
}

/// 运行时剪贴板操作回执（`GET/POST /clipboard`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 操作完成后的剪贴板文本内容（为空时为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// 运行期动态调整逻辑视口尺寸与 DPI 缩放比请求（`POST /resize` 与 `ui.resize`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResizeRequest {
    /// 目标逻辑宽度（逻辑像素，必须 `>= 1`）。
    pub width: u32,
    /// 目标逻辑高度（逻辑像素，必须 `>= 1`）。
    pub height: u32,
    /// 可选 OS DPI 缩放比（如 `1.0`、`1.25`、`1.5`、`2.0`；省略时沿用当前 `os_scale`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<f32>,
    /// 调整后是否执行 `settle` 帧稳定化（默认 `true`）。
    #[serde(default = "default_true")]
    pub settle: bool,
}

/// 运行期窗口视口调整回执（`POST /resize`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResizeOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 生效后的逻辑视口尺寸 `[width, height]`。
    pub logical_size: [f32; 2],
    /// 生效后的物理渲染尺寸 `[width, height]`。
    pub physical_size: [u32; 2],
    /// 生效后的 OS DPI 缩放比。
    pub scale_factor: f32,
    /// 稳定化推进帧数。
    pub settled_frames: u32,
}

/// 顶层独立键盘按键注入请求（`POST /key` 与 MCP `key`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRequest {
    /// 按键名称（如 `"PageDown"`、`"Escape"`、`"Tab"`、`"Enter"`、`"a"`、`"F5"` 等）。
    pub key: String,
    /// 可选修饰键状态（默认全为 `false`）。
    #[serde(default)]
    pub modifiers: DragModifiersSnapshot,
    /// 按键注入后是否执行 `settle` 帧稳定化（默认 `true`）。
    #[serde(default = "default_true")]
    pub settle: bool,
}

/// 顶层独立键盘按键注入回执（`POST /key` 与 MCP `key`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyOutcome {
    /// 是否执行成功。
    pub ok: bool,
    /// 已注入的按键名称。
    pub key: String,
    /// 生效的修饰键状态快照。
    pub modifiers: DragModifiersSnapshot,
    /// 稳定化推进帧数。
    pub settled_frames: u32,
}

/// 单条无头布局几何断言违规诊断（`unbound-headless::Diagnostic` 的序列化投影）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectDiagnostic {
    /// 触发的几何规则名称。
    pub rule: String,
    /// 违规节点键。
    pub node: u64,
    /// 节点构造源码位置（`file:line`）。
    pub source: String,
    /// 自根节点起的节点路径。
    pub path: String,
    /// 节点屏幕矩形 `[left, top, right, bottom]`。
    pub rect: [f32; 4],
    /// 自根节点到当前节点的祖先键链。
    pub chain: Vec<u64>,
    /// 诊断说明文本。
    pub message: String,
}

/// 单帧结构化体检快照（`GET /inspect` 与 `ui.inspect`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectJson {
    /// 所属窗口 ID。
    pub window_id: u64,
    /// 当前逻辑视口尺寸 `[width, height]`。
    pub viewport: [f32; 2],
    /// 当前物理视口尺寸 `[width, height]`。
    pub physical_viewport: [f32; 2],
    /// 当前 OS DPI 缩放比。
    pub scale_factor: f32,
    /// 当前光标快照。
    pub cursor: CursorSnapshot,
    /// 当前帧完整活跃语义树快照（含几何、Z 序与标签）。
    pub tree: TreeSnapshot,
    /// 本次参与 7 条无头几何规则检查的布局节点总数。
    pub layout_nodes: usize,
    /// 7 条纯函数几何规则是否全部通过（无违规）。
    pub clean: bool,
    /// 几何体检耗时（微秒）。
    pub elapsed_us: u64,
    /// 全部违规诊断列表（按 `(rule, node)` 确定性排序）。
    pub diagnostics: Vec<InspectDiagnostic>,
}

/// 最小复现步骤记录。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproStep {
    /// 步骤序号。
    pub index: usize,
    /// 动作或命令类型。
    pub kind: String,
    /// 载荷详情。
    pub payload: serde_json::Value,
    /// 发生窗口 ID。
    pub window_id: u64,
}

/// 最小复现导出包。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproBundle {
    /// 应用名称。
    pub app_name: String,
    /// 已录制的控制面操作序列。
    pub steps: Vec<ReproStep>,
}

/// 控制面只读性能快照响应（`GET /perf/snapshot` 与 MCP `perf_snapshot`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfSnapshotResponse {
    /// 当前三档按需性能采集模式（`off` / `live` / `recording`）。
    pub telemetry_mode: TelemetryMode,
    /// 当前是否处于显式录制会话中。
    pub is_recording: bool,
    /// 平滑显示帧率（FPS）。
    pub fps: f32,
    /// 滑动窗口活跃帧 1% Low 帧率（FPS）。
    pub fps_1_percent_low: f32,
    /// 滑动窗口活跃帧平均工作耗时（毫秒）。
    pub avg_work_ms: f32,
    /// 滑动窗口活跃帧 P95 工作耗时（毫秒）。
    pub p95_work_ms: f32,
    /// 按需非阻塞 GPU 总耗时（毫秒）；关闭或硬件不支持时为 `None`。
    pub gpu_total_ms: Option<f32>,
    /// 当前目标单帧预算（毫秒）。
    pub budget_ms: f32,
    /// 滑动窗口内工作耗时超过预算的活跃掉帧数。
    pub dropped_frames: u32,
    /// 经视口剔除后的可见图元数。
    pub visible_primitives: u32,
    /// 本帧录制的图形绘制调用数。
    pub recorded_draw_calls: u32,
    /// 跨 Pass 间接绘制运行批次数。
    pub indirect_draw_runs: u32,
    /// 进程工作集 / 常驻集字节数（Windows `WorkingSetSize`，Linux `VmRSS`）。
    pub ram_working_set_bytes: Option<u64>,
    /// 渲染器分类账追踪的互不重叠显存总字节数。
    pub vram_tracked_bytes: u64,
    /// 驱动显存预算采集可用性状态。
    pub vram_availability: MetricAvailability,
    /// 进程内存探针采集可用性状态。
    pub ram_availability: MetricAvailability,
}

/// TLSF 持久缓冲池地址空间投影后的单个桶单元格 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfTlsfBucket {
    /// 该桶内已分配字节占比（`0.0..=1.0`）。
    pub allocated_ratio: f32,
    /// 该桶内隔离待回收字节占比（`0.0..=1.0`）。
    pub quarantined_ratio: f32,
    /// 该桶内空闲字节占比（`0.0..=1.0`）。
    pub free_ratio: f32,
    /// 该桶中占比最高的主导状态（`"allocated"` / `"quarantined"` / `"free"`）。
    pub dominant_state: String,
}

/// TLSF 持久缓冲池块级拓扑与桶投影汇总 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfTlsfSummary {
    /// 拓扑单调版本号。
    pub generation: u64,
    /// 缓冲池总容量（字节）。
    pub capacity_bytes: u64,
    /// 处于活跃已分配状态的物理块总字节数。
    pub used_bytes: u64,
    /// 处于 Epoch 隔离等待退役状态的物理块总字节数。
    pub quarantined_bytes: u64,
    /// 处于空闲链表中的物理块总字节数。
    pub free_bytes: u64,
    /// 精确最大连续空闲块字节数。
    pub largest_free_bytes: u64,
    /// 物理块总数。
    pub block_count: u32,
    /// 空闲物理块总数。
    pub free_block_count: u32,
    /// 空闲碎片率（`0.0..=1.0`）。
    pub fragmentation_ratio: f32,
    /// 按地址空间投影后的固定桶数组。
    pub buckets: Vec<PerfTlsfBucket>,
}

impl PerfTlsfSummary {
    /// 将 `unbound-gpu` 导出的 [`TlsfTopologySnapshot`] 投影为指定桶数的控制面纯值 DTO。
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

/// 进程内存（RAM）、显存分类账（VRAM）与按需 TLSF 拓扑响应（`GET /perf/memory` 与 MCP `perf_memory`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfMemoryResponse {
    /// 跨平台进程内存与框架子系统账本。
    pub ram: RamLedger,
    /// GPU 显存分类账与驱动预算快照。
    pub vram: VramLedgerSnapshot,
    /// 可选 TLSF 持久缓冲池块级拓扑投影汇总（首次请求若尚未导出可能为 `None`）。
    pub tlsf: Option<PerfTlsfSummary>,
}

/// 开始两段式性能录制请求（`POST /perf/record/start` 与 MCP `perf_record_start`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStartRequest {
    /// 可选录制标签名称。
    #[serde(default)]
    pub label: Option<String>,
}

/// 开始两段式性能录制响应（`POST /perf/record/start` 与 MCP `perf_record_start`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStartResponse {
    /// 当前是否已处于录制状态。
    pub recording: bool,
    /// 录制开始时的单调时钟时间戳（毫秒）。
    pub started_at_ms: f64,
    /// 可选录制标签名称。
    pub label: Option<String>,
}

/// 停止两段式性能录制响应（`POST /perf/record/stop` 与 MCP `perf_record_stop`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfRecordStopResponse {
    /// 本次录制会话产出的结构化汇总报告；若此前未在录制则为 `None`。
    pub summary: Option<PerformanceRecordingSummary>,
}

/// 单帧渲染解剖捕获响应（`POST /perf/capture-frame` 与 MCP `perf_capture_frame`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfCaptureFrameResponse {
    /// 捕获到的纯 CPU 单帧渲染解剖快照；若尚未完成任何宿主渲染帧则为 `None`。
    pub capture: Option<FrameCaptureSnapshot>,
}

/// 性能基线管理与增量对比显式动作。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PerfDiffAction {
    /// 将当前实时性能指标保存为指定名称的基线。
    SaveBaseline {
        /// 基线名称。
        name: String,
    },
    /// 将当前实时性能指标与已保存的指定基线计算增量对比报告。
    CompareBaseline {
        /// 已保存的基线名称。
        name: String,
    },
}

/// 性能基线保存或增量对比请求（`POST /perf/diff` 与 MCP `perf_diff`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfDiffRequest {
    /// 要对照的已保存基线名称（当 `action` 为 `None` 时生效）。
    #[serde(default)]
    pub baseline_name: String,
    /// 可选同时将当前指标保存为指定名称的基线。
    #[serde(default)]
    pub save_current_as: Option<String>,
    /// 可选显式动作（`saveBaseline` 或 `compareBaseline`）；设置时优先按该动作语义执行。
    #[serde(default)]
    pub action: Option<PerfDiffAction>,
}

/// 性能基线保存或增量对比响应（`POST /perf/diff` 与 MCP `perf_diff`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfDiffResponse {
    /// 本次请求保存的基线名称（若执行了保存）。
    pub saved_baseline: Option<String>,
    /// 与目标基线计算得到的全量增量对比报告（若目标基线存在且请求对比）。
    pub report: Option<PerformanceDiffReport>,
}

/// DevTools 顶层一级面板导航目标。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DevToolsPanelTarget {
    /// 元素检查器与语义树面板。
    #[default]
    Elements,
    /// 实时控制台日志流面板。
    Console,
    /// 性能剖析、显存与单帧解剖面板。
    Performance,
    /// 显存资源检视器面板。
    Vram,
}

/// DevTools Performance 面板内的子视图导航目标。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerformanceSubViewTarget {
    /// 实时帧耗时与录制时间线视图。
    #[default]
    Timeline,
    /// RAM / VRAM 分类账与 TLSF 拓扑视图。
    #[serde(alias = "memory_vram", alias = "memory-vram")]
    MemoryVram,
    /// 单帧渲染解剖与过度绘制热力图视图。
    #[serde(alias = "frame_capture", alias = "frame-capture")]
    FrameCapture,
}

/// DevTools 面板显隐与视图导航请求（`POST /devtools/navigate` 与 MCP `devtools_navigate`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevToolsNavigateRequest {
    /// 可选显式设置 DevTools 面板开关状态。
    #[serde(default)]
    pub open: Option<bool>,
    /// 可选切换顶层一级面板（`elements` / `performance` / `vram`）。
    #[serde(default)]
    pub panel: Option<DevToolsPanelTarget>,
    /// 可选切换性能面板子视图（`timeline` / `memoryVram` / `frameCapture`）。
    #[serde(default)]
    pub perf_view: Option<PerformanceSubViewTarget>,
    /// 可选在 Elements 面板高亮并展开指定控件节点键。
    #[serde(default)]
    pub highlight_node_key: Option<u64>,
    /// 可选在单帧解剖视图高亮指定宿主图元索引。
    #[serde(default)]
    pub highlight_primitive: Option<u32>,
}

/// DevTools 面板显隐与视图导航响应（`POST /devtools/navigate` 与 MCP `devtools_navigate`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevToolsNavigateResponse {
    /// 操作完成后的 DevTools 开关状态。
    pub open: bool,
    /// 当前生效的顶层一级面板。
    pub panel: DevToolsPanelTarget,
    /// 当前生效的性能面板子视图。
    pub perf_view: PerformanceSubViewTarget,
}

/// 控制面控制台日志单条 JSON 载荷（`GET /console` 与 MCP `console_read`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEntryJson {
    /// 全局单调递增日志序列号。
    pub seq: u64,
    /// 相对启动捕获时刻的毫秒时间戳。
    pub timestamp_ms: u64,
    /// 日志来源（`stdout` / `stderr` / `log` / `tracing`）。
    pub source: String,
    /// 日志级别（`trace` / `debug` / `info` / `warn` / `error`）。
    pub level: String,
    /// 可选模块目标。
    pub target: String,
    /// 纯文本内容（或 `include_ansi = true` 时的原始 ANSI 文本）。
    pub text: String,
}

/// 控制台日志查询请求参数（`GET /console` 与 MCP `console_read`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleQueryRequest {
    /// 仅返回 `seq > since_seq` 的增量日志。
    #[serde(default)]
    pub since_seq: Option<u64>,
    /// 最多返回的最新条目数。
    #[serde(default)]
    pub limit: Option<usize>,
    /// 最低日志级别过滤（`trace` / `debug` / `info` / `warn` / `error`）。
    #[serde(default)]
    pub min_level: Option<String>,
    /// 日志来源过滤（`stdout` / `stderr` / `log` / `tracing`）。
    #[serde(default)]
    pub source: Option<String>,
    /// 大小写不敏感子串搜索词。
    #[serde(default)]
    pub search: Option<String>,
    /// 是否返回含原始 ANSI 转义序列的文本（默认 `false` 返回纯文本）。
    #[serde(default)]
    pub include_ansi: bool,
}

/// 控制台日志查询响应（`GET /console` 与 MCP `console_read`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleQueryResponse {
    /// 过滤后的日志条目列表。
    pub entries: Vec<ConsoleEntryJson>,
    /// 轻量控制台缓冲统计摘要。
    pub stats: unbound_widgets::devtools::DevToolsConsoleStats,
}

/// 显存资源预算与硬件可用性摘要 DTO（`GET /perf/vram/resources`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramBudgetDto {
    /// 12 类已追踪显存总字节数。
    pub tracked_total_bytes: u64,
    /// 渲染管线内部辅助缓冲与每帧深度附件总字节数。
    pub pipeline_internal_bytes: u64,
    /// `VK_EXT_memory_budget` 上报的驱动实际设备本地显存占用（若可用）。
    pub driver_usage_bytes: Option<u64>,
    /// `VK_EXT_memory_budget` 上报的驱动显存预算（若可用）。
    pub driver_budget_bytes: Option<u64>,
    /// 驱动实际占用与已追踪总量的差值。
    pub uncategorized_delta_bytes: Option<u64>,
    /// 当前是否运行在 CPU 软光栅化驱动（如 Lavapipe / SwiftShader）。
    pub is_software_rasterizer: bool,
    /// 硬件显存预算遥测可用性状态（含 `Unavailable { reason }`）。
    pub availability: MetricAvailability,
}

/// 5 路宿主可见 Staging 缓冲分解 DTO（含延迟退役队列）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramStagingBreakdownDto {
    /// 核心渲染器通用回读与上传 Staging 缓冲字节数。
    pub core_staging_bytes: u64,
    /// `TileAtlasManager` Staging 环与延迟销毁队列总字节数。
    pub tile_atlas_staging_bytes: u64,
    /// `Bc7AtlasManager` Staging 环与延迟销毁队列总字节数。
    pub bc7_atlas_staging_bytes: u64,
    /// `VideoSurfaceManager` Staging 环与延迟销毁队列总字节数。
    pub video_staging_bytes: u64,
    /// `AtlasSet` 持久化同步上传 Staging 缓冲字节数。
    pub atlas_staging_bytes: u64,
    /// 处于延迟销毁队列等待围栏退役的 Staging 字节数汇总。
    pub deferred_staging_bytes: u64,
    /// 5 路 Staging 缓冲字节总和。
    pub total_bytes: u64,
}

/// 12 类显存分类汇总条目 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramCategorySummaryDto {
    /// 稳定分类标识（如 `"GlyphAtlas"` / `"ExternalTexture"`）。
    pub category: String,
    /// 本地化分类显示名称。
    pub display_name: String,
    /// 该分类已追踪字节数（与 `GpuMemoryLedger` 对应字段严格一致）。
    pub bytes: u64,
    /// 该分类下包含的物理资源条目数。
    pub resource_count: u32,
}

/// L2 按需图集装箱子项明细 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramSubItemDto {
    /// 子项显示标签（优先 `debug_label`，缺省为框架语义描述）。
    pub label: String,
    /// 物理纹理中的像素矩形 `[x, y, width, height]`。
    pub pixel_rect: [u32; 4],
    /// 归一化 UV 矩形 `[u_min, v_min, u_max, v_max]`。
    pub uv_rect: [f32; 4],
    /// 子项估算占用字节数。
    pub bytes: u64,
    /// 补充元信息。
    pub meta: String,
}

/// L1/L2 显存资源条目 DTO。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourceDto {
    /// 快照内确定性唯一资源 ID。
    pub id: u64,
    /// 物理资源细分类别稳定标识。
    pub kind: String,
    /// 归属的 12 类显存分类稳定标识。
    pub category: String,
    /// 宿主可选注入的原始语义调试标签（未注入时为 `None`）。
    pub debug_label: Option<String>,
    /// 本地化回退显示名称（优先 `debug_label`，缺失时按类别与尺寸/ID 合成）。
    pub display_name: String,
    /// 像素格式或缓冲类型描述。
    pub format: String,
    /// 宽度（像素；线性缓冲时为 `0`）。
    pub width: u32,
    /// 高度（像素；线性缓冲时为 `0`）。
    pub height: u32,
    /// 驱动实际分配或计账的显存/缓冲精确字节数。
    pub allocation_bytes: u64,
    /// 理论像素/载荷估算字节数。
    pub estimated_bytes: u64,
    /// 是否仅基于理论估算。
    pub is_estimated_only: bool,
    /// 绑定的外部或内部 Bindless 槽位。
    pub bindless_slot: Option<u32>,
    /// 图集层索引。
    pub layer_index: Option<u32>,
    /// 图集装箱或显存池占用率（`0.0..=1.0`）。
    pub occupancy_ratio: Option<f32>,
    /// 装箱子项计数。
    pub sub_item_count: u32,
    /// 是否支持零拷贝主通道采样预览及离屏 Blit PNG 导出。
    pub previewable: bool,
    /// 若不可采样，标注具体技术原因。
    pub unsampleable_reason: Option<String>,
    /// 资源绑定或分配代次。
    pub generation: u64,
    /// L2 按需采集的装箱子项列表（仅当 `includeSubItems=true` 或指定 `resourceId` 时填充）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_items: Option<Vec<PerfVramSubItemDto>>,
}

/// 只读显存资源盘点查询请求（`GET /perf/vram/resources` 与 MCP `perf_vram_resources`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourcesQuery {
    /// 可选按 12 类显存分类过滤。
    #[serde(default)]
    pub category: Option<String>,
    /// 是否采集 L2 装箱子项明细（指定 `resourceId` 时自动采集该资源子项）。
    #[serde(default)]
    pub include_sub_items: bool,
    /// 可选仅查询指定资源 ID。
    #[serde(default)]
    pub resource_id: Option<u64>,
    /// 分页起始偏移（默认 `0`）。
    #[serde(default)]
    pub offset: usize,
    /// 分页最大返回条数（默认 `200`）。
    #[serde(default)]
    pub limit: Option<usize>,
}

/// 只读显存资源盘点响应（`GET /perf/vram/resources` 与 MCP `perf_vram_resources`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfVramResourcesResponse {
    /// 12 类已追踪显存总字节数。
    pub tracked_total_bytes: u64,
    /// 渲染管线内部辅助缓冲与每帧深度附件总字节数。
    pub pipeline_internal_bytes: u64,
    /// 显存预算与硬件可用性摘要（含 `Unavailable { reason }`）。
    pub budget: PerfVramBudgetDto,
    /// 5 路宿主可见 Staging 缓冲分解。
    pub staging_breakdown: PerfVramStagingBreakdownDto,
    /// 12 类显存分类汇总（顺序与 `VramCategory::ALL` 一致）。
    pub categories: Vec<PerfVramCategorySummaryDto>,
    /// 过滤后的匹配资源总数（分页前）。
    pub total_resources: usize,
    /// 当前分页偏移量。
    pub offset: usize,
    /// 当前分页上限。
    pub limit: usize,
    /// 分页后的显存资源条目列表。
    pub resources: Vec<PerfVramResourceDto>,
}

/// 把二进制切片编码为标准 Base64 字符串。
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

/// 把标准 Base64 字符串解码为字节数组。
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
        DevToolsNavigateRequest, DevToolsNavigateResponse, DevToolsPanelTarget,
        PerfCaptureFrameResponse, PerfDiffAction, PerfDiffRequest, PerfDiffResponse,
        PerfMemoryResponse, PerfRecordStartRequest, PerfRecordStartResponse,
        PerfRecordStopResponse, PerfSnapshotResponse, PerfTlsfSummary, PerfVramBudgetDto,
        PerfVramCategorySummaryDto, PerfVramResourceDto, PerfVramResourcesQuery,
        PerfVramResourcesResponse, PerfVramStagingBreakdownDto, PerfVramSubItemDto,
        PerformanceSubViewTarget,
    };
    use unbound_gpu::{TlsfBlockSegment, TlsfBlockState, TlsfTopologySnapshot};
    use unbound_widgets::{
        FrameCaptureSnapshot, MetricAvailability, PerformanceDiffReport, PerformanceMetricDelta,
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

        let capture_resp = PerfCaptureFrameResponse {
            capture: Some(FrameCaptureSnapshot {
                frame_id: 42,
                viewport: [1280.0, 720.0],
                total_primitives: 100,
                visible_primitives: 88,
                culled_primitives: 12,
                ..FrameCaptureSnapshot::default()
            }),
        };
        let capture_resp_rt: PerfCaptureFrameResponse = serde_json::from_str(
            &serde_json::to_string(&capture_resp).expect("serialize PerfCaptureFrameResponse"),
        )
        .expect("deserialize PerfCaptureFrameResponse");
        assert_eq!(capture_resp_rt, capture_resp);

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
            panel: Some(DevToolsPanelTarget::Performance),
            perf_view: Some(PerformanceSubViewTarget::MemoryVram),
            highlight_node_key: Some(99),
            highlight_primitive: Some(7),
        };
        let nav_req_rt: DevToolsNavigateRequest = serde_json::from_str(
            &serde_json::to_string(&nav_req).expect("serialize DevToolsNavigateRequest"),
        )
        .expect("deserialize DevToolsNavigateRequest");
        assert_eq!(nav_req_rt, nav_req);

        let nav_resp = DevToolsNavigateResponse {
            open: true,
            panel: DevToolsPanelTarget::Performance,
            perf_view: PerformanceSubViewTarget::FrameCapture,
        };
        let nav_resp_rt: DevToolsNavigateResponse = serde_json::from_str(
            &serde_json::to_string(&nav_resp).expect("serialize DevToolsNavigateResponse"),
        )
        .expect("deserialize DevToolsNavigateResponse");
        assert_eq!(nav_resp_rt, nav_resp);

        let nav_vram = DevToolsNavigateRequest {
            open: Some(true),
            panel: Some(DevToolsPanelTarget::Vram),
            perf_view: None,
            highlight_node_key: None,
            highlight_primitive: None,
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
    }
}
