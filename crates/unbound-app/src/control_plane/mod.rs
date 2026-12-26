//! 框架原生控制面网关（Control Plane Gateway）与无头后台宿主。
//!
//! 为所有基于 `unbound-app` 的桌面应用自动提供回环 HTTP/JSON 与原生 `/mcp` 控制面接入，
//! 并在用户私有运行时目录写入实例发现清单；Release 构建默认关闭监听，仅在显式配置、
//! `--ctl`、`UNBOUND_CTL=1` 或 Debug/测试模式下启用。

pub mod bridge;
pub mod discovery;
pub mod ipc;
pub mod mcp_provider;
pub mod protocol;
pub(crate) mod render_handlers;
pub mod render_protocol;
pub mod server;
pub mod signal;

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use unbound_math::Vec2;
use unbound_platform::{WindowConfig, WindowId};

use crate::clock::ClockMode;
use crate::multi_window::MultiWindowFactory;
use crate::testing::{DesktopCompositeMetadata, VirtualDesktopHarness};
use crate::{AppRuntime, Application};

pub use crate::control_plane_types::{
    CommandRisk, ControlCommandSpec, ControlPlanePolicy, ControlPlaneTransport, CustomControlInfo,
    is_kill_switch_active, resolve_effective_enabled, resolve_enabled_policy,
};

pub use bridge::{
    ControlBridge, ControlBridgeHandle, ExtensionCallback, FacadeControlHost, ReadbackPixels,
    ScopedHostHooks, ScopedScreenshotCallback, ScreenshotCallback, cursor_kind_name,
    encode_rgba_png, filter_nodes, settle_runtime, snapshot_cursor, snapshot_tree,
};
pub use discovery::{
    InstanceManifest, list_active_manifests, remove_manifest, resolve_instances_dir,
    select_manifest, select_manifest_with_path, write_manifest,
};
pub use ipc::{
    IpcListener, IpcStream, build_ipc_endpoint, cleanup_stale_ipc_endpoint, connect_ipc,
    is_ipc_endpoint_reachable,
};
pub use mcp_provider::UiControlToolProvider;
pub use protocol::{
    ActionOutcome, ClipboardOutcome, ClipboardRequest, ClockAdvanceOutcome, CommandInfo,
    ConsoleEntryJson, ConsoleQueryRequest, ConsoleQueryResponse, ControlStatus, CursorSnapshot,
    DesktopScreenshotResult, DevToolsNavigateRequest, DevToolsNavigateResponse,
    DevToolsPanelTarget, DndInjectOutcome, DndInjectSpec, DndIntegrityLevelSpec, DndInterruptSpec,
    DndPayloadSpec, GestureOutcome, GestureRequest, HoverOutcome, HoverRequest, InspectDiagnostic,
    InspectJson, KeyOutcome, KeyRequest, NodeQuerySpec, NodeSnapshot, PerfDiffAction,
    PerfDiffRequest, PerfDiffResponse, PerfMemoryResponse, PerfRecordStartRequest,
    PerfRecordStartResponse, PerfRecordStopResponse, PerfSnapshotResponse, PerfTlsfBucket,
    PerfTlsfSummary, PerfVramBudgetDto, PerfVramCategorySummaryDto, PerfVramResourceDto,
    PerfVramResourcesQuery, PerfVramResourcesResponse, PerfVramStagingBreakdownDto,
    PerfVramSubItemDto, PerformanceSubViewTarget, ReproBundle, ReproStep, ResizeOutcome,
    ResizeRequest, ScreenshotResult, ScreenshotScope, SemanticActionSpec,
    TEST_INJECTORS_DISABLED_CODE, TreeSnapshot, WaitConditionSpec, WindowSummary, WindowTarget,
    decode_base64, encode_base64,
};
pub use render_protocol::{
    ERR_CODE_CAPTURE_ABORTED_DEVICE_LOST, ERR_CODE_CAPTURE_ABORTED_RESIZE,
    ERR_CODE_CAPTURE_EXPIRED, ERR_CODE_CAPTURE_TIMEOUT, ERR_CODE_CAPTURE_WINDOW_MISMATCH,
    ERR_CODE_EVENT_NOT_FOUND, ERR_CODE_INCLUDE_DEVTOOLS_FORBIDDEN, ERR_CODE_PIXEL_OUT_OF_BOUNDS,
    ERR_CODE_PNG_PATH_DISABLED_CROSS_DEVICE, ERR_CODE_WINDOW_NOT_RENDERABLE,
    RENDER_CAPTURE_SUMMARY_MAX_BYTES, RENDER_INSPECT_PRIMITIVES_MAX_LIMIT,
    RENDER_LIST_EVENTS_MAX_LIMIT, RENDER_PIXEL_HISTORY_MAX_ENTRIES, RENDER_READBACK_INLINE_MAX_DIM,
    RenderCaptureApiRequest, RenderCaptureEntryDto, RenderCaptureModeTarget,
    RenderCaptureSummaryResponse, RenderDiagnosticModeTarget, RenderDiffCapturesRequest,
    RenderDiffCapturesResponse, RenderEpochDto, RenderErrorPayload, RenderEventPipelineDto,
    RenderEventSummaryDto, RenderExternalResourceDto, RenderIndirectCommandDto,
    RenderInspectEventRequest, RenderInspectEventResponse, RenderListCapturesResponse,
    RenderListEventsRequest, RenderListEventsResponse, RenderPassBriefDto, RenderPassDiffDto,
    RenderPixelHistoryEntryDto, RenderPixelHistoryRequest, RenderPixelHistoryResponse,
    RenderPrimitiveDto, RenderPrimitivePageDto, RenderReadbackFormat, RenderReadbackStatsDto,
    RenderReadbackTargetRequest, RenderReadbackTargetResponse, RenderRtSnapshotDto,
    RenderSetDiagnosticModeRequest, RenderSetDiagnosticModeResponse,
};
pub use server::{DesktopScreenshotCallback, GatewayExtensionCallback, is_origin_allowed};
use server::{GatewayState, GatewayWindowEntry, spawn_gateway_server, spawn_ipc_gateway_server};
pub use signal::{install_graceful_shutdown_handler, is_shutdown_requested};

/// 控制面网关启动配置。
#[derive(Clone, Debug)]
pub struct ControlPlaneConfig {
    /// 启用策略。
    pub policy: ControlPlanePolicy,
    /// 传输层模式（默认 [`ControlPlaneTransport::LocalIpc`] 本地无端口 IPC）。
    pub transport: ControlPlaneTransport,
    /// 是否显式关闭本地 Bearer 令牌鉴权（仅建议开发调试期使用）。
    pub no_auth: bool,
    /// 应用名称（默认取可执行文件 stem）。
    pub app_name: String,
    /// 可选覆盖运行时目录（测试隔离用）。
    pub runtime_dir: Option<PathBuf>,
    /// 是否处于无头后台宿主模式。
    pub headless: bool,
    /// 是否启用无窗离屏 Vulkan 渲染模式（需启用 `offscreen` 特性；无硬件 GPU 时自动回退 Lavapipe/SwiftShader）。
    pub offscreen: bool,
    /// 是否允许测试注入接口（`/dnd/*` 与 `/clock/*`）。
    ///
    /// 默认仅在 `headless == true` 或 Debug 构建（`cfg!(debug_assertions)`）时允许；
    /// Release 常规 GUI 实例（`!headless && !allow_test_injectors`）默认拒绝注入并返回 HTTP 403。
    pub allow_test_injectors: bool,
}

impl Default for ControlPlaneConfig {
    fn default() -> Self {
        let app_name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
            .unwrap_or_else(|| "unbound-app".to_owned());
        let launch = crate::launch::launch_options();
        let transport = if launch.ctl_http {
            ControlPlaneTransport::Dual
        } else {
            ControlPlaneTransport::LocalIpc
        };
        Self {
            policy: ControlPlanePolicy::Auto,
            transport,
            no_auth: launch.ctl_no_auth,
            app_name,
            runtime_dir: None,
            headless: false,
            offscreen: launch.offscreen,
            allow_test_injectors: cfg!(debug_assertions) || launch.ctl_test_injectors,
        }
    }
}

impl ControlPlaneConfig {
    /// 指定应用名称。
    #[must_use]
    pub fn with_app_name(mut self, name: impl Into<String>) -> Self {
        self.app_name = name.into();
        self
    }

    /// 指定启用策略。
    #[must_use]
    pub const fn with_policy(mut self, policy: ControlPlanePolicy) -> Self {
        self.policy = policy;
        self
    }

