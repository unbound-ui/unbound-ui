//! Windows 平台 `WebView2Host` 非阻塞异步双模式渲染宿主完整实现。
//!
//! 基于单 `CoreWebView2Environment` + 单 `ICoreWebView2CompositionController`：
//! - 纯非阻塞异步状态机：构造立即返回 `Creating` 态句柄，期间收到的控制命令入队暂存并在
//!   就绪后按序幂等冲刷；生产路径零嵌套消息泵（彻底移除 `pump_messages_until`），
//!   每当事件、状态迁跃或新帧到达时触发零耦合 `on_wake` 回调唤醒主循环；
//! - 默认离屏内置纹理模式：WinRT `ContainerVisual` + WGC (`CreateFromVisual` + `CreateFreeThreaded`)，
//!   开启 `ID3D10Multithread` 多线程保护并排除 `DXGI_ADAPTER_FLAG_SOFTWARE` 软件驱动，
//!   按 `CaptureReadbackPolicy` 保障 `take_latest_frame()` 稳定产出 RGBA8 帧；
//! - 零重载双模式热切：通过 `put_RootVisualTarget` 与 `put_ParentWindow` 在离屏 Visual 与安全区子 `HWND`
//!   之间实时互切，失败先回滚，采用 `SW_SHOWNOACTIVATE` 与外部父窗口 `WS_CLIPCHILDREN` 保护；
//! - 完整覆盖 `NavigateToString`、虚拟主机目录映射、历史前进/后退/停止、`NewWindowRequested` 拦截、
//!   鼠标与键盘输入转发、`SetRasterizationScale`、`SetIsMuted`、非阻塞事件化 `CapturePreview(PNG)` 与
//!   `TrySuspend` / `Resume` 及 `ProcessFailed` 自动恢复与 3 次崩溃熔断终态。

mod environment;
mod wgc;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, atomic::AtomicU64};
use std::time::Duration;

use unbound_gpu::{
    ExternalImageDesc, ExternalMemoryHandleKind, ExternalTextureFormat, PhysicalDeviceLuid,
};
use unbound_platform::ChildWindowRect;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND,
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND,
    COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL, COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE,
    COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN,
    COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE, COREWEBVIEW2_WEB_ERROR_STATUS,
    ICoreWebView2, ICoreWebView2_3, ICoreWebView2_8, ICoreWebView2CompositionController,
    ICoreWebView2Controller, ICoreWebView2Controller3, ICoreWebView2Environment,
    ICoreWebView2Environment3, ICoreWebView2Environment10,
    ICoreWebView2NavigationCompletedEventArgs2,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CapturePreviewCompletedHandler,
    CreateCoreWebView2CompositionControllerCompletedHandler, DocumentTitleChangedEventHandler,
    ExecuteScriptCompletedHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, ProcessFailedEventHandler, TrySuspendCompletedHandler,
    string_from_pcwstr,
};
use windows::Graphics::Capture::GraphicsCaptureSession;
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_F6, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, GWL_STYLE,
    GetClassNameW, GetWindowLongW, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW,
};
use windows_core::{BOOL, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

use crate::capture_policy::{
    CaptureReadbackPolicy, CaptureTierDecision, OffscreenCaptureTier, SharedTextureExportInfo,
    is_device_removed_hresult,
};
use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
use crate::host::WebViewHost;
use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewHostResourceAccessKind, WebViewKeyEvent, WebViewLifecycleState, WebViewModifiers,
    WebViewMouseButton, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode, WebViewViewport,
    WebViewWakeCallback, classify_focus_escape_key,
};

pub use self::environment::detect_webview2_runtime_availability;
use self::environment::{
    EnvironmentAcquireOutcome, acquire_shared_environment_async, ensure_sta_initialized,
    pump_messages_for,
};
pub use self::wgc::SharedTextureLease;
use self::wgc::{CaptureMailbox, D3d11CaptureDevice, WgcCaptureSession};

/// 供 `WebView2Host` 构造使用的 Windows 平台配置。
#[derive(Debug, Clone)]
pub struct WebView2HostConfig {
    /// 平台无关的基础创建参数（初始 URL、模式、视口、隐私模式、Profile 目录、回读策略与唤醒回调）。
    pub options: WebViewCreateOptions,
    /// 可选外部主窗口句柄（`HWND` 强转为 `isize`），仅用于 `ChildWindow` 挂载及模式热切；
    /// `EmbeddedTexture` 模式固定由内部独立隐藏宿主窗口承载，避免外部渲染管线干扰。
    pub parent_hwnd: Option<isize>,
    /// 可选外部安全区子窗口句柄（对接 `unbound-platform::ChildWindowHost`）；为空时自动创建内部子窗口。
    pub child_hwnd: Option<isize>,
    /// 子窗口直显模式下的安全区矩形（像素）；为空时默认贴合 `(0, 0, width, height)`。
    pub child_safe_rect: Option<ChildWindowRect>,
    /// `unbound-gpu` 物理设备导出的 Vulkan `deviceLUID`，用于校验 L1 共享纹理同卡导入。
    pub vulkan_device_luid: Option<[u8; 8]>,
    /// Vulkan 逻辑设备是否已启用 `VK_KHR_external_memory_win32`。
    pub vulkan_supports_external_memory_win32: bool,
    /// Vulkan 逻辑设备是否已启用 `VK_KHR_win32_keyed_mutex` 或 `VK_KHR_external_semaphore_win32`。
    pub vulkan_supports_win32_sync: bool,
    /// 预留的外部异步操作超时配置（生产路径纯非阻塞，不再内部自旋等待）。
    pub operation_timeout: Duration,
    /// 连续 `ProcessFailed` 熔断阈值（默认 3）。
    pub process_failure_threshold: u32,
}

impl Default for WebView2HostConfig {
    fn default() -> Self {
        Self {
            options: WebViewCreateOptions::default(),
            parent_hwnd: None,
            child_hwnd: None,
            child_safe_rect: None,
            vulkan_device_luid: None,
            vulkan_supports_external_memory_win32: false,
            vulkan_supports_win32_sync: false,
            operation_timeout: Duration::from_secs(20),
            process_failure_threshold: DEFAULT_PROCESS_FAILURE_THRESHOLD,
        }
    }
}

impl WebView2HostConfig {
    /// 从基础 [`WebViewCreateOptions`] 构造默认 Windows 配置。
    #[must_use]
    pub fn new(options: WebViewCreateOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    /// 绑定 `unbound-gpu` 物理设备的 LUID 与 Win32 外部显存同步能力，启用 L1 零拷贝判定。
    #[must_use]
    pub const fn with_vulkan_interop(
        mut self,
        luid: Option<PhysicalDeviceLuid>,
        supports_external_memory_win32: bool,
        supports_win32_sync: bool,
    ) -> Self {
        self.vulkan_device_luid = match luid {
            Some(v) => Some(v.bytes),
            None => None,
        };
        self.vulkan_supports_external_memory_win32 = supports_external_memory_win32;
        self.vulkan_supports_win32_sync = supports_win32_sync;
        self
    }

    /// 绑定外部主窗口与安全区子窗口句柄。
    #[must_use]
    pub const fn with_hwnds(mut self, parent_hwnd: isize, child_hwnd: Option<isize>) -> Self {
        self.parent_hwnd = Some(parent_hwnd);
        self.child_hwnd = child_hwnd;
        self
    }

    /// 设置子窗口模式下的安全区几何矩形。
    #[must_use]
    pub const fn with_child_safe_rect(mut self, rect: ChildWindowRect) -> Self {
        self.child_safe_rect = Some(rect);
        self
    }
}

/// `Creating` 阶段暂存命令队列硬上限，防止帧循环高频调用导致内存无界膨胀。
const MAX_PENDING_COMMANDS: usize = 64;

/// 宿主处于 `Creating` 态期间暂存的待冲刷命令。
#[derive(Debug, Clone, PartialEq)]
enum PendingCommand {
    Navigate(String),
    NavigateToHtml(String),
    Reload,
    GoBack,
    GoForward,
    Stop,
    SetVirtualHostMapping {
        host_name: String,
        folder_path: PathBuf,
        access_kind: WebViewHostResourceAccessKind,
    },
    ClearVirtualHostMapping(String),
    SetRenderMode(WebViewRenderMode),
    Resize(WebViewViewport),
    SetVisible(bool),
    SetMuted(bool),
    TrySuspend,
    Resume,
    CapturePreviewPng,
}

/// `Creating` 期有界合并命令队列：
/// - 状态类（`Resize` / `SetVisible` / `SetMuted` / `SetRenderMode`）按类别尾覆盖，仅保留最新值；
/// - 导航类（`Navigate` / `NavigateToHtml`）仅保留最新目标且追加于队列尾部，确保严格位于
///   所有前序 `SetVirtualHostMapping` 之后、不覆盖虚拟主机映射指令；
/// - 达到硬上限时优先淘汰最早的非映射指令，严守有界内存护栏。
struct PendingCommandQueue {
    commands: VecDeque<PendingCommand>,
    max_len: usize,
}

impl PendingCommandQueue {
    fn new() -> Self {
        Self::with_max_len(MAX_PENDING_COMMANDS)
    }

    fn with_max_len(max_len: usize) -> Self {
        Self {
            commands: VecDeque::new(),
            max_len: max_len.max(1),
        }
    }

    fn push(&mut self, cmd: PendingCommand) {
        match cmd {
            PendingCommand::Resize(_) => {
                self.commands
                    .retain(|existing| !matches!(existing, PendingCommand::Resize(_)));
            }
            PendingCommand::SetVisible(_) => {
                self.commands
                    .retain(|existing| !matches!(existing, PendingCommand::SetVisible(_)));
            }
            PendingCommand::SetMuted(_) => {
                self.commands
                    .retain(|existing| !matches!(existing, PendingCommand::SetMuted(_)));
            }
            PendingCommand::SetRenderMode(_) => {
                self.commands
                    .retain(|existing| !matches!(existing, PendingCommand::SetRenderMode(_)));
            }
            PendingCommand::Navigate(_) | PendingCommand::NavigateToHtml(_) => {
                self.commands.retain(|existing| {
                    !matches!(
                        existing,
                        PendingCommand::Navigate(_) | PendingCommand::NavigateToHtml(_)
                    )
                });
            }
            PendingCommand::Reload
            | PendingCommand::GoBack
            | PendingCommand::GoForward
            | PendingCommand::Stop
            | PendingCommand::SetVirtualHostMapping { .. }
            | PendingCommand::ClearVirtualHostMapping(_)
            | PendingCommand::TrySuspend
            | PendingCommand::Resume
            | PendingCommand::CapturePreviewPng => {}
        }
        self.enforce_capacity_limit();
        self.commands.push_back(cmd);
    }

    /// 控制器异常重建时回填原 URL：若队列中已有更新的导航目标则不覆盖，
    /// 否则插入到最后一个 `SetVirtualHostMapping` 之后（若无映射则置顶）。
    fn push_fallback_navigate(&mut self, url: String) {
        if self.commands.iter().any(|existing| {
            matches!(
                existing,
                PendingCommand::Navigate(_) | PendingCommand::NavigateToHtml(_)
            )
        }) {
            return;
        }
        self.enforce_capacity_limit();
        let insert_idx = self
            .commands
            .iter()
            .rposition(|existing| matches!(existing, PendingCommand::SetVirtualHostMapping { .. }))
            .map_or(0, |idx| idx + 1);
        self.commands
            .insert(insert_idx, PendingCommand::Navigate(url));
    }

    fn clear(&mut self) {
        self.commands.clear();
    }

    fn drain_all(&mut self) -> VecDeque<PendingCommand> {
        std::mem::take(&mut self.commands)
    }

    fn enforce_capacity_limit(&mut self) {
        while self.commands.len() >= self.max_len {
            let evict_idx = self
                .commands
                .iter()
                .position(|cmd| !matches!(cmd, PendingCommand::SetVirtualHostMapping { .. }))
                .unwrap_or(0);
            let _ = self.commands.remove(evict_idx);
        }
    }
}

/// 由 COM 事件回调与宿主方法共享的 STA 内部状态。
struct CallbackState {
    events: Vec<WebViewEvent>,
    on_wake: Option<WebViewWakeCallback>,
    current_url: Option<String>,
    current_title: Option<String>,
    lifecycle_state: WebViewLifecycleState,
    breaker: ProcessFailureBreaker,
    navigation_completed_count: u64,
    pending_environment: Option<ICoreWebView2Environment>,
    pending_ready_controller: Option<ActiveController>,
    pending_suspend_result: Option<Result<bool, String>>,
    circuit_break_requested: bool,
    auto_reload_requested: bool,
    auto_rebuild_requested: bool,
}

impl CallbackState {
    fn wake_callback(&self) -> Option<WebViewWakeCallback> {
        self.on_wake.clone()
    }

