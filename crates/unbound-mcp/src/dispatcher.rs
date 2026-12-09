//! MCP JSON-RPC 2.0 生命周期调度器（`McpDispatcher`）。

use std::sync::Arc;

use serde_json::{Value, json};
use tracing::debug;

use crate::policy::McpPolicyStore;
use crate::protocol::{
    JSONRPC_VERSION, JsonRpcError, MCP_PROTOCOL_VERSION, ServerInfo, jsonrpc_err_response,
    jsonrpc_ok_response,
};
use crate::registry::McpToolRegistry;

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
        }
    }

    /// 覆盖 `initialize` 握手返回的协议版本字符串。
    #[must_use]
    pub fn with_protocol_version(mut self, version: impl Into<String>) -> Self {
        self.protocol_version = version.into();
        self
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
        let Some(obj) = req.as_object() else {
            return Some(jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::invalid_request("JSON-RPC request must be a JSON object"),
            ));
        };

        let id = obj.get("id").cloned();

        if let Some(version) = obj.get("jsonrpc")
            && version.as_str() != Some(JSONRPC_VERSION)
        {
            return Some(jsonrpc_err_response(
                id.unwrap_or(Value::Null),
                &JsonRpcError::invalid_request("unsupported jsonrpc version; expected \"2.0\""),
            ));
        }

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return Some(jsonrpc_err_response(
                id.unwrap_or(Value::Null),
                &JsonRpcError::invalid_request("missing or non-string `method` field"),
            ));
        };

        let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC 2.0 通知（无 id）或标准 `notifications/initialized` 均不返回响应体。
        if id.is_none() || method == "notifications/initialized" {
            debug!(method, "received MCP notification");
            return None;
        }
        let id = id.unwrap_or(Value::Null);

        let outcome = match method {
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
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.handle_tools_list()),
            "tools/call" => self.handle_tools_call(params),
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
        let policy = self.policy.snapshot();
        let tools: Vec<Value> = self
            .registry
            .list_authorized_tools(&policy)
            .into_iter()
            .map(|spec| spec.to_wire_value())
            .collect();
        json!({ "tools": tools })
    }

    fn handle_tools_call(&self, params: Value) -> Result<Value, JsonRpcError> {
        let Some(params_obj) = params.as_object() else {
            return Err(JsonRpcError::invalid_params(
                "`tools/call` params must be a JSON object",
            ));
        };

        let Some(name) = params_obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            return Err(JsonRpcError::invalid_params(
                "missing or empty tool `name` in `tools/call`",
            ));
        };

        let arguments = match params_obj.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(val) if val.is_object() => val.clone(),
            Some(_) => {
                return Err(JsonRpcError::invalid_params(
                    "`arguments` in `tools/call` must be a JSON object",
                ));
            }
        };

        let Some((spec, provider)) = self.registry.resolve_tool(name) else {
            return Err(JsonRpcError::method_not_found(format!(
                "unknown tool `{name}`"
            )));
        };

        let policy = self.policy.snapshot();
        if let Err(reason) = policy.authorize_call(&spec, &arguments) {
            return Err(JsonRpcError::unauthorized_tier(reason));
        }

        let call_result = provider.call_tool(name, arguments)?;
        Ok(call_result.to_value())
    }
}