    /// 指定传输模式（默认 [`ControlPlaneTransport::LocalIpc`]）。
    #[must_use]
    pub const fn with_transport(mut self, transport: ControlPlaneTransport) -> Self {
        self.transport = transport;
        self
    }

    /// 便捷开关：启用或关闭回环 HTTP 监听。
    ///
    /// 传入 `true` 时在默认 `LocalIpc` 下升级为 [`ControlPlaneTransport::Dual`]（保留 `LoopbackHttp` 不变）；
    /// 传入 `false` 时切回纯本地无端口 [`ControlPlaneTransport::LocalIpc`]。
    #[must_use]
    pub const fn with_http_loopback(mut self, enabled: bool) -> Self {
        self.transport = if enabled {
            match self.transport {
                ControlPlaneTransport::LoopbackHttp => ControlPlaneTransport::LoopbackHttp,
                ControlPlaneTransport::LocalIpc | ControlPlaneTransport::Dual => {
                    ControlPlaneTransport::Dual
                }
            }
        } else {
            ControlPlaneTransport::LocalIpc
        };
        self
    }

    /// 指定是否关闭鉴权。
    #[must_use]
    pub const fn with_no_auth(mut self, no_auth: bool) -> Self {
        self.no_auth = no_auth;
        self
    }

    /// 指定运行时目录覆盖路径。
    #[must_use]
    pub fn with_runtime_dir(mut self, dir: PathBuf) -> Self {
        self.runtime_dir = Some(dir);
        self
    }

    /// 标记是否以无头后台宿主模式运行。
    #[must_use]
    pub const fn with_headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    /// 标记是否启用无窗离屏 Vulkan 渲染模式（`--offscreen`）。
    #[must_use]
    pub const fn with_offscreen(mut self, offscreen: bool) -> Self {
        self.offscreen = offscreen;
        self
    }

    /// 显式控制是否允许测试注入接口（`/dnd/*` 与 `/clock/*`）。
    #[must_use]
    pub const fn with_test_injectors(mut self, allow: bool) -> Self {
        self.allow_test_injectors = allow;
        self
    }

    /// 将进程启动选项 [`crate::launch::LaunchOptions`] 合并到当前控制面配置中（ADR-0082）。
    ///
    /// [`ControlPlanePolicy::Disabled`] 严格生效，不会被 `--headless` 或 `--ctl` 静默覆写。
    #[must_use]
    pub const fn apply_launch_options(mut self, launch: crate::launch::LaunchOptions) -> Self {
        if launch.is_headless() {
            if matches!(self.policy, ControlPlanePolicy::Auto) {
                self.policy = ControlPlanePolicy::Enabled;
            }
            self.headless = true;
            self.allow_test_injectors = true;
        } else if launch.ctl && matches!(self.policy, ControlPlanePolicy::Auto) {
            self.policy = ControlPlanePolicy::Enabled;
        }
        if launch.offscreen {
            self.offscreen = true;
        }
        if launch.ctl_no_auth {
            self.no_auth = true;
        }
        if launch.ctl_http {
            self = self.with_http_loopback(true);
        }
        if launch.ctl_test_injectors {
            self.allow_test_injectors = true;
        }
        self
    }

    /// 结合宿主能力 [`crate::host_capabilities::HostCapabilities`] 与启动选项合并控制面配置。
    ///
    /// 若 `capabilities.allow_headless_routing` 为 `false`，无头启动参数不会升级控制面策略；
    /// 若 `capabilities.control_plane_policy` 为 [`ControlPlanePolicy::Disabled`]，则禁止被任何启动参数覆写。
    #[must_use]
    pub const fn apply_launch_options_for_host(
        mut self,
        launch: crate::launch::LaunchOptions,
        capabilities: &crate::host_capabilities::HostCapabilities,
    ) -> Self {
        self.policy = capabilities.control_plane_policy;
        if capabilities.effective_headless_routing(launch) {
            if matches!(self.policy, ControlPlanePolicy::Auto) {
                self.policy = ControlPlanePolicy::Enabled;
            }
            self.headless = true;
            self.allow_test_injectors = true;
        } else if launch.ctl && matches!(self.policy, ControlPlanePolicy::Auto) {
            self.policy = ControlPlanePolicy::Enabled;
        }
        if launch.offscreen {
            self.offscreen = true;
        }
        if launch.ctl_no_auth {
            self.no_auth = true;
        }
        if launch.ctl_http {
            self = self.with_http_loopback(true);
        }
        if launch.ctl_test_injectors {
            self.allow_test_injectors = true;
        }
        self
    }

    /// 判定当前配置下是否允许测试注入接口（`/dnd/*` 与 `/clock/*`）。
    #[must_use]
    pub const fn test_injectors_enabled(&self) -> bool {
        self.headless || self.allow_test_injectors
    }

    /// 判定当前环境与配置下是否应当启动控制面网关。
    #[must_use]
    pub fn should_enable(&self) -> bool {
        let args: Vec<String> = std::env::args().collect();
        let env_control_plane = std::env::var("UNBOUND_CONTROL_PLANE").ok();
        let env_ctl = std::env::var("UNBOUND_CTL").ok();
        resolve_effective_enabled(
            self.policy,
            cfg!(debug_assertions),
            &args,
            env_control_plane.as_deref(),
            env_ctl.as_deref(),
        )
    }

    /// 不读取进程命令行参数（仅依据策略、编译模式与 `UNBOUND_*` 环境变量）判定是否启动控制面网关。
    #[must_use]
    pub fn should_enable_from_env_only(&self) -> bool {
        let env_control_plane = std::env::var("UNBOUND_CONTROL_PLANE").ok();
        let env_ctl = std::env::var("UNBOUND_CTL").ok();
        resolve_effective_enabled(
            self.policy,
            cfg!(debug_assertions),
            &[],
            env_control_plane.as_deref(),
            env_ctl.as_deref(),
        )
    }
}

/// 运行中的控制面网关句柄（进程内单实例，可注册多窗口）。
pub struct ControlPlaneGateway {
    state: Arc<GatewayState>,
    manifest_path: PathBuf,
    instances_dir: PathBuf,
    started_at_ms: u64,
    tcp_thread: Option<JoinHandle<()>>,
    ipc_thread: Option<JoinHandle<()>>,
    ipc_listener: Option<Arc<IpcListener>>,
    ipc_stopped: Arc<AtomicBool>,
}

struct ManifestRegistrationGuard {
    path: Option<PathBuf>,
}

impl ManifestRegistrationGuard {
    fn acquire(path: &Path) -> std::io::Result<Self> {
        register_active_manifest_path(path)?;
        Ok(Self {
            path: Some(path.to_path_buf()),
        })
    }

    fn defuse(mut self) {
        self.path = None;
    }
}

impl Drop for ManifestRegistrationGuard {
    fn drop(&mut self) {
        if let Some(ref path) = self.path {
            unregister_active_manifest_path(path);
        }
    }
}

