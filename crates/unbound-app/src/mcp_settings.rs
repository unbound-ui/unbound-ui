//! 原生 MCP（Model Context Protocol）设置模块契约、数据结构与 Win11 设置卡片构建器。
//!
//! 为所有基于 `unbound-app` 的桌面应用提供开箱即用的 MCP 服务治理契约：
//! - 传输模式与网络暴露边界（关闭、仅 `stdio`、本机回环 HTTP/SSE、跨设备固定端口 + 持久化高熵 Bearer Token）；
//! - 分级权限开关（`ReadOnly` 默认开启，`Write` / `UiControl` / `Admin` 默认关闭且需用户显式开启）；
//! - 持久化 Bearer Token 生成、轮换与多客户端配置片段导出；
//! - 上层业务 [`ToolProvider`]、自定义 [`McpCapabilityTier`] 与 [`ToolCallGuard`] 隐私守卫扩展钩子；
//! - 基于 `crate::settings` 的可嵌入 Win11 设置卡片构建器 [`build_mcp_settings_section`]。

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use unbound_icons::FluentIcon;
use unbound_mcp::{
    McpCapabilityTier, McpDispatcher, McpHttpConfig, McpHttpServer, McpPolicy, McpPolicyStore,
    McpToolRegistry, NetworkExposureMode, ServerInfo, TokenStore, ToolCallGuard, ToolProvider,
};
use unbound_widgets::{ButtonDesc, ButtonVariant, SwitchDesc};

use crate::{ViewBuilder, mix_key};

/// 跨设备固定端口模式下的默认 MCP HTTP/SSE 监听端口。
pub const DEFAULT_MCP_HTTP_PORT: u16 = 18420;

/// MCP 服务传输模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportMode {
    /// 彻底关闭外部 HTTP/SSE 监听。
    Disabled,
    /// 仅允许通过子进程 `stdio` 桥接访问，不开放任何网络端口。
    StdioOnly,
    /// 仅监听本机回环 `127.0.0.1` HTTP/SSE 端点（默认安全传输模式）。
    #[default]
    LoopbackHttp,
    /// 跨设备局域网 / Tailscale 固定端口监听，强制启用持久化高熵 Bearer Token 鉴权。
    CrossDeviceHttp,
}

impl McpTransportMode {
    /// 返回稳定协议标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::StdioOnly => "stdio_only",
            Self::LoopbackHttp => "loopback_http",
            Self::CrossDeviceHttp => "cross_device_http",
        }
    }

    /// 转换为 `unbound-mcp` 底层网络暴露模式。
    #[must_use]
    pub const fn exposure_mode(self) -> NetworkExposureMode {
        match self {
            Self::CrossDeviceHttp => NetworkExposureMode::CrossDevice,
            Self::Disabled | Self::StdioOnly | Self::LoopbackHttp => {
                NetworkExposureMode::LoopbackOnly
            }
        }
    }

    /// 当前模式是否需要启动内置 HTTP/SSE 服务端。
    #[must_use]
    pub const fn uses_http_server(self) -> bool {
        matches!(self, Self::LoopbackHttp | Self::CrossDeviceHttp)
    }
}

/// 单个 MCP 权限档位在设置界面中的声明元数据。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCapabilityToggle {
    /// 对应的底层权限档位或业务 Scope。
    pub tier: McpCapabilityTier,
    /// 面向用户的可读名称（英文）。
    pub label: String,
    /// 权限用途与风险提示说明（英文）。
    pub description: String,
    /// 默认是否开启。
    pub enabled_by_default: bool,
    /// 是否属于高危敏感档位（UI 可据此显示警示语义）。
    pub high_risk: bool,
}

impl McpCapabilityToggle {
    /// 创建业务自定义权限档位开关描述（默认关闭）。
    #[must_use]
    pub fn custom(
        scope: impl Into<String>,
        label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            tier: McpCapabilityTier::custom(scope),
            label: label.into(),
            description: description.into(),
            enabled_by_default: false,
            high_risk: false,
        }
    }

    /// 标记默认开启状态。
    #[must_use]
    pub const fn with_default_enabled(mut self, enabled: bool) -> Self {
        self.enabled_by_default = enabled;
        self
    }

    /// 标记高危风险提示。
    #[must_use]
    pub const fn with_high_risk(mut self, high_risk: bool) -> Self {
        self.high_risk = high_risk;
        self
    }
}

const fn default_true() -> bool {
    true
}

const fn default_mcp_port() -> u16 {
    DEFAULT_MCP_HTTP_PORT
}

fn default_bind_host() -> String {
    "127.0.0.1".to_owned()
}

/// 可持久化序列化的原生 MCP 设置配置模型。
///
/// 默认安全策略：
/// - `enabled = false`（需用户显式启用）；
/// - `transport = LoopbackHttp`（默认关闭跨设备暴露）；
/// - `read_only_enabled = true`，`write_enabled = false`，`ui_control_enabled = false`，`admin_enabled = false`；
/// - `UiControlToolProvider` 默认关闭，必须由用户显式开启 `ui_control_enabled` 后才对外可见且可调用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSettingsConfig {
    /// 是否启用内置 MCP 服务。
    #[serde(default)]
    pub enabled: bool,
    /// 传输模式（默认本机回环 HTTP/SSE，关闭跨设备）。
    #[serde(default)]
    pub transport: McpTransportMode,
    /// 监听绑定主机地址（回环模式固定使用 `127.0.0.1`，跨设备模式默认 `0.0.0.0`）。
    #[serde(default = "default_bind_host")]
    pub bind_host: String,
    /// 固定监听端口（默认 `18420`；回环模式下设为 `0` 可由系统分配空闲端口）。
    #[serde(default = "default_mcp_port")]
    pub port: u16,
    /// 本机回环模式下是否同样强制要求 Bearer Token 鉴权（跨设备模式下始终强制要求）。
    #[serde(default)]
    pub require_token_on_loopback: bool,
    /// 跨设备模式下允许的 `Host` 白名单（留空则放行匹配监听端口的合法 Host）。
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    /// 除本机回环外额外允许的 `Origin` 白名单。
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// 是否开放只读业务数据查询权限档位（`ReadOnly`，默认开启）。
    #[serde(default = "default_true")]
    pub read_only_enabled: bool,
    /// 是否开放业务写入权限档位（`Write`，默认关闭）。
    #[serde(default)]
    pub write_enabled: bool,
    /// 是否开放高危底层 UI 操控权限档位（`UiControl`，默认关闭）。
    #[serde(default)]
    pub ui_control_enabled: bool,
    /// 是否开放高危管理/注入权限档位（`Admin`，默认关闭）。
    #[serde(default)]
    pub admin_enabled: bool,
    /// 上层业务自定义权限档位（`McpCapabilityTier::Custom(scope)`）开关表。
    #[serde(default)]
    pub custom_tiers: BTreeMap<String, bool>,
}

