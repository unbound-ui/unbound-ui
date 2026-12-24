//! 可扩展 `ToolProvider` 接口与动态 `McpToolRegistry` 工具注册表。

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};

use crate::policy::McpPolicy;
use crate::protocol::{JsonRpcError, ToolAnnotations, ToolCallResult};

/// 单个 MCP 工具的注册规格（包含协议字段与内部治理元数据）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpToolSpec {
    /// MCP 工具唯一名称。
    pub name: String,
    /// 工具功能说明（面向模型与调用方）。
    pub description: String,
    /// 工具入参 JSON Schema 对象。
    pub input_schema: Value,
    /// 所属命名空间（可由提供者自动继承）。
    pub namespace: Option<String>,
    /// 所属功能分组（可由提供者自动继承）。
    pub group: Option<String>,
    /// 调用该工具所需的最低 MCP 权限档位。
    pub required_tier: crate::policy::McpCapabilityTier,
    /// 可选 MCP 工具行为注解提示。
    pub annotations: Option<ToolAnnotations>,
}

impl McpToolSpec {
    /// 创建基础工具规格，默认 JSON Schema 为空对象且要求 `Public` 权限档位。
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
        required_tier: crate::policy::McpCapabilityTier,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            namespace: None,
            group: None,
            required_tier,
            annotations: None,
        }
    }

    /// 设置工具命名空间。
    #[must_use]
    pub fn with_namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = Some(namespace.into());
        self
    }

    /// 设置工具分组。
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// 设置工具行为注解提示。
    #[must_use]
    pub fn with_annotations(mut self, annotations: ToolAnnotations) -> Self {
        self.annotations = Some(annotations);
        self
    }

    /// 序列化为标准 MCP `tools/list` 协议元素（不泄露内部权限档位等治理字段）。
    #[must_use]
    pub fn to_wire_value(&self) -> Value {
        let mut obj = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
        });
        if let Some(ref annotations) = self.annotations
            && let Ok(ann_val) = serde_json::to_value(annotations)
        {
            obj["annotations"] = ann_val;
        }
        obj
    }
}

/// 可扩展 MCP 工具提供者接口。
///
/// 上层应用（或 `unbound-app` 的 UI 控制面）通过实现此 trait 注入业务工具，
/// 无需修改协议层或传输层代码。
pub trait ToolProvider: Send + Sync {
    /// 提供者全局唯一标识符（用于注册冲突检测与动态注销）。
    fn provider_id(&self) -> &str;

    /// 可选默认命名空间，自动补全到未单独指定 `namespace` 的工具规格上。
    fn namespace(&self) -> Option<&str> {
        None
    }

    /// 可选默认分组名，自动补全到未单独指定 `group` 的工具规格上。
    fn group(&self) -> Option<&str> {
        None
    }

    /// 返回当前提供者暴露的所有工具规格（由注册表按策略统一过滤）。
    fn list_tools(&self) -> Vec<McpToolSpec>;

    /// 执行指定名称的工具调用。
    fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolCallResult, JsonRpcError>;
}

/// 工具注册表错误类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// 提供者 ID 为空。
    EmptyProviderId,
    /// 同名提供者已注册。
    DuplicateProvider(String),
    /// 工具名为空。
    EmptyToolName {
        /// 触发错误的提供者 ID。
        provider_id: String,
    },
    /// 工具名与已有提供者冲突。
    DuplicateTool {
        /// 冲突的工具名。
        tool_name: String,
        /// 已占用该工具名的提供者 ID。
        existing_provider: String,
    },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyProviderId => f.write_str("tool provider id must not be empty"),
            Self::DuplicateProvider(id) => write!(f, "tool provider `{id}` is already registered"),
            Self::EmptyToolName { provider_id } => {
                write!(
                    f,
                    "tool provider `{provider_id}` declared an empty tool name"
                )
            }
            Self::DuplicateTool {
                tool_name,
                existing_provider,
            } => write!(
                f,
                "tool `{tool_name}` is already registered by provider `{existing_provider}`"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}

struct RegisteredProvider {
    id: String,
    provider: Arc<dyn ToolProvider>,
    cached_tools: Vec<McpToolSpec>,
}

#[derive(Clone, Copy)]
struct ToolIndexEntry {
    provider_idx: usize,
    tool_idx: usize,
}

#[derive(Default)]
struct RegistryInner {
    providers: Vec<RegisteredProvider>,
    /// 工具名到 `(provider_idx, tool_idx)` 的 O(1) 索引，用于高频 `resolve_tool` 与冲突检查。
    tool_index: HashMap<String, ToolIndexEntry>,
}

impl RegistryInner {
    fn rebuild_tool_index(&mut self) {
        self.tool_index.clear();
        for (provider_idx, entry) in self.providers.iter().enumerate() {
            for (tool_idx, spec) in entry.cached_tools.iter().enumerate() {
                self.tool_index.insert(
                    spec.name.clone(),
                    ToolIndexEntry {
                        provider_idx,
                        tool_idx,
                    },
                );
            }
        }
    }
}

/// 线程安全的 MCP 工具注册表，支持动态注册、注销、按命名空间/分组自省与策略过滤。
#[derive(Default)]
pub struct McpToolRegistry {
    inner: RwLock<RegistryInner>,
}

impl fmt::Debug for McpToolRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = self.provider_ids();
        f.debug_struct("McpToolRegistry")
            .field("providers", &ids)
            .finish()
    }
}