impl ControlPlaneGateway {
    /// 按配置启动控制面网关：按 `config.transport` 绑定本地 IPC 与/或 `127.0.0.1:0`、生成令牌并写入发现清单。
    ///
    /// 若用户级全局 Kill Switch（`UNBOUND_CONTROL_PLANE=off|0|false` 或 `UNBOUND_CTL=0|false|off`）
    /// 已激活，则直接返回 `PermissionDenied`，绝不监听端口或写入清单。
    pub fn start(config: ControlPlaneConfig) -> std::io::Result<Self> {
        let env_control_plane = std::env::var("UNBOUND_CONTROL_PLANE").ok();
        let env_ctl = std::env::var("UNBOUND_CTL").ok();
        if is_kill_switch_active(env_control_plane.as_deref(), env_ctl.as_deref()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "control plane disabled by user kill switch (UNBOUND_CONTROL_PLANE / UNBOUND_CTL)",
            ));
        }

        let instances_dir = resolve_instances_dir(config.runtime_dir.as_deref());
        let pid = std::process::id();
        let manifest_path = discovery::manifest_path(&instances_dir, &config.app_name, pid);
        let reg_guard = ManifestRegistrationGuard::acquire(&manifest_path)?;

        let want_ipc = matches!(
            config.transport,
            ControlPlaneTransport::LocalIpc | ControlPlaneTransport::Dual
        );
        let want_tcp = matches!(
            config.transport,
            ControlPlaneTransport::LoopbackHttp | ControlPlaneTransport::Dual
        );

        let ipc_listener = if want_ipc {
            let endpoint = build_ipc_endpoint(&instances_dir, &config.app_name, pid);
            Some(Arc::new(IpcListener::bind(&endpoint)?))
        } else {
            None
        };
        let tcp_listener = if want_tcp {
            Some(TcpListener::bind("127.0.0.1:0")?)
        } else {
            None
        };

        let addr = tcp_listener
            .as_ref()
            .map(TcpListener::local_addr)
            .transpose()?;
        let ipc_endpoint = ipc_listener.as_ref().map(|l| l.endpoint().to_owned());

        let token = if config.no_auth {
            None
        } else {
            Some(unbound_mcp::generate_bearer_token()?)
        };
        let started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        let mcp_registry = Arc::new(unbound_mcp::McpToolRegistry::new());
        let mcp_policy =
            unbound_mcp::McpPolicyStore::new(unbound_mcp::McpPolicy::allow_all_builtin());
        let mcp_dispatcher = Arc::new(unbound_mcp::McpDispatcher::new(
            unbound_mcp::ServerInfo::new(
                format!("{}-control-plane", config.app_name),
                env!("CARGO_PKG_VERSION"),
            ),
            Arc::clone(&mcp_registry),
            mcp_policy.clone(),
        ));

        let state = Arc::new(GatewayState {
            app_name: config.app_name.clone(),
            addr,
            ipc_endpoint,
            token,
            headless: config.headless,
            offscreen: config.offscreen,
            allow_test_injectors: config.allow_test_injectors,
            started_at: Instant::now(),
            windows: Mutex::new(HashMap::new()),
            waker: Mutex::new(None),
            desktop_screenshot: Mutex::new(None),
            gateway_extension: RwLock::new(None),
            custom_commands: Arc::new(RwLock::new(Vec::new())),
            repro_steps: Mutex::new(Vec::new()),
            mcp_registry: Arc::clone(&mcp_registry),
            mcp_policy,
            mcp_dispatcher,
            capture_window_index: Mutex::new(HashMap::new()),
            undocked_devtools_hosts: Mutex::new(HashMap::new()),
            last_focused_window: Mutex::new(None),
            cross_device_http: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
        });
        mcp_registry
            .register_provider(Arc::new(UiControlToolProvider::new(Arc::downgrade(&state))))
            .map_err(|err| {
                std::io::Error::other(format!("register UiControlToolProvider failed: {err}"))
            })?;

        let tcp_thread = tcp_listener
            .map(|listener| spawn_gateway_server(listener, Arc::clone(&state)))
            .transpose()?;
        let ipc_stopped = Arc::new(AtomicBool::new(ipc_listener.is_none()));
        let ipc_thread = ipc_listener
            .as_ref()
            .map(|listener| {
                spawn_ipc_gateway_server(
                    Arc::clone(listener),
                    Arc::clone(&state),
                    Arc::clone(&ipc_stopped),
                )
            })
            .transpose()?;

        reg_guard.defuse();
        let gateway = Self {
            state,
            manifest_path,
            instances_dir,
            started_at_ms,
            tcp_thread,
            ipc_thread,
            ipc_listener,
            ipc_stopped,
        };
        gateway.sync_manifest()?;
        Ok(gateway)
    }

    /// 按策略条件启动：若未开启则返回 `Ok(None)`，绝不监听端口。
    pub fn start_if_enabled(config: ControlPlaneConfig) -> std::io::Result<Option<Self>> {
        if !config.should_enable() {
            return Ok(None);
        }
        Self::start(config).map(Some)
    }

    /// 返回实际监听的回环 TCP 地址（纯本地 IPC 模式下返回 `None`）。
    #[must_use]
    pub fn tcp_addr(&self) -> Option<SocketAddr> {
        self.state.addr
    }

    /// 返回实际绑定的本地无端口 IPC 端点（纯回环 TCP 模式下返回 `None`）。
    #[must_use]
    pub fn ipc_endpoint(&self) -> Option<&str> {
        self.state.ipc_endpoint.as_deref()
    }

    /// 返回本地 Bearer 令牌（若开启了鉴权）。
    #[must_use]
    pub fn token(&self) -> Option<&str> {
        self.state.token.as_deref()
    }

    /// 返回当前写入磁盘的发现清单路径。
    #[must_use]
    pub fn manifest_path(&self) -> &std::path::Path {
        &self.manifest_path
    }

    /// 返回当前网关是否允许测试注入接口（`/dnd/*` 与 `/clock/*`）。
    #[must_use]
    pub fn test_injectors_enabled(&self) -> bool {
        self.state.test_injectors_enabled()
    }

    /// 返回当前网关是否处于无窗离屏 Vulkan 渲染模式。
    #[must_use]
    pub fn offscreen_enabled(&self) -> bool {
        self.state.offscreen
    }

    /// 获取控制面底层复用的 `unbound-mcp` 协议调度器。
    #[must_use]
    pub fn mcp_dispatcher(&self) -> &Arc<unbound_mcp::McpDispatcher> {
        &self.state.mcp_dispatcher
    }

    /// 获取控制面底层 `unbound-mcp` 工具注册表（可用于挂载上层业务 `ToolProvider`）。
    #[must_use]
    pub fn mcp_registry(&self) -> &Arc<unbound_mcp::McpToolRegistry> {
        &self.state.mcp_registry
    }

    /// 获取控制面运行时 MCP 权限策略存储（支持运行期热切换档位与隐私守卫）。
    #[must_use]
    pub fn mcp_policy(&self) -> &unbound_mcp::McpPolicyStore {
        &self.state.mcp_policy
    }

    /// 快捷开启或关闭高危底层 UI 操控权限档位（[`unbound_mcp::McpCapabilityTier::UiControl`]）。
    pub fn set_ui_control_enabled(&self, enabled: bool) {
        if enabled {
            self.state
                .mcp_policy
                .enable_tier(unbound_mcp::McpCapabilityTier::UiControl);
        } else {
            self.state
                .mcp_policy
                .disable_tier(&unbound_mcp::McpCapabilityTier::UiControl);
        }
    }

    /// 向控制面 MCP 注册表挂载额外的上层业务 `ToolProvider`。
    pub fn register_mcp_provider(
        &self,
        provider: Arc<dyn unbound_mcp::ToolProvider>,
    ) -> Result<(), unbound_mcp::RegistryError> {
        self.state.mcp_registry.register_provider(provider)
    }

    /// 挂载或清除控制面 MCP 调用期守卫拦截器（如隐私锁校验）。
    pub fn set_mcp_call_guard(&self, guard: Option<unbound_mcp::ToolCallGuard>) {
        self.state.mcp_policy.update(|policy| {
            policy.set_call_guard(guard);
        });
    }

    /// 将统一 MCP 设置段（[`unbound_settings_core::McpSection`]）转换为控制面策略。
    #[must_use]
    pub fn mcp_section_to_policy(
        settings: &unbound_settings_core::McpSection,
        call_guard: Option<unbound_mcp::ToolCallGuard>,
    ) -> unbound_mcp::McpPolicy {
        let mut policy =
            unbound_mcp::McpPolicy::allow_only([unbound_mcp::McpCapabilityTier::Public]);
        if settings.read_only_enabled {
            policy.enable_tier(unbound_mcp::McpCapabilityTier::ReadOnly);
        }
        if settings.write_enabled {
            policy.enable_tier(unbound_mcp::McpCapabilityTier::Write);
        }
        if settings.ui_control_enabled {
            policy.enable_tier(unbound_mcp::McpCapabilityTier::UiControl);
        }
        if settings.admin_enabled {
            policy.enable_tier(unbound_mcp::McpCapabilityTier::Admin);
        }
        for (scope, enabled) in &settings.custom_tiers {
            if *enabled {
                policy.enable_tier(unbound_mcp::McpCapabilityTier::custom(scope.clone()));
            }
        }
        policy.set_call_guard(call_guard);
        policy
    }

    /// 将统一 MCP 设置配置同步应用到控制面策略容器（热更新，无需重启网关）。
    pub fn apply_mcp_settings(
        &self,
        settings: &unbound_settings_core::McpSection,
        guard: Option<unbound_mcp::ToolCallGuard>,
    ) {
        let next_policy = Self::mcp_section_to_policy(settings, guard);
        self.state.mcp_policy.update(|policy| {
            *policy = next_policy;
        });
        self.state.cross_device_http.store(
            matches!(
                settings.transport,
                unbound_settings_core::McpTransportMode::CrossDeviceHttp
            ),
            Ordering::Relaxed,
        );
    }

    /// 显式切换跨设备 HTTP 暴露状态（供测试与多端传输适配器联动 `png_path` 隐私防线）。
    pub fn set_cross_device_http(&self, enabled: bool) {
        self.state
            .cross_device_http
            .store(enabled, Ordering::Relaxed);
    }

    /// 绑定独立（Undocked）DevTools 窗口与其所属宿主窗口，确保 `window: "focused"` 自动回退到宿主窗。
    pub fn bind_undocked_devtools_host(&self, devtools_window_id: u64, host_window_id: u64) {
        if let Ok(mut guard) = self.state.undocked_devtools_hosts.lock() {
            guard.insert(devtools_window_id, host_window_id);
        }
    }

    /// 解除独立（Undocked）DevTools 窗口与宿主窗口的绑定关系。
    pub fn unbind_undocked_devtools_host(&self, devtools_window_id: u64) {
        if let Ok(mut guard) = self.state.undocked_devtools_hosts.lock() {
            guard.remove(&devtools_window_id);
        }
    }

    /// 注册唤醒回调函数，收到控制面请求时立即唤醒 UI 事件循环。
    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.state.waker.lock() {
            *guard = Some(waker);
        }
    }

    /// 注册虚拟桌面全景合成截屏回调（供 `GET/POST /screenshot?desktop=true` 与 MCP `desktop: true` 使用）。
    pub fn set_desktop_screenshot(&self, callback: DesktopScreenshotCallback) {
        if let Ok(mut guard) = self.state.desktop_screenshot.lock() {
            *guard = Some(callback);
        }
    }

    /// 注册并发无锁的网关后台扩展处理器（供 `POST /ext` 与 `/mcp` 在连接工作线程直接执行）。
    ///
    /// 返回 `Some(Ok(value))` / `Some(Err(err))` 时直接响应客户端；返回 `None` 时自动回落至
    /// UI 主线程的 `control_extension`（`BridgeCommand::CallExtension`）。
    pub fn set_gateway_extension(&self, callback: GatewayExtensionCallback) {
        if let Ok(mut guard) = self.state.gateway_extension.write() {
            *guard = Some(callback);
        }
    }

    /// 注册或更新应用级自定义控制面业务命令元信息（供 `GET /commands` 与 `/mcp` 动态自省暴露）。
    ///
    /// 同名命令会按名称覆盖更新，其余命令按注册顺序保留。
    pub fn register_custom_commands(&self, commands: Vec<ControlCommandSpec>) {
        if let Ok(mut guard) = self.state.custom_commands.write() {
            for cmd in commands {
                if let Some(existing) = guard.iter_mut().find(|c| c.name == cmd.name) {
                    *existing = cmd;
                } else {
                    guard.push(cmd);
                }
            }
        }
    }

    /// 读取当前已注册的自定义控制面业务命令元信息快照。
    #[must_use]
    pub fn custom_commands(&self) -> Vec<ControlCommandSpec> {
        self.state.custom_commands_snapshot()
    }

    /// 注册一个受管窗口并返回其 UI 线程接收句柄。
    pub fn register_window(&self, summary: WindowSummary) -> ControlBridgeHandle {
        let clock_mode = if self.state.test_injectors_enabled() {
            ClockMode::Virtual
        } else {
            ClockMode::Wall
        };
        let (bridge, handle) = ControlBridge::new_with_clock(summary.id, clock_mode);
        {
            let mut guard = self
                .state
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.insert(summary.id, GatewayWindowEntry { summary, bridge });
        }
        let _ = self.sync_manifest();
        handle
    }

    /// 更新已注册窗口的摘要元数据（如标题、焦点、尺寸）。
    pub fn update_window(&self, summary: WindowSummary) {
        let changed = {
            let mut guard = self
                .state
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = guard.get_mut(&summary.id) {
                if entry.summary != summary {
                    entry.summary = summary;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if changed {
            let _ = self.sync_manifest();
        }
    }

    /// 标记指定窗口获得焦点（同时清除其余窗口的焦点标记）。
    pub fn set_focused_window(&self, window_id: u64) {
        if let Ok(mut guard) = self.state.last_focused_window.lock() {
            *guard = Some(window_id);
        }
        let changed = {
            let mut guard = self
                .state
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut updated = false;
            for (&id, entry) in guard.iter_mut() {
                let want = id == window_id;
                if entry.summary.is_focused != want {
                    entry.summary.is_focused = want;
                    updated = true;
                }
            }
            updated
        };
        if changed {
            let _ = self.sync_manifest();
        }
    }

    /// 注销已关闭的窗口。
    pub fn unregister_window(&self, window_id: u64) {
        let removed = {
            let mut guard = self
                .state
                .windows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.remove(&window_id).is_some()
        };
        self.state.forget_window_captures(window_id);
        if let Ok(mut guard) = self.state.undocked_devtools_hosts.lock() {
            guard.retain(|&dt_id, &mut host_id| dt_id != window_id && host_id != window_id);
        }
        if removed {
            let _ = self.sync_manifest();
        }
    }

    /// 读取已录制的最小复现步骤。
    #[must_use]
    pub fn repro_steps(&self) -> Vec<ReproStep> {
        self.state
            .repro_steps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// 将当前步骤追加至网关级复现账本。
    pub fn record_repro_steps(&self, steps: Vec<ReproStep>) {
        if steps.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.state.repro_steps.lock() {
            for mut step in steps {
                step.index = guard.len();
                guard.push(step);
            }
        }
    }

    fn sync_manifest(&self) -> std::io::Result<()> {
        let executable = std::env::current_exe()
            .ok()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let manifest = InstanceManifest {
            pid: std::process::id(),
            app_name: self.state.app_name.clone(),
            executable,
            addr: self.state.addr.map(|a| a.to_string()).unwrap_or_default(),
            ipc_endpoint: self.state.ipc_endpoint.clone(),
            token: self.state.token.clone(),
            no_auth: self.state.token.is_none(),
            headless: self.state.headless,
            started_at_ms: self.started_at_ms,
            windows: self.state.windows_snapshot(),
        };
        write_manifest(&self.instances_dir, &manifest)?;
        Ok(())
    }
}

static ACTIVE_MANIFEST_PATHS: std::sync::OnceLock<Mutex<Vec<PathBuf>>> = std::sync::OnceLock::new();

fn active_manifest_registry() -> &'static Mutex<Vec<PathBuf>> {
    ACTIVE_MANIFEST_PATHS.get_or_init(|| Mutex::new(Vec::new()))
}

fn register_active_manifest_path(path: &Path) -> std::io::Result<()> {
    let mut guard = active_manifest_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.iter().any(|p| p == path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!(
                "control plane gateway already active for manifest {}",
                path.display()
            ),
        ));
    }
    guard.push(path.to_path_buf());
    Ok(())
}

