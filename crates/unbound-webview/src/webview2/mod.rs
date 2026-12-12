//! Windows 平台 `WebView2Host` 双模式渲染宿主完整实现。
//!
//! 基于单 `CoreWebView2Environment` + 单 `ICoreWebView2CompositionController`：
//! - 默认离屏内置纹理模式：WinRT `ContainerVisual` + WGC (`CreateFromVisual` + `CreateFreeThreaded`)，
//!   优先走 D3D11 共享纹理 + `VK_KHR_external_memory_win32`（L1），无物理 GPU 或 LUID 不匹配时平滑降级
//!   至 D3D11 Staging CPU 回读（L2）；
//! - 零重载双模式热切：通过 `put_RootVisualTarget` 与 `put_ParentWindow` 在离屏 Visual 与安全区子 `HWND`
//!   之间实时互切，失败先回滚，COM 异常或 `DXGI_ERROR_DEVICE_REMOVED` 时走 `ExecuteScript` 状态快照重建；
//! - 完整覆盖 `SendMouseInput`、`SetIsMuted`、`CapturePreview(PNG)`、`TrySuspend` / `Resume`
//!   及 `ProcessFailed` 自动恢复与 3 次崩溃熔断终态。

mod environment;
mod wgc;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, atomic::AtomicU64};
use std::time::Duration;

use unbound_gpu::{
    ExternalImageDesc, ExternalMemoryHandleKind, ExternalTextureFormat, PhysicalDeviceLuid,
};
use unbound_platform::ChildWindowRect;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, COREWEBVIEW2_MOUSE_EVENT_KIND,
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
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE, ICoreWebView2, ICoreWebView2_3,
    ICoreWebView2_8, ICoreWebView2CompositionController, ICoreWebView2Controller,
    ICoreWebView2Environment, ICoreWebView2Environment3, ICoreWebView2Environment10,
};
use webview2_com::{
    CapturePreviewCompletedHandler, CreateCoreWebView2CompositionControllerCompletedHandler,
    DocumentTitleChangedEventHandler, ExecuteScriptCompletedHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, ProcessFailedEventHandler,
    TrySuspendCompletedHandler, string_from_pcwstr,
};
use windows::Graphics::Capture::GraphicsCaptureSession;
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{STATFLAG_NONAME, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_HIDE,
    SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WNDCLASSW,
    WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW,
};
use windows_core::{BOOL, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

use crate::capture_policy::{
    CAPTURE_RECOVERY_SNAPSHOT_JS, CaptureTierDecision, OffscreenCaptureTier, PageRecoverySnapshot,
    SharedTextureExportInfo, is_device_removed_hresult,
};
use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
use crate::host::WebViewHost;
use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewLifecycleState, WebViewModifiers, WebViewMouseButton, WebViewMouseEvent,
    WebViewPreviewPng, WebViewRenderMode, WebViewViewport,
};

pub use self::environment::detect_webview2_runtime_availability;
use self::environment::{
    acquire_shared_environment, ensure_sta_initialized, pump_messages_for, pump_messages_until,
};
pub use self::wgc::SharedTextureLease;
use self::wgc::{CaptureMailbox, D3d11CaptureDevice, WgcCaptureSession};

/// 供 `WebView2Host` 构造使用的 Windows 平台配置。
#[derive(Debug, Clone)]
pub struct WebView2HostConfig {
    /// 平台无关的基础创建参数（初始 URL、模式、视口、隐私模式、Profile 目录与静音）。
    pub options: WebViewCreateOptions,
    /// 可选外部主窗口句柄（`HWND` 强转为 `isize`）；为空时自动创建内部离屏宿主窗口。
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
    /// 异步 COM 回调（创建环境、创建控制器、截屏、休眠、脚本）等待超时。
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

/// 由 COM 事件回调与宿主方法共享的 STA 内部状态。
struct CallbackState {
    events: Vec<WebViewEvent>,
    current_url: Option<String>,
    current_title: Option<String>,
    lifecycle_state: WebViewLifecycleState,
    breaker: ProcessFailureBreaker,
    navigation_completed_count: u64,
    circuit_break_requested: bool,
    auto_reload_requested: bool,
    auto_rebuild_requested: bool,
}

/// 已注册到 `ICoreWebView2` 的 4 个 COM 事件令牌，销毁旧 Controller 前必须逐一注销。
#[derive(Default)]
struct WebViewEventTokens {
    nav_starting: Option<i64>,
    nav_completed: Option<i64>,
    title_changed: Option<i64>,
    process_failed: Option<i64>,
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
        // SAFETY: 所有 token 均由同一 ICoreWebView2 实例注册，注销后立即关闭 Controller。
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
            if let Some(token) = self.event_tokens.process_failed {
                let _ = self.webview.remove_ProcessFailed(token);
            }
            let _ = self.composition_controller.SetRootVisualTarget(None);
            let _ = self.controller.Close();
        }
    }
}