    fn push_event_deferred(&mut self, event: WebViewEvent) -> Option<WebViewWakeCallback> {
        self.events.push(event);
        self.on_wake.clone()
    }
}

/// 在 `RefMut<CallbackState>` 守卫释放后安全触发自定义唤醒回调，杜绝回调重入借用 panic。
fn invoke_wake(wake: Option<WebViewWakeCallback>) {
    if let Some(on_wake) = wake {
        on_wake();
    }
}

/// 向共享回调状态追加单条事件，并在释放 `RefMut` 后触发 `on_wake`。
fn push_event_and_wake(callback_state: &RefCell<CallbackState>, event: WebViewEvent) {
    let wake = callback_state.borrow_mut().push_event_deferred(event);
    invoke_wake(wake);
}

/// 已注册到 `ICoreWebView2` 与 `ICoreWebView2Controller` 的 COM 事件令牌，销毁旧 Controller 前必须逐一注销。
#[derive(Default)]
struct WebViewEventTokens {
    nav_starting: Option<i64>,
    nav_completed: Option<i64>,
    title_changed: Option<i64>,
    new_window_requested: Option<i64>,
    process_failed: Option<i64>,
    accelerator_key_pressed: Option<i64>,
}

/// 托管内部创建的 Win32 窗口句柄的 RAII 守卫，确保构造中途失败与 Drop 均零泄漏。
struct OwnedHwnd {
    hwnd: HWND,
    owned: bool,
}

impl OwnedHwnd {
    const fn new_owned(hwnd: HWND) -> Self {
        Self { hwnd, owned: true }
    }

    const fn borrowed(hwnd: HWND) -> Self {
        Self { hwnd, owned: false }
    }

    const fn raw(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for OwnedHwnd {
    fn drop(&mut self) {
        if self.owned && !self.hwnd.0.is_null() {
            // SAFETY: 该 HWND 由本模块在当前 STA 线程创建并独占所有权，仅在 Drop 时销毁一次。
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

/// 托管隐私模式临时 Profile 目录的 RAII 守卫，确保构造中途失败与 Drop 自动清理目录。
struct EphemeralDirGuard(PathBuf);

impl Drop for EphemeralDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 活动中的单个 `ICoreWebView2CompositionController` 句柄组。
struct ActiveController {
    composition_controller: ICoreWebView2CompositionController,
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    event_tokens: WebViewEventTokens,
}

impl ActiveController {
    /// 先注销全部 COM 事件回调，再解绑 Visual 并关闭底层 Controller，防止陈旧回调污染状态。
    fn unregister_events_and_close(self) {
        // SAFETY: 所有 token 均由同一 ICoreWebView2 / Controller 实例注册，注销后立即关闭 Controller。
        unsafe {
            if let Some(token) = self.event_tokens.nav_starting {
                let _ = self.webview.remove_NavigationStarting(token);
            }
            if let Some(token) = self.event_tokens.nav_completed {
                let _ = self.webview.remove_NavigationCompleted(token);
            }
            if let Some(token) = self.event_tokens.title_changed {
                let _ = self.webview.remove_DocumentTitleChanged(token);
            }
            if let Some(token) = self.event_tokens.new_window_requested {
                let _ = self.webview.remove_NewWindowRequested(token);
            }
            if let Some(token) = self.event_tokens.process_failed {
                let _ = self.webview.remove_ProcessFailed(token);
            }
            if let Some(token) = self.event_tokens.accelerator_key_pressed {
                let _ = self.controller.remove_AcceleratorKeyPressed(token);
            }
            let _ = self.composition_controller.SetRootVisualTarget(None);
            let _ = self.controller.Close();
        }
    }
}

/// Windows 非阻塞双模式 WebView2 宿主。
pub struct WebView2Host {
    capabilities: WebViewCapabilities,
    render_mode: WebViewRenderMode,
    viewport: WebViewViewport,
    capture_readback_policy: CaptureReadbackPolicy,
    on_wake: Option<WebViewWakeCallback>,
    child_safe_rect: Option<ChildWindowRect>,
    is_private: bool,
    visible: bool,
    muted: bool,
    current_url: Option<String>,
    resize_apply_count: u64,
    vulkan_device_luid: Option<[u8; 8]>,
    vulkan_supports_external_memory_win32: bool,
    vulkan_supports_win32_sync: bool,
    pending_commands: PendingCommandQueue,
    active: Option<ActiveController>,
    wgc_session: Option<WgcCaptureSession>,
    /// 保持 WinRT `DispatcherQueueController` 在宿主生命周期内存活。
    _dispatcher_queue: Option<windows::System::DispatcherQueueController>,
    _compositor: Compositor,
    root_visual: ContainerVisual,
    webview_visual: ContainerVisual,
    webview_visual_unk: IUnknown,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    child_dcomp_visual: IDCompositionVisual,
    d3d: D3d11CaptureDevice,
    environment: Option<ICoreWebView2Environment>,
    /// 专用于 `EmbeddedTexture` 离屏合成的内部独立隐藏宿主窗口 RAII 守卫。
    offscreen_host_hwnd: OwnedHwnd,
    /// 先于父窗口销毁的子窗口 RAII 守卫（用于 `ChildWindow` 挂载及模式热切）。
    child_hwnd: OwnedHwnd,
    /// 晚于子窗口销毁的父窗口 RAII 守卫（仅用于 `ChildWindow` 挂载及模式热切）。
    parent_hwnd: OwnedHwnd,
    /// 隐私模式下创建的临时隔离目录 RAII 守卫（在 Controller 与 Environment 释放后自动清理）。
    _ephemeral_private_dir: Option<EphemeralDirGuard>,
    capture_mailbox: Arc<Mutex<CaptureMailbox>>,
    frame_generation: Arc<AtomicU64>,
    callback_state: Rc<RefCell<CallbackState>>,
}

impl WebView2Host {
    /// 非阻塞创建 Windows `WebView2Host` 实例。
    ///
    /// 调用立即返回处于 [`WebViewLifecycleState::Creating`] 态的宿主句柄，绝不阻塞调用线程；
    /// 底层环境与控制器就绪后通过 `on_wake` 唤醒主循环并派发 [`WebViewEvent::HostReady`]，
    /// 期间收到的导航、虚拟主机映射、缩放与可见性等命令会自动入队并在就绪后按序冲刷。
    ///
    /// # Errors
    /// 当线程套间不兼容（如 MTA）、缺少 WebView2 Runtime、视口非法、初始 URL 非法
    /// 或 WinRT/D3D11/COM 发起失败时返回对应 [`WebViewError`]。
    pub fn new(config: WebView2HostConfig) -> WebViewResult<Self> {
        if !config.options.viewport.is_valid() {
            return Err(WebViewError::InvalidViewport {
                width: config.options.viewport.width,
                height: config.options.viewport.height,
            });
        }
        if let Some(ref initial_url) = config.options.initial_url
            && initial_url.trim().is_empty()
        {
            return Err(WebViewError::InvalidUrl {
                url: initial_url.clone(),
                reason: String::from("url must not be empty"),
            });
        }

        // 严格校验 STA 套间模型，MTA 线程直接返回 ThreadApartmentMismatch。
        ensure_sta_initialized()?;

        if !detect_webview2_runtime_availability().is_ready() {
            return Err(WebViewError::MissingRuntime);
        }

        let (offscreen_host_hwnd, parent_hwnd, child_hwnd) = ensure_host_windows(
            config.parent_hwnd,
            config.child_hwnd,
            config.options.viewport,
        )?;

        let dispatcher_queue = unsafe {
            let dq_opts = DispatcherQueueOptions {
                dwSize: u32::try_from(std::mem::size_of::<DispatcherQueueOptions>()).unwrap_or(12),
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            // 若当前线程已存在 DispatcherQueueController，忽略重复创建错误继续复用。
            CreateDispatcherQueueController(dq_opts).ok()
        };

        let compositor = Compositor::new().map_err(|err| WebViewError::BackendFailure {
            reason: format!("WinRT Compositor::new failed: {err}"),
        })?;
        let root_visual =
            compositor
                .CreateContainerVisual()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateContainerVisual(root) failed: {err}"),
                })?;
        let webview_visual =
            compositor
                .CreateContainerVisual()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateContainerVisual(webview) failed: {err}"),
                })?;
        let visual_size = windows_numerics::Vector2 {
            X: config.options.viewport.width as f32,
            Y: config.options.viewport.height as f32,
        };
        let _ = root_visual.SetSize(visual_size);
        let _ = webview_visual.SetSize(visual_size);
        root_visual
            .Children()
            .and_then(|children| children.InsertAtTop(&webview_visual))
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("failed to attach webview visual to root visual: {err}"),
            })?;
        let webview_visual_unk: IUnknown =
            webview_visual
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("failed to cast webview visual to IUnknown: {err}"),
                })?;