impl Default for McpSettingsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            transport: McpTransportMode::LoopbackHttp,
            bind_host: default_bind_host(),
            port: default_mcp_port(),
            require_token_on_loopback: false,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            read_only_enabled: true,
            write_enabled: false,
            ui_control_enabled: false,
            admin_enabled: false,
            custom_tiers: BTreeMap::new(),
        }
    }
}

impl McpSettingsConfig {
    /// 返回内置标准权限档位的声明描述列表。
    #[must_use]
    pub fn default_builtin_toggles() -> Vec<McpCapabilityToggle> {
        vec![
            McpCapabilityToggle {
                tier: McpCapabilityTier::ReadOnly,
                label: "Read-only data access".to_owned(),
                description: "Allow MCP clients to read application state and business data."
                    .to_owned(),
                enabled_by_default: true,
                high_risk: false,
            },
            McpCapabilityToggle {
                tier: McpCapabilityTier::Write,
                label: "Write & mutation actions".to_owned(),
                description: "Allow MCP clients to create, update, or delete business records."
                    .to_owned(),
                enabled_by_default: false,
                high_risk: false,
            },
            McpCapabilityToggle {
                tier: McpCapabilityTier::UiControl,
                label: "UI automation & screenshots".to_owned(),
                description:
                    "High risk: allow clicking, typing, clipboard access, and capturing window screenshots."
                        .to_owned(),
                enabled_by_default: false,
                high_risk: true,
            },
            McpCapabilityToggle {
                tier: McpCapabilityTier::Admin,
                label: "Admin & test injectors".to_owned(),
                description: "High risk: allow administrative operations and virtual test hooks."
                    .to_owned(),
                enabled_by_default: false,
                high_risk: true,
            },
        ]
    }

    /// 返回当前生效的网络暴露模式。
    #[must_use]
    pub const fn effective_exposure(&self) -> NetworkExposureMode {
        self.transport.exposure_mode()
    }

    /// 解析当前配置对应的套接字绑定地址。
    #[must_use]
    pub fn effective_bind_addr(&self) -> SocketAddr {
        let port = if self.transport == McpTransportMode::CrossDeviceHttp && self.port == 0 {
            DEFAULT_MCP_HTTP_PORT
        } else {
            self.port
        };
        let ip = match self.transport {
            McpTransportMode::CrossDeviceHttp => self
                .bind_host
                .trim()
                .parse::<IpAddr>()
                .ok()
                .filter(|addr| !addr.is_loopback())
                .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
            _ => IpAddr::V4(Ipv4Addr::LOCALHOST),
        };
        SocketAddr::new(ip, port)
    }

    /// 校验配置合法性（例如跨设备模式不允许动态端口 `0`）。
    pub fn validate(&self) -> Result<(), String> {
        if self.transport == McpTransportMode::CrossDeviceHttp && self.port == 0 {
            return Err("cross-device MCP transport requires a fixed non-zero port".to_owned());
        }
        if !self.bind_host.trim().is_empty() && self.bind_host.trim().parse::<IpAddr>().is_err() {
            return Err(format!("invalid MCP bind host `{}`", self.bind_host));
        }
        Ok(())
    }

    /// 根据当前权限开关与可选调用守卫生成 [`McpPolicy`]。
    #[must_use]
    pub fn to_mcp_policy(&self, call_guard: Option<ToolCallGuard>) -> McpPolicy {
        let mut policy = McpPolicy::allow_only([McpCapabilityTier::Public]);
        if self.read_only_enabled {
            policy.enable_tier(McpCapabilityTier::ReadOnly);
        }
        if self.write_enabled {
            policy.enable_tier(McpCapabilityTier::Write);
        }
        if self.ui_control_enabled {
            policy.enable_tier(McpCapabilityTier::UiControl);
        }
        if self.admin_enabled {
            policy.enable_tier(McpCapabilityTier::Admin);
        }
        for (scope, enabled) in &self.custom_tiers {
            if *enabled {
                policy.enable_tier(McpCapabilityTier::custom(scope.clone()));
            }
        }
        policy.set_call_guard(call_guard);
        policy
    }

    /// 转换为 `unbound-mcp` HTTP 服务端配置；未启用 HTTP 传输时返回 `None`。
    #[must_use]
    pub fn to_http_config(&self) -> Option<McpHttpConfig> {
        if !self.enabled || !self.transport.uses_http_server() {
            return None;
        }
        let addr = self.effective_bind_addr();
        let base = match self.transport {
            McpTransportMode::CrossDeviceHttp => McpHttpConfig::cross_device(addr),
            McpTransportMode::LoopbackHttp => McpHttpConfig::loopback(addr.port()),
            McpTransportMode::Disabled | McpTransportMode::StdioOnly => return None,
        };
        Some(
            base.with_require_token_on_loopback(self.require_token_on_loopback)
                .with_allowed_hosts(self.allowed_hosts.clone())
                .with_allowed_origins(self.allowed_origins.clone()),
        )
    }

