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
