//! MCP JSON-RPC 2.0 生命周期调度器（`McpDispatcher`）。

use std::sync::Arc;

use serde_json::{Map, Value, json};
use tracing::debug;

use crate::http::DEFAULT_MAX_BODY_BYTES;
use crate::policy::McpPolicyStore;
use crate::protocol::{
    JSONRPC_VERSION, JsonRpcError, MCP_PROTOCOL_VERSION, ServerInfo, jsonrpc_err_response,
    jsonrpc_ok_response,
};
use crate::registry::McpToolRegistry;

/// JSON-RPC `id` 字符串最大允许字节数，防止超大字符串回显导致反射放大。
const MAX_JSONRPC_ID_BYTES: usize = 256;

/// 单次 JSON-RPC 消息允许的最大嵌套深度，防范畸形超深 JSON 引发递归栈溢出或 DoS。
const MAX_JSON_NESTING_DEPTH: usize = 64;

/// 校验 JSON-RPC 2.0 `id` 字段是否为合法标量类型（`string` / `number` / `null`）且字符串长度受限。
///
/// 拒绝将大型嵌套对象、数组或超长字符串直接回显到响应 `id` 中，防范反射放大攻击。
#[inline]
pub(crate) fn is_valid_jsonrpc_id(id: &Value) -> bool {
    match id {
        Value::Null | Value::Number(_) => true,
        Value::String(s) => s.len() <= MAX_JSONRPC_ID_BYTES,
        _ => false,
    }
}