    /// 生成面向 Streamable HTTP/SSE MCP 客户端的 JSON 配置片段。
    #[must_use]
    pub fn build_http_client_snippet(
        &self,
        server_name: &str,
        endpoint_url: &str,
        bearer_token: Option<&str>,
    ) -> String {
        let mut server_entry = json!({
            "type": "http",
            "url": endpoint_url,
        });
        if let Some(token) = bearer_token.filter(|t| !t.trim().is_empty()) {
            server_entry["headers"] = json!({
                "Authorization": format!("Bearer {token}")
            });
        }
        let payload = json!({
            "mcpServers": {
                server_name: server_entry
            }
        });
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
    }

    /// 生成面向本地 `stdio` 桥接的 MCP 客户端 JSON 配置片段。
    #[must_use]
    pub fn build_stdio_client_snippet(
        &self,
        server_name: &str,
        command: &str,
        args: &[String],
    ) -> String {
        let payload = json!({
            "mcpServers": {
                server_name: {
                    "command": command,
                    "args": args,
                }
            }
        });
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
    }

    /// 导出当前模式下适用的客户端配置片段列表。
    #[must_use]
    pub fn export_client_snippets(
        &self,
        server_name: &str,
        endpoint_url: Option<&str>,
        bearer_token: Option<&str>,
        stdio_command: Option<(&str, &[String])>,
    ) -> Vec<McpClientSnippet> {
        let mut snippets = Vec::new();
        if let Some(url) = endpoint_url {
            let token_for_snippet = if self.transport == McpTransportMode::CrossDeviceHttp
                || self.require_token_on_loopback
            {
                bearer_token
            } else {
                None
            };
            let http_json = self.build_http_client_snippet(server_name, url, token_for_snippet);
            snippets.push(McpClientSnippet {
                client: McpClientKind::GenericStreamableHttp,
                title: "Streamable HTTP (MCP)".to_owned(),
                json_snippet: http_json.clone(),
            });
            snippets.push(McpClientSnippet {
                client: McpClientKind::Cursor,
                title: "Cursor (~/.cursor/mcp.json)".to_owned(),
                json_snippet: http_json,
            });
        }
        if let Some((cmd, args)) = stdio_command {
            let stdio_json = self.build_stdio_client_snippet(server_name, cmd, args);
            snippets.push(McpClientSnippet {
                client: McpClientKind::ClaudeDesktop,
                title: "Claude Desktop (stdio)".to_owned(),
                json_snippet: stdio_json.clone(),
            });
            snippets.push(McpClientSnippet {
                client: McpClientKind::StdioCommand,
                title: "Local stdio bridge".to_owned(),
                json_snippet: stdio_json,
            });
        }
        snippets
    }
}

/// 支持导出的 MCP 客户端配置模板类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpClientKind {
    /// Claude Desktop 配置模板。
    ClaudeDesktop,
    /// Cursor 配置模板。
    Cursor,
    /// 通用 Streamable HTTP 配置模板。
    GenericStreamableHttp,
    /// 本地命令行 `stdio` 配置模板。
    StdioCommand,
}

/// 导出的单个客户端配置片段。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpClientSnippet {
    /// 目标客户端分类。
    pub client: McpClientKind,
    /// 面向 UI 展示的标题。
    pub title: String,
    /// 可直接复制粘贴的 JSON 配置片段。
    pub json_snippet: String,
}

/// 生成脱敏后的 Bearer Token 预览串，避免界面明文泄露完整密钥。
#[must_use]
pub fn mask_token_preview(token: Option<&str>) -> String {
    let Some(raw) = token.map(str::trim).filter(|t| !t.is_empty()) else {
        return "None".to_owned();
    };
    let char_count = raw.chars().count();
    if char_count <= 10 {
        return "********".to_owned();
    }
    let prefix: String = raw.chars().take(4).collect();
    let suffix: String = raw.chars().skip(char_count - 4).collect();
    format!("{prefix}...{suffix}")
}

/// 上层业务应用向框架 MCP 设置模块注入业务工具、自定义权限档位与隐私守卫的扩展钩子。
#[derive(Default)]
pub struct McpExtensionHooks {
    /// 额外注册的上层业务 [`ToolProvider`] 列表。
    pub providers: Vec<Arc<dyn ToolProvider>>,
    /// 上层应用声明的自定义业务权限档位描述（用于设置界面渲染与默认开关初始化）。
    pub custom_tiers: Vec<McpCapabilityToggle>,
    /// 可选调用期守卫拦截器（如隐私锁校验）。
    pub call_guard: Option<ToolCallGuard>,
}

impl McpExtensionHooks {
    /// 创建空扩展钩子集合。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 挂载一个业务 [`ToolProvider`]。
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn ToolProvider>) -> Self {
        self.providers.push(provider);
        self
    }

    /// 声明一个自定义业务权限档位开关。
    #[must_use]
    pub fn with_custom_tier(mut self, toggle: McpCapabilityToggle) -> Self {
        self.custom_tiers.push(toggle);
        self
    }

    /// 挂载调用期隐私守卫或细粒度策略拦截器。
    #[must_use]
    pub fn with_call_guard(mut self, guard: ToolCallGuard) -> Self {
        self.call_guard = Some(guard);
        self
    }
}

/// 原生 MCP 设置模块静态描述信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpSettingsDescriptor {
    /// 宿主应用名称。
    pub app_name: String,
    /// 导出客户端配置片段时使用的 `mcpServers` 键名。
    pub server_name: String,
    /// 持久化 Bearer Token 文件路径（`None` 表示仅使用内存临时令牌）。
    pub token_persist_path: Option<PathBuf>,
    /// 可选 `stdio` 桥接启动命令（例如当前应用可执行文件路径）。
    pub stdio_command: Option<String>,
    /// `stdio` 桥接启动参数（例如 `["ctl", "mcp"]`）。
    pub stdio_args: Vec<String>,
    /// 上层应用声明的自定义权限档位描述列表。
    pub custom_tiers: Vec<McpCapabilityToggle>,
}