        let d3d = D3d11CaptureDevice::create()?;
        let dcomp_device: IDCompositionDevice = unsafe {
            DCompositionCreateDevice(&d3d.dxgi_device).map_err(|err| {
                WebViewError::BackendFailure {
                    reason: format!("DCompositionCreateDevice failed: {err}"),
                }
            })?
        };
        // SAFETY: dcomp_device 与 child_hwnd 均在当前 STA 线程有效存活。
        let dcomp_target: IDCompositionTarget = unsafe {
            dcomp_device
                .CreateTargetForHwnd(child_hwnd.raw(), true)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateTargetForHwnd(child) failed: {err}"),
                })?
        };
        let child_dcomp_visual: IDCompositionVisual = unsafe {
            dcomp_device
                .CreateVisual()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("IDCompositionDevice::CreateVisual failed: {err}"),
                })?
        };
        unsafe {
            dcomp_target.SetRoot(&child_dcomp_visual).map_err(|err| {
                WebViewError::BackendFailure {
                    reason: format!("IDCompositionTarget::SetRoot failed: {err}"),
                }
            })?;
            dcomp_device
                .Commit()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("IDCompositionDevice::Commit failed: {err}"),
                })?;
        }

        let wgc_supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
        let capabilities = WebViewCapabilities {
            supports_embedded_texture: wgc_supported,
            supports_child_window: true,
            supports_live_hotswap: wgc_supported,
            supports_suspend: true,
        };

        let mut initial_events = Vec::new();
        if !wgc_supported {
            initial_events.push(WebViewEvent::CaptureDegraded {
                reason: String::from("windows_graphics_capture_unsupported"),
            });
        }

        let on_wake = config.options.on_wake.clone();
        let callback_state = Rc::new(RefCell::new(CallbackState {
            events: initial_events,
            on_wake: on_wake.clone(),
            current_url: None,
            current_title: None,
            lifecycle_state: WebViewLifecycleState::Creating,
            breaker: ProcessFailureBreaker::new(config.process_failure_threshold),
            navigation_completed_count: 0,
            pending_environment: None,
            pending_ready_controller: None,
            pending_suspend_result: None,
            circuit_break_requested: false,
            auto_reload_requested: false,
            auto_rebuild_requested: false,
        }));

        let initial_hwnd = match config.options.initial_mode {
            WebViewRenderMode::EmbeddedTexture => offscreen_host_hwnd.raw(),
            WebViewRenderMode::ChildWindow => child_hwnd.raw(),
        };
        let is_private = config.options.is_private;
        let env_cb_state = Rc::clone(&callback_state);
        let (env_outcome, ephemeral_private_dir) = acquire_shared_environment_async(
            config.options.profile_dir.as_deref(),
            is_private,
            move |env_res| {
                if matches!(
                    env_cb_state.borrow().lifecycle_state,
                    WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
                ) {
                    return;
                }
                match env_res {
                    Ok(env) => {
                        env_cb_state.borrow_mut().pending_environment = Some(env.clone());
                        if let Err(err) = start_create_composition_controller_async(
                            &env,
                            initial_hwnd,
                            is_private,
                            Rc::clone(&env_cb_state),
                        ) {
                            let wake = {
                                let mut st = env_cb_state.borrow_mut();
                                if matches!(
                                    st.lifecycle_state,
                                    WebViewLifecycleState::Closed
                                        | WebViewLifecycleState::CircuitBroken
                                ) {
                                    None
                                } else {
                                    st.lifecycle_state = WebViewLifecycleState::Closed;
                                    st.push_event_deferred(WebViewEvent::HostCreationFailed {
                                        reason: err.to_string(),
                                    })
                                }
                            };
                            invoke_wake(wake);
                        }
                    }
                    Err(reason) => {
                        let wake = {
                            let mut st = env_cb_state.borrow_mut();
                            if matches!(
                                st.lifecycle_state,
                                WebViewLifecycleState::Closed
                                    | WebViewLifecycleState::CircuitBroken
                            ) {
                                None
                            } else {
                                st.lifecycle_state = WebViewLifecycleState::Closed;
                                st.push_event_deferred(WebViewEvent::HostCreationFailed { reason })
                            }
                        };
                        invoke_wake(wake);
                    }
                }
            },
        )?;
        let ephemeral_private_dir = ephemeral_private_dir.map(EphemeralDirGuard);

        let environment = match env_outcome {
            EnvironmentAcquireOutcome::Ready(env) => {
                start_create_composition_controller_async(
                    &env,
                    initial_hwnd,
                    is_private,
                    Rc::clone(&callback_state),
                )?;
                Some(env)
            }
            EnvironmentAcquireOutcome::Pending => None,
        };

        let mut pending_commands = PendingCommandQueue::new();
        if let Some(url) = config.options.initial_url {
            pending_commands.push(PendingCommand::Navigate(url));
        }

        let host = Self {
            capabilities,
            render_mode: config.options.initial_mode,
            viewport: config.options.viewport,
            capture_readback_policy: config.options.capture_readback_policy,
            on_wake,
            child_safe_rect: config.child_safe_rect,
            is_private,
            visible: true,
            muted: config.options.default_muted,
            current_url: None,
            resize_apply_count: 0,
            vulkan_device_luid: config.vulkan_device_luid,
            vulkan_supports_external_memory_win32: config.vulkan_supports_external_memory_win32,
            vulkan_supports_win32_sync: config.vulkan_supports_win32_sync,
            pending_commands,
            active: None,
            wgc_session: None,
            _dispatcher_queue: dispatcher_queue,
            _compositor: compositor,
            root_visual,
            webview_visual,
            webview_visual_unk,
            dcomp_device,
            _dcomp_target: dcomp_target,
            child_dcomp_visual,
            d3d,
            environment,
            offscreen_host_hwnd,
            child_hwnd,
            parent_hwnd,
            _ephemeral_private_dir: ephemeral_private_dir,
            capture_mailbox: Arc::new(Mutex::new(CaptureMailbox::default())),
            frame_generation: Arc::new(AtomicU64::new(0)),
            callback_state,
        };

        Ok(host)
    }

    /// 返回当前实际生效的离屏捕获层级（L1 共享显存或 L2 CPU 回读）。
    #[must_use]
    pub fn active_capture_tier(&self) -> Option<OffscreenCaptureTier> {
        self.capture_mailbox
            .lock()
            .ok()
            .and_then(|mb| mb.active_tier)
            .or_else(|| self.wgc_session.as_ref().map(|s| s.decision.tier))
    }

    /// 返回当前 WGC 会话的 L1/L2 分级决策与降级诊断原因。
    #[must_use]
    pub fn capture_tier_decision(&self) -> Option<CaptureTierDecision> {
        self.wgc_session.as_ref().map(|s| s.decision)
    }

    /// 返回当前 D3D11 捕获设备是否运行在非软件物理 GPU 硬件适配器上。
    #[must_use]
    pub const fn is_hardware_capture_adapter(&self) -> bool {
        self.d3d.is_hardware
    }

    /// 返回实际生效的 `resize()` 应用次数（相同视口幂等短路不会递增）。
    #[must_use]
    pub const fn resize_apply_count(&self) -> u64 {
        self.resize_apply_count
    }

    /// 返回当前有效视口规格。
    #[must_use]
    pub const fn viewport(&self) -> WebViewViewport {
        self.viewport
    }

    /// 返回累计已完成的 `NavigationCompleted` 事件次数。
    #[must_use]
    pub fn navigation_completed_count(&self) -> u64 {
        self.callback_state.borrow().navigation_completed_count
    }

    /// 获取最近一次 L1 共享纹理的 RAII 租约；持有租约期间底层 `NT HANDLE` 不会被提前关闭。
    #[must_use]
    pub fn latest_shared_texture_lease(&self) -> Option<SharedTextureLease> {
        self.capture_mailbox
            .lock()
            .ok()
            .and_then(|mb| mb.latest_shared_lease.clone())
    }

    /// 查询最近一次 L1 共享纹理导出信息（仅在 L1 路径激活且捕获到有效帧后可用）。
    #[must_use]
    pub fn latest_shared_texture(&self) -> Option<SharedTextureExportInfo> {
        self.latest_shared_texture_lease().map(|lease| lease.info())
    }

    /// 返回带生命周期守卫的 `ExternalImageDesc` 与 [`SharedTextureLease`]，确保导入期间句柄持续有效。
    #[must_use]
    pub fn latest_external_image_desc_with_lease(
        &self,
    ) -> Option<(ExternalImageDesc, SharedTextureLease)> {
        let lease = self.latest_shared_texture_lease()?;
        let info = lease.info();
        let allocation_size = u64::from(info.width)
            .saturating_mul(u64::from(info.height))
            .saturating_mul(4);
        let desc = ExternalImageDesc::from_format(
            info.width,
            info.height,
            ExternalTextureFormat::Bgra8Unorm,
            ExternalMemoryHandleKind::D3D11Texture,
            info.nt_handle,
            allocation_size,
        );
        Some((desc, lease))
    }

    /// 将当前 L1 共享纹理导出信息转换为 `unbound-gpu::ExternalImageDesc`（`Bgra8Unorm`）。
    #[must_use]
    pub fn latest_external_image_desc(&self) -> Option<ExternalImageDesc> {
        self.latest_external_image_desc_with_lease()
            .map(|(desc, _lease)| desc)
    }

    /// 查询当前是否处于 WGC 活跃抓帧状态。
    #[must_use]
    pub const fn is_frame_capture_active(&self) -> bool {
        self.wgc_session.is_some()
    }

    /// 更新子窗口模式下的安全区矩形并立即同步位置。
    ///
    /// # Errors
    /// 当宿主不可用或底层窗口更新失败时返回错误。
    pub fn set_child_safe_rect(&mut self, rect: ChildWindowRect) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        self.child_safe_rect = Some(rect);
        if self.render_mode == WebViewRenderMode::ChildWindow {
            self.apply_child_hwnd_geometry();
            if let Some(ref active) = self.active {
                let bounds = RECT {
                    left: 0,
                    top: 0,
                    right: i32::try_from(rect.width).unwrap_or(1280).max(1),
                    bottom: i32::try_from(rect.height).unwrap_or(720).max(1),
                };
                unsafe {
                    let _ = active.controller.SetBounds(bounds);
                    let _ = active.controller.NotifyParentWindowPositionChanged();
                }
            }
        }
        Ok(())
    }

    /// 在当前页面以非阻塞方式执行 JavaScript，完成后通过回调返回 JSON 编码结果。
    ///
    /// # Errors
    /// 当宿主尚未就绪、已关闭、已熔断或底层 `ExecuteScript` 发起失败时返回错误。
    pub fn execute_script_async<F>(&mut self, script: &str, on_complete: F) -> WebViewResult<()>
    where
        F: FnOnce(WebViewResult<String>) + 'static,
    {
        self.sync_callback_state();
        self.ensure_operational()?;
        let active = self
            .active
            .as_ref()
            .ok_or_else(|| WebViewError::BackendFailure {
                reason: String::from("cannot execute script while webview host is still creating"),
            })?;

        let wake = self.on_wake.clone();
        let cb_slot = RefCell::new(Some(on_complete));
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, res| {
            let outcome = match hr {
                Ok(()) => Ok(res),
                Err(err) => Err(WebViewError::BackendFailure {
                    reason: format!("ExecuteScript hr error: {err}"),
                }),
            };
            if let Some(cb) = cb_slot.borrow_mut().take() {
                cb(outcome);
            }
            if let Some(ref on_wake) = wake {
                on_wake();
            }
            Ok(())
        }));

        let script_wide = HSTRING::from(script);
        // SAFETY: script_wide 在 ExecuteScript 调用期间有效，handler 为有效 COM 回调对象。
        unsafe {
            active
                .webview
                .ExecuteScript(PCWSTR(script_wide.as_ptr()), &handler)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ExecuteScript call failed: {err}"),
                })?;
        }
        Ok(())
    }

    /// 泵送 Win32 消息循环并同步最新回调状态（仅用于无头测试或显式主动轮询，绝不吞噬 `WM_QUIT`）。
    pub fn pump_messages(&mut self, duration: Duration) {
        pump_messages_for(duration);
        self.sync_callback_state();
    }

    /// 模拟注入一次 `ProcessFailed` 裁决（供无头自动化验证 3 次熔断终态）。
    pub fn handle_process_failure(&mut self, kind: ProcessFailureKind) -> WebViewLifecycleState {
        let (decision, wake) = {
            let mut state = self.callback_state.borrow_mut();
            if state.lifecycle_state == WebViewLifecycleState::Closed {
                return WebViewLifecycleState::Closed;
            }
            let decision = state.breaker.record_failure(kind);
            match decision {
                ProcessFailureDecision::Recover {
                    consecutive_failures,
                } => {
                    state.events.push(WebViewEvent::ProcessFailed {
                        kind,
                        consecutive_failures,
                        recovered: true,
                    });
                    if kind == ProcessFailureKind::BrowserProcessExited {
                        state.auto_rebuild_requested = true;
                    } else {
                        state.auto_reload_requested = true;
                    }
                }
                ProcessFailureDecision::TripCircuitBreaker {
                    consecutive_failures,
                } => {
                    state.lifecycle_state = WebViewLifecycleState::CircuitBroken;
                    state.circuit_break_requested = true;
                    state.events.push(WebViewEvent::ProcessFailed {
                        kind,
                        consecutive_failures,
                        recovered: false,
                    });
                    state.events.push(WebViewEvent::CircuitBreakerTripped {
                        kind,
                        consecutive_failures,
                    });
                }
            }
            (decision, state.wake_callback())
        };
        invoke_wake(wake);

        self.sync_callback_state();
        match decision {
            ProcessFailureDecision::Recover { .. } => self.callback_state.borrow().lifecycle_state,
            ProcessFailureDecision::TripCircuitBreaker { .. } => {
                WebViewLifecycleState::CircuitBroken
            }
        }
    }

    /// 同步处理来自异步 COM 回调的就绪控制器、休眠结果、当前 URL、熔断停帧、自动重建与自动重载请求。
    fn sync_callback_state(&mut self) {
        let (
            pending_env,
            pending_controller,
            pending_suspend,
            should_break,
            should_rebuild,
            should_reload,
            latest_url,
            current_lifecycle,
        ) = {
            let mut state = self.callback_state.borrow_mut();
            let env = state.pending_environment.take();
            let ctrl = state.pending_ready_controller.take();
            let susp = state.pending_suspend_result.take();
            let sb = state.circuit_break_requested;
            let srb = state.auto_rebuild_requested;
            let sr = state.auto_reload_requested;
            state.circuit_break_requested = false;
            state.auto_rebuild_requested = false;
            state.auto_reload_requested = false;
            (
                env,
                ctrl,
                susp,
                sb,
                srb,
                sr,
                state.current_url.clone(),
                state.lifecycle_state,
            )
        };

        if let Some(env) = pending_env {
            self.environment = Some(env);
        }
        if latest_url.is_some() {
            self.current_url = latest_url;
        }

        if let Some(ready_ctrl) = pending_controller {
            if matches!(
                current_lifecycle,
                WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
            ) {
                ready_ctrl.unregister_events_and_close();
            } else {
                self.install_ready_controller(ready_ctrl);
            }
        }

        if let Some(suspend_outcome) = pending_suspend {
            self.finish_async_suspend(suspend_outcome);
        }

        if should_break {
            self.stop_wgc();
            self.pending_commands.clear();
            if let Ok(mut mb) = self.capture_mailbox.lock() {
                mb.latest_rgba_frame = None;
                mb.latest_shared_lease = None;
            }
            // SAFETY: child_hwnd 在宿主存活期间有效。
            unsafe {
                let _ = ShowWindow(self.child_hwnd.raw(), SW_HIDE);
            }
        } else if should_rebuild {
            let _ = self.begin_async_controller_rebuild(self.render_mode);
        } else if should_reload && let Some(ref active) = self.active {
            // SAFETY: active.webview 为当前 STA 线程持有的有效 COM 接口。
            unsafe {
                let _ = active.webview.Reload();
            }
        }
    }

    /// 装载异步就绪的 `ActiveController`，应用初始绑定/缩放/静音/WGC，发射 `HostReady` 并冲刷暂存命令队列。
    fn install_ready_controller(&mut self, ready_ctrl: ActiveController) {
        if let Some(old) = self.active.take() {
            old.unregister_events_and_close();
        }
        self.active = Some(ready_ctrl);
        let wake = {
            let mut state = self.callback_state.borrow_mut();
            state.lifecycle_state = WebViewLifecycleState::Active;
            state.push_event_deferred(WebViewEvent::HostReady)
        };
        invoke_wake(wake);

        let _ = self.bind_visual_for_mode(self.render_mode);
        self.apply_rasterization_scale(self.viewport.scale_factor);
        self.apply_muted_to_webview(self.muted);
        if self.render_mode == WebViewRenderMode::EmbeddedTexture
            && self.capabilities.supports_embedded_texture
            && let Err(err) = self.start_wgc_if_needed()
        {
            push_event_and_wake(
                &self.callback_state,
                WebViewEvent::CaptureDegraded {
                    reason: err.to_string(),
                },
            );
        }

        let queued = self.pending_commands.drain_all();
        for cmd in queued {
            if matches!(
                self.callback_state.borrow().lifecycle_state,
                WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
            ) {
                break;
            }
            let _ = match cmd {
                PendingCommand::Navigate(url) => self.navigate(&url),
                PendingCommand::NavigateToHtml(html) => self.navigate_to_html(&html),
                PendingCommand::Reload => self.reload(),
                PendingCommand::GoBack => self.go_back(),
                PendingCommand::GoForward => self.go_forward(),
                PendingCommand::Stop => self.stop(),
                PendingCommand::SetVirtualHostMapping {
                    host_name,
                    folder_path,
                    access_kind,
                } => self.set_virtual_host_mapping(&host_name, &folder_path, access_kind),
                PendingCommand::ClearVirtualHostMapping(host_name) => {
                    self.clear_virtual_host_mapping(&host_name)
                }
                PendingCommand::SetRenderMode(mode) => self.set_render_mode(mode),
                PendingCommand::Resize(viewport) => self.resize(viewport),
                PendingCommand::SetVisible(visible) => self.set_visible(visible),
                PendingCommand::SetMuted(muted) => self.set_muted(muted),
                PendingCommand::TrySuspend => self.try_suspend(),
                PendingCommand::Resume => self.resume(),
                PendingCommand::CapturePreviewPng => self.capture_preview_png(),
            };
        }
    }

    /// 处理异步 `TrySuspend` 完成回调并同步恢复或落定休眠态。
    fn finish_async_suspend(&mut self, outcome: Result<bool, String>) {
        let controller_opt = self.active.as_ref().map(|a| a.controller.clone());
        match outcome {
            Ok(true) => {
                let wake = {
                    let mut state = self.callback_state.borrow_mut();
                    state.lifecycle_state = WebViewLifecycleState::Suspended;
                    state
                        .events
                        .push(WebViewEvent::SuspendStateChanged { suspended: true });
                    state.push_event_deferred(WebViewEvent::SuspendCompleted { result: Ok(true) })
                };
                if let Ok(mut mb) = self.capture_mailbox.lock() {
                    mb.latest_rgba_frame = None;
                    mb.latest_shared_lease = None;
                }
                invoke_wake(wake);
            }
            Ok(false) => {
                if let Some(controller) = controller_opt {
                    unsafe {
                        let _ = controller.SetIsVisible(self.visible);
                    }
                }
                let _ = self.start_wgc_if_needed();
                push_event_and_wake(
                    &self.callback_state,
                    WebViewEvent::SuspendCompleted { result: Ok(false) },
                );
            }
            Err(reason) => {
                if let Some(controller) = controller_opt {
                    unsafe {
                        let _ = controller.SetIsVisible(self.visible);
                    }
                }
                let _ = self.start_wgc_if_needed();
                push_event_and_wake(
                    &self.callback_state,
                    WebViewEvent::SuspendCompleted {
                        result: Err(WebViewError::SuspendFailed { reason }),
                    },
                );
            }
        }
    }

    fn ensure_operational(&self) -> WebViewResult<()> {
        let state = self.callback_state.borrow();
        match state.lifecycle_state {
            WebViewLifecycleState::Creating
            | WebViewLifecycleState::Active
            | WebViewLifecycleState::Suspended => Ok(()),
            WebViewLifecycleState::CircuitBroken => Err(WebViewError::CircuitBroken {
                consecutive_failures: state.breaker.consecutive_failures(),
            }),
            WebViewLifecycleState::Closed => Err(WebViewError::HostClosed),
        }
    }

    fn current_bounds_rect(&self) -> RECT {
        if self.render_mode == WebViewRenderMode::ChildWindow
            && let Some(safe) = self.child_safe_rect
        {
            return RECT {
                left: 0,
                top: 0,
                right: i32::try_from(safe.width).unwrap_or(1280).max(1),
                bottom: i32::try_from(safe.height).unwrap_or(720).max(1),
            };
        }
        RECT {
            left: 0,
            top: 0,
            right: i32::try_from(self.viewport.width).unwrap_or(1280).max(1),
            bottom: i32::try_from(self.viewport.height).unwrap_or(720).max(1),
        }
    }

    fn apply_child_hwnd_geometry(&self) {
        let (x, y, w, h) = match self.child_safe_rect {
            Some(rect) => (
                rect.x,
                rect.y,
                i32::try_from(rect.width).unwrap_or(1280).max(1),
                i32::try_from(rect.height).unwrap_or(720).max(1),
            ),
            None => (
                0,
                0,
                i32::try_from(self.viewport.width).unwrap_or(1280).max(1),
                i32::try_from(self.viewport.height).unwrap_or(720).max(1),
            ),
        };
        // SAFETY: child_hwnd 为宿主生命周期内有效的子窗口句柄。
        unsafe {
            let _ = SetWindowPos(
                self.child_hwnd.raw(),
                None,
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn apply_rasterization_scale(&self, scale_factor: f32) {
        if let Some(ref active) = self.active
            && let Ok(ctrl3) = active.controller.cast::<ICoreWebView2Controller3>()
        {
            // SAFETY: ctrl3 为当前 STA 线程持有的有效 ICoreWebView2Controller3 接口。
            unsafe {
                let _ = ctrl3.SetRasterizationScale(f64::from(scale_factor));
            }
        }
    }

    /// 将当前 `CompositionController` 绑定至目标模式对应的 Visual 与父窗口。
    fn bind_visual_for_mode(&self, mode: WebViewRenderMode) -> Result<(), windows_core::Error> {
        let Some(ref active) = self.active else {
            return Ok(());
        };
        let bounds = RECT {
            left: 0,
            top: 0,
            right: i32::try_from(self.viewport.width).unwrap_or(1280).max(1),
            bottom: i32::try_from(self.viewport.height).unwrap_or(720).max(1),
        };
        unsafe {
            match mode {
                WebViewRenderMode::EmbeddedTexture => {
                    active.composition_controller.SetRootVisualTarget(None)?;
                    let _ = self.dcomp_device.Commit();
                    let _ = ShowWindow(self.child_hwnd.raw(), SW_HIDE);
                    active
                        .controller
                        .SetParentWindow(self.offscreen_host_hwnd.raw())?;
                    active
                        .composition_controller
                        .SetRootVisualTarget(&self.webview_visual_unk)?;
                    active.controller.SetBounds(bounds)?;
                    active.controller.NotifyParentWindowPositionChanged()?;
                    active.controller.SetIsVisible(self.visible)?;
                }
                WebViewRenderMode::ChildWindow => {
                    active.composition_controller.SetRootVisualTarget(None)?;
                    self.apply_child_hwnd_geometry();
                    if self.visible {
                        let _ = ShowWindow(self.child_hwnd.raw(), SW_SHOWNOACTIVATE);
                    }
                    active.controller.SetParentWindow(self.child_hwnd.raw())?;
                    let child_unk: IUnknown = self.child_dcomp_visual.cast()?;
                    active
                        .composition_controller
                        .SetRootVisualTarget(&child_unk)?;
                    self.dcomp_device.Commit()?;
                    let child_bounds = if let Some(safe) = self.child_safe_rect {
                        RECT {
                            left: 0,
                            top: 0,
                            right: i32::try_from(safe.width).unwrap_or(1280).max(1),
                            bottom: i32::try_from(safe.height).unwrap_or(720).max(1),
                        }
                    } else {
                        bounds
                    };
                    active.controller.SetBounds(child_bounds)?;
                    active.controller.NotifyParentWindowPositionChanged()?;
                    active.controller.SetIsVisible(self.visible)?;
                }
            }
        }
        Ok(())
    }

    fn start_wgc_if_needed(&mut self) -> WebViewResult<()> {
        if self.wgc_session.is_some()
            || !self.visible
            || self.render_mode != WebViewRenderMode::EmbeddedTexture
            || self.callback_state.borrow().lifecycle_state != WebViewLifecycleState::Active
        {
            return Ok(());
        }
        if !self.capabilities.supports_embedded_texture {
            push_event_and_wake(
                &self.callback_state,
                WebViewEvent::CaptureDegraded {
                    reason: String::from("windows_graphics_capture_unsupported"),
                },
            );
            return Err(WebViewError::GraphicsCaptureUnavailable {
                reason: String::from("windows_graphics_capture_unsupported"),
            });
        }
        let session = WgcCaptureSession::start(
            &self.root_visual,
            &self.d3d,
            self.viewport.width,
            self.viewport.height,
            self.vulkan_device_luid,
            self.vulkan_supports_external_memory_win32,
            self.vulkan_supports_win32_sync,
            self.capture_readback_policy,
            self.on_wake.clone(),
            Arc::clone(&self.capture_mailbox),
            Arc::clone(&self.frame_generation),
        )?;
        self.wgc_session = Some(session);
        Ok(())
    }

    fn stop_wgc(&mut self) {
        if let Some(session) = self.wgc_session.take() {
            session.stop();
        }
        if let Ok(mut mb) = self.capture_mailbox.lock() {
            mb.latest_shared_lease = None;
            mb.active_tier = None;
        }
    }

    fn apply_muted_to_webview(&self, muted: bool) {
        if let Some(ref active) = self.active
            && let Ok(wv8) = active.webview.cast::<ICoreWebView2_8>()
        {
            unsafe {
                let _ = wv8.SetIsMuted(muted);
            }
        }
    }

    /// 以纯非阻塞方式重建 `CompositionController`（用于 `BrowserProcessExited` 或 `DXGI_ERROR_DEVICE_REMOVED`）。
    /// 若重建发起失败则回退至 `Closed` 并派发 `HostCreationFailed`，避免永久滞留 `Creating`。
    fn begin_async_controller_rebuild(
        &mut self,
        target_mode: WebViewRenderMode,
    ) -> WebViewResult<()> {
        let Some(env) = self.environment.clone() else {
            let reason = String::from("cannot rebuild controller before environment is ready");
            let wake = {
                let mut state = self.callback_state.borrow_mut();
                state.lifecycle_state = WebViewLifecycleState::Closed;
                state.push_event_deferred(WebViewEvent::HostCreationFailed {
                    reason: reason.clone(),
                })
            };
            invoke_wake(wake);
            return Err(WebViewError::BackendFailure { reason });
        };

        self.stop_wgc();
        if let Some(old) = self.active.take() {
            old.unregister_events_and_close();
        }
        self.render_mode = target_mode;
        self.callback_state.borrow_mut().lifecycle_state = WebViewLifecycleState::Creating;
        if let Some(url) = self.current_url.clone() {
            self.pending_commands.push_fallback_navigate(url);
        }

        let target_hwnd = match target_mode {
            WebViewRenderMode::EmbeddedTexture => self.offscreen_host_hwnd.raw(),
            WebViewRenderMode::ChildWindow => self.child_hwnd.raw(),
        };
        if let Err(err) = start_create_composition_controller_async(
            &env,
            target_hwnd,
            self.is_private,
            Rc::clone(&self.callback_state),
        ) {
            let wake = {
                let mut state = self.callback_state.borrow_mut();
                state.lifecycle_state = WebViewLifecycleState::Closed;
                state.push_event_deferred(WebViewEvent::HostCreationFailed {
                    reason: err.to_string(),
                })
            };
            invoke_wake(wake);
            return Err(err);
        }
        Ok(())
    }
}

impl WebViewHost for WebView2Host {
    fn capabilities(&self) -> WebViewCapabilities {
        self.capabilities
    }

    fn render_mode(&self) -> WebViewRenderMode {
        self.render_mode
    }

    fn lifecycle_state(&self) -> WebViewLifecycleState {
        self.callback_state.borrow().lifecycle_state
    }

    fn is_private(&self) -> bool {
        self.is_private
    }

    fn current_url(&self) -> Option<&str> {
        self.current_url.as_deref()
    }

    fn navigate(&mut self, url: &str) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return Err(WebViewError::InvalidUrl {
                url: url.to_owned(),
                reason: String::from("url must not be empty"),
            });
        }
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::Navigate(trimmed.to_owned()));
            return Ok(());
        }

        if self.lifecycle_state() == WebViewLifecycleState::Suspended {
            self.resume()?;
        }

        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        let url_wide = HSTRING::from(trimmed);
        unsafe {
            active
                .webview
                .Navigate(PCWSTR(url_wide.as_ptr()))
                .map_err(|err| WebViewError::InvalidUrl {
                    url: trimmed.to_owned(),
                    reason: format!("ICoreWebView2::Navigate failed: {err}"),
                })?;
        }
        self.current_url = Some(trimmed.to_owned());
        self.callback_state.borrow_mut().current_url = Some(trimmed.to_owned());
        Ok(())
    }

    fn navigate_to_html(&mut self, html: &str) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::NavigateToHtml(html.to_owned()));
            return Ok(());
        }
        if self.lifecycle_state() == WebViewLifecycleState::Suspended {
            self.resume()?;
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        let html_wide = HSTRING::from(html);
        unsafe {
            active
                .webview
                .NavigateToString(PCWSTR(html_wide.as_ptr()))
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("NavigateToString failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn reload(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::Reload);
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        unsafe {
            active
                .webview
                .Reload()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ICoreWebView2::Reload failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn go_back(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::GoBack);
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        unsafe {
            let mut can_back = BOOL(0);
            if active.webview.CanGoBack(&mut can_back).is_ok() && can_back.as_bool() {
                active
                    .webview
                    .GoBack()
                    .map_err(|err| WebViewError::BackendFailure {
                        reason: format!("ICoreWebView2::GoBack failed: {err}"),
                    })?;
            }
        }
        Ok(())
    }

    fn go_forward(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::GoForward);
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        unsafe {
            let mut can_fwd = BOOL(0);
            if active.webview.CanGoForward(&mut can_fwd).is_ok() && can_fwd.as_bool() {
                active
                    .webview
                    .GoForward()
                    .map_err(|err| WebViewError::BackendFailure {
                        reason: format!("ICoreWebView2::GoForward failed: {err}"),
                    })?;
            }
        }
        Ok(())
    }

    fn stop(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::Stop);
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        unsafe {
            active
                .webview
                .Stop()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ICoreWebView2::Stop failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn set_virtual_host_mapping(
        &mut self,
        host_name: &str,
        folder_path: &Path,
        access_kind: WebViewHostResourceAccessKind,
    ) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        validate_virtual_host_name(host_name)?;
        if folder_path.as_os_str().is_empty() {
            return Err(WebViewError::InvalidVirtualHost {
                host_name: host_name.to_owned(),
                reason: String::from("folder path must not be empty"),
            });
        }
        let normalized_host = host_name.trim().to_ascii_lowercase();
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::SetVirtualHostMapping {
                    host_name: normalized_host,
                    folder_path: folder_path.to_path_buf(),
                    access_kind,
                });
            return Ok(());
        }

        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        let wv3: ICoreWebView2_3 =
            active
                .webview
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ICoreWebView2_3 unavailable for virtual host mapping: {err}"),
                })?;
        let host_wide = HSTRING::from(normalized_host.as_str());
        let folder_wide = HSTRING::from(folder_path.to_string_lossy().as_ref());
        let raw_kind = map_host_resource_access_kind(access_kind);
        // SAFETY: host_wide 与 folder_wide 在调用期间有效存活。
        unsafe {
            wv3.SetVirtualHostNameToFolderMapping(
                PCWSTR(host_wide.as_ptr()),
                PCWSTR(folder_wide.as_ptr()),
                raw_kind,
            )
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("SetVirtualHostNameToFolderMapping failed: {err}"),
            })?;
        }
        Ok(())
    }

    fn clear_virtual_host_mapping(&mut self, host_name: &str) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        validate_virtual_host_name(host_name)?;
        let normalized_host = host_name.trim().to_ascii_lowercase();
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::ClearVirtualHostMapping(normalized_host));
            return Ok(());
        }

        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        let wv3: ICoreWebView2_3 =
            active
                .webview
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ICoreWebView2_3 unavailable for virtual host clearing: {err}"),
                })?;
        let host_wide = HSTRING::from(normalized_host.as_str());
        // SAFETY: host_wide 在调用期间有效存活。
        unsafe {
            wv3.ClearVirtualHostNameToFolderMapping(PCWSTR(host_wide.as_ptr()))
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("ClearVirtualHostNameToFolderMapping failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if !self.capabilities.supports_mode(mode) {
            return Err(WebViewError::UnsupportedCapability {
                capability: match mode {
                    WebViewRenderMode::EmbeddedTexture => "embedded_texture",
                    WebViewRenderMode::ChildWindow => "child_window",
                },
            });
        }
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            if self.render_mode != mode && !self.capabilities.supports_live_hotswap {
                return Err(WebViewError::UnsupportedCapability {
                    capability: "live_hotswap",
                });
            }
            self.pending_commands
                .push(PendingCommand::SetRenderMode(mode));
            return Ok(());
        }
        if self.render_mode == mode {
            return Ok(());
        }
        if !self.capabilities.supports_live_hotswap {
            return Err(WebViewError::UnsupportedCapability {
                capability: "live_hotswap",
            });
        }

        let previous = self.render_mode;
        if previous == WebViewRenderMode::EmbeddedTexture {
            self.stop_wgc();
        }

        match self.bind_visual_for_mode(mode) {
            Ok(()) => {
                self.render_mode = mode;
                if mode == WebViewRenderMode::EmbeddedTexture
                    && let Err(wgc_err) = self.start_wgc_if_needed()
                {
                    // 重启 WGC 失败则尝试安全回滚回原模式。
                    let _ = self.bind_visual_for_mode(previous);
                    self.render_mode = previous;
                    let reason = wgc_err.to_string();
                    push_event_and_wake(
                        &self.callback_state,
                        WebViewEvent::RenderModeSwitchRolledBack {
                            from: previous,
                            attempted: mode,
                            reason: reason.clone(),
                        },
                    );
                    return Err(WebViewError::RenderModeSwitchFailed {
                        current: previous,
                        target: mode,
                        rolled_back: true,
                        reason,
                    });
                }
                push_event_and_wake(
                    &self.callback_state,
                    WebViewEvent::RenderModeChanged {
                        from: previous,
                        to: mode,
                        preserved_state: true,
                    },
                );
                Ok(())
            }
            Err(com_err) => {
                let hr = com_err.code().0;
                let reason = format!("hot-switch COM error: {com_err}");

                // 优先尝试安全回滚原模式；若遇设备丢失或回滚失败，再走非阻塞重建 Controller。
                let rollback_ok = !is_device_removed_hresult(hr)
                    && self.bind_visual_for_mode(previous).is_ok()
                    && (previous != WebViewRenderMode::EmbeddedTexture
                        || self.start_wgc_if_needed().is_ok());

                if rollback_ok {
                    self.render_mode = previous;
                    push_event_and_wake(
                        &self.callback_state,
                        WebViewEvent::RenderModeSwitchRolledBack {
                            from: previous,
                            attempted: mode,
                            reason: reason.clone(),
                        },
                    );
                    return Err(WebViewError::RenderModeSwitchFailed {
                        current: previous,
                        target: mode,
                        rolled_back: true,
                        reason,
                    });
                }

                // 严重 COM 异常或 DXGI_ERROR_DEVICE_REMOVED：触发非阻塞重建。
                self.begin_async_controller_rebuild(mode)?;
                push_event_and_wake(
                    &self.callback_state,
                    WebViewEvent::RenderModeChanged {
                        from: previous,
                        to: mode,
                        preserved_state: false,
                    },
                );
                Ok(())
            }
        }
    }

    fn resize(&mut self, viewport: WebViewViewport) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if !viewport.is_valid() {
            return Err(WebViewError::InvalidViewport {
                width: viewport.width,
                height: viewport.height,
            });
        }
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::Resize(viewport));
            return Ok(());
        }
        // `(width, height, scale_factor)` 完全一致时幂等短路，避免无谓重建 WGC 捕获池与重排。
        if self.viewport == viewport {
            return Ok(());
        }

        let size_changed =
            self.viewport.width != viewport.width || self.viewport.height != viewport.height;
        let scale_changed =
            (self.viewport.scale_factor - viewport.scale_factor).abs() > f32::EPSILON;

        self.viewport = viewport;
        self.resize_apply_count = self.resize_apply_count.saturating_add(1);

        if scale_changed {
            self.apply_rasterization_scale(viewport.scale_factor);
        }

        if size_changed {
            let visual_size = windows_numerics::Vector2 {
                X: viewport.width as f32,
                Y: viewport.height as f32,
            };
            let _ = self.root_visual.SetSize(visual_size);
            let _ = self.webview_visual.SetSize(visual_size);

            let offscreen_w = i32::try_from(viewport.width).unwrap_or(1280).max(1);
            let offscreen_h = i32::try_from(viewport.height).unwrap_or(720).max(1);
            // SAFETY: `offscreen_host_hwnd` 由本宿主独占并处于隐藏态，仅同步物理尺寸不触发显窗或焦点切换。
            unsafe {
                let _ = SetWindowPos(
                    self.offscreen_host_hwnd.raw(),
                    None,
                    0,
                    0,
                    offscreen_w,
                    offscreen_h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if self.render_mode == WebViewRenderMode::ChildWindow {
                self.apply_child_hwnd_geometry();
            }
            if let Some(ref active) = self.active {
                let bounds = self.current_bounds_rect();
                unsafe {
                    let _ = active.controller.SetBounds(bounds);
                    let _ = active.controller.NotifyParentWindowPositionChanged();
                }
            }
            if let Ok(mut mb) = self.capture_mailbox.lock() {
                mb.latest_shared_lease = None;
            }
            if self.render_mode == WebViewRenderMode::EmbeddedTexture && self.wgc_session.is_some()
            {
                self.stop_wgc();
                self.start_wgc_if_needed()?;
            }
        }
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::SetVisible(visible));
            return Ok(());
        }
        self.visible = visible;
        if let Some(ref active) = self.active {
            unsafe {
                let _ = active.controller.SetIsVisible(visible);
            }
        }
        if self.render_mode == WebViewRenderMode::ChildWindow {
            // SAFETY: child_hwnd 在宿主存活期间有效；使用 SW_SHOWNOACTIVATE 防止抢夺主窗口焦点。
            unsafe {
                let _ = ShowWindow(
                    self.child_hwnd.raw(),
                    if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
                );
            }
        } else if visible {
            self.start_wgc_if_needed()?;
        } else {
            self.stop_wgc();
        }
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn send_mouse_input(&mut self, event: WebViewMouseEvent) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() != WebViewLifecycleState::Active {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward mouse input while webview is not active"),
            });
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;

        let (kind, vkeys, mouse_data, pt) = match event {
            WebViewMouseEvent::Move { x, y, modifiers } => (
                COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE,
                modifiers_to_virtual_keys(modifiers),
                0u32,
                POINT {
                    x: x.round() as i32,
                    y: y.round() as i32,
                },
            ),
            WebViewMouseEvent::ButtonDown {
                button,
                x,
                y,
                modifiers,
            } => {
                let (kind, data) = mouse_button_kind(button, true);
                (
                    kind,
                    modifiers_to_virtual_keys(modifiers),
                    data,
                    POINT {
                        x: x.round() as i32,
                        y: y.round() as i32,
                    },
                )
            }
            WebViewMouseEvent::ButtonUp {
                button,
                x,
                y,
                modifiers,
            } => {
                let (kind, data) = mouse_button_kind(button, false);
                (
                    kind,
                    modifiers_to_virtual_keys(modifiers),
                    data,
                    POINT {
                        x: x.round() as i32,
                        y: y.round() as i32,
                    },
                )
            }
            WebViewMouseEvent::Wheel {
                delta_x,
                delta_y,
                x,
                y,
                modifiers,
            } => {
                let (kind, delta) = if delta_y.abs() >= delta_x.abs() {
                    (COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, delta_y)
                } else {
                    (COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL, delta_x)
                };
                let wheel_data = u32::from_ne_bytes((delta.round() as i32).to_ne_bytes());
                (
                    kind,
                    modifiers_to_virtual_keys(modifiers),
                    wheel_data,
                    POINT {
                        x: x.round() as i32,
                        y: y.round() as i32,
                    },
                )
            }
            WebViewMouseEvent::Leave => (
                COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE,
                COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE,
                0u32,
                POINT { x: 0, y: 0 },
            ),
        };

        unsafe {
            active
                .composition_controller
                .SendMouseInput(kind, vkeys, mouse_data, pt)
                .map_err(|err| WebViewError::InputRejected {
                    reason: format!("SendMouseInput failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn send_key_input(&mut self, event: WebViewKeyEvent) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() != WebViewLifecycleState::Active {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward key input while webview is not active"),
            });
        }
        let (host_root_hwnd, forbidden_parent) = match self.render_mode {
            WebViewRenderMode::EmbeddedTexture => (
                self.offscreen_host_hwnd.raw(),
                self.offscreen_host_hwnd.raw(),
            ),
            WebViewRenderMode::ChildWindow => (self.child_hwnd.raw(), self.parent_hwnd.raw()),
        };
        let target_hwnd =
            find_webview_input_hwnd(host_root_hwnd, forbidden_parent).ok_or_else(|| {
                WebViewError::InputRejected {
                    reason: String::from("no WebView2 Chromium child input HWND found"),
                }
            })?;

        let (msg, wparam, lparam) = match event {
            WebViewKeyEvent::KeyDown {
                virtual_key,
                scan_code,
                is_repeat,
                ..
            } => {
                let mut lp: usize = 1 | (usize::from(scan_code & 0xFF) << 16);
                if is_repeat {
                    lp |= 1 << 30;
                }
                (
                    WM_KEYDOWN,
                    WPARAM(usize::from(virtual_key)),
                    LPARAM(lp as isize),
                )
            }
            WebViewKeyEvent::KeyUp {
                virtual_key,
                scan_code,
                ..
            } => {
                let lp: usize = 1 | (usize::from(scan_code & 0xFF) << 16) | (1 << 30) | (1 << 31);
                (
                    WM_KEYUP,
                    WPARAM(usize::from(virtual_key)),
                    LPARAM(lp as isize),
                )
            }
            WebViewKeyEvent::Char { character, .. } => {
                let mut utf16 = [0u16; 2];
                let encoded = character.encode_utf16(&mut utf16);
                for &unit in &*encoded {
                    // SAFETY: target_hwnd 在宿主存活期间有效；PostMessageW 为非阻塞投递。
                    unsafe {
                        PostMessageW(
                            Some(target_hwnd),
                            WM_CHAR,
                            WPARAM(usize::from(unit)),
                            LPARAM(1),
                        )
                        .map_err(|err| WebViewError::InputRejected {
                            reason: format!("PostMessageW(WM_CHAR) failed: {err}"),
                        })?;
                    }
                }
                return Ok(());
            }
        };

        // SAFETY: target_hwnd 在宿主存活期间有效；PostMessageW 为非阻塞投递。
        unsafe {
            PostMessageW(Some(target_hwnd), msg, wparam, lparam).map_err(|err| {
                WebViewError::InputRejected {
                    reason: format!("PostMessageW(key) failed: {err}"),
                }
            })?;
        }
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::SetMuted(muted));
            return Ok(());
        }
        self.apply_muted_to_webview(muted);
        if self.muted != muted {
            self.muted = muted;
            push_event_and_wake(
                &self.callback_state,
                WebViewEvent::AudioMuteChanged { muted },
            );
        }
        Ok(())
    }

    fn is_muted(&self) -> bool {
        self.muted
    }

    fn try_suspend(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if !self.capabilities.supports_suspend {
            return Err(WebViewError::UnsupportedCapability {
                capability: "suspend",
            });
        }
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::TrySuspend);
            return Ok(());
        }
        if self.lifecycle_state() == WebViewLifecycleState::Suspended {
            push_event_and_wake(
                &self.callback_state,
                WebViewEvent::SuspendCompleted { result: Ok(true) },
            );
            return Ok(());
        }

        let (wv3, controller) = {
            let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
            let wv3: ICoreWebView2_3 =
                active
                    .webview
                    .cast()
                    .map_err(|err| WebViewError::SuspendFailed {
                        reason: format!("ICoreWebView2_3 unavailable: {err}"),
                    })?;
            (wv3, active.controller.clone())
        };

        // 休眠前隐藏可见性并停止 WGC 抓帧，满足 WebView2 TrySuspend 要求。
        self.stop_wgc();
        // SAFETY: controller 为当前 STA 线程持有的有效 COM 接口。
        unsafe {
            let _ = controller.SetIsVisible(false);
        }

        let cb_state = Rc::clone(&self.callback_state);
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, is_successful| {
            let outcome = match hr {
                Ok(()) => Ok(is_successful),
                Err(err) => Err(format!("TrySuspend hr error: {err}")),
            };
            let wake = {
                let mut st = cb_state.borrow_mut();
                st.pending_suspend_result = Some(outcome);
                st.wake_callback()
            };
            invoke_wake(wake);
            Ok(())
        }));

        // SAFETY: wv3 与 handler 均在当前 STA 线程有效存活，立即非阻塞返回。
        unsafe {
            if let Err(err) = wv3.TrySuspend(&handler) {
                let _ = controller.SetIsVisible(self.visible);
                let _ = self.start_wgc_if_needed();
                return Err(WebViewError::SuspendFailed {
                    reason: format!("TrySuspend call failed: {err}"),
                });
            }
        }
        Ok(())
    }

    fn resume(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands.push(PendingCommand::Resume);
            return Ok(());
        }
        if self.lifecycle_state() != WebViewLifecycleState::Suspended {
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        if let Ok(wv3) = active.webview.cast::<ICoreWebView2_3>() {
            unsafe {
                wv3.Resume().map_err(|err| WebViewError::SuspendFailed {
                    reason: format!("ICoreWebView2_3::Resume failed: {err}"),
                })?;
            }
        }
        unsafe {
            let _ = active.controller.SetIsVisible(self.visible);
        }
        let wake = {
            let mut state = self.callback_state.borrow_mut();
            state.lifecycle_state = WebViewLifecycleState::Active;
            state.push_event_deferred(WebViewEvent::SuspendStateChanged { suspended: false })
        };
        invoke_wake(wake);
        let _ = self.start_wgc_if_needed();
        Ok(())
    }

    fn take_latest_frame(&mut self) -> Option<WebViewFrame> {
        self.sync_callback_state();
        if self.render_mode != WebViewRenderMode::EmbeddedTexture
            || self.lifecycle_state() != WebViewLifecycleState::Active
        {
            return None;
        }
        self.capture_mailbox
            .lock()
            .ok()
            .and_then(|mut mb| mb.latest_rgba_frame.take())
    }

    fn capture_preview_png(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Creating {
            self.pending_commands
                .push(PendingCommand::CapturePreviewPng);
            return Ok(());
        }
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;

        let stream = unsafe {
            CreateStreamOnHGlobal(Default::default(), true).map_err(|err| {
                WebViewError::CapturePreviewFailed {
                    reason: format!("CreateStreamOnHGlobal failed: {err}"),
                }
            })?
        };

        let stream_for_cb = stream.clone();
        let cb_state = Rc::clone(&self.callback_state);
        let width = self.viewport.width;
        let height = self.viewport.height;
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
            let result = match hr {
                Ok(()) => read_all_stream_bytes(&stream_for_cb).map(|bytes| WebViewPreviewPng {
                    width,
                    height,
                    bytes,
                }),
                Err(err) => Err(WebViewError::CapturePreviewFailed {
                    reason: format!("CapturePreview hr error: {err}"),
                }),
            };
            push_event_and_wake(&cb_state, WebViewEvent::PreviewPngCaptured { result });
            Ok(())
        }));

        // SAFETY: stream 与 handler 在异步 COM 生命周期内受引用计数保护，调用立即非阻塞返回。
        unsafe {
            active
                .webview
                .CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
                .map_err(|err| WebViewError::CapturePreviewFailed {
                    reason: format!("CapturePreview call failed: {err}"),
                })?;
        }
        Ok(())
    }

    fn drain_events(&mut self) -> Vec<WebViewEvent> {
        self.sync_callback_state();
        std::mem::take(&mut self.callback_state.borrow_mut().events)
    }

    fn close(&mut self) {
        self.callback_state.borrow_mut().lifecycle_state = WebViewLifecycleState::Closed;
        self.stop_wgc();
        self.pending_commands.clear();
        if let Some(active) = self.active.take() {
            active.unregister_events_and_close();
        }
        let pending = self
            .callback_state
            .borrow_mut()
            .pending_ready_controller
            .take();
        if let Some(pending) = pending {
            pending.unregister_events_and_close();
        }
        // SAFETY: child_hwnd 在宿主存活期间有效。
        unsafe {
            let _ = ShowWindow(self.child_hwnd.raw(), SW_HIDE);
        }
        self.visible = false;
    }
}