/// Windows 双模式 WebView2 宿主。
pub struct WebView2Host {
    capabilities: WebViewCapabilities,
    render_mode: WebViewRenderMode,
    viewport: WebViewViewport,
    child_safe_rect: Option<ChildWindowRect>,
    is_private: bool,
    visible: bool,
    muted: bool,
    current_url: Option<String>,
    operation_timeout: Duration,
    vulkan_device_luid: Option<[u8; 8]>,
    vulkan_supports_external_memory_win32: bool,
    vulkan_supports_win32_sync: bool,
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
    environment: ICoreWebView2Environment,
    /// 先于父窗口销毁的子窗口 RAII 守卫。
    child_hwnd: OwnedHwnd,
    /// 晚于子窗口销毁的父窗口 RAII 守卫。
    parent_hwnd: OwnedHwnd,
    /// 隐私模式下创建的临时隔离目录 RAII 守卫（在 Controller 与 Environment 释放后自动清理）。
    _ephemeral_private_dir: Option<EphemeralDirGuard>,
    capture_mailbox: Arc<Mutex<CaptureMailbox>>,
    frame_generation: Arc<AtomicU64>,
    callback_state: Rc<RefCell<CallbackState>>,
}

impl WebView2Host {
    /// 创建 Windows `WebView2Host` 实例。
    ///
    /// # Errors
    /// 当缺少 WebView2 Runtime、视口非法、COM/WinRT 初始化失败或初始导航失败时返回 [`WebViewError`]。
    pub fn new(config: WebView2HostConfig) -> WebViewResult<Self> {
        if !config.options.viewport.is_valid() {
            return Err(WebViewError::InvalidViewport {
                width: config.options.viewport.width,
                height: config.options.viewport.height,
            });
        }

        ensure_sta_initialized();

        let (environment, ephemeral_private_dir) = acquire_shared_environment(
            config.options.profile_dir.as_deref(),
            config.options.is_private,
            config.operation_timeout,
        )?;
        let ephemeral_private_dir = ephemeral_private_dir.map(EphemeralDirGuard);

        let (parent_hwnd, child_hwnd) = ensure_host_windows(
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

        let callback_state = Rc::new(RefCell::new(CallbackState {
            events: Vec::new(),
            current_url: None,
            current_title: None,
            lifecycle_state: WebViewLifecycleState::Active,
            breaker: ProcessFailureBreaker::new(config.process_failure_threshold),
            navigation_completed_count: 0,
            circuit_break_requested: false,
            auto_reload_requested: false,
            auto_rebuild_requested: false,
        }));

        let initial_hwnd = match config.options.initial_mode {
            WebViewRenderMode::EmbeddedTexture => parent_hwnd.raw(),
            WebViewRenderMode::ChildWindow => child_hwnd.raw(),
        };
        let active = create_composition_controller(
            &environment,
            initial_hwnd,
            config.options.is_private,
            config.operation_timeout,
            Rc::clone(&callback_state),
        )?;

        let mut host = Self {
            capabilities,
            render_mode: config.options.initial_mode,
            viewport: config.options.viewport,
            child_safe_rect: config.child_safe_rect,
            is_private: config.options.is_private,
            visible: true,
            muted: config.options.default_muted,
            current_url: None,
            operation_timeout: config.operation_timeout,
            vulkan_device_luid: config.vulkan_device_luid,
            vulkan_supports_external_memory_win32: config.vulkan_supports_external_memory_win32,
            vulkan_supports_win32_sync: config.vulkan_supports_win32_sync,
            active: Some(active),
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
            child_hwnd,
            parent_hwnd,
            _ephemeral_private_dir: ephemeral_private_dir,
            capture_mailbox: Arc::new(Mutex::new(CaptureMailbox::default())),
            frame_generation: Arc::new(AtomicU64::new(0)),
            callback_state,
        };

        host.bind_visual_for_mode(config.options.initial_mode)
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("bind_visual_for_mode failed: {err}"),
            })?;
        host.apply_muted_to_webview(config.options.default_muted);
        if config.options.initial_mode == WebViewRenderMode::EmbeddedTexture && wgc_supported {
            host.start_wgc_if_needed()?;
        }
        if let Some(url) = config.options.initial_url {
            host.navigate(&url)?;
        }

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