impl McpSettingsDescriptor {
    /// 使用应用名与服务端标识构造默认设置模块描述。
    #[must_use]
    pub fn new(app_name: impl Into<String>, server_name: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            server_name: server_name.into(),
            token_persist_path: None,
            stdio_command: None,
            stdio_args: vec!["ctl".to_owned(), "mcp".to_owned()],
            custom_tiers: Vec::new(),
        }
    }

    /// 指定持久化 Bearer Token 文件路径。
    #[must_use]
    pub fn with_token_persist_path(mut self, path: PathBuf) -> Self {
        self.token_persist_path = Some(path);
        self
    }

    /// 指定 `stdio` 桥接命令与参数。
    #[must_use]
    pub fn with_stdio_command(mut self, command: impl Into<String>, args: Vec<String>) -> Self {
        self.stdio_command = Some(command.into());
        self.stdio_args = args;
        self
    }
}

/// 原生 MCP 设置模块运行时只读状态快照（供设置 UI 绑定与状态自省）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpSettingsSnapshot {
    /// 当前生效配置。
    pub config: McpSettingsConfig,
    /// HTTP/SSE 服务端当前是否处于运行监听状态。
    pub running: bool,
    /// 当前实际监听的 MCP HTTP/SSE 完整 URL（未监听时为 `None`）。
    pub endpoint_url: Option<String>,
    /// 当前是否已配置有效 Bearer Token。
    pub has_token: bool,
    /// 脱敏后的 Bearer Token 预览串。
    pub token_preview: String,
    /// 当前已注册的所有 `ToolProvider` ID 列表。
    pub registered_providers: Vec<String>,
    /// 在当前权限策略下对客户端可见的工具数量。
    pub visible_tool_count: usize,
    /// 注册表中所有已注册工具总数。
    pub total_tool_count: usize,
    /// 上层应用声明的自定义权限档位开关描述。
    pub custom_tiers: Vec<McpCapabilityToggle>,
    /// 最近一次启动或配置切换错误（如有）。
    pub last_error: Option<String>,
}

/// 驱动原生 MCP 设置状态机的标准意图动作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpSettingsAction {
    /// 启用或关闭 MCP 服务。
    SetEnabled(bool),
    /// 切换传输模式。
    SetTransportMode(McpTransportMode),
    /// 修改监听端口。
    SetPort(u16),
    /// 修改绑定主机地址。
    SetBindHost(String),
    /// 切换回环模式下是否强制要求 Bearer Token。
    SetRequireTokenOnLoopback(bool),
    /// 开关 `ReadOnly` 权限档位。
    SetReadOnlyEnabled(bool),
    /// 开关 `Write` 权限档位。
    SetWriteEnabled(bool),
    /// 开关 `UiControl` 高危底层 UI 操控权限档位。
    SetUiControlEnabled(bool),
    /// 开关 `Admin` 权限档位。
    SetAdminEnabled(bool),
    /// 开关指定自定义业务权限档位。
    SetCustomTierEnabled {
        /// 自定义权限 Scope 名称。
        scope: String,
        /// 目标启用状态。
        enabled: bool,
    },
    /// 立即轮换为全新的 256 位高熵 Bearer Token。
    RotateToken,
    /// 清空当前 Bearer Token（跨设备模式下会被拒绝，防止无鉴权暴露）。
    ClearToken,
}

/// 原生 MCP 设置模块运行时控制器。
///
/// 统一托管 [`TokenStore`]、[`McpPolicyStore`]、[`McpToolRegistry`]、[`McpDispatcher`]
/// 与可选 [`McpHttpServer`] 生命周期，支持设置变更后零重启热更新权限档位与令牌轮换。
pub struct McpSettingsController {
    config: McpSettingsConfig,
    descriptor: McpSettingsDescriptor,
    token_store: TokenStore,
    policy_store: McpPolicyStore,
    registry: Arc<McpToolRegistry>,
    dispatcher: Arc<McpDispatcher>,
    call_guard: Option<ToolCallGuard>,
    http_server: Option<McpHttpServer>,
    last_error: Option<String>,
}

impl McpSettingsController {
    /// 使用描述信息、初始配置与上层扩展钩子初始化 MCP 设置控制器。
    pub fn new(
        mut descriptor: McpSettingsDescriptor,
        mut initial_config: McpSettingsConfig,
        hooks: McpExtensionHooks,
    ) -> io::Result<Self> {
        initial_config
            .validate()
            .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;

        for toggle in &hooks.custom_tiers {
            if let McpCapabilityTier::Custom(ref scope) = toggle.tier {
                initial_config
                    .custom_tiers
                    .entry(scope.clone())
                    .or_insert(toggle.enabled_by_default);
            }
            if !descriptor
                .custom_tiers
                .iter()
                .any(|existing| existing.tier == toggle.tier)
            {
                descriptor.custom_tiers.push(toggle.clone());
            }
        }

        let token_store = match descriptor.token_persist_path {
            Some(ref path) => TokenStore::load_or_create(path)?,
            None => {
                if initial_config.transport == McpTransportMode::CrossDeviceHttp
                    || initial_config.require_token_on_loopback
                {
                    TokenStore::generate_ephemeral()?
                } else {
                    TokenStore::disabled()
                }
            }
        };

        let registry = Arc::new(McpToolRegistry::new());
        for provider in hooks.providers {
            registry
                .register_provider(provider)
                .map_err(|err| io::Error::other(err.to_string()))?;
        }

        let policy_store =
            McpPolicyStore::new(initial_config.to_mcp_policy(hooks.call_guard.clone()));
        let dispatcher = Arc::new(McpDispatcher::new(
            ServerInfo::new(&descriptor.app_name, env!("CARGO_PKG_VERSION")),
            Arc::clone(&registry),
            policy_store.clone(),
        ));

        let mut controller = Self {
            config: initial_config,
            descriptor,
            token_store,
            policy_store,
            registry,
            dispatcher,
            call_guard: hooks.call_guard,
            http_server: None,
            last_error: None,
        };
        controller.reconcile_runtime();
        Ok(controller)
    }

