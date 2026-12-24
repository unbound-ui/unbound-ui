//! MCP 权限档位（`McpCapabilityTier`）与运行时策略过滤器。

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::McpToolSpec;

/// 运行时工具调用拦截器回调签名（可用于隐私锁或业务细粒度策略校验）。
pub type ToolCallGuard =
    Arc<dyn Fn(&McpToolSpec, &Value) -> Result<(), String> + Send + Sync + 'static>;

/// MCP 工具所需的权限档位与可扩展业务 Scope。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpCapabilityTier {
    /// 基础公开自省能力（例如状态查询、健康检查）。
    Public,
    /// 只读业务数据或只读状态查询能力。
    ReadOnly,
    /// 业务数据写入与修改能力。
    Write,
    /// 高危桌面 UI 操控能力（点击、输入、截图、剪贴板、窗口调整等），默认关闭。
    UiControl,
    /// 高危管理或测试注入能力，默认关闭。
    Admin,
    /// 上层应用自定义的业务权限档位或 Scope（例如 `app.assets.read`）。
    Custom(String),
}

impl McpCapabilityTier {
    /// 构造自定义业务权限档位。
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

/// MCP 运行时权限策略：控制工具在 `tools/list` 的可见性与 `tools/call` 的执行授权。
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
    /// 默认安全策略：仅开放 `Public` 与 `ReadOnly`，默认关闭 `Write`、`UiControl`、`Admin` 及自定义档位。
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
    /// 仅放行指定集合中的权限档位。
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

    /// 放行全部内置标准权限档位（不包含未显式声明的 `Custom` 业务档位）。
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

    /// 开启指定权限档位。
    pub fn enable_tier(&mut self, tier: McpCapabilityTier) -> &mut Self {
        self.allowed_tiers.insert(tier);
        self
    }

    /// 关闭指定权限档位。
    pub fn disable_tier(&mut self, tier: &McpCapabilityTier) -> &mut Self {
        self.allowed_tiers.remove(tier);
        self
    }

    /// 挂载可选的调用期自定义守卫拦截器（如隐私锁校验）。
    pub fn set_call_guard(&mut self, guard: Option<ToolCallGuard>) -> &mut Self {
        self.call_guard = guard;
        self
    }

    /// 返回当前已授权的权限档位只读视图。
    #[must_use]
    pub fn allowed_tiers(&self) -> &BTreeSet<McpCapabilityTier> {
        &self.allowed_tiers
    }

    /// 判断某权限档位当前是否已授权。
    #[must_use]
    pub fn is_tier_allowed(&self, tier: &McpCapabilityTier) -> bool {
        self.allowed_tiers.contains(tier)
    }

    /// 判断工具在 `tools/list` 阶段是否应对客户端可见。
    #[must_use]
    pub fn is_tool_visible(&self, tool: &McpToolSpec) -> bool {
        self.is_tier_allowed(&tool.required_tier)
    }

    /// 在 `tools/call` 执行阶段进行双重校验（档位授权 + 可选调用守卫）。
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

/// 线程安全的共享运行时策略容器，支持服务运行期间热更新权限档位。
#[derive(Clone, Debug, Default)]
pub struct McpPolicyStore {
    inner: Arc<RwLock<McpPolicy>>,
}

impl McpPolicyStore {
    /// 使用初始策略创建共享策略容器。
    #[must_use]
    pub fn new(policy: McpPolicy) -> Self {
        Self {
            inner: Arc::new(RwLock::new(policy)),
        }
    }

    /// 读取当前策略快照。
    #[must_use]
    pub fn snapshot(&self) -> McpPolicy {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// 原地修改当前运行时策略。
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

    /// 在读锁内零克隆访问当前策略（避免高频 `tools/list` 路径克隆整套 `BTreeSet`）。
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

    /// 零克隆执行 `tools/call` 档位授权校验，并在释放读锁后调用可选守卫回调以防重入死锁。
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

    /// 快捷开启指定权限档位。
    pub fn enable_tier(&self, tier: McpCapabilityTier) {
        self.update(|policy| {
            policy.enable_tier(tier);
        });
    }

    /// 快捷关闭指定权限档位。
    pub fn disable_tier(&self, tier: &McpCapabilityTier) {
        self.update(|policy| {
            policy.disable_tier(tier);
        });
    }
}