    /// 直接加载本地 HTML 字符串（适合离线测试或内置页渲染，无需公网连接）。
    ///
    /// # Errors
    /// 当宿主不可用或 `NavigateToString` 调用失败时返回错误。
    pub fn navigate_to_html(&mut self, html: &str) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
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

    /// 在当前页面同步执行 JavaScript 并返回 JSON 编码结果字符串。
    ///
    /// # Errors
    /// 当宿主不可用、脚本调用失败或超时时返回错误。
    pub fn execute_script(&mut self, script: &str) -> WebViewResult<String> {
        self.sync_callback_state();
        self.ensure_operational()?;
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;
        execute_script_sync(&active.webview, script, self.operation_timeout)
    }

    /// 泵送 Win32 消息循环并同步最新回调状态（供无头测试与主动轮询使用）。
    pub fn pump_messages(&mut self, duration: Duration) {
        pump_messages_for(duration);
        self.sync_callback_state();
    }

    /// 等待下一次 `NavigationCompleted` 事件完成或超时。
    pub fn wait_for_navigation_completed(&mut self, timeout: Duration) -> bool {
        let initial_count = self.callback_state.borrow().navigation_completed_count;
        let ok = pump_messages_until(timeout, || {
            self.callback_state.borrow().navigation_completed_count > initial_count
        });
        self.sync_callback_state();
        ok
    }

    /// 模拟注入一次 `ProcessFailed` 裁决（供无头自动化验证 3 次熔断终态）。
    pub fn handle_process_failure(&mut self, kind: ProcessFailureKind) -> WebViewLifecycleState {
        let decision = {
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
            decision
        };

        self.sync_callback_state();
        match decision {
            ProcessFailureDecision::Recover { .. } => self.callback_state.borrow().lifecycle_state,
            ProcessFailureDecision::TripCircuitBreaker { .. } => {
                WebViewLifecycleState::CircuitBroken
            }
        }
    }

    /// 同步处理来自异步 COM 回调的当前 URL、熔断停帧、自动重建与自动重载请求。
    fn sync_callback_state(&mut self) {
        let (should_break, should_rebuild, should_reload, latest_url) = {
            let mut state = self.callback_state.borrow_mut();
            let sb = state.circuit_break_requested;
            let srb = state.auto_rebuild_requested;
            let sr = state.auto_reload_requested;
            state.circuit_break_requested = false;
            state.auto_rebuild_requested = false;
            state.auto_reload_requested = false;
            (sb, srb, sr, state.current_url.clone())
        };
        if latest_url.is_some() {
            self.current_url = latest_url;
        }
        if should_break {
            self.stop_wgc();
            if let Ok(mut mb) = self.capture_mailbox.lock() {
                mb.latest_rgba_frame = None;
                mb.latest_shared_lease = None;
            }
            // SAFETY: child_hwnd 在宿主存活期间有效。
            unsafe {
                let _ = ShowWindow(self.child_hwnd.raw(), SW_HIDE);
            }
        } else if should_rebuild {
            let _ = self.rebuild_controller_with_snapshot(self.render_mode);
        } else if should_reload && let Some(ref active) = self.active {
            // SAFETY: active.webview 为当前 STA 线程持有的有效 COM 接口。
            unsafe {
                let _ = active.webview.Reload();
            }
        }
    }