    /// 执行一条设置动作，自动热更新权限策略、轮换令牌或重启/关闭 HTTP 服务端。
    pub fn apply(&mut self, action: McpSettingsAction) -> Result<(), String> {
        let mut needs_server_reconcile = false;
        let mut needs_policy_sync = false;

        match action {
            McpSettingsAction::SetEnabled(enabled) => {
                self.config.enabled = enabled;
                needs_server_reconcile = true;
            }
            McpSettingsAction::SetTransportMode(mode) => {
                self.config.transport = mode;
                needs_server_reconcile = true;
            }
            McpSettingsAction::SetPort(port) => {
                self.config.port = port;
                needs_server_reconcile = true;
            }
            McpSettingsAction::SetBindHost(host) => {
                self.config.bind_host = host;
                needs_server_reconcile = true;
            }
            McpSettingsAction::SetRequireTokenOnLoopback(required) => {
                self.config.require_token_on_loopback = required;
                if required {
                    if !self.token_store.has_token() {
                        self.token_store
                            .rotate()
                            .map_err(|e| format!("failed to generate token: {e}"))?;
                    }
                } else if self.config.transport != McpTransportMode::CrossDeviceHttp {
                    self.token_store
                        .set_token(None)
                        .map_err(|e| format!("failed to clear bearer token: {e}"))?;
                }
                needs_server_reconcile = true;
            }
            McpSettingsAction::SetReadOnlyEnabled(enabled) => {
                self.config.read_only_enabled = enabled;
                needs_policy_sync = true;
            }
            McpSettingsAction::SetWriteEnabled(enabled) => {
                self.config.write_enabled = enabled;
                needs_policy_sync = true;
            }
            McpSettingsAction::SetUiControlEnabled(enabled) => {
                self.config.ui_control_enabled = enabled;
                needs_policy_sync = true;
            }
            McpSettingsAction::SetAdminEnabled(enabled) => {
                self.config.admin_enabled = enabled;
                needs_policy_sync = true;
            }
            McpSettingsAction::SetCustomTierEnabled { scope, enabled } => {
                self.config.custom_tiers.insert(scope, enabled);
                needs_policy_sync = true;
            }
            McpSettingsAction::RotateToken => {
                self.token_store
                    .rotate()
                    .map_err(|e| format!("failed to rotate bearer token: {e}"))?;
            }
            McpSettingsAction::ClearToken => {
                if self.config.transport == McpTransportMode::CrossDeviceHttp
                    || self.config.require_token_on_loopback
                {
                    return Err(
                        "cannot clear Bearer token while cross-device mode or require_token_on_loopback is active"
                            .to_owned(),
                    );
                }
                self.token_store
                    .set_token(None)
                    .map_err(|e| format!("failed to clear bearer token: {e}"))?;
            }
        }

        if needs_policy_sync {
            let next_policy = self.config.to_mcp_policy(self.call_guard.clone());
            self.policy_store.update(|policy| {
                *policy = next_policy;
            });
        }
        if needs_server_reconcile {
            self.reconcile_runtime();
            if let Some(ref err) = self.last_error {
                return Err(err.clone());
            }
        }
        Ok(())
    }

    fn reconcile_runtime(&mut self) {
        self.http_server = None;
        self.last_error = None;

        if let Err(err) = self.config.validate() {
            self.last_error = Some(err);
            return;
        }

        let Some(http_cfg) = self.config.to_http_config() else {
            return;
        };

        if (http_cfg.exposure == NetworkExposureMode::CrossDevice
            || self.config.require_token_on_loopback)
            && !self.token_store.has_token()
            && let Err(err) = self.token_store.rotate()
        {
            self.last_error = Some(format!("failed to generate bearer token: {err}"));
            return;
        }

        match McpHttpServer::start(
            http_cfg,
            Arc::clone(&self.dispatcher),
            self.token_store.clone(),
        ) {
            Ok(server) => {
                self.http_server = Some(server);
            }
            Err(err) => {
                self.last_error = Some(format!("failed to start MCP HTTP server: {err}"));
            }
        }
    }

    /// 返回当前运行状态与设置项的只读快照。
    #[must_use]
    pub fn snapshot(&self) -> McpSettingsSnapshot {
        let policy = self.policy_store.snapshot();
        let total_tool_count = self.registry.list_all_tools().len();
        let visible_tool_count = self.registry.list_authorized_tools(&policy).len();
        let current_token = self.token_store.current_token();

        McpSettingsSnapshot {
            config: self.config.clone(),
            running: self.http_server.is_some(),
            endpoint_url: self.http_server.as_ref().map(McpHttpServer::endpoint_url),
            has_token: self.token_store.has_token(),
            token_preview: mask_token_preview(current_token.as_deref()),
            registered_providers: self.registry.provider_ids(),
            visible_tool_count,
            total_tool_count,
            custom_tiers: self.descriptor.custom_tiers.clone(),
            last_error: self.last_error.clone(),
        }
    }

    /// 导出适用于常见 MCP 客户端的 JSON 配置片段列表。
    #[must_use]
    pub fn export_client_snippets(&self) -> Vec<McpClientSnippet> {
        let endpoint = self.http_server.as_ref().map(McpHttpServer::endpoint_url);
        let token = self.token_store.current_token();
        let stdio = self
            .descriptor
            .stdio_command
            .as_deref()
            .map(|cmd| (cmd, self.descriptor.stdio_args.as_slice()));
        self.config.export_client_snippets(
            &self.descriptor.server_name,
            endpoint.as_deref(),
            token.as_deref(),
            stdio,
        )
    }

