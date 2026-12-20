//! 全平台零外部依赖的离线测试桩 [`MockWebViewHost`]。
//!
//! 专为无公网、无真实 WebView2 Runtime 的无头单元测试与回归门禁设计，
//! 支持异步建连（`Creating -> Active`）与命令排队冲刷、`on_wake` 唤醒回调、
//! 脚本化注入导航结果（含真实 `http_status` / `web_error_status`）、虚拟主机目录映射、
//! 鼠标与键盘输入转发、历史导航控制、双模式热切成功或失败回滚、非阻塞截屏与休眠、
//! 进程崩溃熔断以及确定性 RGBA8 纹理帧与合法 PNG 截屏字节流。

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::capture_policy::CaptureReadbackPolicy;
use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
use crate::host::WebViewHost;
use crate::png_encode::encode_rgba8_to_png;
use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewHostResourceAccessKind, WebViewKeyEvent, WebViewLifecycleState, WebViewMouseEvent,
    WebViewRenderMode, WebViewViewport, WebViewWakeCallback,
};

/// 脚本化注入的单次导航结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptedNavigationOutcome {
    /// 导航是否成功。
    pub is_success: bool,
    /// 可选 HTTP 状态码。
    pub http_status: Option<u16>,
    /// 可选底层 Web 错误状态码（成功时为 `None`）。
    pub web_error_status: Option<u32>,
    /// 可选页面标题；为 `None` 时自动生成确定性标题。
    pub title: Option<String>,
}

impl ScriptedNavigationOutcome {
    /// 构造成功的脚本化导航结果。
    #[must_use]
    pub fn success(http_status: u16, title: impl Into<String>) -> Self {
        Self {
            is_success: true,
            http_status: Some(http_status),
            web_error_status: None,
            title: Some(title.into()),
        }
    }

    /// 构造失败的脚本化导航结果。
    #[must_use]
    pub const fn failure(http_status: Option<u16>) -> Self {
        Self {
            is_success: false,
            http_status,
            web_error_status: None,
            title: None,
        }
    }

    /// 构造附带底层 `web_error_status` 的失败脚本化导航结果。
    #[must_use]
    pub const fn failure_with_error(
        http_status: Option<u16>,
        web_error_status: Option<u32>,
    ) -> Self {
        Self {
            is_success: false,
            http_status,
            web_error_status,
            title: None,
        }
    }
}

/// 宿主处于 `Creating` 态期间入队暂存的待冲刷命令。
#[derive(Debug, Clone)]
enum PendingMockCommand {
    Navigate(String),
    NavigateToHtml(String),
    Reload,
    GoBack,
    GoForward,
    Stop,
    SetRenderMode(WebViewRenderMode),
    Resize(WebViewViewport),
    SetVisible(bool),
    SetMuted(bool),
    SetVirtualHostMapping {
        host_name: String,
        folder_path: PathBuf,
        access_kind: WebViewHostResourceAccessKind,
    },
    ClearVirtualHostMapping(String),
    TrySuspend,
    Resume,
    CapturePreviewPng,
}

/// 全平台零依赖离线测试桩。
pub struct MockWebViewHost {
    capabilities: WebViewCapabilities,
    render_mode: WebViewRenderMode,
    lifecycle_state: WebViewLifecycleState,
    viewport: WebViewViewport,
    capture_readback_policy: CaptureReadbackPolicy,
    on_wake: Option<WebViewWakeCallback>,
    is_private: bool,
    profile_dir: Option<PathBuf>,
    visible: bool,
    muted: bool,
    current_url: Option<String>,
    current_title: Option<String>,
    last_loaded_html: Option<String>,
    /// 导航历史栈（用于验证 `go_back` / `go_forward`）。
    history: Vec<String>,
    /// 当前在 `history` 中的游标索引。
    history_index: Option<usize>,
    /// `stop()` 调用计数。
    stop_count: u64,
    /// 实际生效的 `resize()` 应用次数（用于验证相同视口幂等短路）。
    resize_apply_count: u64,
    /// 已注册的虚拟主机目录映射表。
    virtual_hosts: BTreeMap<String, (PathBuf, WebViewHostResourceAccessKind)>,
    /// `Creating` 态期间暂存的待冲刷命令队列。
    pending_commands: VecDeque<PendingMockCommand>,
    /// 模拟页面 DOM / 播放进度状态标识；零重载热切时保持不变，导航或重载时刷新。
    dom_state_token: u64,
    frame_generation: u64,
    pending_frame: Option<WebViewFrame>,
    breaker: ProcessFailureBreaker,
    events: Vec<WebViewEvent>,
    recorded_mouse_inputs: Vec<WebViewMouseEvent>,
    recorded_key_inputs: Vec<WebViewKeyEvent>,
    scripted_navigations: VecDeque<ScriptedNavigationOutcome>,
    scripted_mode_switch_failures: VecDeque<String>,
    scripted_suspend_outcomes: VecDeque<Result<bool, String>>,
    scripted_capture_failures: VecDeque<String>,
}