fn unregister_active_manifest_path(path: &Path) {
    let mut guard = active_manifest_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.retain(|p| p != path);
}

impl Drop for ControlPlaneGateway {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::Release);
        if let Some(ref listener) = self.ipc_listener {
            for _ in 0..200 {
                if self.ipc_stopped.load(Ordering::Acquire) {
                    break;
                }
                listener.wake_for_shutdown();
                if self.ipc_stopped.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        remove_manifest(&self.manifest_path);
        unregister_active_manifest_path(&self.manifest_path);
        if let Some(handle) = self.tcp_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.ipc_thread.take() {
            let _ = handle.join();
        }
        let _ = self.ipc_listener.take();
        self.state
            .mcp_registry
            .unregister_provider("unbound-app.ui-control");
    }
}

/// 纯服务无头宿主（`--headless=service` / `UNBOUND_HEADLESS=service`）：
/// 不创建 [`AppRuntime`] 或任何 UI 树与帧循环，仅托管 [`ControlPlaneGateway`]、
/// `custom_commands` 与并发无锁 `gateway_extension`，阻塞等待退出信号后干净退出并清理发现清单。
pub fn run_headless_service_host(
    config: ControlPlaneConfig,
    custom_commands: Vec<ControlCommandSpec>,
    gateway_extension: Option<GatewayExtensionCallback>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()> {
    signal::install_graceful_shutdown_handler();
    let config = config
        .with_headless(true)
        .with_test_injectors(true)
        .with_policy(ControlPlanePolicy::Enabled);
    let gateway = ControlPlaneGateway::start(config)?;
    if !custom_commands.is_empty() {
        gateway.register_custom_commands(custom_commands);
    }
    if let Some(ext) = gateway_extension {
        gateway.set_gateway_extension(ext);
    }

    while !signal::is_shutdown_requested(stop_signal.as_ref()) {
        std::thread::sleep(Duration::from_millis(16));
    }

    drop(gateway);
    Ok(())
}

/// 单窗无头宿主每帧回调类型别名。
pub type HeadlessFrameCallback<A> = Box<dyn FnMut(&mut AppRuntime<A>)>;

/// 单窗无头宿主扩展钩子配置（供运行器自动分流与高级调用方复用）。
pub struct HeadlessSingleWindowHooks<A: Application> {
    /// 单窗绑定的宿主能力集（默认 `HostCapabilities::desktop_app()`）。
    pub host_capabilities: crate::host_capabilities::HostCapabilities,
    /// 每帧步进前执行的宿主回调（与 `WindowedRunOptions::with_frame_callback` 同构）。
    pub on_frame: Option<HeadlessFrameCallback<A>>,
    /// UI 线程 `app.*` 控制面扩展处理器。
    pub extension: Option<ExtensionCallback<A>>,
    /// 可选自定义截图回调。
    pub screenshot: Option<ScreenshotCallback<A>>,
    /// 应用级自定义控制面业务命令元信息。
    pub custom_commands: Vec<ControlCommandSpec>,
    /// 并发无锁后台网关扩展处理器。
    pub gateway_extension: Option<GatewayExtensionCallback>,
    /// 若为 `Some(n)` 则进入无头冒烟自检模式（`--headless-smoke`），步进 `n` 帧并校验基础不变量后退出。
    pub smoke_frames: Option<u32>,
}

impl<A: Application> Default for HeadlessSingleWindowHooks<A> {
    fn default() -> Self {
        Self {
            host_capabilities: crate::host_capabilities::HostCapabilities::desktop_app(),
            on_frame: None,
            extension: None,
            screenshot: None,
            custom_commands: Vec::new(),
            gateway_extension: None,
            smoke_frames: None,
        }
    }
}

/// 严格按宿主策略与 Kill Switch 启动无头控制面网关：
/// 绝不将 [`ControlPlanePolicy::Disabled`] 静默覆写为 `Enabled`。
fn start_headless_control_gateway(
    config: ControlPlaneConfig,
    offscreen: bool,
) -> std::io::Result<ControlPlaneGateway> {
    if config.policy == ControlPlanePolicy::Disabled {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "control plane disabled by host policy",
        ));
    }
    let mut cfg = config.with_headless(true).with_test_injectors(true);
    if offscreen {
        cfg = cfg.with_offscreen(true);
    }
    // 仅在策略允许（非 Disabled）时启用网关；Kill Switch 仍由 ControlPlaneGateway::start 内部最高优先级裁决。
    if cfg.policy == ControlPlanePolicy::Auto && !cfg.should_enable() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "control plane disabled by kill switch or runtime policy",
        ));
    }
    ControlPlaneGateway::start(cfg)
}