    /// 读取当前生效的完整 Bearer Token（用于显式复制操作）。
    #[must_use]
    pub fn current_token(&self) -> Option<String> {
        self.token_store.current_token()
    }

    /// 获取底层工具注册表（支持运行期继续动态挂载业务 [`ToolProvider`]）。
    #[must_use]
    pub fn registry(&self) -> &Arc<McpToolRegistry> {
        &self.registry
    }

    /// 获取底层运行时权限策略容器。
    #[must_use]
    pub fn policy_store(&self) -> &McpPolicyStore {
        &self.policy_store
    }

    /// 获取底层令牌存储。
    #[must_use]
    pub fn token_store(&self) -> &TokenStore {
        &self.token_store
    }

    /// 获取底层 MCP 协议调度器。
    #[must_use]
    pub fn dispatcher(&self) -> &Arc<McpDispatcher> {
        &self.dispatcher
    }
}

/// Win11 原生 MCP 设置卡片各交互控件的确定性节点键集合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpSettingsCardKeys {
    /// 设置分节根键。
    pub section: u64,
    /// 可折叠设置卡片主键。
    pub expander: u64,
    /// MCP 服务总开关。
    pub enabled_switch: u64,
    /// 本机回环传输模式按钮。
    pub transport_loopback_btn: u64,
    /// 跨设备固定端口模式按钮。
    pub transport_cross_device_btn: u64,
    /// `ReadOnly` 权限开关。
    pub read_only_switch: u64,
    /// `Write` 权限开关。
    pub write_switch: u64,
    /// `UiControl` 高危权限开关。
    pub ui_control_switch: u64,
    /// `Admin` 权限开关。
    pub admin_switch: u64,
    /// 轮换 Bearer Token 按钮。
    pub rotate_token_btn: u64,
    /// 复制客户端配置片段按钮。
    pub copy_snippet_btn: u64,
}

impl McpSettingsCardKeys {
    /// 基于调用方提供的稳定根键派生全部子控件节点键。
    #[must_use]
    pub const fn from_base(base_key: u64) -> Self {
        Self {
            section: mix_key(base_key, 0x4d43_5001),
            expander: mix_key(base_key, 0x4d43_5002),
            enabled_switch: mix_key(base_key, 0x4d43_5003),
            transport_loopback_btn: mix_key(base_key, 0x4d43_5004),
            transport_cross_device_btn: mix_key(base_key, 0x4d43_5005),
            read_only_switch: mix_key(base_key, 0x4d43_5006),
            write_switch: mix_key(base_key, 0x4d43_5007),
            ui_control_switch: mix_key(base_key, 0x4d43_5008),
            admin_switch: mix_key(base_key, 0x4d43_5009),
            rotate_token_btn: mix_key(base_key, 0x4d43_500a),
            copy_snippet_btn: mix_key(base_key, 0x4d43_500b),
        }
    }

    /// 为上层业务自定义权限档位派生稳定的开关节点键。
    #[must_use]
    pub fn custom_tier_switch(&self, scope: &str) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in scope.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        mix_key(self.expander, hash)
    }
}

