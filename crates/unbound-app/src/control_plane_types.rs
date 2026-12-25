//! 控制面无条件编译的纯值协议类型。
//!
//! 本模块不依赖任何运行时、网络或平台特性，不受 `control-plane` feature 门控，
//! 供 `unbound-app` 与上层 `unbound-ui` 在默认构建及 `--no-default-features` 下
//! 共享同一份策略、传输模式与自省元数据类型，避免重复定义与漂移。

use serde::{Deserialize, Serialize};

/// 控制面启用策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlPlanePolicy {
    /// 自动策略：Release 默认关闭，除非存在 `--ctl`、`UNBOUND_CTL=1`；Debug/测试默认开启（除非 `--no-ctl` 或 `UNBOUND_CTL=0`）。
    #[default]
    Auto,
    /// 强制开启控制面网关。
    Enabled,
    /// 强制关闭控制面网关。
    Disabled,
}

/// 控制面网关传输模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlPlaneTransport {
    /// 默认：仅监听本地无端口 IPC（Unix Domain Socket / Windows Named Pipe），不开放任何 TCP 端口。
    #[default]
    LocalIpc,
    /// 仅监听本机回环 TCP HTTP（`127.0.0.1:0`）。
    LoopbackHttp,
    /// 双栈模式：同时监听本地无端口 IPC 与本机回环 TCP HTTP（`127.0.0.1:0`）。
    Dual,
}

/// 自定义控制面业务命令的风险分级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandRisk {
    /// 只读查询，不修改应用或外部持久化状态。
    ReadOnly,
    /// 修改应用内存或工作区状态，但无不可逆破坏性副作用。
    Mutating,
    /// 具有破坏性或不可逆副作用（如删除数据、重置配置、外部提交）。
    Destructive,
}

impl CommandRisk {
    /// 返回与 `serde(rename_all = "snake_case")` 一致的稳定风险标识字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Mutating => "mutating",
            Self::Destructive => "destructive",
        }
    }
}

/// 应用注册的自定义业务命令自省描述（建议以 `app.` 命名空间开头）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlCommandSpec {
    /// 命令名称（建议以 `app.` 开头，例如 `app.export_scene`）。
    pub name: String,
    /// 面向 AI Agent 与人类开发者的简明语义说明。
    pub description: String,
    /// 命令风险分级。
    pub risk: CommandRisk,
    /// 参数 JSON Schema（对象模式，例如 `{"type":"object","properties":{...}}`）。
    #[serde(alias = "params_schema")]
    pub params_schema: serde_json::Value,
}

/// 应用自绘或业务自定义控件的只读语义状态描述（供 `app.control.inspect` 返回）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomControlInfo {
    /// 自定义控件唯一稳定标识。
    #[serde(alias = "control_id")]
    pub control_id: String,
    /// 控件角色（如 `"canvas"`, `"timeline"`, `"node_graph"`）。
    pub role: String,
    /// 面向人类与 Agent 的可读标签。
    pub label: String,
    /// 控件当前结构化状态快照。
    pub state: serde_json::Value,
    /// 该控件支持的语义动作名称列表（供 `app.control.action` 调用）。
    pub actions: Vec<String>,
}

/// 判定用户级全局 Kill Switch 是否激活。
///
/// 当 `UNBOUND_CONTROL_PLANE` 为 `off` / `0` / `false`（忽略大小写与首尾空白）
/// 或 `UNBOUND_CTL` 为 `0` / `false` / `off`（忽略大小写与首尾空白）时返回 `true`。
#[must_use]
pub fn is_kill_switch_active(env_control_plane: Option<&str>, env_ctl: Option<&str>) -> bool {
    let is_off_value = |val: &str| {
        let trimmed = val.trim();
        trimmed == "0"
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("false")
    };
    env_control_plane.is_some_and(is_off_value) || env_ctl.is_some_and(is_off_value)
}

/// 纯函数判定控制面最终是否启用（综合策略、编译模式、命令行参数、环境变量与全局 Kill Switch）。
///
/// 用户级 Kill Switch（`UNBOUND_CONTROL_PLANE=off|0|false` 或 `UNBOUND_CTL=0|false|off`）
/// 优先级最高，即使 `policy == ControlPlanePolicy::Enabled` 也会无条件返回 `false`。
#[must_use]
pub fn resolve_effective_enabled(
    policy: ControlPlanePolicy,
    is_debug: bool,
    args: &[String],
    env_control_plane: Option<&str>,
    env_ctl: Option<&str>,
) -> bool {
    if is_kill_switch_active(env_control_plane, env_ctl) {
        return false;
    }
    if let Some(val) = env_control_plane {
        let trimmed = val.trim();
        if (trimmed == "1"
            || trimmed.eq_ignore_ascii_case("on")
            || trimmed.eq_ignore_ascii_case("true"))
            && policy != ControlPlanePolicy::Disabled
        {
            return true;
        }
    }
    resolve_enabled_policy(policy, is_debug, args, env_ctl)
}

/// 纯函数判定控制面是否开启（便于单测独立验证 Release 默认关闭策略）。
#[must_use]
pub fn resolve_enabled_policy(
    policy: ControlPlanePolicy,
    is_debug: bool,
    args: &[String],
    env_ctl: Option<&str>,
) -> bool {
    match policy {
        ControlPlanePolicy::Enabled => true,
        ControlPlanePolicy::Disabled => false,
        ControlPlanePolicy::Auto => {
            if args.iter().any(|a| a == "--no-ctl") {
                return false;
            }
            if let Some(val) = env_ctl {
                if val == "0" || val.eq_ignore_ascii_case("false") {
                    return false;
                }
                if val == "1" || val.eq_ignore_ascii_case("true") {
                    return true;
                }
            }
            if args.iter().any(|a| a == "--ctl") {
                return true;
            }
            is_debug
        }
    }
}