impl fmt::Debug for MockWebViewHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockWebViewHost")
            .field("capabilities", &self.capabilities)
            .field("render_mode", &self.render_mode)
            .field("lifecycle_state", &self.lifecycle_state)
            .field("viewport", &self.viewport)
            .field("capture_readback_policy", &self.capture_readback_policy)
            .field("is_private", &self.is_private)
            .field("visible", &self.visible)
            .field("muted", &self.muted)
            .field("current_url", &self.current_url)
            .field("pending_commands_len", &self.pending_commands.len())
            .finish()
    }
}

impl MockWebViewHost {
    /// 使用完整默认能力集创建已就绪（`Active`）的 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当初始视口非法或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn new(options: WebViewCreateOptions) -> WebViewResult<Self> {
        Self::with_capabilities(options, WebViewCapabilities::full())
    }

    /// 使用完整默认能力集创建处于异步初始化中（`Creating`）的 `MockWebViewHost`。
    ///
    /// 适用于测试 `Creating` 态期间命令入队与 [`Self::complete_creation`] 后的幂等冲刷。
    ///
    /// # Errors
    /// 当初始视口非法或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn new_creating(options: WebViewCreateOptions) -> WebViewResult<Self> {
        Self::with_capabilities_creating(options, WebViewCapabilities::full())
    }

    /// 使用自定义能力声明创建已就绪（`Active`）的 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当视口非法、能力不支持初始模式或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn with_capabilities(
        options: WebViewCreateOptions,
        capabilities: WebViewCapabilities,
    ) -> WebViewResult<Self> {
        Self::with_capabilities_and_threshold(
            options,
            capabilities,
            DEFAULT_PROCESS_FAILURE_THRESHOLD,
        )
    }

    /// 使用自定义能力声明创建处于 `Creating` 态的 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当视口非法、能力不支持初始模式或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn with_capabilities_creating(
        options: WebViewCreateOptions,
        capabilities: WebViewCapabilities,
    ) -> WebViewResult<Self> {
        Self::build_internal(
            options,
            capabilities,
            DEFAULT_PROCESS_FAILURE_THRESHOLD,
            true,
        )
    }

    /// 使用自定义能力声明与崩溃熔断阈值创建已就绪（`Active`）的 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当视口非法、能力不支持初始模式或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn with_capabilities_and_threshold(
        options: WebViewCreateOptions,
        capabilities: WebViewCapabilities,
        failure_threshold: u32,
    ) -> WebViewResult<Self> {
        Self::build_internal(options, capabilities, failure_threshold, false)
    }

    fn build_internal(
        options: WebViewCreateOptions,
        capabilities: WebViewCapabilities,
        failure_threshold: u32,
        start_creating: bool,
    ) -> WebViewResult<Self> {
        if !options.viewport.is_valid() {
            return Err(WebViewError::InvalidViewport {
                width: options.viewport.width,
                height: options.viewport.height,
            });
        }
        if !capabilities.supports_mode(options.initial_mode) {
            return Err(WebViewError::UnsupportedCapability {
                capability: mode_capability_name(options.initial_mode),
            });
        }
        if let Some(ref initial_url) = options.initial_url {
            validate_url(initial_url)?;
        }

        // 隐私模式强制隔离，不绑定常规 Profile 目录。
        let effective_profile_dir = if options.is_private {
            None
        } else {
            options.profile_dir
        };

        let mut host = Self {
            capabilities,
            render_mode: options.initial_mode,
            lifecycle_state: if start_creating {
                WebViewLifecycleState::Creating
            } else {
                WebViewLifecycleState::Active
            },
            viewport: options.viewport,
            capture_readback_policy: options.capture_readback_policy,
            on_wake: options.on_wake,
            is_private: options.is_private,
            profile_dir: effective_profile_dir,
            visible: true,
            muted: options.default_muted,
            current_url: None,
            current_title: None,
            last_loaded_html: None,
            history: Vec::new(),
            history_index: None,
            stop_count: 0,
            resize_apply_count: 0,
            virtual_hosts: BTreeMap::new(),
            pending_commands: VecDeque::new(),
            dom_state_token: 0,
            frame_generation: 0,
            pending_frame: None,
            breaker: ProcessFailureBreaker::new(failure_threshold),
            events: Vec::new(),
            recorded_mouse_inputs: Vec::new(),
            recorded_key_inputs: Vec::new(),
            scripted_navigations: VecDeque::new(),
            scripted_mode_switch_failures: VecDeque::new(),
            scripted_suspend_outcomes: VecDeque::new(),
            scripted_capture_failures: VecDeque::new(),
        };

        if let Some(initial_url) = options.initial_url {
            if start_creating {
                host.pending_commands
                    .push_back(PendingMockCommand::Navigate(initial_url));
            } else {
                host.navigate(&initial_url)?;
            }
        } else if !start_creating {
            host.refresh_frame_if_capturing();
        }

        Ok(host)
    }

    /// 将处于 `Creating` 态的测试桩推进至 `Active`，发射 `HostReady` 并按序冲刷暂存命令。
    pub fn complete_creation(&mut self) {
        if self.lifecycle_state != WebViewLifecycleState::Creating {
            return;
        }
        self.lifecycle_state = WebViewLifecycleState::Active;
        self.push_event(WebViewEvent::HostReady);
        let queued = std::mem::take(&mut self.pending_commands);
        for cmd in queued {
            if matches!(
                self.lifecycle_state,
                WebViewLifecycleState::Closed | WebViewLifecycleState::CircuitBroken
            ) {
                break;
            }
            let _ = match cmd {
                PendingMockCommand::Navigate(url) => self.navigate(&url),
                PendingMockCommand::NavigateToHtml(html) => self.navigate_to_html(&html),
                PendingMockCommand::Reload => self.reload(),
                PendingMockCommand::GoBack => self.go_back(),
                PendingMockCommand::GoForward => self.go_forward(),
                PendingMockCommand::Stop => self.stop(),
                PendingMockCommand::SetRenderMode(mode) => self.set_render_mode(mode),
                PendingMockCommand::Resize(viewport) => self.resize(viewport),
                PendingMockCommand::SetVisible(visible) => self.set_visible(visible),
                PendingMockCommand::SetMuted(muted) => self.set_muted(muted),
                PendingMockCommand::SetVirtualHostMapping {
                    host_name,
                    folder_path,
                    access_kind,
                } => self.set_virtual_host_mapping(&host_name, &folder_path, access_kind),
                PendingMockCommand::ClearVirtualHostMapping(host_name) => {
                    self.clear_virtual_host_mapping(&host_name)
                }
                PendingMockCommand::TrySuspend => self.try_suspend(),
                PendingMockCommand::Resume => self.resume(),
                PendingMockCommand::CapturePreviewPng => self.capture_preview_png(),
            };
        }
        if self.pending_frame.is_none() {
            self.refresh_frame_if_capturing();
        }
    }

    /// 模拟异步初始化失败：将 `Creating` 态测试桩切至 `Closed` 并派发 `HostCreationFailed`。
    pub fn fail_creation(&mut self, reason: impl Into<String>) {
        if self.lifecycle_state != WebViewLifecycleState::Creating {
            return;
        }
        self.pending_commands.clear();
        self.lifecycle_state = WebViewLifecycleState::Closed;
        self.visible = false;
        self.pending_frame = None;
        self.push_event(WebViewEvent::HostCreationFailed {
            reason: reason.into(),
        });
    }

    /// 入队一次脚本化导航结果，供下一次 `navigate` 或 `reload` 消费。
    pub fn enqueue_navigation_outcome(&mut self, outcome: ScriptedNavigationOutcome) {
        self.scripted_navigations.push_back(outcome);
    }

    /// 入队一次脚本化模式热切失败原因，用于验证热切失败时的安全回滚语义。
    pub fn enqueue_mode_switch_failure(&mut self, reason: impl Into<String>) {
        self.scripted_mode_switch_failures.push_back(reason.into());
    }

    /// 入队一次脚本化 `TrySuspend` 结果（`Ok(false)` 表示页面阻止挂起，`Err` 表示底层调用失败）。
    pub fn enqueue_suspend_outcome(&mut self, outcome: Result<bool, String>) {
        self.scripted_suspend_outcomes.push_back(outcome);
    }

    /// 入队一次脚本化截屏失败原因。
    pub fn enqueue_capture_failure(&mut self, reason: impl Into<String>) {
        self.scripted_capture_failures.push_back(reason.into());
    }

    /// 模拟页面触发新窗口请求（已被宿主拦截），向事件队列派发 `NewWindowRequested`。
    pub fn inject_new_window_request(&mut self, url: impl Into<String>) {
        if self.lifecycle_state == WebViewLifecycleState::Closed {
            return;
        }
        self.push_event(WebViewEvent::NewWindowRequested { url: url.into() });
    }

    /// 模拟离屏捕获降级或 WGC 不可用上报，派发 `CaptureDegraded`。
    pub fn inject_capture_degraded(&mut self, reason: impl Into<String>) {
        if self.lifecycle_state == WebViewLifecycleState::Closed {
            return;
        }
        self.push_event(WebViewEvent::CaptureDegraded {
            reason: reason.into(),
        });
    }

    /// 脚本化注入一次 `ProcessFailed` 进程崩溃事件。
    ///
    /// 返回本次处理后的最新生命周期状态；当连续崩溃次数达到阈值（默认 3 次）时进入 `CircuitBroken`。
    pub fn inject_process_failure(&mut self, kind: ProcessFailureKind) -> WebViewLifecycleState {
        if self.lifecycle_state == WebViewLifecycleState::Closed {
            return WebViewLifecycleState::Closed;
        }

        match self.breaker.record_failure(kind) {
            ProcessFailureDecision::Recover {
                consecutive_failures,
            } => {
                self.push_event(WebViewEvent::ProcessFailed {
                    kind,
                    consecutive_failures,
                    recovered: true,
                });
                // 自动恢复后重建页面状态并重新生成当前帧。
                self.dom_state_token = self.dom_state_token.saturating_add(1);
                self.refresh_frame_if_capturing();
            }
            ProcessFailureDecision::TripCircuitBreaker {
                consecutive_failures,
            } => {
                self.lifecycle_state = WebViewLifecycleState::CircuitBroken;
                self.pending_frame = None;
                self.pending_commands.clear();
                self.push_event(WebViewEvent::ProcessFailed {
                    kind,
                    consecutive_failures,
                    recovered: false,
                });
                self.push_event(WebViewEvent::CircuitBreakerTripped {
                    kind,
                    consecutive_failures,
                });
            }
        }
        self.lifecycle_state
    }

    /// 返回当前模拟 DOM / 媒体状态令牌；零重载热切时该值必须保持不变。
    #[must_use]
    pub const fn dom_state_token(&self) -> u64 {
        self.dom_state_token
    }

    /// 返回当前页面标题。
    #[must_use]
    pub fn current_title(&self) -> Option<&str> {
        self.current_title.as_deref()
    }

    /// 返回最近一次通过 `navigate_to_html` 加载的内存 HTML 内容。
    #[must_use]
    pub fn last_loaded_html(&self) -> Option<&str> {
        self.last_loaded_html.as_deref()
    }

    /// 返回当前有效视口规格。
    #[must_use]
    pub const fn viewport(&self) -> WebViewViewport {
        self.viewport
    }

    /// 返回配置的离屏捕获回读策略。
    #[must_use]
    pub const fn capture_readback_policy(&self) -> CaptureReadbackPolicy {
        self.capture_readback_policy
    }

    /// 返回实际生效的 `resize()` 次数（相同视口短路不会递增）。
    #[must_use]
    pub const fn resize_apply_count(&self) -> u64 {
        self.resize_apply_count
    }

    /// 返回 `stop()` 调用次数。
    #[must_use]
    pub const fn stop_count(&self) -> u64 {
        self.stop_count
    }

    /// 返回当前已注册的虚拟主机目录映射表。
    #[must_use]
    pub const fn virtual_host_mappings(
        &self,
    ) -> &BTreeMap<String, (PathBuf, WebViewHostResourceAccessKind)> {
        &self.virtual_hosts
    }

    /// 返回 `Creating` 态期间尚在排队的命令数量。
    #[must_use]
    pub fn pending_command_count(&self) -> usize {
        self.pending_commands.len()
    }

    /// 返回当前生效的常规 Profile 目录（隐私模式下恒为 `None`）。
    #[must_use]
    pub fn profile_dir(&self) -> Option<&Path> {
        self.profile_dir.as_deref()
    }

    /// 返回当前是否正在执行离屏帧捕获（仅在活跃、可见且处于 `EmbeddedTexture` 模式时为 `true`）。
    #[must_use]
    pub const fn is_frame_capture_active(&self) -> bool {
        matches!(self.lifecycle_state, WebViewLifecycleState::Active)
            && self.visible
            && matches!(self.render_mode, WebViewRenderMode::EmbeddedTexture)
    }

    /// 返回已记录的全部鼠标输入转发历史。
    #[must_use]
    pub fn recorded_mouse_inputs(&self) -> &[WebViewMouseEvent] {
        &self.recorded_mouse_inputs
    }

    /// 返回已记录的全部键盘输入转发历史。
    #[must_use]
    pub fn recorded_key_inputs(&self) -> &[WebViewKeyEvent] {
        &self.recorded_key_inputs
    }

    /// 返回当前连续 `ProcessFailed` 崩溃计数。
    #[must_use]
    pub const fn consecutive_process_failures(&self) -> u32 {
        self.breaker.consecutive_failures()
    }

    /// 模拟跨进程 `AcceleratorKeyPressed` 按键回调。
    ///
    /// 仅当宿主处于 [`WebViewLifecycleState::Active`] 且按键匹配纯 `F6` / `Shift+F6` 时
    /// 派发 [`WebViewEvent::FocusEscapeRequested`] 并返回 `true`（表示已标记为已处理）；
    /// 其他按键或非活跃生命周期状态返回 `false` 且不产生任何事件。
    pub fn simulate_accelerator_key(
        &mut self,
        virtual_key: u32,
        key_down: bool,
        shift: bool,
        ctrl: bool,
        alt: bool,
    ) -> bool {
        if let Some(backwards) = crate::types::classify_focus_escape_key(
            virtual_key,
            key_down,
            shift,
            ctrl,
            alt,
            self.lifecycle_state,
        ) {
            self.push_event(WebViewEvent::FocusEscapeRequested { backwards });
            true
        } else {
            false
        }
    }

    fn notify_wake(&self) {
        if let Some(ref on_wake) = self.on_wake {
            on_wake();
        }
    }

    fn push_event(&mut self, event: WebViewEvent) {
        self.events.push(event);
        self.notify_wake();
    }

    /// 校验宿主是否处于允许操作的非终态。
    fn ensure_operational(&self) -> WebViewResult<()> {
        match self.lifecycle_state {
            WebViewLifecycleState::Creating
            | WebViewLifecycleState::Active
            | WebViewLifecycleState::Suspended => Ok(()),
            WebViewLifecycleState::CircuitBroken => Err(WebViewError::CircuitBroken {
                consecutive_failures: self.breaker.consecutive_failures(),
            }),
            WebViewLifecycleState::Closed => Err(WebViewError::HostClosed),
        }
    }

    /// 当处于离屏抓帧激活条件时，生成一帧新的确定性 RGBA8 纹理帧。
    fn refresh_frame_if_capturing(&mut self) {
        if !self.is_frame_capture_active() {
            self.pending_frame = None;
            return;
        }
        self.frame_generation = self.frame_generation.saturating_add(1);
        let pixels_rgba8 = synthesize_deterministic_rgba8(
            self.viewport.width,
            self.viewport.height,
            self.current_url.as_deref().unwrap_or("about:blank"),
            self.frame_generation,
            self.is_private,
        );
        self.pending_frame = Some(WebViewFrame {
            width: self.viewport.width,
            height: self.viewport.height,
            generation: self.frame_generation,
            pixels_rgba8,
        });
        self.notify_wake();
    }

    /// 执行一次内部导航流程并派发对应事件。
    fn perform_navigation(&mut self, url: &str, record_history: bool) -> WebViewResult<()> {
        validate_url(url)?;
        // 若处于休眠态发起新导航，自动唤醒至活跃态。
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            self.lifecycle_state = WebViewLifecycleState::Active;
            self.push_event(WebViewEvent::SuspendStateChanged { suspended: false });
        }

        let target_url = url.to_owned();
        self.push_event(WebViewEvent::NavigationStarted {
            url: target_url.clone(),
        });

        let outcome = self.scripted_navigations.pop_front().unwrap_or_else(|| {
            ScriptedNavigationOutcome::success(200, format!("MockPage: {target_url}"))
        });

        self.current_url = Some(target_url.clone());
        self.dom_state_token = self.dom_state_token.saturating_add(1);

        if record_history {
            if let Some(idx) = self.history_index {
                self.history.truncate(idx + 1);
            }
            self.history.push(target_url.clone());
            self.history_index = Some(self.history.len() - 1);
        }

        if outcome.is_success {
            self.breaker.record_healthy_activity();
        }

        self.push_event(WebViewEvent::NavigationCompleted {
            url: target_url,
            is_success: outcome.is_success,
            http_status: outcome.http_status,
            web_error_status: outcome.web_error_status,
        });

        if let Some(title) = outcome.title {
            self.current_title = Some(title.clone());
            self.push_event(WebViewEvent::TitleChanged { title });
        }

        self.refresh_frame_if_capturing();
        Ok(())
    }
}

