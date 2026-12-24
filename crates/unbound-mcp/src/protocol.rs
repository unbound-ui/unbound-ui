//! MCP JSON-RPC 2.0 协议类型、工具定义与标准错误码。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// JSON-RPC 协议版本号常量。
pub const JSONRPC_VERSION: &str = "2.0";

/// 默认协商的 MCP 协议版本。
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON 解析错误码（JSON-RPC 2.0 Parse error）。
pub const ERR_PARSE_ERROR: i32 = -32700;

/// 无效请求错误码（JSON-RPC 2.0 Invalid Request）。
pub const ERR_INVALID_REQUEST: i32 = -32600;

/// 方法或工具未找到错误码（JSON-RPC 2.0 Method not found）。
pub const ERR_METHOD_NOT_FOUND: i32 = -32601;

/// 参数校验失败错误码（JSON-RPC 2.0 Invalid params）。
pub const ERR_INVALID_PARAMS: i32 = -32602;

/// 服务端内部错误码（JSON-RPC 2.0 Internal error）。
pub const ERR_INTERNAL_ERROR: i32 = -32603;

/// 权限档位或运行时策略拒绝错误码（MCP 服务端自定义错误区间 `-32000..-32099`）。
pub const ERR_UNAUTHORIZED_TIER: i32 = -32001;

/// JSON-RPC 2.0 错误对象。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonRpcError {
    /// 标准或服务端自定义错误码。
    pub code: i32,
    /// 面向调用方的英文错误摘要。
    pub message: String,
    /// 可选结构化附加诊断数据。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    /// 构造指定错误码与消息的 JSON-RPC 错误。
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// 附带结构化诊断载荷。
    #[must_use]
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// 构造 `-32700` JSON 解析错误。
    #[must_use]
    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(ERR_PARSE_ERROR, message)
    }

    /// 构造 `-32600` 无效请求错误。
    #[must_use]
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_REQUEST, message)
    }

    /// 构造 `-32601` 方法或工具未找到错误。
    #[must_use]
    pub fn method_not_found(message: impl Into<String>) -> Self {
        Self::new(ERR_METHOD_NOT_FOUND, message)
    }

    /// 构造 `-32602` 参数无效错误。
    #[must_use]
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_PARAMS, message)
    }

    /// 构造 `-32603` 内部错误。
    #[must_use]
    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new(ERR_INTERNAL_ERROR, message)
    }

    /// 构造 `-32001` 权限档位未授权错误。
    #[must_use]
    pub fn unauthorized_tier(message: impl Into<String>) -> Self {
        Self::new(ERR_UNAUTHORIZED_TIER, message)
    }
}

/// 构造标准 JSON-RPC 2.0 成功响应对象。
#[must_use]
pub fn jsonrpc_ok_response(id: Value, result: Value) -> Value {
    let mut map = Map::with_capacity(3);
    map.insert(
        "jsonrpc".to_owned(),
        Value::String(JSONRPC_VERSION.to_owned()),
    );
    map.insert("id".to_owned(), id);
    map.insert("result".to_owned(), result);
    Value::Object(map)
}

/// 构造标准 JSON-RPC 2.0 错误响应对象。
#[must_use]
pub fn jsonrpc_err_response(id: Value, error: &JsonRpcError) -> Value {
    let mut err_map = Map::with_capacity(if error.data.is_some() { 3 } else { 2 });
    err_map.insert("code".to_owned(), Value::from(error.code));
    err_map.insert("message".to_owned(), Value::String(error.message.clone()));
    if let Some(ref data) = error.data {
        err_map.insert("data".to_owned(), data.clone());
    }
    let mut map = Map::with_capacity(3);
    map.insert(
        "jsonrpc".to_owned(),
        Value::String(JSONRPC_VERSION.to_owned()),
    );
    map.insert("id".to_owned(), id);
    map.insert("error".to_owned(), Value::Object(err_map));
    Value::Object(map)
}

/// MCP 服务端标识信息（用于 `initialize` 握手返回 `serverInfo`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// 服务端名称。
    pub name: String,
    /// 服务端版本号。
    pub version: String,
}

impl ServerInfo {
    /// 创建新的服务端标识信息。
    #[must_use]
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }
}

/// MCP 工具行为注解提示（对应 MCP `annotations` 字段）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAnnotations {
    /// 工具是否仅执行只读操作。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_hint: Option<bool>,
    /// 工具是否可能产生破坏性副作用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destructive_hint: Option<bool>,
    /// 工具重复调用是否具备幂等性。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idempotent_hint: Option<bool>,
    /// 工具是否与外部开放世界交互。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_world_hint: Option<bool>,
}

/// MCP 工具调用内容块。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum McpContent {
    /// 纯文本或序列化 JSON 文本内容块。
    Text {
        /// 文本正文。
        text: String,
    },
    /// Base64 编码图像内容块。
    Image {
        /// Base64 编码字节串。
        data: String,
        /// MIME 类型（例如 `image/png`）。
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

/// MCP `tools/call` 标准返回载荷。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallResult {
    /// 返回给模型的多模态内容列表。
    pub content: Vec<McpContent>,
    /// 是否将本次结果标记为工具执行期错误。
    #[serde(rename = "isError", skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
}

impl ToolCallResult {
    /// 构造单段文本成功结果。
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![McpContent::Text { text: text.into() }],
            is_error: None,
        }
    }

    /// 将 JSON 值格式化为可读 JSON 文本并包装为成功结果。
    #[must_use]
    pub fn json(value: &Value) -> Self {
        let text = serde_json::to_string_pretty(value).unwrap_or_default();
        Self::text(text)
    }

    /// 将 `Result<Value, String>` 转换为标准 MCP 工具结果（错误映射为 `isError: true`）。
    #[must_use]
    pub fn from_json_result(outcome: Result<Value, String>) -> Self {
        match outcome {
            Ok(val) => Self::json(&val),
            Err(err) => Self::error(err),
        }
    }

    /// 构造单张 Base64 图像成功结果。
    #[must_use]
    pub fn image(data_base64: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            content: vec![McpContent::Image {
                data: data_base64.into(),
                mime_type: mime_type.into(),
            }],
            is_error: None,
        }
    }

    /// 构造工具执行期错误结果（`isError: true`）。
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![McpContent::Text {
                text: message.into(),
            }],
            is_error: Some(true),
        }
    }

    /// 转换为标准 JSON 值。
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| {
            json!({
                "isError": true,
                "content": [{ "type": "text", "text": "failed to serialize tool call result" }]
            })
        })
    }
}
