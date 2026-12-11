//! 全平台零外部依赖的离线测试桩 [`MockWebViewHost`]。
//!
//! 专为无公网、无真实 WebView2 Runtime 的无头单元测试与回归门禁设计，
//! 支持脚本化注入导航结果、双模式热切成功或失败回滚、进程崩溃熔断、
//! 确定性 RGBA8 纹理帧与合法 PNG 截屏字节流。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
use crate::host::WebViewHost;
use crate::png_encode::encode_rgba8_to_png;
use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewLifecycleState, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode,
    WebViewViewport,
};

/// 脚本化注入的单次导航结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptedNavigationOutcome {
    /// 导航是否成功。
    pub is_success: bool,
    /// 可选 HTTP 状态码。
    pub http_status: Option<u16>,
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
            title: Some(title.into()),
        }
    }

    /// 构造失败的脚本化导航结果。
    #[must_use]
    pub const fn failure(http_status: Option<u16>) -> Self {
        Self {
            is_success: false,
            http_status,
            title: None,
        }
    }
}

/// 全平台零依赖离线测试桩。
#[derive(Debug)]
pub struct MockWebViewHost {
    capabilities: WebViewCapabilities,
    render_mode: WebViewRenderMode,
    lifecycle_state: WebViewLifecycleState,
    viewport: WebViewViewport,
    is_private: bool,
    profile_dir: Option<PathBuf>,
    visible: bool,
    muted: bool,
    current_url: Option<String>,
    current_title: Option<String>,
    /// 模拟页面 DOM / 播放进度状态标识；零重载热切时保持不变，导航或重载时刷新。
    dom_state_token: u64,
    frame_generation: u64,
    pending_frame: Option<WebViewFrame>,
    breaker: ProcessFailureBreaker,
    events: Vec<WebViewEvent>,
    recorded_mouse_inputs: Vec<WebViewMouseEvent>,
    scripted_navigations: VecDeque<ScriptedNavigationOutcome>,
    scripted_mode_switch_failures: VecDeque<String>,
    scripted_suspend_outcomes: VecDeque<Result<bool, String>>,
    scripted_capture_failures: VecDeque<String>,
}