impl Drop for WebView2Host {
    fn drop(&mut self) {
        // 先停 WGC 并关闭 Controller，再由字段 RAII 守卫按声明顺序释放 child_hwnd、parent_hwnd 与临时目录。
        self.close();
    }
}

#[derive(Default)]
struct InputHwndSearchState {
    forbidden_parent: HWND,
    render_widget_hwnd: Option<HWND>,
    widget_win_hwnd: Option<HWND>,
}

unsafe extern "system" fn enum_webview_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut InputHwndSearchState) };
    if hwnd == state.forbidden_parent || hwnd.0.is_null() {
        return BOOL(1);
    }
    let mut class_buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if len <= 0 {
        return BOOL(1);
    }
    let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
    if class_name == "Chrome_RenderWidgetHostHWND" {
        state.render_widget_hwnd = Some(hwnd);
        return BOOL(0);
    }
    if state.widget_win_hwnd.is_none()
        && (class_name == "Chrome_WidgetWin_0" || class_name == "Chrome_WidgetWin_1")
    {
        state.widget_win_hwnd = Some(hwnd);
    }
    BOOL(1)
}

/// 在当前宿主窗口子树内递归查找 WebView2 实际承载键盘输入的 Chromium 子窗口句柄，
/// 严格排除 `forbidden_parent` 以防键盘消息回投主窗口导致死循环。
fn find_webview_input_hwnd(host_root: HWND, forbidden_parent: HWND) -> Option<HWND> {
    let mut search = InputHwndSearchState {
        forbidden_parent,
        render_widget_hwnd: None,
        widget_win_hwnd: None,
    };
    let lparam = LPARAM((&mut search as *mut InputHwndSearchState) as isize);
    // SAFETY: `search` 在整个同步 `EnumChildWindows` 调用期间存活且仅在当前 STA 线程访问。
    unsafe {
        let _ = EnumChildWindows(Some(host_root), Some(enum_webview_child_proc), lparam);
    }
    let target = search.render_widget_hwnd.or(search.widget_win_hwnd)?;
    if target == forbidden_parent || target.0.is_null() {
        return None;
    }
    Some(target)
}