    fn ensure_operational(&self) -> WebViewResult<()> {
        let state = self.callback_state.borrow();
        match state.lifecycle_state {
            WebViewLifecycleState::Active | WebViewLifecycleState::Suspended => Ok(()),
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
                    active.controller.SetParentWindow(self.parent_hwnd.raw())?;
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
                        let _ = ShowWindow(self.child_hwnd.raw(), SW_SHOW);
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
            || !self.capabilities.supports_embedded_texture
            || !self.visible
            || self.render_mode != WebViewRenderMode::EmbeddedTexture
            || self.callback_state.borrow().lifecycle_state != WebViewLifecycleState::Active
        {
            return Ok(());
        }
        let session = WgcCaptureSession::start(
            &self.root_visual,
            &self.d3d,
            self.viewport.width,
            self.viewport.height,
            self.vulkan_device_luid,
            self.vulkan_supports_external_memory_win32,
            self.vulkan_supports_win32_sync,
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

    /// 采集轻量页面快照并在严重 COM / 设备丢失异常后重建 `CompositionController`。
    fn rebuild_controller_with_snapshot(
        &mut self,
        target_mode: WebViewRenderMode,
    ) -> WebViewResult<()> {
        let snapshot = self.active.as_ref().and_then(|active| {
            execute_script_sync(
                &active.webview,
                CAPTURE_RECOVERY_SNAPSHOT_JS,
                Duration::from_secs(2),
            )
            .ok()
            .and_then(|raw| PageRecoverySnapshot::parse_execute_script_result(&raw))
        });

        self.stop_wgc();
        if let Some(old) = self.active.take() {
            old.unregister_events_and_close();
        }

        let target_hwnd = match target_mode {
            WebViewRenderMode::EmbeddedTexture => self.parent_hwnd.raw(),
            WebViewRenderMode::ChildWindow => self.child_hwnd.raw(),
        };
        let rebuilt = create_composition_controller(
            &self.environment,
            target_hwnd,
            self.is_private,
            self.operation_timeout,
            Rc::clone(&self.callback_state),
        )?;
        self.active = Some(rebuilt);
        self.render_mode = target_mode;
        self.bind_visual_for_mode(target_mode)
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("failed to bind visual after controller rebuild: {err}"),
            })?;
        self.apply_muted_to_webview(self.muted);
        if target_mode == WebViewRenderMode::EmbeddedTexture {
            self.start_wgc_if_needed()?;
        }

        if let Some(snap) = snapshot {
            if self.navigate(&snap.url).is_ok() {
                let _ = self.wait_for_navigation_completed(Duration::from_secs(5));
                let restore_js = snap.build_restore_script();
                if let Some(ref active) = self.active {
                    let _ =
                        execute_script_sync(&active.webview, &restore_js, Duration::from_secs(2));
                }
            }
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

    fn reload(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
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

    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.render_mode == mode {
            return Ok(());
        }
        if !self.capabilities.supports_mode(mode) {
            return Err(WebViewError::UnsupportedCapability {
                capability: match mode {
                    WebViewRenderMode::EmbeddedTexture => "embedded_texture",
                    WebViewRenderMode::ChildWindow => "child_window",
                },
            });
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
                if mode == WebViewRenderMode::EmbeddedTexture {
                    if let Err(wgc_err) = self.start_wgc_if_needed() {
                        // 重启 WGC 失败则尝试安全回滚回原模式。
                        let _ = self.bind_visual_for_mode(previous);
                        self.render_mode = previous;
                        let reason = wgc_err.to_string();
                        self.callback_state.borrow_mut().events.push(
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
                }
                self.callback_state
                    .borrow_mut()
                    .events
                    .push(WebViewEvent::RenderModeChanged {
                        from: previous,
                        to: mode,
                        preserved_state: true,
                    });
                Ok(())
            }
            Err(com_err) => {
                let hr = com_err.code().0;
                let reason = format!("hot-switch COM error: {com_err}");

                // 优先尝试安全回滚原模式；若遇设备丢失或回滚失败，再走轻量快照 + 重建 Controller。
                let rollback_ok = !is_device_removed_hresult(hr)
                    && self.bind_visual_for_mode(previous).is_ok()
                    && (previous != WebViewRenderMode::EmbeddedTexture
                        || self.start_wgc_if_needed().is_ok());

                if rollback_ok {
                    self.render_mode = previous;
                    self.callback_state.borrow_mut().events.push(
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

                // 严重 COM 异常或 DXGI_ERROR_DEVICE_REMOVED：触发轻量快照重建。
                self.rebuild_controller_with_snapshot(mode)?;
                self.callback_state
                    .borrow_mut()
                    .events
                    .push(WebViewEvent::RenderModeChanged {
                        from: previous,
                        to: mode,
                        preserved_state: false,
                    });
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
        self.viewport = viewport;
        let visual_size = windows_numerics::Vector2 {
            X: viewport.width as f32,
            Y: viewport.height as f32,
        };
        let _ = self.root_visual.SetSize(visual_size);
        let _ = self.webview_visual.SetSize(visual_size);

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
        if self.render_mode == WebViewRenderMode::EmbeddedTexture && self.wgc_session.is_some() {
            self.stop_wgc();
            self.start_wgc_if_needed()?;
        }
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        self.visible = visible;
        if let Some(ref active) = self.active {
            unsafe {
                let _ = active.controller.SetIsVisible(visible);
            }
        }
        if self.render_mode == WebViewRenderMode::ChildWindow {
            // SAFETY: child_hwnd 在宿主存活期间有效。
            unsafe {
                let _ = ShowWindow(
                    self.child_hwnd.raw(),
                    if visible { SW_SHOW } else { SW_HIDE },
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
        if self.lifecycle_state() == WebViewLifecycleState::Suspended {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward mouse input while webview is suspended"),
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

    fn set_muted(&mut self, muted: bool) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
        self.apply_muted_to_webview(muted);
        if self.muted != muted {
            self.muted = muted;
            self.callback_state
                .borrow_mut()
                .events
                .push(WebViewEvent::AudioMuteChanged { muted });
        }
        Ok(())
    }

    fn is_muted(&self) -> bool {
        self.muted
    }

    fn try_suspend(&mut self) -> WebViewResult<bool> {
        self.sync_callback_state();
        self.ensure_operational()?;
        if self.lifecycle_state() == WebViewLifecycleState::Suspended {
            return Ok(true);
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

        let done: Rc<RefCell<Option<Result<bool, String>>>> = Rc::new(RefCell::new(None));
        let done_clone = Rc::clone(&done);
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, is_successful| {
            let outcome = match hr {
                Ok(()) => Ok(is_successful),
                Err(err) => Err(format!("TrySuspend hr error: {err}")),
            };
            *done_clone.borrow_mut() = Some(outcome);
            Ok(())
        }));

        let suspend_outcome: WebViewResult<bool> = (|| {
            // SAFETY: wv3 与 handler 均在当前 STA 线程有效存活。
            unsafe {
                wv3.TrySuspend(&handler)
                    .map_err(|err| WebViewError::SuspendFailed {
                        reason: format!("TrySuspend call failed: {err}"),
                    })?;
            }
            if !pump_messages_until(self.operation_timeout, || done.borrow().is_some()) {
                return Err(WebViewError::SuspendFailed {
                    reason: String::from("TrySuspend timed out"),
                });
            }
            done.borrow_mut()
                .take()
                .ok_or_else(|| WebViewError::SuspendFailed {
                    reason: String::from("TrySuspend callback missing"),
                })?
                .map_err(|reason| WebViewError::SuspendFailed { reason })
        })();

        match suspend_outcome {
            Ok(true) => {
                let mut state = self.callback_state.borrow_mut();
                state.lifecycle_state = WebViewLifecycleState::Suspended;
                state
                    .events
                    .push(WebViewEvent::SuspendStateChanged { suspended: true });
                if let Ok(mut mb) = self.capture_mailbox.lock() {
                    mb.latest_rgba_frame = None;
                    mb.latest_shared_lease = None;
                }
                Ok(true)
            }
            Ok(false) => {
                // 挂起被页面拒绝：恢复可见性与抓帧。
                // SAFETY: controller 为当前 STA 线程持有的有效 COM 接口。
                unsafe {
                    let _ = controller.SetIsVisible(self.visible);
                }
                let _ = self.start_wgc_if_needed();
                Ok(false)
            }
            Err(err) => {
                // 调用失败、超时或回调异常时同样恢复原可见性与 WGC 抓帧，避免卡死在黑屏不可见态。
                // SAFETY: controller 为当前 STA 线程持有的有效 COM 接口。
                unsafe {
                    let _ = controller.SetIsVisible(self.visible);
                }
                let _ = self.start_wgc_if_needed();
                Err(err)
            }
        }
    }

    fn resume(&mut self) -> WebViewResult<()> {
        self.sync_callback_state();
        self.ensure_operational()?;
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
        {
            let mut state = self.callback_state.borrow_mut();
            state.lifecycle_state = WebViewLifecycleState::Active;
            state
                .events
                .push(WebViewEvent::SuspendStateChanged { suspended: false });
        }
        self.start_wgc_if_needed()?;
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

    fn capture_preview_png(&mut self) -> WebViewResult<WebViewPreviewPng> {
        self.sync_callback_state();
        self.ensure_operational()?;
        let active = self.active.as_ref().ok_or(WebViewError::HostClosed)?;

        let stream = unsafe {
            CreateStreamOnHGlobal(Default::default(), true).map_err(|err| {
                WebViewError::CapturePreviewFailed {
                    reason: format!("CreateStreamOnHGlobal failed: {err}"),
                }
            })?
        };

        let done: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
        let done_clone = Rc::clone(&done);
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
            *done_clone.borrow_mut() =
                Some(hr.map_err(|err| format!("CapturePreview hr error: {err}")));
            Ok(())
        }));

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

        if !pump_messages_until(self.operation_timeout, || done.borrow().is_some()) {
            return Err(WebViewError::CapturePreviewFailed {
                reason: String::from("CapturePreview timed out"),
            });
        }

        done.borrow_mut()
            .take()
            .ok_or_else(|| WebViewError::CapturePreviewFailed {
                reason: String::from("CapturePreview callback missing"),
            })?
            .map_err(|reason| WebViewError::CapturePreviewFailed { reason })?;

        // SAFETY: stream 为 CreateStreamOnHGlobal 创建的有效内存流；循环读取严格限定在 buffer 剩余切片内。
        let bytes = unsafe {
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
            buffer
        };

        Ok(WebViewPreviewPng {
            width: self.viewport.width,
            height: self.viewport.height,
            bytes,
        })
    }

    fn drain_events(&mut self) -> Vec<WebViewEvent> {
        self.sync_callback_state();
        std::mem::take(&mut self.callback_state.borrow_mut().events)
    }

    fn close(&mut self) {
        self.stop_wgc();
        if let Some(active) = self.active.take() {
            active.unregister_events_and_close();
        }
        // SAFETY: child_hwnd 在宿主存活期间有效。
        unsafe {
            let _ = ShowWindow(self.child_hwnd.raw(), SW_HIDE);
        }
        self.visible = false;
        self.callback_state.borrow_mut().lifecycle_state = WebViewLifecycleState::Closed;
    }
}

impl Drop for WebView2Host {
    fn drop(&mut self) {
        // 先停 WGC 并关闭 Controller，再由字段 RAII 守卫按声明顺序释放 child_hwnd、parent_hwnd 与临时目录。
        self.close();
    }
}

unsafe extern "system" fn internal_host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// 准备或创建供 WebView2 绑定的父窗口与子窗口句柄。
fn ensure_host_windows(
    parent_hwnd: Option<isize>,
    child_hwnd: Option<isize>,
    viewport: WebViewViewport,
) -> WebViewResult<(OwnedHwnd, OwnedHwnd)> {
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

    let parent = if let Some(raw) = parent_hwnd {
        OwnedHwnd::borrowed(HWND(raw as *mut std::ffi::c_void))
    } else {
        let title = HSTRING::from("Unbound WebView2 Host");
        // SAFETY: class_name 与 title 在 CreateWindowExW 调用期间有效，返回句柄立即交由 OwnedHwnd 托管。
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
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
        // SAFETY: parent.raw() 有效存活；若此处失败返回，parent 守卫自动销毁刚创建的父窗口。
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

    Ok((parent, child))
}

/// 创建 `ICoreWebView2CompositionController`（隐私模式强制启用 `InPrivate`）并订阅核心事件。
fn create_composition_controller(
    environment: &ICoreWebView2Environment,
    hwnd: HWND,
    is_private: bool,
    timeout: Duration,
    callback_state: Rc<RefCell<CallbackState>>,
) -> WebViewResult<ActiveController> {
    let comp_cell: Rc<RefCell<Option<Result<ICoreWebView2CompositionController, String>>>> =
        Rc::new(RefCell::new(None));
    let comp_cell_clone = Rc::clone(&comp_cell);
    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
        move |hr, ctrl| {
            let outcome = match (hr, ctrl) {
                (Ok(()), Some(controller)) => Ok(controller),
                (Err(err), _) => Err(format!("CreateCompositionController hr error: {err}")),
                _ => Err(String::from("CreateCompositionController returned None")),
            };
            *comp_cell_clone.borrow_mut() = Some(outcome);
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

    if !pump_messages_until(timeout, || comp_cell.borrow().is_some()) {
        return Err(WebViewError::BackendFailure {
            reason: String::from("CreateCoreWebView2CompositionController timed out"),
        });
    }

    let composition_controller = comp_cell
        .borrow_mut()
        .take()
        .ok_or_else(|| WebViewError::BackendFailure {
            reason: String::from("CreateCompositionController callback missing"),
        })?
        .map_err(|reason| WebViewError::BackendFailure { reason })?;

    let controller: ICoreWebView2Controller =
        composition_controller
            .cast()
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("cast ICoreWebView2Controller failed: {err}"),
            })?;
    let webview: ICoreWebView2 = unsafe {
        controller
            .CoreWebView2()
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("CoreWebView2() failed: {err}"),
            })?
    };

    let event_tokens = subscribe_webview_events(&webview, callback_state);

    Ok(ActiveController {
        composition_controller,
        controller,
        webview,
        event_tokens,
    })
}

/// 订阅导航开始/完成、标题变化与 `ProcessFailed` 熔断回调。
fn subscribe_webview_events(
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
                    let mut state = nav_start_state.borrow_mut();
                    state.current_url = Some(url.clone());
                    state.events.push(WebViewEvent::NavigationStarted { url });
                }
            }
            Ok(())
        }));

    // NavigationCompleted
    let nav_done_state = Rc::clone(&callback_state);
    let nav_done_handler =
        NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let mut is_success_bool = BOOL(0);
            if let Some(args) = args {
                let _ = unsafe { args.IsSuccess(&mut is_success_bool) };
            }
            let is_success = is_success_bool.as_bool();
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

            let mut state = nav_done_state.borrow_mut();
            state.navigation_completed_count = state.navigation_completed_count.saturating_add(1);
            state.current_url = Some(url.clone());
            if is_success {
                state.breaker.record_healthy_activity();
            }
            state.events.push(WebViewEvent::NavigationCompleted {
                url,
                is_success,
                http_status: None,
            });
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
                let mut state = title_state.borrow_mut();
                state.current_title = Some(title.clone());
                state.events.push(WebViewEvent::TitleChanged { title });
            }
        }
        Ok(())
    }));

    // ProcessFailed
    let fail_state = callback_state;
    let fail_handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
        let mut raw_kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            let _ = unsafe { args.ProcessFailedKind(&mut raw_kind) };
        }
        let kind = map_process_failed_kind(raw_kind);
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
                state.events.push(WebViewEvent::ProcessFailed {
                    kind,
                    consecutive_failures,
                    recovered: true,
                });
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
        Ok(())
    }));

    let mut tokens = WebViewEventTokens::default();
    // SAFETY: 四个事件处理器均为有效 COM 对象，成功注册的令牌保存在 ActiveController 中供销毁前注销。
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
        if webview.add_ProcessFailed(&fail_handler, &mut token).is_ok() {
            tokens.process_failed = Some(token);
        }
    }
    tokens
}

fn execute_script_sync(
    webview: &ICoreWebView2,
    script: &str,
    timeout: Duration,
) -> WebViewResult<String> {
    let done: Rc<RefCell<Option<Result<String, String>>>> = Rc::new(RefCell::new(None));
    let done_clone = Rc::clone(&done);
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, res| {
        let outcome = match hr {
            Ok(()) => Ok(res),
            Err(err) => Err(format!("ExecuteScript hr error: {err}")),
        };
        *done_clone.borrow_mut() = Some(outcome);
        Ok(())
    }));

    let script_wide = HSTRING::from(script);
    unsafe {
        webview
            .ExecuteScript(PCWSTR(script_wide.as_ptr()), &handler)
            .map_err(|err| WebViewError::BackendFailure {
                reason: format!("ExecuteScript call failed: {err}"),
            })?;
    }
    if !pump_messages_until(timeout, || done.borrow().is_some()) {
        return Err(WebViewError::BackendFailure {
            reason: String::from("ExecuteScript timed out"),
        });
    }
    done.borrow_mut()
        .take()
        .ok_or_else(|| WebViewError::BackendFailure {
            reason: String::from("ExecuteScript callback missing"),
        })?
        .map_err(|reason| WebViewError::BackendFailure { reason })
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
