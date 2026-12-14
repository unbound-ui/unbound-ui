//! UI 线程侧控制面请求桥与语义动作 / 手势会话 / 虚拟拖拽 / 时钟执行器。
//!
//! 严守三条不可让步的约定：
//! 1. **语义优先、禁止外部原始坐标滥用**：语义动作仅接受节点 ID；分阶段手势优先使用
//!    [`SemanticAnchorTarget`] 语义锚点与窗外相对坐标，原始窗口坐标必须显式开启调试开关；
//! 2. **禁止 OS 级输入注入**：仅向 `AppRuntime` 注入进程内合成指针/键盘/文本事件，
//!    或通过 `VirtualPlatformDnD` 驱动测试期虚拟平台拖拽契约；
//! 3. **禁止第二套语义**：树快照与节点查询直接消费 `unbound_a11y::Semantics`。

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
    GestureOutcome, HoverOutcome, HoverRequest, InspectDiagnostic, InspectJson, KeyOutcome,
    KeyRequest, NodeQuerySpec, NodeSnapshot, PerfDiffAction, PerfDiffRequest, PerfDiffResponse,
    PerfMemoryResponse, PerfRecordStartResponse, PerfRecordStopResponse, PerfSnapshotResponse,
    PerfTlsfSummary, PerfVramBudgetDto, PerfVramCategorySummaryDto, PerfVramResourceDto,
    PerfVramResourcesQuery, PerfVramResourcesResponse, PerfVramStagingBreakdownDto,
    PerfVramSubItemDto, PerformanceSubViewTarget, ReproStep, ResizeOutcome, ResizeRequest,
    ScreenshotResult, SemanticActionSpec, TreeSnapshot, WaitConditionSpec, encode_base64,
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

/// 默认单次请求等待 UI 线程回执的超时时间。
pub const DEFAULT_BRIDGE_TIMEOUT: Duration = Duration::from_secs(10);

/// 帧稳定化最大推进帧数，避免连续动画导致无限等待。
const MAX_SETTLE_FRAMES: u32 = 8;

