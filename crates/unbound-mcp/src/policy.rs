use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::McpToolSpec;

pub type ToolCallGuard =
    Arc<dyn Fn(&McpToolSpec, &Value) -> Result<(), String> + Send + Sync + 'static>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpCapabilityTier {
    Public,
    ReadOnly,
    Write,
    UiControl,
    Admin,
    Custom(String),
}

impl McpCapabilityTier {
    #[must_use]
    pub fn custom(scope: impl Into<String>) -> Self {
        Self::Custom(scope.into())
    }
}

impl fmt::Display for McpCapabilityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public => f.write_str("public"),
            Self::ReadOnly => f.write_str("read_only"),
            Self::Write => f.write_str("write"),
            Self::UiControl => f.write_str("ui_control"),
            Self::Admin => f.write_str("admin"),
            Self::Custom(scope) => write!(f, "custom:{scope}"),
        }
    }
}

#[derive(Clone)]
pub struct McpPolicy {
    allowed_tiers: BTreeSet<McpCapabilityTier>,
    call_guard: Option<ToolCallGuard>,
}

impl fmt::Debug for McpPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpPolicy")
            .field("allowed_tiers", &self.allowed_tiers)
            .field("has_call_guard", &self.call_guard.is_some())
            .finish()
    }
}

impl Default for McpPolicy {
    fn default() -> Self {
        let mut allowed_tiers = BTreeSet::new();
        allowed_tiers.insert(McpCapabilityTier::Public);
        allowed_tiers.insert(McpCapabilityTier::ReadOnly);
        Self {
            allowed_tiers,
            call_guard: None,
        }
    }
}

impl McpPolicy {
    #[must_use]
    pub fn allow_only<I>(tiers: I) -> Self
    where
        I: IntoIterator<Item = McpCapabilityTier>,
    {
        Self {
            allowed_tiers: tiers.into_iter().collect(),
            call_guard: None,
        }
    }

    #[must_use]
    pub fn allow_all_builtin() -> Self {
        Self::allow_only([
            McpCapabilityTier::Public,
            McpCapabilityTier::ReadOnly,
            McpCapabilityTier::Write,
            McpCapabilityTier::UiControl,
            McpCapabilityTier::Admin,
        ])
    }

    pub fn enable_tier(&mut self, tier: McpCapabilityTier) -> &mut Self {
        self.allowed_tiers.insert(tier);
        self
    }

    pub fn disable_tier(&mut self, tier: &McpCapabilityTier) -> &mut Self {
        self.allowed_tiers.remove(tier);
        self
    }

    pub fn set_call_guard(&mut self, guard: Option<ToolCallGuard>) -> &mut Self {
        self.call_guard = guard;
        self
    }

    #[must_use]
    pub fn allowed_tiers(&self) -> &BTreeSet<McpCapabilityTier> {
        &self.allowed_tiers
    }

    #[must_use]
    pub fn is_tier_allowed(&self, tier: &McpCapabilityTier) -> bool {
        self.allowed_tiers.contains(tier)
    }

    #[must_use]
    pub fn is_tool_visible(&self, tool: &McpToolSpec) -> bool {
        self.is_tier_allowed(&tool.required_tier)
    }

    pub fn authorize_call(&self, tool: &McpToolSpec, arguments: &Value) -> Result<(), String> {
        if !self.is_tier_allowed(&tool.required_tier) {
            return Err(format!(
                "tool `{}` requires unauthorized capability tier `{}`",
                tool.name, tool.required_tier
            ));
        }
        if let Some(ref guard) = self.call_guard {
            guard(tool, arguments)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct McpPolicyStore {
    inner: Arc<RwLock<McpPolicy>>,
}

impl McpPolicyStore {
    #[must_use]
    pub fn new(policy: McpPolicy) -> Self {
        Self {
            inner: Arc::new(RwLock::new(policy)),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> McpPolicy {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn update<F>(&self, f: F)
    where
        F: FnOnce(&mut McpPolicy),
    {
        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut guard);
    }

    pub(crate) fn with_read<R, F>(&self, f: F) -> R
    where
        F: FnOnce(&McpPolicy) -> R,
    {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&guard)
    }

    pub(crate) fn authorize_call(
        &self,
        tool: &McpToolSpec,
        arguments: &Value,
    ) -> Result<(), String> {
        let call_guard = {
            let guard = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.is_tier_allowed(&tool.required_tier) {
                return Err(format!(
                    "tool `{}` requires unauthorized capability tier `{}`",
                    tool.name, tool.required_tier
                ));
            }
            guard.call_guard.clone()
        };
        if let Some(guard_fn) = call_guard {
            guard_fn(tool, arguments)?;
        }
        Ok(())
    }

    pub fn enable_tier(&self, tier: McpCapabilityTier) {
        self.update(|policy| {
            policy.enable_tier(tier);
        });
    }

    pub fn disable_tier(&self, tier: &McpCapabilityTier) {
        self.update(|policy| {
            policy.disable_tier(tier);
        });
    }
}