unsafe extern "system" fn internal_host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// 准备或创建供 WebView2 绑定的离屏专用隐藏宿主窗口、父窗口与子窗口句柄；
/// 外部 `parent_hwnd` 仅用于 `ChildWindow` 挂载及模式热切，并自动补齐 `WS_CLIPCHILDREN` + `SWP_FRAMECHANGED`。
fn ensure_host_windows(
    parent_hwnd: Option<isize>,
    child_hwnd: Option<isize>,
    viewport: WebViewViewport,
) -> WebViewResult<(OwnedHwnd, OwnedHwnd, OwnedHwnd)> {
    let hinstance = unsafe {
        GetModuleHandleW(None).map_err(|err| WebViewError::BackendFailure {
            reason: format!("GetModuleHandleW failed: {err}"),
        })?
    };
    let class_name = HSTRING::from("UnboundWebView2InternalHost");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(internal_host_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let w = i32::try_from(viewport.width).unwrap_or(1280).max(1);
    let h = i32::try_from(viewport.height).unwrap_or(720).max(1);

    // 始终创建内部独立隐藏宿主窗口承载 `EmbeddedTexture` 的 CompositionController 与视觉树，
    // 彻底隔离外部父窗口上的 Vulkan 交换链与 DWM 全客户区扩展玻璃。
    let offscreen_title = HSTRING::from("Unbound WebView2 Offscreen Host");
    // SAFETY: `class_name` 与 `offscreen_title` 在 `CreateWindowExW` 调用期间有效，
    // 返回句柄立即交由 `OwnedHwnd` 托管且保持隐藏态。
    let offscreen_hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(offscreen_title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            w,
            h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|err| WebViewError::BackendFailure {
            reason: format!("CreateWindowExW(offscreen_host) failed: {err}"),
        })?
    };
    let offscreen_host = OwnedHwnd::new_owned(offscreen_hwnd);

    let parent = if let Some(raw) = parent_hwnd {
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        // 挂载外部主窗口时确保具备 `WS_CLIPCHILDREN`，并通过 `SWP_FRAMECHANGED` 立即刷新样式缓存。
        // SAFETY: `hwnd` 为调用方传入的有效父窗口句柄，仅追加 `WS_CLIPCHILDREN` 样式位并通知 Win32 刷新。
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let clip_bit = WS_CLIPCHILDREN.0 as i32;
            if style != 0 && (style & clip_bit) == 0 {
                let _ = SetWindowLongW(hwnd, GWL_STYLE, style | clip_bit);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        OwnedHwnd::borrowed(hwnd)
    } else {
        let title = HSTRING::from("Unbound WebView2 Host");
        // SAFETY: `class_name` 与 `title` 在 `CreateWindowExW` 调用期间有效，返回句柄立即交由 `OwnedHwnd` 托管。
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w,
                h,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("CreateWindowExW(parent) failed: {err}"),
            })?
        };
        OwnedHwnd::new_owned(hwnd)
    };

    let child = if let Some(raw) = child_hwnd {
        OwnedHwnd::borrowed(HWND(raw as *mut std::ffi::c_void))
    } else {
        let title = HSTRING::from("Unbound WebView2 Child");
        // SAFETY: `parent.raw()` 有效存活；若此处失败返回，`offscreen_host` 与 `parent` 守卫自动销毁各自拥有的窗口。
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                w,
                h,
                Some(parent.raw()),
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("CreateWindowExW(child) failed: {err}"),
            })?
        };
        OwnedHwnd::new_owned(hwnd)
    };

    Ok((offscreen_host, parent, child))
}