/// 在无窗口后台宿主模式下运行 [`Application`] 并托管控制面网关（`<app> --headless --ctl`）。
///
/// 当 `config.offscreen == true` 且启用 `offscreen` 特性时，自动在无 OS 窗口与交换链的条件下
/// 复用离屏 Vulkan 渲染管线（无硬件 GPU 时自动回退 Lavapipe/SwiftShader），响应单窗与 `--desktop` 截屏。
pub fn run_headless_control_host<A: Application>(
    app: A,
    config: ControlPlaneConfig,
    width: u32,
    height: u32,
    extension: Option<ExtensionCallback<A>>,
    screenshot: Option<ScreenshotCallback<A>>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()> {
    run_headless_control_host_with_hooks(
        app,
        config,
        width,
        height,
        HeadlessSingleWindowHooks {
            extension,
            screenshot,
            ..HeadlessSingleWindowHooks::default()
        },
        stop_signal,
    )
}

/// 带完整帧回调、自定义命令与冒烟模式支持的单窗无头宿主入口。
pub fn run_headless_control_host_with_hooks<A: Application>(
    app: A,
    config: ControlPlaneConfig,
    width: u32,
    height: u32,
    mut hooks: HeadlessSingleWindowHooks<A>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()> {
    if config.offscreen {
        #[cfg(feature = "offscreen")]
        {
            return run_headless_offscreen_control_host(
                app,
                config,
                width,
                height,
                hooks,
                stop_signal,
            );
        }
        #[cfg(not(feature = "offscreen"))]
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "offscreen rendering requires the `offscreen` feature",
            ));
        }
    }

    let w = width.max(1);
    let h = height.max(1);
    let mut runtime = AppRuntime::with_host_capabilities(
        app,
        Vec2::new(w as f32, h as f32),
        hooks.host_capabilities,
    );

    if let Some(smoke_frames) = hooks.smoke_frames {
        let frames = smoke_frames.max(1);
        for _ in 0..frames {
            if let Some(ref mut cb) = hooks.on_frame {
                cb(&mut runtime);
            }
            let _ = runtime.tick(1.0 / 60.0);
            let _ = runtime.frame(0.0);
        }
        verify_smoke_runtime(&runtime)?;
        return Ok(());
    }

    signal::install_graceful_shutdown_handler();
    let gateway = start_headless_control_gateway(config, false)?;
    if !hooks.custom_commands.is_empty() {
        gateway.register_custom_commands(hooks.custom_commands);
    }
    if let Some(gw_ext) = hooks.gateway_extension {
        gateway.set_gateway_extension(gw_ext);
    }
    let handle = gateway.register_window(WindowSummary {
        id: 1,
        title: "Headless Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: w,
        height: h,
    });

    if let Some(ref mut cb) = hooks.on_frame {
        cb(&mut runtime);
    }
    let _ = runtime.tick(1.0 / 60.0);
    let _ = runtime.frame(0.0);

    let mut ext = hooks.extension;
    let mut shot = hooks.screenshot;

    loop {
        if signal::is_shutdown_requested(stop_signal.as_ref()) {
            break;
        }
        let mut step_repro = Vec::new();
        handle.drain(
            &mut runtime,
            1,
            ext.as_mut(),
            shot.as_mut(),
            Some(&mut step_repro),
        );
        gateway.record_repro_steps(step_repro);
        let phys = runtime.context().physical_viewport();
        gateway.update_window(WindowSummary {
            id: 1,
            title: "Headless Main".to_owned(),
            is_main: true,
            is_focused: true,
            width: phys.x.round().max(1.0) as u32,
            height: phys.y.round().max(1.0) as u32,
        });
        if !handle.has_active_gesture() {
            if let Some(ref mut cb) = hooks.on_frame {
                cb(&mut runtime);
            }
            let _ = runtime.tick(1.0 / 60.0);
            let _ = runtime.frame(0.0);
        }
        if drain_single_window_control_host_should_exit(&mut runtime) {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }

    runtime.invoke_on_app_exit();
    Ok(())
}

/// 排空单窗无头控制面宿主的窗口命令并按 `WindowClosePolicy` 仲裁是否退出。
///
/// `WindowCommand::Close` 与 `WindowCommand::ExitApp` 为已裁决的强制退出命令；`WindowCommand::RequestClose` 复用
/// `decide_window_close` + `request_close_outcome()` + 同帧防重入闭环，仅在策略裁决退出、
/// 应用显式发出 `WindowCommand::Close` / `WindowCommand::ExitApp`、或非 `Custom` 策略下应用未返回 `Propagation::Stop`
/// 且未自行关闭/隐藏时触发 `on_app_exit` 并返回 `true`。
fn drain_single_window_control_host_should_exit<A: Application>(
    runtime: &mut AppRuntime<A>,
) -> bool {
    let should_exit = drain_single_window_control_host_commands(runtime, true).0;
    if should_exit {
        runtime.invoke_on_app_exit();
    }
    should_exit
}

