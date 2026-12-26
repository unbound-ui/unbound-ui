use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlPlanePolicy {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlPlaneTransport {
    #[default]
    LocalIpc,
    LoopbackHttp,
    Dual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandRisk {
    ReadOnly,
    Mutating,
    Destructive,
}

impl CommandRisk {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Mutating => "mutating",
            Self::Destructive => "destructive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlCommandSpec {
    pub name: String,
    pub description: String,
    pub risk: CommandRisk,
    #[serde(alias = "params_schema")]
    pub params_schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomControlInfo {
    #[serde(alias = "control_id")]
    pub control_id: String,
    pub role: String,
    pub label: String,
    pub state: serde_json::Value,
    pub actions: Vec<String>,
}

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