/// 发送至特定窗口 UI 线程的内部控制面请求。
pub(crate) enum BridgeCommand {
    /// 读取稳定化后的语义树。
    QueryTree,
    /// 按查询条件查找节点。
    FindNodes { query: NodeQuerySpec },
    /// 执行语义动作并按需等待帧稳定。
    PerformAction {
        action: SemanticActionSpec,
        settle: bool,
        include_tree: bool,
    },
    /// 等待条件满足。
    WaitCondition {
        condition: WaitConditionSpec,
        timeout_ms: u64,
    },
    /// 列举 `CommandRegistry` 命令。
    ListCommands,
    /// 执行 `CommandRegistry` 命令。
    RunCommand { id: String, settle: bool },
    /// 调用宿主自定义 `app.*` 扩展处理器。
    CallExtension {
        method: String,
        params: serde_json::Value,
        settle: bool,
    },
    /// 截取当前窗口画面（手势激活期间跳过默认 `settle` 以保护瞬态预览）。
    Screenshot,
    /// 执行一条分阶段有状态手势动作。
    Gesture {
        action: StagedGestureAction,
        allow_raw_coords: bool,
    },
    /// 只读查询当前手势会话与拖拽诊断状态（不结束会话，不触发 `settle`）。
    GestureStatus,
    /// 只读查询完整拖拽诊断快照（不结束会话，不触发 `settle`）。
    DragStatus,
    /// 驱动当前窗口绑定的 [`VirtualPlatformDnD`] 测试注入器。
    DndInject { spec: DndInjectSpec },
    /// 在无头/测试模式下按固定帧步长推进确定性虚拟时钟。
    ClockAdvance { ms: u64 },
    /// 无按键自由指针悬停/移动（不依赖拖拽手势会话）。
    Hover { request: HoverRequest },
    /// 只读查询当前帧解析出的逻辑光标样式。
    Cursor,
    /// 读写或清空运行时内存剪贴板。
    Clipboard { request: ClipboardRequest },
    /// 运行期动态调整逻辑视口尺寸与 DPI 缩放比。
    Resize { request: ResizeRequest },
    /// 顶层独立键盘按键注入（无需启动拖拽手势会话）。
    Key { request: KeyRequest },
    /// 按需运行 `unbound-headless::Harness` 7 条几何规则并导出结构化体检快照。
    Inspect,
    /// 只读查询当前性能快照（绝不触发 `settle` 重绘）。
    PerfSnapshot,
    /// 只读查询 RAM/VRAM 账本与按需 TLSF 桶投影拓扑（绝不触发 `settle` 重绘）。
    PerfMemory { include_tlsf_buckets: Option<usize> },
    /// 只读查询 L1/L2 显存资源盘点与预算摘要（绝不触发 `settle` 重绘）。
    PerfVramResources(PerfVramResourcesQuery),
    /// 非阻塞开启两段式性能录制并自动激活 `ControlPlane` 遥测消费者。
    PerfRecordStart { label: Option<String> },
    /// 结束当前两段式性能录制并返回结构化汇总报告。
    PerfRecordStop,
    /// 保存命名性能基线或与已保存基线计算增量 Diff 报告。
    PerfDiff(PerfDiffRequest),
    /// 控制 DevTools 显隐、面板页签切换与节点/图元/帧调试联动导航。
    DevToolsNavigate(DevToolsNavigateRequest),
    /// 阶段一：触发单帧 GPU 渲染管线捕获（ADR-0103 非阻塞提交）。
    RenderCapture {
        request: RenderCaptureApiRequest,
        test_injectors_enabled: bool,
        offscreen: bool,
    },
    /// 阶段二：在捕获完成后读取 ≤ 8 KiB 摘要载荷。
    RenderCaptureSummary { capture_id: u64 },
    /// 查询本窗口 `RenderCaptureStore` 是否持有指定 `capture_id`（用于多窗路由校验）。
    RenderHasCapture { capture_id: u64 },
    /// 列举本窗口存活的抓帧快照清单。
    RenderListCaptures,
    /// 分页查询指定抓帧的 Pass / Event 列表。
    RenderListEvents(RenderListEventsRequest),
    /// 查询单个 Pass / Event 的管线、绑定、资源与可选图元分页明细。
    RenderInspectEvent(RenderInspectEventRequest),
    /// 查询宿主物理坐标 `(x, y)` 处的像素历史贡献链路。
    RenderPixelHistory(RenderPixelHistoryRequest),
    /// 回读指定抓帧目标的统计信息并按需导出私有目录 PNG 或受限内联缩略图。
    RenderReadbackTarget(RenderReadbackTargetRequest),
    /// 对比同一窗口两次抓帧的 Pass/耗时/图元/Indirect 差异。
    RenderDiffCaptures(RenderDiffCapturesRequest),
    /// 切换实时视口或冻结画布的渲染诊断可视化模式。
    RenderSetDiagnosticMode(RenderSetDiagnosticModeRequest),
}

/// 内部控制面回执。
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
    Error(String),
}

pub(crate) struct PendingBridgeItem {
    pub(crate) command: BridgeCommand,
    pub(crate) reply: Sender<BridgeResponse>,
}

/// 控制面跨线程发送端（可安全跨线程克隆并由网关持有）。
#[derive(Clone)]
pub struct ControlBridge {
    tx: Sender<PendingBridgeItem>,
}

impl ControlBridge {
    /// 创建一对跨线程发送端与 UI 线程接收端（默认使用虚拟时钟，窗口 ID 为 `1`）。
    #[must_use]
    pub fn new() -> (Self, ControlBridgeHandle) {
        Self::new_with_clock(1, ClockMode::Virtual)
    }

