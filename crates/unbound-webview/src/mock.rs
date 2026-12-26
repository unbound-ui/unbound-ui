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
use crate::validation::{
    validate_html_payload, validate_mouse_event, validate_navigation_url,
    validate_virtual_host_folder, validate_virtual_host_name,
};

const MAX_PENDING_COMMANDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptedNavigationOutcome {
    pub is_success: bool,
    pub http_status: Option<u16>,
    pub web_error_status: Option<u32>,
    pub title: Option<String>,
}

impl ScriptedNavigationOutcome {
    #[must_use]
    pub fn success(http_status: u16, title: impl Into<String>) -> Self {
        Self {
            is_success: true,
            http_status: Some(http_status),
            web_error_status: None,
            title: Some(title.into()),
        }
    }

    #[must_use]
    pub const fn failure(http_status: Option<u16>) -> Self {
        Self {
            is_success: false,
            http_status,
            web_error_status: None,
            title: None,
        }
    }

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
    history: Vec<String>,
    history_index: Option<usize>,
    stop_count: u64,
    resize_apply_count: u64,
    virtual_hosts: BTreeMap<String, (PathBuf, WebViewHostResourceAccessKind)>,
    pending_commands: VecDeque<PendingMockCommand>,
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
    pub fn new(options: WebViewCreateOptions) -> WebViewResult<Self> {
        Self::with_capabilities(options, WebViewCapabilities::full())
    }

