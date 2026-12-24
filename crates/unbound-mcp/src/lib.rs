//! `unbound-mcp`：零 GUI 依赖的原生 Model Context Protocol (MCP) JSON-RPC 2.0 协议层与双传输鉴权运行时。
//!
//! 本 crate 严禁依赖任何窗口、渲染、音频、异步运行时或平台 GUI crate，
//! 可独立嵌入后端网关、轻量 CLI 或桌面应用控制面，统一提供：
//! - MCP JSON-RPC 2.0 生命周期调度（`initialize`、`notifications/initialized`、`ping`、`tools/list`、`tools/call`）；
//! - 可扩展 [`ToolProvider`] 接口与动态 [`McpToolRegistry`] 工具注册表；
//! - [`McpCapabilityTier`] 分级权限档位与运行时策略过滤器；
//! - 通用 `stdio` JSON-RPC 桥接器与 Streamable HTTP/SSE 服务端（支持仅本机回环模式与跨设备固定端口持久化可轮换高熵 Bearer Token 鉴权模式）。

pub mod auth;
pub mod dispatcher;
pub mod http;
pub mod policy;
pub mod protocol;
pub mod registry;
pub mod stdio;

pub use auth::{
    HttpAuthError, HttpAuthPolicy, NetworkExposureMode, TOKEN_ENTROPY_BYTES, TokenStore,
    TransportPeerKind, constant_time_eq, generate_bearer_token, is_host_allowed,
    is_loopback_origin, is_origin_allowed, is_valid_ipc_host, is_valid_loopback_host,
};
pub use dispatcher::McpDispatcher;
pub use http::{
    CROSS_DEVICE_PNG_PATH_FORBIDDEN_CODE, DEFAULT_MAX_BODY_BYTES,
    DEFAULT_MAX_CONCURRENT_CONNECTIONS, DEFAULT_MAX_HEADER_BYTES, DEFAULT_MAX_HEADERS,
    DEFAULT_READ_TIMEOUT, McpHttpConfig, McpHttpServer, is_cross_device_blocked_readback,
};
pub use policy::{McpCapabilityTier, McpPolicy, McpPolicyStore, ToolCallGuard};
pub use protocol::{
    ERR_INTERNAL_ERROR, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND,
    ERR_PARSE_ERROR, ERR_UNAUTHORIZED_TIER, JSONRPC_VERSION, JsonRpcError, MCP_PROTOCOL_VERSION,
    McpContent, ServerInfo, ToolAnnotations, ToolCallResult, jsonrpc_err_response,
    jsonrpc_ok_response,
};
pub use registry::{McpToolRegistry, McpToolSpec, RegistryError, ToolProvider};
pub use stdio::{
    DEFAULT_MAX_STDIO_LINE_BYTES, run_process_stdio_bridge, run_stdio_bridge,
    run_stdio_bridge_with_max_bytes, run_stdio_with_dispatcher,
};