    /// 创建指定窗口 ID 与时钟模式的控制面桥接句柄。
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

/// UI 线程侧控制面接收句柄。
///
/// 内部封装本窗口专属的 [`GestureSessionManager`]、[`TestClock`] 与 [`VirtualPlatformDnD`]，
/// 支持每帧 `drain` 自动租约轮询与真机物理输入/`Esc` 抢占取消。
pub struct ControlBridgeHandle {
    rx: Receiver<PendingBridgeItem>,
    state: Mutex<ControlBridgeWindowState>,
}

/// 宿主自定义 `app.*` 扩展处理器回调。
pub type ExtensionCallback<A> = Box<
    dyn FnMut(&mut AppRuntime<A>, &str, serde_json::Value) -> Result<serde_json::Value, String>
        + Send,
>;

/// 窗口帧回读截图回调：返回 `(width, height, rgba8_bytes)`。
pub type ScreenshotCallback<A> =
    Box<dyn FnMut(&mut AppRuntime<A>) -> Result<(u32, u32, Vec<u8>), String>>;

/// 可借用当前帧宿主资源（如 `&mut Renderer`）的作用域离屏截图回调。
pub type ScopedScreenshotCallback<'s, A> =
    dyn FnMut(&mut AppRuntime<A>) -> Result<(u32, u32, Vec<u8>), String> + 's;

/// 宿主作用域回调契约：允许控制面在不破坏单一可变借用的前提下同时访问离屏截图与只读显存盘点。
pub trait ScopedHostHooks<A: Application> {
    /// 按需采集当前窗口离屏 RGBA8 截图。
    fn capture_screenshot(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let _ = runtime;
        Err("screenshot readback is not available on this window".to_owned())
    }

    /// 按需采集 L1 显存资源盘点快照（只读，绝不触发 `settle_runtime`）。
    fn collect_vram_inventory(
        &mut self,
        runtime: &mut AppRuntime<A>,
    ) -> Option<unbound_gpu::GpuVramInventorySnapshot> {
        let _ = runtime;
        None
    }

    /// 指示宿主窗口是否绑定了活跃 GPU 渲染器（决定 `render_capture` 走非阻塞 GPU 捕获还是 L2 降级快照）。
    fn has_live_gpu_renderer(&self) -> bool {
        false
    }

    /// 返回窗口当前可渲染状态（最小化、挂起、物理尺寸、离屏标志）。
    fn window_renderability(
        &self,
        runtime: &AppRuntime<A>,
    ) -> Option<crate::render_capture_store::WindowRenderability> {
        let _ = runtime;
        None
    }

    /// 在活跃 GPU 上执行指定抓帧像素历史查询（返回 `None` 时由 CPU 图元链表降级回退）。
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

    /// 在活跃 GPU 上回读指定抓帧已捕获的 RT 快照像素（返回 `None` 时回退零填充占位）。
    fn readback_captured_rt(
        &mut self,
        capture: &unbound_gpu::capture::FrameCaptureResult,
        snapshot_index: usize,
    ) -> Option<Result<ReadbackPixels, String>> {
        let _ = (capture, snapshot_index);
        None
    }

