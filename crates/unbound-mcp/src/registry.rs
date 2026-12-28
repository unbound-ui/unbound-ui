use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, RwLock};

use serde_json::{Value, json};

use crate::policy::McpPolicy;
use crate::protocol::{JsonRpcError, ToolAnnotations, ToolCallResult};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub namespace: Option<String>,
    pub group: Option<String>,
    pub required_tier: crate::policy::McpCapabilityTier,
    pub annotations: Option<ToolAnnotations>,
}

impl McpToolSpec {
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

    #[must_use]
    pub fn with_namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = Some(namespace.into());
        self
    }

    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    #[must_use]
    pub fn with_annotations(mut self, annotations: ToolAnnotations) -> Self {
        self.annotations = Some(annotations);
        self
    }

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

pub trait ToolProvider: Send + Sync {
    fn provider_id(&self) -> &str;

    fn namespace(&self) -> Option<&str> {
        None
    }

    fn group(&self) -> Option<&str> {
        None
    }

    fn list_tools(&self) -> Vec<McpToolSpec>;

    fn resolve_tool_alias(&self, _name: &str) -> Option<String> {
        None
    }

    fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolCallResult, JsonRpcError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    EmptyProviderId,
    DuplicateProvider(String),
    EmptyToolName {
        provider_id: String,
    },
    DuplicateTool {
        tool_name: String,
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
}

#[derive(Default)]
struct RegistryInner {
    providers: Vec<RegisteredProvider>,
}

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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_provider(&self, provider: Arc<dyn ToolProvider>) -> Result<(), RegistryError> {
        let provider_id = provider.provider_id().trim().to_owned();
        if provider_id.is_empty() {
            return Err(RegistryError::EmptyProviderId);
        }

        let new_tools = provider.list_tools();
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

        for existing in &guard.providers {
            for tool in existing.provider.list_tools() {
                if seen_in_new.contains(tool.name.as_str()) {
                    return Err(RegistryError::DuplicateTool {
                        tool_name: tool.name,
                        existing_provider: existing.id.clone(),
                    });
                }
            }
        }

        guard.providers.push(RegisteredProvider {
            id: provider_id,
            provider,
        });
        Ok(())
    }

    pub fn unregister_provider(&self, provider_id: &str) -> bool {
        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = guard.providers.len();
        guard.providers.retain(|entry| entry.id != provider_id);
        guard.providers.len() != before
    }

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

    #[must_use]
    pub fn list_all_tools(&self) -> Vec<McpToolSpec> {
        let providers = self.providers_snapshot();
        let mut all = Vec::new();
        for provider in providers {
            all.extend(normalize_provider_tools(provider.as_ref()));
        }
        all
    }

    #[must_use]
    pub fn list_tools_by_namespace(&self, namespace: &str) -> Vec<McpToolSpec> {
        let providers = self.providers_snapshot();
        let mut out = Vec::new();
        for provider in providers {
            for mut spec in provider.list_tools() {
                apply_provider_defaults(&mut spec, provider.as_ref());
                if spec.namespace.as_deref() == Some(namespace) {
                    out.push(spec);
                }
            }
        }
        out
    }

    #[must_use]
    pub fn list_tools_by_group(&self, group: &str) -> Vec<McpToolSpec> {
        let providers = self.providers_snapshot();
        let mut out = Vec::new();
        for provider in providers {
            for mut spec in provider.list_tools() {
                apply_provider_defaults(&mut spec, provider.as_ref());
                if spec.group.as_deref() == Some(group) {
                    out.push(spec);
                }
            }
        }
        out
    }

    #[must_use]
    pub fn list_authorized_tools(&self, policy: &McpPolicy) -> Vec<McpToolSpec> {
        let providers = self.providers_snapshot();
        let mut out = Vec::new();
        for provider in providers {
            for mut spec in provider.list_tools() {
                apply_provider_defaults(&mut spec, provider.as_ref());
                if policy.is_tool_visible(&spec) {
                    out.push(spec);
                }
            }
        }
        out
    }

    #[must_use]
    pub(crate) fn list_authorized_wire_values(&self, policy: &McpPolicy) -> Vec<Value> {
        let providers = self.providers_snapshot();
        let mut out = Vec::new();
        for provider in providers {
            for mut spec in provider.list_tools() {
                apply_provider_defaults(&mut spec, provider.as_ref());
                if policy.is_tool_visible(&spec) {
                    out.push(spec.to_wire_value());
                }
            }
        }
        out
    }

    #[must_use]
    pub fn resolve_tool(&self, name: &str) -> Option<(McpToolSpec, Arc<dyn ToolProvider>)> {
        let providers = self.providers_snapshot();
        for provider in &providers {
            for mut spec in provider.list_tools() {
                if spec.name == name {
                    apply_provider_defaults(&mut spec, provider.as_ref());
                    return Some((spec, Arc::clone(provider)));
                }
            }
        }
        let dot_normalized = name.contains('.').then(|| name.replace('.', "_"));
        for provider in providers {
            let resolved_name = provider
                .resolve_tool_alias(name)
                .or_else(|| dot_normalized.clone());
            if let Some(target_name) = resolved_name {
                for mut spec in provider.list_tools() {
                    if spec.name == target_name {
                        apply_provider_defaults(&mut spec, provider.as_ref());
                        return Some((spec, provider));
                    }
                }
            }
        }
        None
    }

    fn providers_snapshot(&self) -> Vec<Arc<dyn ToolProvider>> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .providers
            .iter()
            .map(|entry| Arc::clone(&entry.provider))
            .collect()
    }
}

#[inline]
fn apply_provider_defaults(spec: &mut McpToolSpec, provider: &dyn ToolProvider) {
    if spec.namespace.is_none()
        && let Some(ns) = provider.namespace()
    {
        spec.namespace = Some(ns.to_owned());
    }
    if spec.group.is_none()
        && let Some(grp) = provider.group()
    {
        spec.group = Some(grp.to_owned());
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