impl McpToolRegistry {
    /// 创建空工具注册表。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 动态注册一个工具提供者，校验提供者 ID 与静态声明工具名的唯一性。
    pub fn register_provider(&self, provider: Arc<dyn ToolProvider>) -> Result<(), RegistryError> {
        let provider_id = provider.provider_id().trim().to_owned();
        if provider_id.is_empty() {
            return Err(RegistryError::EmptyProviderId);
        }

        let new_tools = normalize_provider_tools(provider.as_ref());
        let mut seen_in_new: HashSet<&str> = HashSet::with_capacity(new_tools.len());
        for tool in &new_tools {
            if tool.name.trim().is_empty() {
                return Err(RegistryError::EmptyToolName { provider_id });
            }
            if !seen_in_new.insert(tool.name.as_str()) {
                return Err(RegistryError::DuplicateTool {
                    tool_name: tool.name.clone(),
                    existing_provider: provider_id,
                });
            }
        }

        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.providers.iter().any(|entry| entry.id == provider_id) {
            return Err(RegistryError::DuplicateProvider(provider_id));
        }

        for tool in &new_tools {
            if let Some(existing_entry) = guard.tool_index.get(tool.name.as_str()) {
                let existing_provider = guard.providers[existing_entry.provider_idx].id.clone();
                return Err(RegistryError::DuplicateTool {
                    tool_name: tool.name.clone(),
                    existing_provider,
                });
            }
        }

        let provider_idx = guard.providers.len();
        for (tool_idx, tool) in new_tools.iter().enumerate() {
            guard.tool_index.insert(
                tool.name.clone(),
                ToolIndexEntry {
                    provider_idx,
                    tool_idx,
                },
            );
        }
        guard.providers.push(RegisteredProvider {
            id: provider_id,
            provider,
            cached_tools: new_tools,
        });
        Ok(())
    }

    /// 按提供者 ID 动态注销工具提供者；若存在并成功移除返回 `true`。
    pub fn unregister_provider(&self, provider_id: &str) -> bool {
        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = guard.providers.len();
        guard.providers.retain(|entry| entry.id != provider_id);
        let removed = guard.providers.len() != before;
        if removed {
            guard.rebuild_tool_index();
        }
        removed
    }

    /// 返回当前已注册的所有提供者 ID 列表。
    #[must_use]
    pub fn provider_ids(&self) -> Vec<String> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .providers
            .iter()
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// 列举所有已注册工具（未经过权限策略过滤，供内部自省使用）。
    #[must_use]
    pub fn list_all_tools(&self) -> Vec<McpToolSpec> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut all = Vec::with_capacity(guard.tool_index.len());
        for entry in &guard.providers {
            all.extend(entry.cached_tools.iter().cloned());
        }
        all
    }

    /// 按指定命名空间筛选工具规格。
    #[must_use]
    pub fn list_tools_by_namespace(&self, namespace: &str) -> Vec<McpToolSpec> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .providers
            .iter()
            .flat_map(|entry| entry.cached_tools.iter())
            .filter(|tool| tool.namespace.as_deref() == Some(namespace))
            .cloned()
            .collect()
    }

    /// 按指定分组名筛选工具规格。
    #[must_use]
    pub fn list_tools_by_group(&self, group: &str) -> Vec<McpToolSpec> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .providers
            .iter()
            .flat_map(|entry| entry.cached_tools.iter())
            .filter(|tool| tool.group.as_deref() == Some(group))
            .cloned()
            .collect()
    }

    /// 按运行时权限策略过滤并返回对客户端可见的工具规格列表。
    #[must_use]
    pub fn list_authorized_tools(&self, policy: &McpPolicy) -> Vec<McpToolSpec> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .providers
            .iter()
            .flat_map(|entry| entry.cached_tools.iter())
            .filter(|tool| policy.is_tool_visible(tool))
            .cloned()
            .collect()
    }

    /// 按运行时权限策略直接构造 `tools/list` 线格式 JSON 列表，跳过中间 `Vec<McpToolSpec>` 克隆。
    #[must_use]
    pub(crate) fn list_authorized_wire_values(&self, policy: &McpPolicy) -> Vec<Value> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = Vec::with_capacity(guard.tool_index.len());
        for entry in &guard.providers {
            for tool in &entry.cached_tools {
                if policy.is_tool_visible(tool) {
                    out.push(tool.to_wire_value());
                }
            }
        }
        out
    }

    /// 根据工具名 O(1) 解析对应的工具规格与所属提供者。
    #[must_use]
    pub fn resolve_tool(&self, name: &str) -> Option<(McpToolSpec, Arc<dyn ToolProvider>)> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&idx) = guard.tool_index.get(name) {
            let entry = &guard.providers[idx.provider_idx];
            return Some((
                entry.cached_tools[idx.tool_idx].clone(),
                Arc::clone(&entry.provider),
            ));
        }
        None
    }
}

fn normalize_provider_tools(provider: &dyn ToolProvider) -> Vec<McpToolSpec> {
    let default_ns = provider.namespace();
    let default_group = provider.group();
    let mut tools = provider.list_tools();
    if default_ns.is_some() || default_group.is_some() {
        for spec in &mut tools {
            if spec.namespace.is_none()
                && let Some(ns) = default_ns
            {
                spec.namespace = Some(ns.to_owned());
            }
            if spec.group.is_none()
                && let Some(grp) = default_group
            {
                spec.group = Some(grp.to_owned());
            }
        }
    }
    tools
}