impl WebViewHost for MockWebViewHost {
    fn capabilities(&self) -> WebViewCapabilities {
        self.capabilities
    }

    fn render_mode(&self) -> WebViewRenderMode {
        self.render_mode
    }

    fn lifecycle_state(&self) -> WebViewLifecycleState {
        self.lifecycle_state
    }

    fn is_private(&self) -> bool {
        self.is_private
    }

    fn current_url(&self) -> Option<&str> {
        self.current_url.as_deref()
    }

    fn navigate(&mut self, url: &str) -> WebViewResult<()> {
        self.ensure_operational()?;
        validate_url(url)?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::Navigate(url.to_owned()));
            return Ok(());
        }
        self.perform_navigation(url, true)
    }

    fn navigate_to_html(&mut self, html: &str) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::NavigateToHtml(html.to_owned()));
            return Ok(());
        }
        self.last_loaded_html = Some(html.to_owned());
        self.perform_navigation("about:blank", true)
    }

    fn reload(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands.push_back(PendingMockCommand::Reload);
            return Ok(());
        }
        let url = self
            .current_url
            .clone()
            .ok_or_else(|| WebViewError::InvalidUrl {
                url: String::new(),
                reason: String::from("cannot reload before any navigation"),
            })?;
        self.perform_navigation(&url, false)
    }

    fn go_back(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands.push_back(PendingMockCommand::GoBack);
            return Ok(());
        }
        if let Some(idx) = self.history_index
            && idx > 0
        {
            let prev_idx = idx - 1;
            self.history_index = Some(prev_idx);
            let url = self.history[prev_idx].clone();
            return self.perform_navigation(&url, false);
        }
        Ok(())
    }

    fn go_forward(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::GoForward);
            return Ok(());
        }
        if let Some(idx) = self.history_index
            && idx + 1 < self.history.len()
        {
            let next_idx = idx + 1;
            self.history_index = Some(next_idx);
            let url = self.history[next_idx].clone();
            return self.perform_navigation(&url, false);
        }
        Ok(())
    }

    fn stop(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands.push_back(PendingMockCommand::Stop);
            return Ok(());
        }
        self.stop_count = self.stop_count.saturating_add(1);
        Ok(())
    }

    fn set_virtual_host_mapping(
        &mut self,
        host_name: &str,
        folder_path: &Path,
        access_kind: WebViewHostResourceAccessKind,
    ) -> WebViewResult<()> {
        self.ensure_operational()?;
        validate_virtual_host_name(host_name)?;
        if folder_path.as_os_str().is_empty() {
            return Err(WebViewError::InvalidVirtualHost {
                host_name: host_name.to_owned(),
                reason: String::from("folder path must not be empty"),
            });
        }
        let normalized_host = host_name.trim().to_ascii_lowercase();
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::SetVirtualHostMapping {
                    host_name: normalized_host,
                    folder_path: folder_path.to_path_buf(),
                    access_kind,
                });
            return Ok(());
        }
        self.virtual_hosts
            .insert(normalized_host, (folder_path.to_path_buf(), access_kind));
        Ok(())
    }

    fn clear_virtual_host_mapping(&mut self, host_name: &str) -> WebViewResult<()> {
        self.ensure_operational()?;
        validate_virtual_host_name(host_name)?;
        let normalized_host = host_name.trim().to_ascii_lowercase();
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::ClearVirtualHostMapping(normalized_host));
            return Ok(());
        }
        self.virtual_hosts.remove(&normalized_host);
        Ok(())
    }

    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()> {
        self.ensure_operational()?;
        if !self.capabilities.supports_mode(mode) {
            return Err(WebViewError::UnsupportedCapability {
                capability: mode_capability_name(mode),
            });
        }
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            if self.render_mode != mode && !self.capabilities.supports_live_hotswap {
                return Err(WebViewError::UnsupportedCapability {
                    capability: "live_hotswap",
                });
            }
            self.pending_commands
                .push_back(PendingMockCommand::SetRenderMode(mode));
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
        if let Some(reason) = self.scripted_mode_switch_failures.pop_front() {
            // 严格遵守失败回滚契约：保持切换前的渲染模式并派发回滚事件。
            self.render_mode = previous;
            self.push_event(WebViewEvent::RenderModeSwitchRolledBack {
                from: previous,
                attempted: mode,
                reason: reason.clone(),
            });
            return Err(WebViewError::RenderModeSwitchFailed {
                current: previous,
                target: mode,
                rolled_back: true,
                reason,
            });
        }

        self.render_mode = mode;
        // 零重载热切不递增 `dom_state_token`，以表达 DOM 与播放进度完整保留。
        self.push_event(WebViewEvent::RenderModeChanged {
            from: previous,
            to: mode,
            preserved_state: true,
        });
        self.refresh_frame_if_capturing();
        Ok(())
    }

    fn resize(&mut self, viewport: WebViewViewport) -> WebViewResult<()> {
        self.ensure_operational()?;
        if !viewport.is_valid() {
            return Err(WebViewError::InvalidViewport {
                width: viewport.width,
                height: viewport.height,
            });
        }
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::Resize(viewport));
            return Ok(());
        }
        // 相同 `(width, height, scale_factor)` 幂等短路，避免重复重建底层捕获池与缩放开销。
        if self.viewport == viewport {
            return Ok(());
        }
        self.viewport = viewport;
        self.resize_apply_count = self.resize_apply_count.saturating_add(1);
        self.refresh_frame_if_capturing();
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::SetVisible(visible));
            return Ok(());
        }
        self.visible = visible;
        self.refresh_frame_if_capturing();
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn send_mouse_input(&mut self, event: WebViewMouseEvent) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state != WebViewLifecycleState::Active {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward mouse input while webview is not active"),
            });
        }
        self.recorded_mouse_inputs.push(event);
        Ok(())
    }

    fn send_key_input(&mut self, event: WebViewKeyEvent) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state != WebViewLifecycleState::Active {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward key input while webview is not active"),
            });
        }
        self.recorded_key_inputs.push(event);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::SetMuted(muted));
            return Ok(());
        }
        if self.muted != muted {
            self.muted = muted;
            self.push_event(WebViewEvent::AudioMuteChanged { muted });
        }
        Ok(())
    }

    fn is_muted(&self) -> bool {
        self.muted
    }

    fn try_suspend(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if !self.capabilities.supports_suspend {
            return Err(WebViewError::UnsupportedCapability {
                capability: "suspend",
            });
        }
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::TrySuspend);
            return Ok(());
        }
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            self.push_event(WebViewEvent::SuspendCompleted { result: Ok(true) });
            return Ok(());
        }

        if let Some(scripted) = self.scripted_suspend_outcomes.pop_front() {
            match scripted {
                Ok(true) => {}
                Ok(false) => {
                    self.push_event(WebViewEvent::SuspendCompleted { result: Ok(false) });
                    return Ok(());
                }
                Err(reason) => {
                    self.push_event(WebViewEvent::SuspendCompleted {
                        result: Err(WebViewError::SuspendFailed { reason }),
                    });
                    return Ok(());
                }
            }
        }

        self.lifecycle_state = WebViewLifecycleState::Suspended;
        self.pending_frame = None;
        self.push_event(WebViewEvent::SuspendStateChanged { suspended: true });
        self.push_event(WebViewEvent::SuspendCompleted { result: Ok(true) });
        Ok(())
    }

    fn resume(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands.push_back(PendingMockCommand::Resume);
            return Ok(());
        }
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            self.lifecycle_state = WebViewLifecycleState::Active;
            self.push_event(WebViewEvent::SuspendStateChanged { suspended: false });
            self.refresh_frame_if_capturing();
        }
        Ok(())
    }

    fn take_latest_frame(&mut self) -> Option<WebViewFrame> {
        if !self.is_frame_capture_active() {
            return None;
        }
        self.pending_frame.take()
    }

    fn capture_preview_png(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.pending_commands
                .push_back(PendingMockCommand::CapturePreviewPng);
            return Ok(());
        }
        let result = if let Some(reason) = self.scripted_capture_failures.pop_front() {
            Err(WebViewError::CapturePreviewFailed { reason })
        } else {
            let rgba8 = synthesize_deterministic_rgba8(
                self.viewport.width,
                self.viewport.height,
                self.current_url.as_deref().unwrap_or("about:blank"),
                self.frame_generation.max(1),
                self.is_private,
            );
            encode_rgba8_to_png(self.viewport.width, self.viewport.height, &rgba8)
        };
        self.push_event(WebViewEvent::PreviewPngCaptured { result });
        Ok(())
    }

    fn drain_events(&mut self) -> Vec<WebViewEvent> {
        std::mem::take(&mut self.events)
    }

    fn close(&mut self) {
        self.lifecycle_state = WebViewLifecycleState::Closed;
        self.visible = false;
        self.pending_frame = None;
        self.pending_commands.clear();
    }
}