fn drain_single_window_control_host_commands<A: Application>(
    runtime: &mut AppRuntime<A>,
    allow_request_close: bool,
) -> (bool, bool) {
    struct ControlHostCommandAdapter<'a, A: Application> {
        runtime: &'a mut AppRuntime<A>,
    }

    impl<A: Application> crate::window_host_core::WindowCommandHost
        for ControlHostCommandAdapter<'_, A>
    {
        fn drain_commands(&mut self) -> Vec<crate::WindowCommand> {
            self.runtime.drain_window_commands()
        }

        fn dispatch_command(
            &mut self,
            cmd: crate::WindowCommand,
        ) -> crate::window_host_core::CommandStepOutcome {
            match cmd {
                crate::WindowCommand::Close | crate::WindowCommand::ExitApp => {
                    crate::window_host_core::CommandStepOutcome::exit()
                }
                crate::WindowCommand::SetVisible(false)
                | crate::WindowCommand::HideAfterCleanPresent
                | crate::WindowCommand::HideAfterImmediateCloak => {
                    crate::window_host_core::CommandStepOutcome::handled_close_or_hide(None)
                }
                _ => crate::window_host_core::CommandStepOutcome::NONE,
            }
        }

        fn begin_request_close(&mut self) -> crate::window_host_core::RequestCloseActionResult {
            let policy = self.runtime.window_close_policy();
            match crate::decide_window_close(policy, 1, self.runtime.has_live_tray()) {
                crate::CloseAction::HideToTray => {
                    crate::window_host_core::RequestCloseActionResult::HiddenToTray {
                        explicit_visible: None,
                    }
                }
                crate::CloseAction::Exit => {
                    crate::window_host_core::RequestCloseActionResult::Exit { exit_now: true }
                }
                crate::CloseAction::DispatchToApp => {
                    let outcome = self.runtime.request_close_outcome();
                    crate::window_host_core::RequestCloseActionResult::Dispatched {
                        policy,
                        stopped: outcome.propagation == crate::Propagation::Stop,
                    }
                }
            }
        }

        fn apply_fallback_close(&mut self) -> bool {
            true
        }
    }

    let mut adapter = ControlHostCommandAdapter { runtime };
    let outcome =
        crate::window_host_core::dispatch_window_commands(&mut adapter, allow_request_close);
    (outcome.should_exit, outcome.handled_close_or_hide)
}

/// 校验无头冒烟自检模式下单窗运行时的基础不变量（视口有效且语义树快照可正常构建）。
fn verify_smoke_runtime<A: Application>(runtime: &AppRuntime<A>) -> std::io::Result<()> {
    let phys = runtime.context().physical_viewport();
    if phys.x < 1.0 || phys.y < 1.0 {
        return Err(std::io::Error::other(format!(
            "headless smoke check failed: invalid viewport {}x{}",
            phys.x, phys.y
        )));
    }
    let tree = snapshot_tree(runtime.semantics());
    if tree.nodes.is_empty() {
        return Err(std::io::Error::other(
            "headless smoke check failed: semantic tree is empty",
        ));
    }
    Ok(())
}