    /// 将诊断可视化模式同步应用到实时视口渲染器。
    fn set_live_diagnostic_mode(&mut self, mode: unbound_gpu::capture::DiagnosticViewMode) {
        let _ = mode;
    }
}

/// GPU / CPU 渲染目标回读像素缓冲。
#[derive(Clone, Debug)]
pub enum ReadbackPixels {
    /// 8-bit 线性/sRGB RGBA 颜色像素缓冲。
    Rgba8 {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// 32-bit 浮点深度缓冲（`D32_SFLOAT`）。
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

/// 供 `unbound-ui` 等轻量门面宿主在 UI 主线程排空控制面请求的回调契约。
///
/// 通过单一 `&mut self` 接收者避免多闭包并发借用冲突，使未持有完整 `AppRuntime` 的门面窗口
/// 也能 100% 复用 `ControlPlaneGateway` 与 `/status`、`/windows`、`/commands`、`/ext`、
/// `/screenshot`、`/resize`、`/cursor`、`/key`、`/mcp` 协议。
pub trait FacadeControlHost {
    /// 当前窗口逻辑视口尺寸 `[width, height]`。
    fn viewport_logical(&self) -> [f32; 2];

    /// 当前窗口物理视口尺寸 `[width, height]`。
    fn viewport_physical(&self) -> [u32; 2];

    /// 当前 DPI 缩放比。
    fn scale_factor(&self) -> f32;

    /// 当前逻辑光标坐标 `[x, y]`。
    fn cursor_position(&self) -> [f32; 2];

    /// 执行应用自定义 `app.*` 控制面命令（含 `app.control.inspect` / `app.control.action`）。
    fn call_extension(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String>;

    /// 按需离屏截图并返回 `(width, height, rgba8_bytes)`。
    fn capture_screenshot(&mut self) -> Result<(u32, u32, Vec<u8>), String> {
        Err("screenshot readback is not available on this window".to_owned())
    }

    /// 响应运行期逻辑尺寸与 DPI 缩放变更请求。
    fn resize(&mut self, request: ResizeRequest) -> Result<ResizeOutcome, String> {
        let _ = request;
        Err("resize is not supported on this window".to_owned())
    }

    /// 响应显式 `allowRawCoords: true` 下的原始窗口坐标悬停移动。
    fn hover_raw(&mut self, x: f32, y: f32) {
        let _ = (x, y);
    }

    /// 响应顶层键盘按键注入。
    fn inject_key(&mut self, request: KeyRequest) -> Result<KeyOutcome, String> {
        let _ = request;
        Err("key injection is not supported on this window".to_owned())
    }
}

impl ControlBridgeHandle {
    /// 在 UI 线程每帧排空控制面请求、轮询手势租约超时并按需完成 `settle` 帧稳定同步。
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

    /// 与 [`Self::drain`] 语义一致，但接受可借用当前帧宿主资源（如 `&mut Renderer`）的按需离屏截图闭包。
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

    /// 与 [`Self::drain_with_screenshot`] 语义一致，但额外支持按需只读显存盘点采集钩子。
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
            // 视口尺寸或缩放比变化后立即交还宿主循环，确保离屏渲染目标先完成重建与重绘，
            // 再处理同一批次后续可能到达的 `Screenshot` 请求。
            if is_resize {
                break;
            }
        }
    }

    /// 面向 `unbound-ui` 门面宿主的无 `AppRuntime` 控制面请求排空接口。
    ///
    /// 在 UI 主线程非阻塞排空本窗口队列并回传响应；遇到 `Resize` 请求后立即交还循环，
    /// 以便宿主先完成视口与离屏渲染目标同步，再处理后续可能到达的 `Screenshot` 请求。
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

    /// 真机物理鼠标按下抢占接口：若存在活跃 `ctl` 手势会话，立即安全回滚并归还控制权。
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

    /// 真机物理按键抢占接口：检测到真实 `Esc` 按下时立即取消活跃 `ctl` 手势会话。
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

    /// 返回本窗口绑定的 [`VirtualPlatformDnD`] 共享句柄（线程安全可克隆）。
    #[must_use]
    pub fn virtual_dnd(&self) -> VirtualPlatformDnD {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .virtual_dnd
            .clone()
    }

    /// 当前窗口是否存在活跃的 `ctl` 手势会话。
    #[must_use]
    pub fn has_active_gesture(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .is_active()
    }

    /// 返回当前活跃手势会话 ID（无活跃会话时返回 `None`）。
    #[must_use]
    pub fn active_gesture_session_id(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .active_session()
            .map(|s| s.session_id().to_owned())
    }

    /// 返回最近一次手势取消、租约超时或物理抢占终止记录。
    #[must_use]
    pub fn last_gesture_termination(&self) -> Option<GestureTermination> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .last_termination()
            .cloned()
    }

    /// 动态配置本窗口后续新建手势会话的租约超时时长（毫秒）。
    pub fn set_gesture_lease_timeout_ms(&self, timeout_ms: u64) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gestures
            .set_lease_timeout_ms(timeout_ms);
    }