/// 校验基础 URL 语法是否非空且具备受支持协议前缀。
fn validate_url(url: &str) -> WebViewResult<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(WebViewError::InvalidUrl {
            url: url.to_owned(),
            reason: String::from("url must not be empty"),
        });
    }
    let has_scheme = trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("about:")
        || trimmed.starts_with("data:");
    if !has_scheme {
        return Err(WebViewError::InvalidUrl {
            url: url.to_owned(),
            reason: String::from("unsupported or missing url scheme"),
        });
    }
    Ok(())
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

/// 将渲染模式映射为错误报告使用的能力标识名称。
const fn mode_capability_name(mode: WebViewRenderMode) -> &'static str {
    match mode {
        WebViewRenderMode::EmbeddedTexture => "embedded_texture",
        WebViewRenderMode::ChildWindow => "child_window",
    }
}

/// 按 URL、帧代次与隐私标记生成非全黑、逐像素确定性的 RGBA8 测试纹理。
fn synthesize_deterministic_rgba8(
    width: u32,
    height: u32,
    url: &str,
    generation: u64,
    is_private: bool,
) -> Vec<u8> {
    let mut seed: u64 = 0x517C_C1B7_2722_0A95 ^ generation.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for byte in url.as_bytes() {
        seed = seed.wrapping_mul(0x100_0000_01B3) ^ u64::from(*byte);
    }
    if is_private {
        seed ^= 0xA5A5_5A5A_1234_5678;
    }

    let r_base = ((seed & 0x7F) as u8).saturating_add(48);
    let g_base = (((seed >> 8) & 0x7F) as u8).saturating_add(64);
    let b_base = (((seed >> 16) & 0x7F) as u8).saturating_add(80);

    let total_bytes = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    let mut pixels = Vec::with_capacity(total_bytes);

    for y in 0..height {
        let y_grad = u8::try_from((u64::from(y) * 255) / u64::from(height.max(1))).unwrap_or(255);
        for x in 0..width {
            let x_grad =
                u8::try_from((u64::from(x) * 255) / u64::from(width.max(1))).unwrap_or(255);
            pixels.push(r_base.wrapping_add(x_grad >> 2));
            pixels.push(g_base.wrapping_add(y_grad >> 2));
            pixels.push(b_base.wrapping_add((x_grad ^ y_grad) >> 3));
            pixels.push(0xFF);
        }
    }

    pixels
}