/// 迭代检测 JSON 值的嵌套深度是否超过 `max_depth`（无递归，杜绝栈溢出）。
pub(crate) fn exceeds_json_depth(value: &Value, max_depth: usize) -> bool {
    let mut stack: Vec<(&Value, usize)> = vec![(value, 0)];
    while let Some((current, depth)) = stack.pop() {
        if depth > max_depth {
            return true;
        }
        match current {
            Value::Array(items) => {
                if !items.is_empty() && depth >= max_depth {
                    return true;
                }
                for item in items {
                    if matches!(item, Value::Array(_) | Value::Object(_)) {
                        stack.push((item, depth + 1));
                    }
                }
            }
            Value::Object(map) => {
                if !map.is_empty() && depth >= max_depth {
                    return true;
                }
                for val in map.values() {
                    if matches!(val, Value::Array(_) | Value::Object(_)) {
                        stack.push((val, depth + 1));
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// 原生 MCP JSON-RPC 2.0 协议调度器。
///
/// 完整处理 `initialize`、`notifications/initialized`、`ping`、`tools/list` 与 `tools/call`，
/// 并在 `tools/list` 与 `tools/call` 两阶段统一执行 `McpPolicyStore` 权限策略过滤。
#[derive(Clone, Debug)]
pub struct McpDispatcher {
    server_info: ServerInfo,
    protocol_version: String,
    registry: Arc<McpToolRegistry>,
    policy: McpPolicyStore,
    max_body_bytes: usize,
}

impl McpDispatcher {
    /// 创建新的 MCP 协议调度器。
    #[must_use]
    pub fn new(
        server_info: ServerInfo,
        registry: Arc<McpToolRegistry>,
        policy: McpPolicyStore,
    ) -> Self {
        Self {
            server_info,
            protocol_version: MCP_PROTOCOL_VERSION.to_owned(),
            registry,
            policy,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
        }
    }

    /// 覆盖 `initialize` 握手返回的协议版本字符串。
    #[must_use]
    pub fn with_protocol_version(mut self, version: impl Into<String>) -> Self {
        self.protocol_version = version.into();
        self
    }

    /// 配置 `handle_bytes` 接受的最大单次 JSON-RPC 请求载荷字节上限。
    #[must_use]
    pub const fn with_max_body_bytes(mut self, max_body_bytes: usize) -> Self {
        self.max_body_bytes = max_body_bytes;
        self
    }

    /// 返回当前配置的最大请求载荷字节上限。
    #[must_use]
    pub const fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    /// 获取底层工具注册表引用。
    #[must_use]
    pub fn registry(&self) -> &Arc<McpToolRegistry> {
        &self.registry
    }

    /// 获取底层运行时策略存储引用。
    #[must_use]
    pub fn policy(&self) -> &McpPolicyStore {
        &self.policy
    }

    /// 处理原始 UTF-8 JSON-RPC 字节流；若消息为通知则返回 `None`。
    #[must_use]
    pub fn handle_bytes(&self, body: &[u8]) -> Option<Value> {
        if body.len() > self.max_body_bytes {
            return Some(jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::invalid_request("JSON-RPC request payload exceeds maximum size"),
            ));
        }
        let req: Value = match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(err) => {
                return Some(jsonrpc_err_response(
                    Value::Null,
                    &JsonRpcError::parse_error(format!("parse error: {err}")),
                ));
            }
        };
        self.handle_value(req)
    }

    /// 处理已解析的 JSON-RPC 消息对象；若消息为通知则返回 `None`。
    #[must_use]
    pub fn handle_value(&self, req: Value) -> Option<Value> {
        if exceeds_json_depth(&req, MAX_JSON_NESTING_DEPTH) {
            return Some(jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::invalid_request("JSON-RPC payload exceeds maximum nesting depth"),
            ));
        }
        let Value::Object(mut obj) = req else {
            return Some(jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::invalid_request("JSON-RPC request must be a JSON object"),
            ));
        };

        let id = obj.remove("id");
        if let Some(ref raw_id) = id
            && !is_valid_jsonrpc_id(raw_id)
        {
            return Some(jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::invalid_request("JSON-RPC `id` must be a string, number, or null"),
            ));
        }

        if let Some(version) = obj.get("jsonrpc")
            && version.as_str() != Some(JSONRPC_VERSION)
        {
            return Some(jsonrpc_err_response(
                id.unwrap_or(Value::Null),
                &JsonRpcError::invalid_request("unsupported jsonrpc version; expected \"2.0\""),
            ));
        }

        let Some(Value::String(method)) = obj.remove("method") else {
            return Some(jsonrpc_err_response(
                id.unwrap_or(Value::Null),
                &JsonRpcError::invalid_request("missing or non-string `method` field"),
            ));
        };

        // JSON-RPC 2.0 通知（无 id）或标准 `notifications/initialized` 均不返回响应体。
        if id.is_none() || method == "notifications/initialized" {
            debug!(method = method.as_str(), "received MCP notification");
            return None;
        }
        let id = id.unwrap_or(Value::Null);

        let outcome = match method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": self.protocol_version,
                "capabilities": {
                    "tools": {
                        "listChanged": false
                    }
                },
                "serverInfo": {
                    "name": self.server_info.name,
                    "version": self.server_info.version,
                }
            })),
            "ping" => Ok(Value::Object(Map::new())),
            "tools/list" => Ok(self.handle_tools_list()),
            "tools/call" => {
                let params = obj
                    .remove("params")
                    .unwrap_or_else(|| Value::Object(Map::new()));
                self.handle_tools_call(params)
            }
            other => Err(JsonRpcError::method_not_found(format!(
                "method `{other}` not found"
            ))),
        };

        Some(match outcome {
            Ok(result) => jsonrpc_ok_response(id, result),
            Err(error) => jsonrpc_err_response(id, &error),
        })
    }

    fn handle_tools_list(&self) -> Value {
        let tools = self
            .policy
            .with_read(|policy| self.registry.list_authorized_wire_values(policy));
        json!({ "tools": tools })
    }

    fn handle_tools_call(&self, params: Value) -> Result<Value, JsonRpcError> {
        let Value::Object(mut params_obj) = params else {
            return Err(JsonRpcError::invalid_params(
                "`tools/call` params must be a JSON object",
            ));
        };

        let Some(Value::String(name)) = params_obj.remove("name") else {
            return Err(JsonRpcError::invalid_params(
                "missing or empty tool `name` in `tools/call`",
            ));
        };
        if name.is_empty() {
            return Err(JsonRpcError::invalid_params(
                "missing or empty tool `name` in `tools/call`",
            ));
        }

        let arguments = match params_obj.remove("arguments") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(val) if val.is_object() => val,
            Some(_) => {
                return Err(JsonRpcError::invalid_params(
                    "`arguments` in `tools/call` must be a JSON object",
                ));
            }
        };

        let Some((spec, provider)) = self.registry.resolve_tool(&name) else {
            return Err(JsonRpcError::method_not_found(format!(
                "unknown tool `{name}`"
            )));
        };

        if let Err(reason) = self.policy.authorize_call(&spec, &arguments) {
            return Err(JsonRpcError::unauthorized_tier(reason));
        }

        let call_result = provider.call_tool(&name, arguments)?;
        Ok(call_result.to_value())
    }
}