    /// 切换本窗口的运行时时钟模式（[`ClockMode::Virtual`] 或 [`ClockMode::Wall`]）。
    pub fn set_clock_mode(&self, mode: ClockMode) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.clock = TestClock::new(mode);
    }

    /// 读取本窗口当前时钟时间戳（毫秒）。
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
        } => {
            if !method.starts_with("app.") {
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
            match host.call_extension(&method, params) {
                Ok(result) => BridgeResponse::Extension {
                    result,
                    settled_frames: u32::from(settle),
                },
                Err(err) => BridgeResponse::Error(err),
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
        } => {
            if !method.starts_with("app.") {
                return BridgeResponse::Error(format!(
                    "extension method `{method}` must start with `app.`"
                ));
            }
            let Some(handler) = extension else {
                return BridgeResponse::Error(format!(
                    "no app.* extension handler registered for `{method}`"
                ));
            };
            if let Some(sink) = repro_sink {
                let idx = sink.len();
                sink.push(ReproStep {
                    index: idx,
                    kind: "ext".to_owned(),
                    payload: serde_json::json!({ "method": method, "params": params }),
                    window_id,
                });
            }
            match handler(runtime, &method, params) {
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
                Err(err) => BridgeResponse::Error(err),
            }
        }
        BridgeCommand::Screenshot => {
            // 手势会话激活期间严格保护瞬态预览，跳过默认 `settle` 且绝不结束手势。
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
            // 严格只读：不触发 `settle`，不结束活跃手势会话。
            let mut step = state.gestures.status(runtime);
            step.snapshot.occluded_by_external = state.virtual_dnd.is_occluded_by_external();
            BridgeResponse::Gesture(step_outcome_to_protocol(
                step,
                state.gestures.is_active(),
                state.gestures.last_termination().cloned(),
            ))
        }
        BridgeCommand::DragStatus => {
            // 严格只读：不触发 `settle`，不结束活跃手势会话。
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
        BridgeCommand::Cursor => {
            // 严格只读：不触发 `settle`，手势期间亦可安全查询。
            BridgeResponse::Cursor(snapshot_cursor(runtime))
        }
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
            let mut diagnostics: Vec<InspectDiagnostic> = report
                .diagnostics
                .into_iter()
                .map(|diag| InspectDiagnostic {
                    rule: diag.rule.name().to_owned(),
                    node: diag.node,
                    source: format!("{}:{}", diag.loc.file, diag.loc.line),
                    path: diag.path,
                    rect: [
                        diag.rect.origin.x,
                        diag.rect.origin.y,
                        diag.rect.origin.x + diag.rect.size.x,
                        diag.rect.origin.y + diag.rect.size.y,
                    ],
                    chain: diag.chain,
                    message: diag.message,
                })
                .collect();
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
            // 只读查询：绝不调用 `settle_runtime`，保护按需重绘静止零功耗。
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
            // 只读查询：绝不调用 `settle_runtime`；若尚未导出 TLSF 拓扑则登记按需请求供下一帧导出。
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
            // 只读查询：绝不调用 `settle_runtime`，直接按需采集 L1 快照与请求的 L2 子项。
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

/// 将控制面导航请求中的顶层面板页签、性能子视图、图元高亮与 Frame 联动目标同步至 DevTools 状态。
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
                display_name: vram_category_label(cat, strings).to_owned(),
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
            display_name: vram_category_label(cat, strings).to_owned(),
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
                display_name: format_vram_resource_display_name(res, strings),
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
/// 将 [`CursorKind`] 映射为稳定英文协议字符串及可选自定义光标 ID。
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

/// 采集当前运行时的只读光标快照。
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

/// 帧稳定化同步（`settle`）：推进运行时 `tick` 与 `frame` 直至语义与布局稳定。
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

/// 将 `RGBA8` 像素缓冲编码为 PNG 字节流。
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

/// 从 `unbound_a11y::Semantics` 生成只读语义树快照（深度优先前序 + 环检测）。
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

/// 按 `NodeQuerySpec` 过滤语义树节点。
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

/// 在 `AppRuntime` 上执行语义动作（由节点矩形算出内部中心点并注入合成事件）。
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
