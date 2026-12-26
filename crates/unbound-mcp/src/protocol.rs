use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const JSONRPC_VERSION: &str = "2.0";

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

pub const ERR_PARSE_ERROR: i32 = -32700;

pub const ERR_INVALID_REQUEST: i32 = -32600;

pub const ERR_METHOD_NOT_FOUND: i32 = -32601;

pub const ERR_INVALID_PARAMS: i32 = -32602;

pub const ERR_INTERNAL_ERROR: i32 = -32603;

pub const ERR_UNAUTHORIZED_TIER: i32 = -32001;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    #[must_use]
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    #[must_use]
    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(ERR_PARSE_ERROR, message)
    }

    #[must_use]
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_REQUEST, message)
    }

    #[must_use]
    pub fn method_not_found(message: impl Into<String>) -> Self {
        Self::new(ERR_METHOD_NOT_FOUND, message)
    }

    #[must_use]
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_PARAMS, message)
    }

    #[must_use]
    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new(ERR_INTERNAL_ERROR, message)
    }

    #[must_use]
    pub fn unauthorized_tier(message: impl Into<String>) -> Self {
        Self::new(ERR_UNAUTHORIZED_TIER, message)
    }
}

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
}

impl ServerInfo {
    #[must_use]
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAnnotations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_hint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destructive_hint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idempotent_hint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_world_hint: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum McpContent {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallResult {
    pub content: Vec<McpContent>,
    #[serde(rename = "isError", skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
}

impl ToolCallResult {
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![McpContent::Text { text: text.into() }],
            is_error: None,
        }
    }

    #[must_use]
    pub fn json(value: &Value) -> Self {
        let text = serde_json::to_string_pretty(value).unwrap_or_default();
        Self::text(text)
    }

    #[must_use]
    pub fn from_json_result(outcome: Result<Value, String>) -> Self {
        match outcome {
            Ok(val) => Self::json(&val),
            Err(err) => Self::error(err),
        }
    }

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

    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![McpContent::Text {
                text: message.into(),
            }],
            is_error: Some(true),
        }
    }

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