/// 单窗无头离屏 Vulkan 控制面宿主实现（`offscreen` 特性下启用）。
///
/// 离屏 Vulkan 初始化失败时直接返回 `Err`，严禁静默降级至 L2。
#[cfg(feature = "offscreen")]
fn run_headless_offscreen_control_host<A: Application>(
    app: A,
    config: ControlPlaneConfig,
    width: u32,
    height: u32,
    mut hooks: HeadlessSingleWindowHooks<A>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()> {
    use crate::testing::{DesktopWindowCompositeEntry, OffscreenTestHarness};

    let w = width.max(1);
    let h = height.max(1);
    let mut harness =
        OffscreenTestHarness::try_new_with_host_capabilities(app, w, h, hooks.host_capabilities)
            .map_err(|err| std::io::Error::other(format!("offscreen Vulkan init failed: {err}")))?;

    if let Some(smoke_frames) = hooks.smoke_frames {
        let frames = smoke_frames.max(1);
        for _ in 0..frames {
            if let Some(ref mut cb) = hooks.on_frame {
                cb(harness.runtime_mut());
            }
            let _ = harness
                .render_frame(1.0 / 60.0)
                .map_err(std::io::Error::other)?;
        }
        verify_smoke_runtime(harness.runtime())?;
        return Ok(());
    }

    signal::install_graceful_shutdown_handler();
    if let Some(ref mut cb) = hooks.on_frame {
        cb(harness.runtime_mut());
    }
    let initial_frame = harness.render_frame(0.0).map_err(std::io::Error::other)?;
    let latest_frame = Arc::new(Mutex::new(initial_frame));

    let gateway = start_headless_control_gateway(config, true)?;
    if !hooks.custom_commands.is_empty() {
        gateway.register_custom_commands(hooks.custom_commands);
    }
    if let Some(gw_ext) = hooks.gateway_extension {
        gateway.set_gateway_extension(gw_ext);
    }
    let handle = gateway.register_window(WindowSummary {
        id: 1,
        title: "Headless Offscreen Main".to_owned(),
        is_main: true,
        is_focused: true,
        width: w,
        height: h,
    });

    let (desktop_tx, desktop_rx) = std::sync::mpsc::channel::<
        std::sync::mpsc::Sender<Result<(u32, u32, Vec<u8>, DesktopCompositeMetadata), String>>,
    >();
    let desktop_tx_shared = Mutex::new(desktop_tx);
    gateway.set_desktop_screenshot(Arc::new(move || {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        {
            let sender = desktop_tx_shared
                .lock()
                .map_err(|_| "desktop screenshot channel poisoned".to_owned())?;
            sender
                .send(reply_tx)
                .map_err(|_| "headless offscreen host is no longer running".to_owned())?;
        }
        reply_rx
            .recv_timeout(bridge::DEFAULT_BRIDGE_TIMEOUT)
            .map_err(|_| "desktop screenshot request timed out".to_owned())?
    }));

    let mut current_phys_size = (w, h);
    let mut current_scale_bits = harness.runtime().context().effective_scale().to_bits();
    let mut ext = hooks.extension;
    let mut shot: Option<ScreenshotCallback<A>> = match hooks.screenshot {
        Some(custom) => Some(custom),
        None => {
            let frame_ref = Arc::clone(&latest_frame);
            Some(Box::new(move |_rt| {
                let guard = frame_ref
                    .lock()
                    .map_err(|_| "offscreen frame buffer lock poisoned".to_owned())?;
                Ok((guard.width, guard.height, guard.rgba.clone()))
            }))
        }
    };

    loop {
        if signal::is_shutdown_requested(stop_signal.as_ref()) {
            break;
        }

        let mut step_repro = Vec::new();
        handle.drain(
            harness.runtime_mut(),
            1,
            ext.as_mut(),
            shot.as_mut(),
            Some(&mut step_repro),
        );
        let had_mutating_step = !step_repro.is_empty();
        gateway.record_repro_steps(step_repro);

        let phys = harness.runtime().context().physical_viewport();
        let next_phys = (
            phys.x.round().max(1.0) as u32,
            phys.y.round().max(1.0) as u32,
        );
        let next_scale_bits = harness.runtime().context().effective_scale().to_bits();
        if next_phys != current_phys_size || next_scale_bits != current_scale_bits {
            let resize_ok = if next_phys != current_phys_size {
                harness
                    .resize_renderer_only(next_phys.0, next_phys.1)
                    .is_ok()
            } else {
                true
            };
            if resize_ok {
                current_phys_size = next_phys;
                current_scale_bits = next_scale_bits;
                if let Ok(img) = harness.render_frame(0.0)
                    && let Ok(mut guard) = latest_frame.lock()
                {
                    *guard = img;
                }
            }
            gateway.update_window(WindowSummary {
                id: 1,
                title: "Headless Offscreen Main".to_owned(),
                is_main: true,
                is_focused: true,
                width: next_phys.0,
                height: next_phys.1,
            });
        }

        if !handle.has_active_gesture() {
            if let Some(ref mut cb) = hooks.on_frame {
                cb(harness.runtime_mut());
            }
            if let Ok(img) = harness.render_frame(1.0 / 60.0)
                && let Ok(mut guard) = latest_frame.lock()
            {
                *guard = img;
            }
        } else if had_mutating_step
            && let Ok(img) = harness.render_frame(0.0)
            && let Ok(mut guard) = latest_frame.lock()
        {
            *guard = img;
        }

        while let Ok(reply_tx) = desktop_rx.try_recv() {
            let res = harness.render_frame(0.0).map(|img| {
                if let Ok(mut guard) = latest_frame.lock() {
                    *guard = img.clone();
                }
                let meta = DesktopCompositeMetadata {
                    canvas_width: img.width,
                    canvas_height: img.height,
                    origin_x: 0,
                    origin_y: 0,
                    windows: vec![DesktopWindowCompositeEntry {
                        id: 1,
                        title: "Headless Offscreen Main".to_owned(),
                        role: "standard".to_owned(),
                        purpose: "main".to_owned(),
                        bounds: [0, 0, img.width as i32, img.height as i32],
                        canvas_rect: [0, 0, img.width, img.height],
                        visible: true,
                        z_index: 0,
                    }],
                };
                (img.width, img.height, img.rgba, meta)
            });
            let _ = reply_tx.send(res);
        }

        if drain_single_window_control_host_should_exit(harness.runtime_mut()) {
            break;
        }
        if !had_mutating_step {
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    harness.runtime_mut().invoke_on_app_exit();
    Ok(())
}

/// 多窗无头宿主钩子与冒烟模式配置（与 [`crate::MultiWindowConfig`] 100% 同构）。
pub struct HeadlessMultiWindowHooks<A: Application> {
    /// 主窗绑定的宿主能力集（默认 `HostCapabilities::desktop_app()`）。
    pub host_capabilities: crate::host_capabilities::HostCapabilities,
    /// 每帧渲染前钩子（与桌面多窗路径复用同一份 `BeforeRenderHook`）。
    pub on_before_render: Option<crate::multi_window::BeforeRenderHook<A>>,
    /// 每帧渲染前受管上下文钩子（与桌面多窗路径复用同一份 `BeforeRenderContextHook`）。
    pub on_before_render_context: Option<crate::multi_window::BeforeRenderContextHook<A>>,
    /// 多窗口共享的 UI 主线程 `app.*` 控制面扩展处理器。
    pub control_extension: Option<ExtensionCallback<A>>,
    /// 应用级自定义控制面业务命令元信息。
    pub custom_commands: Vec<ControlCommandSpec>,
    /// 并发无锁后台网关扩展处理器。
    pub gateway_extension: Option<GatewayExtensionCallback>,
    /// 宿主就绪后、首帧步进前的一次性测试钩子。
    #[expect(
        clippy::type_complexity,
        reason = "boxed FnMut virtual desktop harness hook"
    )]
    pub on_harness_ready: Option<Box<dyn FnMut(&mut VirtualDesktopHarness<A>)>>,
    /// 若为 `Some(n)` 则进入无头冒烟自检模式（`--headless-smoke`），步进 `n` 帧并校验基础不变量后退出。
    pub smoke_frames: Option<u32>,
}

impl<A: Application> Default for HeadlessMultiWindowHooks<A> {
    fn default() -> Self {
        Self {
            host_capabilities: crate::host_capabilities::HostCapabilities::desktop_app(),
            on_before_render: None,
            on_before_render_context: None,
            control_extension: None,
            custom_commands: Vec::new(),
            gateway_extension: None,
            on_harness_ready: None,
            smoke_frames: None,
        }
    }
}

/// 在无窗口多窗协调器宿主模式下运行 [`Application`] 并托管控制面网关。
///
/// 当 `config.offscreen == true` 且启用 `offscreen` 特性时，复用 [`VirtualDesktopHarness`]
/// 在不创建任何 OS 窗口与交换链的情况下真实渲染单窗 RGBA/PNG 与多窗 Z 序虚拟桌面合成图
/// （无硬件 GPU 时自动走 Lavapipe/SwiftShader 回退）。
#[allow(clippy::type_complexity)]
pub fn run_headless_multi_window_control_host<A, F>(
    primary_config: WindowConfig,
    factory: F,
    config: ControlPlaneConfig,
    on_harness_ready: Option<Box<dyn FnMut(&mut VirtualDesktopHarness<A>)>>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()>
where
    A: Application,
    F: MultiWindowFactory<A> + 'static,
{
    run_headless_multi_window_host_with_hooks(
        primary_config,
        factory,
        config,
        HeadlessMultiWindowHooks {
            on_harness_ready,
            ..HeadlessMultiWindowHooks::default()
        },
        stop_signal,
    )
}

/// 带完整 `MultiWindowConfig` 钩子（`on_before_render` / `control_extension` / `custom_commands` /
/// `gateway_extension`）与冒烟自检模式支持的多窗无头宿主入口（ADR-0082）。
pub fn run_headless_multi_window_host_with_hooks<A, F>(
    primary_config: WindowConfig,
    factory: F,
    config: ControlPlaneConfig,
    mut hooks: HeadlessMultiWindowHooks<A>,
    stop_signal: Option<Arc<AtomicBool>>,
) -> std::io::Result<()>
where
    A: Application,
    F: MultiWindowFactory<A> + 'static,
{
    #[cfg(not(feature = "offscreen"))]
    if config.offscreen {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "offscreen rendering requires the `offscreen` feature",
        ));
    }

    #[cfg(feature = "offscreen")]
    let offscreen_enabled = config.offscreen;

    #[cfg(feature = "offscreen")]
    let mut harness = if offscreen_enabled {
        VirtualDesktopHarness::try_new_offscreen_with_host(
            primary_config,
            hooks.host_capabilities,
            factory,
        )
        .map_err(|err| std::io::Error::other(format!("offscreen Vulkan init failed: {err}")))?
    } else {
        VirtualDesktopHarness::new_with_host(primary_config, hooks.host_capabilities, factory)
    };

    #[cfg(not(feature = "offscreen"))]
    let mut harness =
        VirtualDesktopHarness::new_with_host(primary_config, hooks.host_capabilities, factory);

    // 100% 复用桌面路径的 `on_before_render` 钩子。
    harness.coordinator_mut().on_before_render = hooks.on_before_render;
    harness.coordinator_mut().on_before_render_context = hooks.on_before_render_context;

    if let Some(ref mut setup) = hooks.on_harness_ready {
        setup(&mut harness);
    }

    if let Some(smoke_frames) = hooks.smoke_frames {
        let frames = smoke_frames.max(1);
        for _ in 0..frames {
            let _ = harness.step_frame(1.0 / 60.0);
        }
        let primary_id = harness.primary_window_id();
        if harness.window_ids().is_empty() {
            return Err(std::io::Error::other(
                "headless smoke check failed: no active windows remained",
            ));
        }
        #[cfg(feature = "offscreen")]
        if offscreen_enabled {
            let _ = harness
                .render_window(primary_id)
                .map_err(std::io::Error::other)?;
        }
        let primary_rt = harness.runtime(primary_id).ok_or_else(|| {
            std::io::Error::other("headless smoke check failed: primary window runtime missing")
        })?;
        verify_smoke_runtime(primary_rt)?;
        return Ok(());
    }

    signal::install_graceful_shutdown_handler();
    let _ = harness.step_frame(1.0 / 60.0);

    let gateway = start_headless_control_gateway(config, false)?;
    if !hooks.custom_commands.is_empty() {
        gateway.register_custom_commands(hooks.custom_commands);
    }
    if let Some(gw_ext) = hooks.gateway_extension {
        gateway.set_gateway_extension(gw_ext);
    }

    let (desktop_tx, desktop_rx) = std::sync::mpsc::channel::<
        std::sync::mpsc::Sender<Result<(u32, u32, Vec<u8>, DesktopCompositeMetadata), String>>,
    >();
    let desktop_tx_shared = Mutex::new(desktop_tx);
    gateway.set_desktop_screenshot(Arc::new(move || {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        {
            let sender = desktop_tx_shared
                .lock()
                .map_err(|_| "desktop screenshot channel poisoned".to_owned())?;
            sender
                .send(reply_tx)
                .map_err(|_| "headless multi-window host is no longer running".to_owned())?;
        }
        reply_rx
            .recv_timeout(bridge::DEFAULT_BRIDGE_TIMEOUT)
            .map_err(|_| "desktop screenshot request timed out".to_owned())?
    }));

    let mut handles: HashMap<u64, ControlBridgeHandle> = HashMap::new();
    #[cfg(feature = "offscreen")]
    let mut cached_frames: HashMap<u64, Arc<Mutex<crate::testing::RgbaImage>>> = HashMap::new();
    let mut control_ext = hooks.control_extension;

    sync_virtual_desktop_windows(&gateway, &harness, &mut handles);
    #[cfg(feature = "offscreen")]
    if offscreen_enabled {
        refresh_virtual_desktop_frames(&mut harness, &mut cached_frames);
    }

    loop {
        if signal::is_shutdown_requested(stop_signal.as_ref()) {
            break;
        }

        sync_virtual_desktop_windows(&gateway, &harness, &mut handles);
        let window_ids = harness.window_ids();
        let mut had_mutating_step = false;

        for win_id in &window_ids {
            let Some(handle) = handles.get(&win_id.0) else {
                continue;
            };
            let mut step_repro = Vec::new();

            #[cfg(feature = "offscreen")]
            let mut shot_cb: Option<ScreenshotCallback<A>> = if offscreen_enabled {
                cached_frames.get(&win_id.0).map(|frame_ref| {
                    let frame_clone = Arc::clone(frame_ref);
                    Box::new(move |_rt: &mut AppRuntime<A>| {
                        let guard = frame_clone
                            .lock()
                            .map_err(|_| "offscreen frame buffer lock poisoned".to_owned())?;
                        Ok((guard.width, guard.height, guard.rgba.clone()))
                    }) as ScreenshotCallback<A>
                })
            } else {
                None
            };

            #[cfg(not(feature = "offscreen"))]
            let mut shot_cb: Option<ScreenshotCallback<A>> = None;

            if let Some(ctx) = harness.coordinator_mut().registry_mut().get_mut(*win_id) {
                handle.drain(
                    &mut ctx.runtime,
                    win_id.0,
                    control_ext.as_mut(),
                    shot_cb.as_mut(),
                    Some(&mut step_repro),
                );
                let phys = ctx.runtime.context().physical_viewport();
                let next_w = phys.x.round().max(1.0) as u32;
                let next_h = phys.y.round().max(1.0) as u32;
                let mut bounds = ctx.outer_bounds();
                if bounds.width != next_w || bounds.height != next_h {
                    bounds.width = next_w;
                    bounds.height = next_h;
                    ctx.set_outer_bounds(bounds);
                    had_mutating_step = true;
                }
            }
            if !step_repro.is_empty() {
                had_mutating_step = true;
            }
            gateway.record_repro_steps(step_repro);
        }

        let _ = harness.pump_pending_windows();
        sync_virtual_desktop_windows(&gateway, &harness, &mut handles);

        let any_active_gesture = handles
            .values()
            .any(ControlBridgeHandle::has_active_gesture);
        if !any_active_gesture {
            let _ = harness.step_frame(1.0 / 60.0);
            sync_virtual_desktop_windows(&gateway, &harness, &mut handles);
        }

        #[cfg(feature = "offscreen")]
        if offscreen_enabled && (!any_active_gesture || had_mutating_step) {
            refresh_virtual_desktop_frames(&mut harness, &mut cached_frames);
        }
        #[cfg(not(feature = "offscreen"))]
        let _ = had_mutating_step;

        while let Ok(reply_tx) = desktop_rx.try_recv() {
            #[cfg(feature = "offscreen")]
            let res = if offscreen_enabled {
                harness.render_desktop_composite().map(|comp| {
                    (
                        comp.image.width,
                        comp.image.height,
                        comp.image.rgba,
                        comp.metadata,
                    )
                })
            } else {
                Err(
                    "desktop screenshot requires offscreen mode (`ControlPlaneConfig::with_offscreen(true)`)"
                        .to_owned(),
                )
            };
            #[cfg(not(feature = "offscreen"))]
            let res: Result<(u32, u32, Vec<u8>, DesktopCompositeMetadata), String> = Err(
                "desktop screenshot requires the `offscreen` feature and offscreen mode".to_owned(),
            );
            let _ = reply_tx.send(res);
        }

        if harness.window_ids().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }

    Ok(())
}