/// 发起非阻塞 `ICoreWebView2CompositionController` 异步创建并在完成回调中订阅全部事件。
fn start_create_composition_controller_async(
    environment: &ICoreWebView2Environment,
    hwnd: HWND,
    is_private: bool,
    callback_state: Rc<RefCell<CallbackState>>,
) -> WebViewResult<()> {
    let cb_state = Rc::clone(&callback_state);
    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
        move |hr, ctrl| {
            let outcome: Result<ActiveController, String> = (|| {
                let composition_controller = match (hr, ctrl) {
                    (Ok(()), Some(controller)) => controller,
                    (Err(err), _) => {
                        return Err(format!("CreateCompositionController hr error: {err}"));
                    }
                    _ => return Err(String::from("CreateCompositionController returned None")),
                };
                let controller: ICoreWebView2Controller = composition_controller
                    .cast()
                    .map_err(|err| format!("cast ICoreWebView2Controller failed: {err}"))?;
                let webview: ICoreWebView2 = unsafe {
                    controller
                        .CoreWebView2()
                        .map_err(|err| format!("CoreWebView2() failed: {err}"))?
                };
                let event_tokens =
                    subscribe_webview_events(&controller, &webview, Rc::clone(&cb_state));
                Ok(ActiveController {
                    composition_controller,
                    controller,
                    webview,
                    event_tokens,
                })
            })();

            match outcome {
                Ok(active) => {
                    let wake = {
                        let mut st = cb_state.borrow_mut();
                        if matches!(
                            st.lifecycle_state,
                            WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
                        ) {
                            drop(st);
                            active.unregister_events_and_close();
                            None
                        } else {
                            st.pending_ready_controller = Some(active);
                            st.wake_callback()
                        }
                    };
                    invoke_wake(wake);
                }
                Err(reason) => {
                    let wake = {
                        let mut st = cb_state.borrow_mut();
                        if matches!(
                            st.lifecycle_state,
                            WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
                        ) {
                            None
                        } else {
                            st.lifecycle_state = WebViewLifecycleState::Closed;
                            st.push_event_deferred(WebViewEvent::HostCreationFailed { reason })
                        }
                    };
                    invoke_wake(wake);
                }
            }
            Ok(())
        },
    ));

    if is_private {
        let env10: ICoreWebView2Environment10 =
            environment
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!(
                        "ICoreWebView2Environment10 required for InPrivate mode: {err}"
                    ),
                })?;
        unsafe {
            let opts = env10.CreateCoreWebView2ControllerOptions().map_err(|err| {
                WebViewError::BackendFailure {
                    reason: format!("CreateCoreWebView2ControllerOptions failed: {err}"),
                }
            })?;
            opts.SetIsInPrivateModeEnabled(true)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("SetIsInPrivateModeEnabled(true) failed: {err}"),
                })?;
            env10
                .CreateCoreWebView2CompositionControllerWithOptions(hwnd, &opts, &handler)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!(
                        "CreateCoreWebView2CompositionControllerWithOptions failed: {err}"
                    ),
                })?;
        }
    } else {
        let env3: ICoreWebView2Environment3 =
            environment
                .cast()
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("cast ICoreWebView2Environment3 failed: {err}"),
                })?;
        unsafe {
            env3.CreateCoreWebView2CompositionController(hwnd, &handler)
                .map_err(|err| WebViewError::BackendFailure {
                    reason: format!("CreateCoreWebView2CompositionController failed: {err}"),
                })?;
        }
    }

    Ok(())
}