/// 在任意 `unbound-app` / `unbound-ui` 应用设置页中构建标准 Win11 原生 MCP 设置分节。
pub fn build_mcp_settings_section(
    view: &mut ViewBuilder<'_>,
    keys: &McpSettingsCardKeys,
    snapshot: &McpSettingsSnapshot,
    expanded: bool,
) {
    let subtitle = if let Some(ref url) = snapshot.endpoint_url {
        format!(
            "Listening on {url} ({}/{} tools visible)",
            snapshot.visible_tool_count, snapshot.total_tool_count
        )
    } else if snapshot.config.enabled {
        format!(
            "Mode: {} ({}/{} tools visible)",
            snapshot.config.transport.as_str(),
            snapshot.visible_tool_count,
            snapshot.total_tool_count
        )
    } else {
        "Allow local or authorized MCP clients to connect safely".to_owned()
    };

    view.settings_section(keys.section, "Model Context Protocol (MCP)", |sec| {
        sec.settings_expander_with_header_control(
            keys.expander,
            Some(FluentIcon::Globe),
            "MCP Server",
            subtitle,
            expanded,
            |hdr| {
                hdr.switch(keys.enabled_switch, SwitchDesc::on(snapshot.config.enabled));
            },
            |card| {
                card.row_with_icon(
                    mix_key(keys.expander, 0x2001),
                    FluentIcon::Settings,
                    "Transport exposure",
                    format!(
                        "Port {} ({})",
                        snapshot.config.port,
                        snapshot.config.transport.as_str()
                    ),
                    |ctrl, _| {
                        ctrl.row(mix_key(keys.expander, 0x101), |btns| {
                            let is_loopback =
                                snapshot.config.transport == McpTransportMode::LoopbackHttp;
                            let loopback_btn =
                                ButtonDesc::label("Loopback").variant(if is_loopback {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                });
                            btns.button(keys.transport_loopback_btn, loopback_btn);

                            let is_cross =
                                snapshot.config.transport == McpTransportMode::CrossDeviceHttp;
                            let cross_btn =
                                ButtonDesc::label("Cross-device").variant(if is_cross {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                });
                            btns.button(keys.transport_cross_device_btn, cross_btn);
                        });
                    },
                );

                card.row_with_icon(
                    mix_key(keys.expander, 0x2002),
                    FluentIcon::Lock,
                    "Bearer token",
                    format!("Active token: {}", snapshot.token_preview),
                    |ctrl, _| {
                        ctrl.row(mix_key(keys.expander, 0x102), |btns| {
                            btns.button(
                                keys.rotate_token_btn,
                                ButtonDesc::label("Rotate token").variant(ButtonVariant::Secondary),
                            );
                            btns.button(
                                keys.copy_snippet_btn,
                                ButtonDesc::label("Copy config").variant(ButtonVariant::Secondary),
                            );
                        });
                    },
                );

                card.row_with_icon(
                    mix_key(keys.expander, 0x2003),
                    FluentIcon::Shield,
                    "Read-only business tools",
                    "Expose ReadOnly tier tools to connected MCP clients",
                    |ctrl, _| {
                        ctrl.switch(
                            keys.read_only_switch,
                            SwitchDesc::on(snapshot.config.read_only_enabled),
                        );
                    },
                );

                card.row_with_icon(
                    mix_key(keys.expander, 0x2004),
                    FluentIcon::Shield,
                    "Write & mutation tools",
                    "Allow Write tier tools to modify application data",
                    |ctrl, _| {
                        ctrl.switch(
                            keys.write_switch,
                            SwitchDesc::on(snapshot.config.write_enabled),
                        );
                    },
                );

                card.row_with_icon(
                    mix_key(keys.expander, 0x2005),
                    FluentIcon::Shield,
                    "UI automation & screenshots (High risk)",
                    "Opt-in: expose UiControlToolProvider for clicking, typing, and screenshots",
                    |ctrl, _| {
                        ctrl.switch(
                            keys.ui_control_switch,
                            SwitchDesc::on(snapshot.config.ui_control_enabled),
                        );
                    },
                );

                card.row_with_icon(
                    mix_key(keys.expander, 0x2007),
                    FluentIcon::Shield,
                    "Admin & test injectors (High risk)",
                    "Opt-in: expose Admin tier tools and virtual test hooks (dnd_inject, clock_advance)",
                    |ctrl, _| {
                        ctrl.switch(
                            keys.admin_switch,
                            SwitchDesc::on(snapshot.config.admin_enabled),
                        );
                    },
                );

                for toggle in &snapshot.custom_tiers {
                    if let McpCapabilityTier::Custom(ref scope) = toggle.tier {
                        let enabled = snapshot
                            .config
                            .custom_tiers
                            .get(scope)
                            .copied()
                            .unwrap_or(toggle.enabled_by_default);
                        let sw_key = keys.custom_tier_switch(scope);
                        card.row_with_icon(
                            mix_key(sw_key, 0x2006),
                            FluentIcon::Shield,
                            toggle.label.clone(),
                            toggle.description.clone(),
                            |ctrl, _| {
                                ctrl.switch(sw_key, SwitchDesc::on(enabled));
                            },
                        );
                    }
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::{Value, json};
    use unbound_mcp::{JsonRpcError, McpCapabilityTier, McpToolSpec, ToolCallResult, ToolProvider};

    use super::{
        DEFAULT_MCP_HTTP_PORT, McpCapabilityToggle, McpExtensionHooks, McpSettingsAction,
        McpSettingsConfig, McpSettingsController, McpSettingsDescriptor, McpTransportMode,
        mask_token_preview,
    };

    struct DummyBusinessProvider;

    impl ToolProvider for DummyBusinessProvider {
        fn provider_id(&self) -> &str {
            "app.notes"
        }

        fn list_tools(&self) -> Vec<McpToolSpec> {
            vec![
                McpToolSpec::new(
                    "notes.list",
                    "List notes",
                    json!({ "type": "object", "properties": {} }),
                    McpCapabilityTier::ReadOnly,
                ),
                McpToolSpec::new(
                    "notes.export",
                    "Export notes",
                    json!({ "type": "object", "properties": {} }),
                    McpCapabilityTier::custom("app.notes.export"),
                ),
            ]
        }

        fn call_tool(&self, name: &str, _arguments: Value) -> Result<ToolCallResult, JsonRpcError> {
            Ok(ToolCallResult::json(&json!({ "called": name })))
        }
    }

    #[test]
    fn settings_config_defaults_disable_cross_device_and_ui_control() {
        let cfg = McpSettingsConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.transport, McpTransportMode::LoopbackHttp);
        assert_eq!(cfg.port, DEFAULT_MCP_HTTP_PORT);
        assert!(cfg.read_only_enabled);
        assert!(!cfg.write_enabled);
        assert!(!cfg.ui_control_enabled);
        assert!(!cfg.admin_enabled);

        let serialized = serde_json::to_string(&cfg).expect("serialize McpSettingsConfig");
        let roundtrip: McpSettingsConfig =
            serde_json::from_str(&serialized).expect("deserialize McpSettingsConfig");
        assert_eq!(cfg, roundtrip);

        let policy = cfg.to_mcp_policy(None);
        assert!(policy.is_tier_allowed(&McpCapabilityTier::Public));
        assert!(policy.is_tier_allowed(&McpCapabilityTier::ReadOnly));
        assert!(!policy.is_tier_allowed(&McpCapabilityTier::Write));
        assert!(!policy.is_tier_allowed(&McpCapabilityTier::UiControl));
        assert!(!policy.is_tier_allowed(&McpCapabilityTier::Admin));
    }

    #[test]
    fn token_rotation_and_client_snippet_export_work() {
        let dir = std::env::temp_dir().join(format!(
            "unbound_mcp_settings_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let token_path = dir.join("mcp.token");

        let descriptor = McpSettingsDescriptor::new("notes-app", "notes-mcp")
            .with_token_persist_path(token_path.clone())
            .with_stdio_command("/usr/local/bin/notes-app", vec!["ctl".into(), "mcp".into()]);

        let locked = Arc::new(AtomicBool::new(false));
        let locked_guard = Arc::clone(&locked);

        let hooks = McpExtensionHooks::new()
            .with_provider(Arc::new(DummyBusinessProvider))
            .with_custom_tier(McpCapabilityToggle::custom(
                "app.notes.export",
                "Export notes",
                "Allow exporting notes",
            ))
            .with_call_guard(Arc::new(move |_spec, _args| {
                if locked_guard.load(Ordering::Acquire) {
                    Err("vault is locked".to_owned())
                } else {
                    Ok(())
                }
            }));

        let cfg = McpSettingsConfig {
            enabled: true,
            port: 0, // 测试中使用动态回环端口避免端口冲突
            require_token_on_loopback: true,
            ..Default::default()
        };

        let mut ctrl =
            McpSettingsController::new(descriptor, cfg, hooks).expect("init McpSettingsController");

        let snap1 = ctrl.snapshot();
        assert!(snap1.running);
        assert!(snap1.has_token);
        assert_eq!(snap1.visible_tool_count, 1);
        assert_eq!(snap1.total_tool_count, 2);

        let token1 = ctrl.current_token().expect("initial token");
        assert_eq!(snap1.token_preview, mask_token_preview(Some(&token1)));

        ctrl.apply(McpSettingsAction::RotateToken)
            .expect("rotate token");
        let token2 = ctrl.current_token().expect("rotated token");
        assert_ne!(token1, token2);

        let snippets = ctrl.export_client_snippets();
        assert!(snippets.iter().any(|s| s.json_snippet.contains(&token2)));
        assert!(
            snippets
                .iter()
                .any(|s| s.json_snippet.contains("notes-mcp"))
        );

        // 开启自定义业务权限档位后，可见工具数立即热更新为 2
        ctrl.apply(McpSettingsAction::SetCustomTierEnabled {
            scope: "app.notes.export".to_owned(),
            enabled: true,
        })
        .expect("enable custom tier");
        assert_eq!(ctrl.snapshot().visible_tool_count, 2);

        // 隐私锁生效时，dispatcher 应拒绝调用
        locked.store(true, Ordering::Release);
        let denied = ctrl
            .dispatcher()
            .handle_value(json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "tools/call",
                "params": { "name": "notes.list", "arguments": {} }
            }))
            .expect("tools/call response");
        assert_eq!(denied["error"]["code"], json!(-32001));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_token_rejected_when_loopback_token_required_and_toggle_syncs_server_and_disk() {
        let dir = std::env::temp_dir().join(format!(
            "unbound_mcp_loopback_toggle_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let token_path = dir.join("mcp.token");

        let descriptor = McpSettingsDescriptor::new("notes-app", "notes-mcp")
            .with_token_persist_path(token_path.clone());
        let cfg = McpSettingsConfig {
            enabled: true,
            port: 0,
            require_token_on_loopback: true,
            ..Default::default()
        };

        let mut ctrl = McpSettingsController::new(descriptor, cfg, McpExtensionHooks::new())
            .expect("init controller");
        assert!(token_path.exists());
        let err = ctrl
            .apply(McpSettingsAction::ClearToken)
            .expect_err("ClearToken must fail when require_token_on_loopback is true");
        assert!(err.contains("require_token_on_loopback"));

        let endpoint = ctrl.snapshot().endpoint_url.expect("endpoint url");
        let addr_str = endpoint
            .strip_prefix("http://")
            .and_then(|s| s.strip_suffix("/mcp"))
            .expect("host:port");

        // With require_token_on_loopback = true, unauthenticated request is rejected (401).
        let mut s1 = std::net::TcpStream::connect(addr_str).expect("connect");
        use std::io::{Read as _, Write as _};
        write!(s1, "GET /health HTTP/1.1\r\nHost: {addr_str}\r\n\r\n").expect("write");
        s1.flush().expect("flush");
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).expect("read");
        assert!(r1.starts_with("HTTP/1.1 401 Unauthorized"), "got: {r1}");

        // Toggle require_token_on_loopback = false -> clears memory & disk token, reconciles server.
        ctrl.apply(McpSettingsAction::SetRequireTokenOnLoopback(false))
            .expect("disable require_token_on_loopback");
        assert!(!ctrl.snapshot().has_token);
        assert!(!token_path.exists());

        let snippets = ctrl.export_client_snippets();
        assert!(
            !snippets
                .iter()
                .any(|s| s.json_snippet.contains("Authorization"))
        );

        let endpoint2 = ctrl
            .snapshot()
            .endpoint_url
            .expect("endpoint url after toggle");
        let addr_str2 = endpoint2
            .strip_prefix("http://")
            .and_then(|s| s.strip_suffix("/mcp"))
            .expect("host:port");
        let mut s2 = std::net::TcpStream::connect(addr_str2).expect("connect");
        write!(s2, "GET /health HTTP/1.1\r\nHost: {addr_str2}\r\n\r\n").expect("write");
        s2.flush().expect("flush");
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).expect("read");
        assert!(r2.starts_with("HTTP/1.1 200 OK"), "got: {r2}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mask_token_preview_handles_multibyte_cjk_and_emoji_without_panic() {
        assert_eq!(mask_token_preview(None), "None");
        assert_eq!(mask_token_preview(Some("   ")), "None");
        assert_eq!(mask_token_preview(Some("short12345")), "********");
        assert_eq!(mask_token_preview(Some("abcdefghijk")), "abcd...hijk");

        // 多字节中文字符数 <= 10 但字节数 > 10，不得按字节切片崩溃。
        assert_eq!(
            mask_token_preview(Some("中文令牌测试")), // lang-ok: UTF-8 CJK regression fixture
            "********"
        );
        // 多字节中文字符数 > 10，按字符边界取前 4 与后 4 字符。
        assert_eq!(
            mask_token_preview(Some("密钥前缀中间内容后缀令牌")), // lang-ok: UTF-8 CJK regression fixture
            "密钥前缀...后缀令牌" // lang-ok: UTF-8 CJK regression fixture
        );

        // Emoji 4 字节字符：短串脱敏与长串首尾预览均不得 panic。
        assert_eq!(mask_token_preview(Some("🔑🔒🔐🧪📦🚀")), "********");
        assert_eq!(
            mask_token_preview(Some("🔑🔒🔐🧪📦🚀✨🎉💡🔥🌟")),
            "🔑🔒🔐🧪...🎉💡🔥🌟"
        );
    }
}