impl MockWebViewHost {
    /// 使用完整默认能力集创建 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当初始视口非法或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn new(options: WebViewCreateOptions) -> WebViewResult<Self> {
        Self::with_capabilities(options, WebViewCapabilities::full())
    }

    /// 使用自定义能力声明创建 `MockWebViewHost`，用于测试部分能力受限或降级路径。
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

    /// 使用自定义能力声明与崩溃熔断阈值创建 `MockWebViewHost`。
    ///
    /// # Errors
    /// 当视口非法、能力不支持初始模式或初始 URL 非法时返回对应 [`WebViewError`]。
    pub fn with_capabilities_and_threshold(
        options: WebViewCreateOptions,
        capabilities: WebViewCapabilities,
        failure_threshold: u32,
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

        // 隐私模式强制隔离，不绑定常规 Profile 目录。
        let effective_profile_dir = if options.is_private {
            None
        } else {
            options.profile_dir
        };

        let mut host = Self {
            capabilities,
            render_mode: options.initial_mode,
            lifecycle_state: WebViewLifecycleState::Active,
            viewport: options.viewport,
            is_private: options.is_private,
            profile_dir: effective_profile_dir,
            visible: true,
            muted: options.default_muted,
            current_url: None,
            current_title: None,
            dom_state_token: 0,
            frame_generation: 0,
            pending_frame: None,
            breaker: ProcessFailureBreaker::new(failure_threshold),
            events: Vec::new(),
            recorded_mouse_inputs: Vec::new(),
            scripted_navigations: VecDeque::new(),
            scripted_mode_switch_failures: VecDeque::new(),
            scripted_suspend_outcomes: VecDeque::new(),
            scripted_capture_failures: VecDeque::new(),
        };

        if let Some(initial_url) = options.initial_url {
            host.navigate(&initial_url)?;
        } else {
            host.refresh_frame_if_capturing();
        }

        Ok(host)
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
                self.events.push(WebViewEvent::ProcessFailed {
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
                self.events.push(WebViewEvent::ProcessFailed {
                    kind,
                    consecutive_failures,
                    recovered: false,
                });
                self.events.push(WebViewEvent::CircuitBreakerTripped {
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

    /// 返回当前有效视口规格。
    #[must_use]
    pub const fn viewport(&self) -> WebViewViewport {
        self.viewport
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

    /// 返回当前连续 `ProcessFailed` 崩溃计数。
    #[must_use]
    pub const fn consecutive_process_failures(&self) -> u32 {
        self.breaker.consecutive_failures()
    }

    /// 校验宿主是否处于允许操作的非终态。
    fn ensure_operational(&self) -> WebViewResult<()> {
        match self.lifecycle_state {
            WebViewLifecycleState::Active | WebViewLifecycleState::Suspended => Ok(()),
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
    }

    /// 执行一次内部导航流程并派发对应事件。
    fn perform_navigation(&mut self, url: &str) -> WebViewResult<()> {
        validate_url(url)?;
        // 若处于休眠态发起新导航，自动唤醒至活跃态。
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            self.lifecycle_state = WebViewLifecycleState::Active;
            self.events
                .push(WebViewEvent::SuspendStateChanged { suspended: false });
        }

        let target_url = url.to_owned();
        self.events.push(WebViewEvent::NavigationStarted {
            url: target_url.clone(),
        });

        let outcome = self.scripted_navigations.pop_front().unwrap_or_else(|| {
            ScriptedNavigationOutcome::success(200, format!("MockPage: {target_url}"))
        });

        self.current_url = Some(target_url.clone());
        self.dom_state_token = self.dom_state_token.saturating_add(1);

        if outcome.is_success {
            self.breaker.record_healthy_activity();
        }

        self.events.push(WebViewEvent::NavigationCompleted {
            url: target_url,
            is_success: outcome.is_success,
            http_status: outcome.http_status,
        });

        if let Some(title) = outcome.title {
            self.current_title = Some(title.clone());
            self.events.push(WebViewEvent::TitleChanged { title });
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
        self.perform_navigation(url)
    }

    fn reload(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        let url = self
            .current_url
            .clone()
            .ok_or_else(|| WebViewError::InvalidUrl {
                url: String::new(),
                reason: String::from("cannot reload before any navigation"),
            })?;
        self.perform_navigation(&url)
    }

    fn set_render_mode(&mut self, mode: WebViewRenderMode) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.render_mode == mode {
            return Ok(());
        }
        if !self.capabilities.supports_mode(mode) {
            return Err(WebViewError::UnsupportedCapability {
                capability: mode_capability_name(mode),
            });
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
            self.events.push(WebViewEvent::RenderModeSwitchRolledBack {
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
        self.events.push(WebViewEvent::RenderModeChanged {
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
        self.viewport = viewport;
        self.refresh_frame_if_capturing();
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> WebViewResult<()> {
        self.ensure_operational()?;
        self.visible = visible;
        self.refresh_frame_if_capturing();
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn send_mouse_input(&mut self, event: WebViewMouseEvent) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            return Err(WebViewError::InputRejected {
                reason: String::from("cannot forward mouse input while webview is suspended"),
            });
        }
        self.recorded_mouse_inputs.push(event);
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.muted != muted {
            self.muted = muted;
            self.events.push(WebViewEvent::AudioMuteChanged { muted });
        }
        Ok(())
    }

    fn is_muted(&self) -> bool {
        self.muted
    }

    fn try_suspend(&mut self) -> WebViewResult<bool> {
        self.ensure_operational()?;
        if !self.capabilities.supports_suspend {
            return Err(WebViewError::UnsupportedCapability {
                capability: "suspend",
            });
        }
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            return Ok(true);
        }

        if let Some(scripted) = self.scripted_suspend_outcomes.pop_front() {
            match scripted {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(reason) => return Err(WebViewError::SuspendFailed { reason }),
            }
        }

        self.lifecycle_state = WebViewLifecycleState::Suspended;
        self.pending_frame = None;
        self.events
            .push(WebViewEvent::SuspendStateChanged { suspended: true });
        Ok(true)
    }

    fn resume(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Suspended {
            self.lifecycle_state = WebViewLifecycleState::Active;
            self.events
                .push(WebViewEvent::SuspendStateChanged { suspended: false });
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

    fn capture_preview_png(&mut self) -> WebViewResult<WebViewPreviewPng> {
        self.ensure_operational()?;
        if let Some(reason) = self.scripted_capture_failures.pop_front() {
            return Err(WebViewError::CapturePreviewFailed { reason });
        }

        let rgba8 = synthesize_deterministic_rgba8(
            self.viewport.width,
            self.viewport.height,
            self.current_url.as_deref().unwrap_or("about:blank"),
            self.frame_generation.max(1),
            self.is_private,
        );
        encode_rgba8_to_png(self.viewport.width, self.viewport.height, &rgba8)
    }

    fn drain_events(&mut self) -> Vec<WebViewEvent> {
        std::mem::take(&mut self.events)
    }

    fn close(&mut self) {
        self.lifecycle_state = WebViewLifecycleState::Closed;
        self.visible = false;
        self.pending_frame = None;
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