/// 订阅导航开始/完成（含真实 HTTP/Web 错误码）、标题变化、`NewWindowRequested` 拦截、
/// `ProcessFailed` 熔断回调与 `AcceleratorKeyPressed` 跨进程 `F6` / `Shift+F6` 焦点逃生回调。
fn subscribe_webview_events(
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
    callback_state: Rc<RefCell<CallbackState>>,
) -> WebViewEventTokens {
    // NavigationStarting
    let nav_start_state = Rc::clone(&callback_state);
    let nav_start_handler =
        NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                let mut uri_pwstr = PWSTR::null();
                if unsafe { args.Uri(&mut uri_pwstr) }.is_ok() && !uri_pwstr.is_null() {
                    let url = string_from_pcwstr(&PCWSTR(uri_pwstr.0));
                    unsafe {
                        windows::Win32::System::Com::CoTaskMemFree(Some(uri_pwstr.0.cast()));
                    }
                    let wake = {
                        let mut state = nav_start_state.borrow_mut();
                        state.current_url = Some(url.clone());
                        state.push_event_deferred(WebViewEvent::NavigationStarted { url })
                    };
                    invoke_wake(wake);
                }
            }
            Ok(())
        }));

    // NavigationCompleted（透传真实 http_status 与 web_error_status）
    let nav_done_state = Rc::clone(&callback_state);
    let nav_done_handler =
        NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let mut is_success_bool = BOOL(0);
            let mut raw_web_err = COREWEBVIEW2_WEB_ERROR_STATUS::default();
            let mut http_status: Option<u16> = None;
            if let Some(args) = args {
                let _ = unsafe { args.IsSuccess(&mut is_success_bool) };
                let _ = unsafe { args.WebErrorStatus(&mut raw_web_err) };
                if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let mut status_code = 0i32;
                    if unsafe { args2.HttpStatusCode(&mut status_code) }.is_ok() && status_code > 0
                    {
                        http_status = u16::try_from(status_code).ok();
                    }
                }
            }
            let is_success = is_success_bool.as_bool();
            let web_error_status = if !is_success || raw_web_err.0 != 0 {
                u32::try_from(raw_web_err.0).ok()
            } else {
                None
            };

            let url = sender
                .and_then(|wv| {
                    let mut uri_pwstr = PWSTR::null();
                    if unsafe { wv.Source(&mut uri_pwstr) }.is_ok() && !uri_pwstr.is_null() {
                        let s = string_from_pcwstr(&PCWSTR(uri_pwstr.0));
                        unsafe {
                            windows::Win32::System::Com::CoTaskMemFree(Some(uri_pwstr.0.cast()));
                        }
                        Some(s)
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| {
                    nav_done_state
                        .borrow()
                        .current_url
                        .clone()
                        .unwrap_or_default()
                });

            let wake = {
                let mut state = nav_done_state.borrow_mut();
                state.navigation_completed_count =
                    state.navigation_completed_count.saturating_add(1);
                state.current_url = Some(url.clone());
                if is_success {
                    state.breaker.record_healthy_activity();
                }
                state.push_event_deferred(WebViewEvent::NavigationCompleted {
                    url,
                    is_success,
                    http_status,
                    web_error_status,
                })
            };
            invoke_wake(wake);
            Ok(())
        }));

    // DocumentTitleChanged
    let title_state = Rc::clone(&callback_state);
    let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender {
            let mut title_pwstr = PWSTR::null();
            if unsafe { wv.DocumentTitle(&mut title_pwstr) }.is_ok() && !title_pwstr.is_null() {
                let title = string_from_pcwstr(&PCWSTR(title_pwstr.0));
                unsafe {
                    windows::Win32::System::Com::CoTaskMemFree(Some(title_pwstr.0.cast()));
                }
                let wake = {
                    let mut state = title_state.borrow_mut();
                    state.current_title = Some(title.clone());
                    state.push_event_deferred(WebViewEvent::TitleChanged { title })
                };
                invoke_wake(wake);
            }
        }
        Ok(())
    }));

    // NewWindowRequested（拦截弹窗并上报目标 URL）
    let new_win_state = Rc::clone(&callback_state);
    let new_win_handler = NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut uri_pwstr = PWSTR::null();
            let url = if unsafe { args.Uri(&mut uri_pwstr) }.is_ok() && !uri_pwstr.is_null() {
                let s = string_from_pcwstr(&PCWSTR(uri_pwstr.0));
                unsafe {
                    windows::Win32::System::Com::CoTaskMemFree(Some(uri_pwstr.0.cast()));
                }
                s
            } else {
                String::new()
            };
            // 明确拦截底层自动弹出独立窗口，交由上层决定处理方式。
            let _ = unsafe { args.SetHandled(true) };
            push_event_and_wake(&new_win_state, WebViewEvent::NewWindowRequested { url });
        }
        Ok(())
    }));

    // ProcessFailed
    let fail_state = Rc::clone(&callback_state);
    let fail_handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
        let mut raw_kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            let _ = unsafe { args.ProcessFailedKind(&mut raw_kind) };
        }
        let kind = map_process_failed_kind(raw_kind);
        let wake = {
            let mut state = fail_state.borrow_mut();
            match state.breaker.record_failure(kind) {
                ProcessFailureDecision::Recover {
                    consecutive_failures,
                } => {
                    if kind == ProcessFailureKind::BrowserProcessExited {
                        state.auto_rebuild_requested = true;
                    } else {
                        state.auto_reload_requested = true;
                    }
                    state.push_event_deferred(WebViewEvent::ProcessFailed {
                        kind,
                        consecutive_failures,
                        recovered: true,
                    })
                }
                ProcessFailureDecision::TripCircuitBreaker {
                    consecutive_failures,
                } => {
                    state.lifecycle_state = WebViewLifecycleState::CircuitBroken;
                    state.circuit_break_requested = true;
                    state.events.push(WebViewEvent::ProcessFailed {
                        kind,
                        consecutive_failures,
                        recovered: false,
                    });
                    state.push_event_deferred(WebViewEvent::CircuitBreakerTripped {
                        kind,
                        consecutive_failures,
                    })
                }
            }
        };
        invoke_wake(wake);
        Ok(())
    }));

    // AcceleratorKeyPressed：仅在 Active 态拦截纯 F6 / Shift+F6 焦点逃生，放行 Tab 与其他常规快捷键。
    let accel_state = Rc::clone(&callback_state);
    let accel_handler =
        AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = Default::default();
            let mut virtual_key = 0u32;
            // SAFETY: args 为 WebView2 COM 回调传入的有效 ICoreWebView2AcceleratorKeyPressedEventArgs。
            unsafe {
                if args.KeyEventKind(&mut kind).is_err()
                    || args.VirtualKey(&mut virtual_key).is_err()
                {
                    return Ok(());
                }
            }
            let key_down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
            if !key_down || virtual_key != u32::from(VK_F6.0) {
                return Ok(());
            }
            // SAFETY: `GetKeyState` 读取与当前 STA 线程消息队列同步的修饰键状态。
            let (shift, ctrl, alt) = unsafe {
                (
                    (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0,
                    (GetKeyState(i32::from(VK_CONTROL.0)) as u16 & 0x8000) != 0,
                    (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0,
                )
            };
            let wake = {
                let mut state = accel_state.borrow_mut();
                if let Some(backwards) = classify_focus_escape_key(
                    virtual_key,
                    key_down,
                    shift,
                    ctrl,
                    alt,
                    state.lifecycle_state,
                ) {
                    // SAFETY: 标记事件已处理，防止 WebView2 再次消费 F6 / Shift+F6。
                    unsafe {
                        let _ = args.SetHandled(true);
                    }
                    state.push_event_deferred(WebViewEvent::FocusEscapeRequested { backwards })
                } else {
                    None
                }
            };
            invoke_wake(wake);
            Ok(())
        }));

    let mut tokens = WebViewEventTokens::default();
    // SAFETY: 六个事件处理器均为有效 COM 对象，成功注册的令牌保存在 ActiveController 中供销毁前注销。
    unsafe {
        let mut token = 0i64;
        if webview
            .add_NavigationStarting(&nav_start_handler, &mut token)
            .is_ok()
        {
            tokens.nav_starting = Some(token);
        }
        let mut token = 0i64;
        if webview
            .add_NavigationCompleted(&nav_done_handler, &mut token)
            .is_ok()
        {
            tokens.nav_completed = Some(token);
        }
        let mut token = 0i64;
        if webview
            .add_DocumentTitleChanged(&title_handler, &mut token)
            .is_ok()
        {
            tokens.title_changed = Some(token);
        }
        let mut token = 0i64;
        if webview
            .add_NewWindowRequested(&new_win_handler, &mut token)
            .is_ok()
        {
            tokens.new_window_requested = Some(token);
        }
        let mut token = 0i64;
        if webview.add_ProcessFailed(&fail_handler, &mut token).is_ok() {
            tokens.process_failed = Some(token);
        }
        let mut token = 0i64;
        if controller
            .add_AcceleratorKeyPressed(&accel_handler, &mut token)
            .is_ok()
        {
            tokens.accelerator_key_pressed = Some(token);
        }
    }
    tokens
}