    pub fn new_creating(options: WebViewCreateOptions) -> WebViewResult<Self> {
        Self::with_capabilities_creating(options, WebViewCapabilities::full())
    }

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
            validate_navigation_url(initial_url)?;
        }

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
                host.enqueue_pending_command(PendingMockCommand::Navigate(initial_url));
            } else {
                host.navigate(&initial_url)?;
            }
        } else if !start_creating {
            host.refresh_frame_if_capturing();
        }

        Ok(host)
    }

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

    pub fn enqueue_navigation_outcome(&mut self, outcome: ScriptedNavigationOutcome) {
        self.scripted_navigations.push_back(outcome);
    }

    pub fn enqueue_mode_switch_failure(&mut self, reason: impl Into<String>) {
        self.scripted_mode_switch_failures.push_back(reason.into());
    }

    pub fn enqueue_suspend_outcome(&mut self, outcome: Result<bool, String>) {
        self.scripted_suspend_outcomes.push_back(outcome);
    }

    pub fn enqueue_capture_failure(&mut self, reason: impl Into<String>) {
        self.scripted_capture_failures.push_back(reason.into());
    }

    pub fn inject_new_window_request(&mut self, url: impl Into<String>) {
        if self.lifecycle_state == WebViewLifecycleState::Closed {
            return;
        }
        self.push_event(WebViewEvent::NewWindowRequested { url: url.into() });
    }

    pub fn inject_capture_degraded(&mut self, reason: impl Into<String>) {
        if self.lifecycle_state == WebViewLifecycleState::Closed {
            return;
        }
        self.push_event(WebViewEvent::CaptureDegraded {
            reason: reason.into(),
        });
    }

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

    #[must_use]
    pub const fn dom_state_token(&self) -> u64 {
        self.dom_state_token
    }

    #[must_use]
    pub fn current_title(&self) -> Option<&str> {
        self.current_title.as_deref()
    }

    #[must_use]
    pub fn last_loaded_html(&self) -> Option<&str> {
        self.last_loaded_html.as_deref()
    }

    #[must_use]
    pub const fn viewport(&self) -> WebViewViewport {
        self.viewport
    }

    #[must_use]
    pub const fn capture_readback_policy(&self) -> CaptureReadbackPolicy {
        self.capture_readback_policy
    }

    #[must_use]
    pub const fn resize_apply_count(&self) -> u64 {
        self.resize_apply_count
    }

    #[must_use]
    pub const fn stop_count(&self) -> u64 {
        self.stop_count
    }

    #[must_use]
    pub const fn virtual_host_mappings(
        &self,
    ) -> &BTreeMap<String, (PathBuf, WebViewHostResourceAccessKind)> {
        &self.virtual_hosts
    }

    #[must_use]
    pub fn pending_command_count(&self) -> usize {
        self.pending_commands.len()
    }

    #[must_use]
    pub fn profile_dir(&self) -> Option<&Path> {
        self.profile_dir.as_deref()
    }

    #[must_use]
    pub const fn is_frame_capture_active(&self) -> bool {
        matches!(self.lifecycle_state, WebViewLifecycleState::Active)
            && self.visible
            && matches!(self.render_mode, WebViewRenderMode::EmbeddedTexture)
    }

    #[must_use]
    pub fn recorded_mouse_inputs(&self) -> &[WebViewMouseEvent] {
        &self.recorded_mouse_inputs
    }

    #[must_use]
    pub fn recorded_key_inputs(&self) -> &[WebViewKeyEvent] {
        &self.recorded_key_inputs
    }

    #[must_use]
    pub const fn consecutive_process_failures(&self) -> u32 {
        self.breaker.consecutive_failures()
    }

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

    fn enqueue_pending_command(&mut self, cmd: PendingMockCommand) {
        if self.pending_commands.len() >= MAX_PENDING_COMMANDS {
            if let Some(evict_idx) = self.pending_commands.iter().position(|existing| {
                !matches!(existing, PendingMockCommand::SetVirtualHostMapping { .. })
            }) {
                self.pending_commands.remove(evict_idx);
            } else {
                self.pending_commands.pop_front();
            }
        }
        self.pending_commands.push_back(cmd);
    }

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

    fn perform_navigation(&mut self, url: &str, record_history: bool) -> WebViewResult<()> {
        validate_navigation_url(url)?;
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
        validate_navigation_url(url)?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.enqueue_pending_command(PendingMockCommand::Navigate(url.to_owned()));
            return Ok(());
        }
        self.perform_navigation(url, true)
    }

    fn navigate_to_html(&mut self, html: &str) -> WebViewResult<()> {
        self.ensure_operational()?;
        validate_html_payload(html)?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.enqueue_pending_command(PendingMockCommand::NavigateToHtml(html.to_owned()));
            return Ok(());
        }
        self.last_loaded_html = Some(html.to_owned());
        self.perform_navigation("about:blank", true)
    }

    fn reload(&mut self) -> WebViewResult<()> {
        self.ensure_operational()?;
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.enqueue_pending_command(PendingMockCommand::Reload);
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
            self.enqueue_pending_command(PendingMockCommand::GoBack);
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
            self.enqueue_pending_command(PendingMockCommand::GoForward);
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
            self.enqueue_pending_command(PendingMockCommand::Stop);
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
        validate_virtual_host_folder(host_name, folder_path)?;
        let normalized_host = host_name.trim().to_ascii_lowercase();
        if self.lifecycle_state == WebViewLifecycleState::Creating {
            self.enqueue_pending_command(PendingMockCommand::SetVirtualHostMapping {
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
            self.enqueue_pending_command(PendingMockCommand::ClearVirtualHostMapping(
                normalized_host,
            ));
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
            self.enqueue_pending_command(PendingMockCommand::SetRenderMode(mode));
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
            self.enqueue_pending_command(PendingMockCommand::Resize(viewport));
            return Ok(());
        }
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
            self.enqueue_pending_command(PendingMockCommand::SetVisible(visible));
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
        validate_mouse_event(event)?;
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
            self.enqueue_pending_command(PendingMockCommand::SetMuted(muted));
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
            self.enqueue_pending_command(PendingMockCommand::TrySuspend);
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
            self.enqueue_pending_command(PendingMockCommand::Resume);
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
            self.enqueue_pending_command(PendingMockCommand::CapturePreviewPng);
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

const fn mode_capability_name(mode: WebViewRenderMode) -> &'static str {
    match mode {
        WebViewRenderMode::EmbeddedTexture => "embedded_texture",
        WebViewRenderMode::ChildWindow => "child_window",
    }
}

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