/// 将 [`VirtualDesktopHarness`] 中的全部存活窗口同步注册/更新到控制面网关。
fn sync_virtual_desktop_windows<A: Application>(
    gateway: &ControlPlaneGateway,
    harness: &VirtualDesktopHarness<A>,
    handles: &mut HashMap<u64, ControlBridgeHandle>,
) {
    let alive: Vec<WindowId> = harness.window_ids();
    let stale: Vec<u64> = handles
        .keys()
        .copied()
        .filter(|id| !alive.contains(&WindowId(*id)))
        .collect();
    for id in stale {
        handles.remove(&id);
        gateway.unregister_window(id);
    }

    let primary_id = harness.primary_window_id();
    let focused_id = harness.coordinator().focused_window_id();
    for win_id in alive {
        let title = harness
            .coordinator()
            .registry()
            .get(win_id)
            .map(|ctx| ctx.config.title.clone())
            .unwrap_or_else(|| format!("Window {}", win_id.0));
        let bounds = harness.coordinator().outer_bounds(win_id);
        let summary = WindowSummary {
            id: win_id.0,
            title,
            is_main: win_id == primary_id,
            is_focused: focused_id == Some(win_id),
            width: bounds.map_or(1, |b| b.width.max(1)),
            height: bounds.map_or(1, |b| b.height.max(1)),
        };
        match handles.entry(win_id.0) {
            std::collections::hash_map::Entry::Occupied(_) => {
                gateway.update_window(summary);
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                let handle = gateway.register_window(summary);
                slot.insert(handle);
            }
        }
    }
}

/// 在离屏模式下刷新所有存活窗口的缓存 RGBA 帧，供单窗 `/screenshot` 零等待回读。
#[cfg(feature = "offscreen")]
fn refresh_virtual_desktop_frames<A: Application>(
    harness: &mut VirtualDesktopHarness<A>,
    cached_frames: &mut HashMap<u64, Arc<Mutex<crate::testing::RgbaImage>>>,
) {
    let alive: Vec<WindowId> = harness.window_ids();
    cached_frames.retain(|id, _| alive.contains(&WindowId(*id)));
    for win_id in alive {
        if let Ok(img) = harness.render_window(win_id) {
            if let Some(slot) = cached_frames.get(&win_id.0) {
                if let Ok(mut guard) = slot.lock() {
                    *guard = img;
                }
            } else {
                cached_frames.insert(win_id.0, Arc::new(Mutex::new(img)));
            }
        }
    }
}

#[cfg(test)]
mod render_mcp_1502_tests;

#[cfg(test)]
mod app_exit_control_host_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::drain_single_window_control_host_should_exit;
    use crate::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
        WindowClosePolicy, WindowCommand,
    };

    struct ControlHostExitApp {
        exit_count: Arc<AtomicUsize>,
    }

    impl Application for ControlHostExitApp {
        type State = ();

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            ctx.set_window_close_policy(WindowClosePolicy::HideToTray);
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}

        fn on_app_exit(&mut self, _state: &mut Self::State, ctx: &mut AppContext) {
            self.exit_count.fetch_add(1, Ordering::SeqCst);
            ctx.exit_app();
            ctx.push_window_command(WindowCommand::Close);
        }
    }

    #[test]
    fn single_window_control_host_exit_app_invokes_hook_once_and_drains_reentrant_commands() {
        let exit_count = Arc::new(AtomicUsize::new(0));
        let mut runtime = AppRuntime::new(
            ControlHostExitApp {
                exit_count: Arc::clone(&exit_count),
            },
            unbound_math::Vec2::new(800.0, 600.0),
        );
        runtime.exit_app();
        assert!(drain_single_window_control_host_should_exit(&mut runtime));
        assert_eq!(exit_count.load(Ordering::SeqCst), 1);
        assert!(runtime.drain_window_commands().is_empty());

        // 幂等性校验：再次触发不会重复执行 on_app_exit。
        runtime.invoke_on_app_exit();
        assert_eq!(exit_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn apply_launch_options_never_overrides_disabled_policy_and_respects_headless_routing() {
        use super::ControlPlaneConfig;
        use crate::control_plane_types::ControlPlanePolicy;
        use crate::host_capabilities::HostCapabilities;
        use crate::launch::{LaunchMode, LaunchOptions};

        let headless_launch = LaunchOptions {
            mode: LaunchMode::HeadlessUi,
            ctl: true,
            ..LaunchOptions::default()
        };

        // Disabled 策略绝不被 --headless 或 --ctl 静默覆写
        let disabled_cfg = ControlPlaneConfig::default()
            .with_policy(ControlPlanePolicy::Disabled)
            .apply_launch_options(headless_launch);
        assert_eq!(disabled_cfg.policy, ControlPlanePolicy::Disabled);

        // allow_headless_routing = false 且无 --ctl 时，无头参数不升级 Auto 策略
        let headless_only = LaunchOptions {
            mode: LaunchMode::HeadlessUi,
            ..LaunchOptions::default()
        };
        let no_headless_caps = HostCapabilities::bare_surface().with_allow_headless_routing(false);
        let cfg_no_headless = ControlPlaneConfig::default()
            .apply_launch_options_for_host(headless_only, &no_headless_caps);
        assert_eq!(cfg_no_headless.policy, ControlPlanePolicy::Auto);
        assert!(!cfg_no_headless.headless);

        // allow_headless_routing = true 且 Auto 策略时，无头参数升级为 Enabled
        let default_bare_caps = HostCapabilities::bare_surface();
        let cfg_bare_headless = ControlPlaneConfig::default()
            .apply_launch_options_for_host(headless_only, &default_bare_caps);
        assert_eq!(cfg_bare_headless.policy, ControlPlanePolicy::Enabled);
        assert!(cfg_bare_headless.headless);

        // Disabled + allow_headless_routing = true 依然保持 Disabled
        let disabled_caps = HostCapabilities::bare_surface()
            .with_control_plane_policy(ControlPlanePolicy::Disabled);
        let cfg_disabled = ControlPlaneConfig::default()
            .apply_launch_options_for_host(headless_launch, &disabled_caps);
        assert_eq!(cfg_disabled.policy, ControlPlanePolicy::Disabled);
    }
}