/// 从 `CreateStreamOnHGlobal` 创建的内存流完整读取字节切片。
fn read_all_stream_bytes(stream: &IStream) -> WebViewResult<Vec<u8>> {
    // SAFETY: stream 为有效 COM IStream，循环读取严格限定在 buffer 剩余切片内。
    unsafe {
        let mut stat = Default::default();
        stream.Stat(&mut stat, STATFLAG_NONAME).map_err(|err| {
            WebViewError::CapturePreviewFailed {
                reason: format!("IStream::Stat failed: {err}"),
            }
        })?;
        let size =
            usize::try_from(stat.cbSize).map_err(|_| WebViewError::CapturePreviewFailed {
                reason: String::from("preview stream size exceeds usize"),
            })?;
        stream.Seek(0, STREAM_SEEK_SET, None).map_err(|err| {
            WebViewError::CapturePreviewFailed {
                reason: format!("IStream::Seek failed: {err}"),
            }
        })?;
        let mut buffer = vec![0u8; size];
        let mut total_read = 0usize;
        while total_read < size {
            let remaining = size - total_read;
            let chunk_req = u32::try_from(remaining).unwrap_or(u32::MAX);
            let mut chunk_read = 0u32;
            stream
                .Read(
                    buffer[total_read..].as_mut_ptr().cast(),
                    chunk_req,
                    Some(&mut chunk_read),
                )
                .ok()
                .map_err(|err| WebViewError::CapturePreviewFailed {
                    reason: format!("IStream::Read failed: {err}"),
                })?;
            if chunk_read == 0 {
                break;
            }
            total_read = total_read.saturating_add(chunk_read as usize);
        }
        buffer.truncate(total_read);
        Ok(buffer)
    }
}

/// 校验虚拟主机名语法（非空且不含协议头、路径分隔符或空白字符）。
fn validate_virtual_host_name(host_name: &str) -> WebViewResult<()> {
    let trimmed = host_name.trim();
    if trimmed.is_empty() {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("virtual host name must not be empty"),
        });
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("virtual host name must be a bare host without scheme or path"),
        });
    }
    Ok(())
}

const fn map_host_resource_access_kind(
    kind: WebViewHostResourceAccessKind,
) -> COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND {
    match kind {
        WebViewHostResourceAccessKind::Deny => COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
        WebViewHostResourceAccessKind::Allow => COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
        WebViewHostResourceAccessKind::DenyCors => COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
    }
}

const fn map_process_failed_kind(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> ProcessFailureKind {
    match kind {
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
            ProcessFailureKind::BrowserProcessExited
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
            ProcessFailureKind::RenderProcessExited
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
            ProcessFailureKind::RenderProcessUnresponsive
        }
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => ProcessFailureKind::GpuProcessExited,
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => {
            ProcessFailureKind::FrameRenderProcessExited
        }
        _ => ProcessFailureKind::Unknown,
    }
}

const fn modifiers_to_virtual_keys(
    modifiers: WebViewModifiers,
) -> COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS {
    let mut bits = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE.0;
    if modifiers.shift {
        bits |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT.0;
    }
    if modifiers.ctrl {
        bits |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL.0;
    }
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(bits)
}

const fn mouse_button_kind(
    button: WebViewMouseButton,
    pressed: bool,
) -> (COREWEBVIEW2_MOUSE_EVENT_KIND, u32) {
    match (button, pressed) {
        (WebViewMouseButton::Left, true) => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, 0),
        (WebViewMouseButton::Left, false) => (COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP, 0),
        (WebViewMouseButton::Right, true) => (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, 0),
        (WebViewMouseButton::Right, false) => (COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP, 0),
        (WebViewMouseButton::Middle, true) => (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN, 0),
        (WebViewMouseButton::Middle, false) => (COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, 0),
        (WebViewMouseButton::XButton1, true) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN, 1),
        (WebViewMouseButton::XButton1, false) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, 1),
        (WebViewMouseButton::XButton2, true) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_DOWN, 2),
        (WebViewMouseButton::XButton2, false) => (COREWEBVIEW2_MOUSE_EVENT_KIND_X_BUTTON_UP, 2),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{PendingCommand, PendingCommandQueue};
    use crate::types::{WebViewHostResourceAccessKind, WebViewRenderMode, WebViewViewport};

    #[test]
    fn state_commands_coalesce_to_latest_value() {
        let mut queue = PendingCommandQueue::new();
        queue.push(PendingCommand::Resize(WebViewViewport::new(800, 600, 1.0)));
        queue.push(PendingCommand::SetVisible(false));
        queue.push(PendingCommand::SetMuted(true));
        queue.push(PendingCommand::SetRenderMode(
            WebViewRenderMode::ChildWindow,
        ));
        queue.push(PendingCommand::Resize(WebViewViewport::new(
            1920, 1080, 1.5,
        )));
        queue.push(PendingCommand::SetVisible(true));
        queue.push(PendingCommand::SetMuted(false));
        queue.push(PendingCommand::SetRenderMode(
            WebViewRenderMode::EmbeddedTexture,
        ));

        let drained: Vec<_> = queue.drain_all().into_iter().collect();
        assert_eq!(
            drained,
            vec![
                PendingCommand::Resize(WebViewViewport::new(1920, 1080, 1.5)),
                PendingCommand::SetVisible(true),
                PendingCommand::SetMuted(false),
                PendingCommand::SetRenderMode(WebViewRenderMode::EmbeddedTexture),
            ]
        );
    }

    #[test]
    fn navigation_commands_coalesce_strictly_after_virtual_host_mappings() {
        let mut queue = PendingCommandQueue::new();
        queue.push(PendingCommand::Navigate(String::from(
            "https://stale.example",
        )));
        queue.push(PendingCommand::SetVirtualHostMapping {
            host_name: String::from("assets.local"),
            folder_path: PathBuf::from("C:/assets"),
            access_kind: WebViewHostResourceAccessKind::Allow,
        });
        queue.push(PendingCommand::NavigateToHtml(String::from(
            "<h1>draft</h1>",
        )));
        queue.push(PendingCommand::Navigate(String::from(
            "https://assets.local/index.html",
        )));

        let drained: Vec<_> = queue.drain_all().into_iter().collect();
        assert_eq!(
            drained,
            vec![
                PendingCommand::SetVirtualHostMapping {
                    host_name: String::from("assets.local"),
                    folder_path: PathBuf::from("C:/assets"),
                    access_kind: WebViewHostResourceAccessKind::Allow,
                },
                PendingCommand::Navigate(String::from("https://assets.local/index.html")),
            ]
        );
    }

    #[test]
    fn fallback_navigate_respects_existing_navigation_and_mapping_order() {
        let mut queue = PendingCommandQueue::new();
        queue.push(PendingCommand::SetVirtualHostMapping {
            host_name: String::from("app.local"),
            folder_path: PathBuf::from("C:/app"),
            access_kind: WebViewHostResourceAccessKind::Allow,
        });
        queue.push(PendingCommand::Reload);
        queue.push_fallback_navigate(String::from("https://app.local/main.html"));

        let drained: Vec<_> = queue.drain_all().into_iter().collect();
        assert_eq!(
            drained,
            vec![
                PendingCommand::SetVirtualHostMapping {
                    host_name: String::from("app.local"),
                    folder_path: PathBuf::from("C:/app"),
                    access_kind: WebViewHostResourceAccessKind::Allow,
                },
                PendingCommand::Navigate(String::from("https://app.local/main.html")),
                PendingCommand::Reload,
            ]
        );

        let mut queue_with_nav = PendingCommandQueue::new();
        queue_with_nav.push(PendingCommand::NavigateToHtml(String::from("<p>new</p>")));
        queue_with_nav.push_fallback_navigate(String::from("https://old.example"));
        let drained_nav: Vec<_> = queue_with_nav.drain_all().into_iter().collect();
        assert_eq!(
            drained_nav,
            vec![PendingCommand::NavigateToHtml(String::from("<p>new</p>"))]
        );
    }

    #[test]
    fn queue_enforces_hard_capacity_limit_while_preserving_mappings() {
        let mut queue = PendingCommandQueue::with_max_len(4);
        queue.push(PendingCommand::SetVirtualHostMapping {
            host_name: String::from("docs.local"),
            folder_path: PathBuf::from("C:/docs"),
            access_kind: WebViewHostResourceAccessKind::Allow,
        });
        for _ in 0..10 {
            queue.push(PendingCommand::Reload);
        }
        queue.push(PendingCommand::Navigate(String::from(
            "https://docs.local/page.html",
        )));

        let drained: Vec<_> = queue.drain_all().into_iter().collect();
        assert_eq!(drained.len(), 4);
        assert!(matches!(
            drained[0],
            PendingCommand::SetVirtualHostMapping { .. }
        ));
        assert_eq!(
            drained.last(),
            Some(&PendingCommand::Navigate(String::from(
                "https://docs.local/page.html"
            )))
        );
    }
}
