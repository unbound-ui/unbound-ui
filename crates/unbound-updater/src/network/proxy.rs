//! 网络代理配置（[`NetworkProxyConfig`]）、系统代理探测与脱敏日志规范。
//!
//! 关键安全与行为约束：
//! - 代理鉴权密码在 [`fmt::Debug`] 与 [`fmt::Display`] 输出中严格脱敏，绝不打印明文；
//! - `Socks5` 默认映射为 `socks5h://` 以确保 DNS 解析经由代理远端执行；
//! - `localhost`、`127.0.0.1`、`::1`、`[::1]` 与 `*.localhost` 在传输层无条件强制绕过代理；
//! - 超时时间严格钳制于 `5..=300` 秒（默认 `30` 秒）。

use std::env;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{UpdaterError, UpdaterResult};

/// 默认请求超时时间（秒）。
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
/// 允许的最小超时时间（秒）。
pub const MIN_TIMEOUT_SECS: u64 = 5;
/// 允许的最大超时时间（秒）。
pub const MAX_TIMEOUT_SECS: u64 = 300;

/// 无条件强制绕过代理的本地回环主机条目。
pub const FORCED_LOOPBACK_NO_PROXY: &[&str] = &["localhost", "127.0.0.1", "::1", ".localhost"];

/// 网络代理模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// 自动跟随系统代理环境变量或操作系统设置。
    #[default]
    Auto,
    /// 使用用户显式配置的手动代理端点。
    Manual,
    /// 直连，不使用任何代理。
    Direct,
}

/// 手动代理协议类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProtocol {
    /// HTTP 代理。
    #[default]
    Http,
    /// HTTPS 代理。
    Https,
    /// SOCKS5 代理（使用 `socks5h://` 启用远端 DNS 解析）。
    Socks5,
}

impl ProxyProtocol {
    /// 转换为 `reqwest::Proxy` 协议前缀。
    #[must_use]
    pub const fn scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5h",
        }
    }
}

/// 代理可选用户名/密码鉴权凭据。
///
/// 实现自定义 [`fmt::Debug`] 与 [`fmt::Display`]，严禁输出明文密码。
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProxyAuth {
    /// 代理鉴权用户名。
    #[serde(default)]
    pub username: String,
    /// 代理鉴权密码（导出配置文件时默认剥离，日志严禁打印）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl ProxyAuth {
    /// 构造带明文密码的代理鉴权配置。
    #[must_use]
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: Some(password.into()),
        }
    }

    /// 返回剥离密码后的脱敏副本（用于导出配置与安全快照）。
    #[must_use]
    pub fn redacted_clone(&self) -> Self {
        Self {
            username: self.username.clone(),
            password: None,
        }
    }

    /// 是否配置了非空用户名。
    #[must_use]
    pub fn has_credentials(&self) -> bool {
        !self.username.trim().is_empty()
    }
}

impl fmt::Debug for ProxyAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyAuth")
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl fmt::Display for ProxyAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.username.is_empty() {
            f.write_str("<anonymous>")
        } else if self.password.is_some() {
            write!(f, "{}:[REDACTED]", self.username)
        } else {
            f.write_str(&self.username)
        }
    }
}

/// 手动代理服务器端点配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualProxyEndpoint {
    /// 代理协议（`http` / `https` / `socks5`）。
    #[serde(default)]
    pub protocol: ProxyProtocol,
    /// 代理主机名或 IP（不含端口）。
    #[serde(default)]
    pub host: String,
    /// 代理监听端口。
    #[serde(default = "default_proxy_port")]
    pub port: u16,
    /// 可选鉴权凭据（`Debug` 自动脱敏）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<ProxyAuth>,
}

const fn default_proxy_port() -> u16 {
    7890
}

impl Default for ManualProxyEndpoint {
    fn default() -> Self {
        Self {
            protocol: ProxyProtocol::Http,
            host: String::new(),
            port: default_proxy_port(),
            auth: None,
        }
    }
}

impl ManualProxyEndpoint {
    /// 拆分形如 `127.0.0.1:7890`、`proxy.example.com:8080` 或 `[::1]:1080` 的主机端口串。
    #[must_use]
    pub fn split_host_port(raw: &str) -> Option<(String, u16)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(rest) = trimmed.strip_prefix('[') {
            let (ipv6, port_part) = rest.split_once("]:")?;
            let port = port_part.trim().parse::<u16>().ok()?;
            return Some((ipv6.trim().to_string(), port));
        }
        let (host, port_part) = trimmed.rsplit_once(':')?;
        if host.contains(':') || host.trim().is_empty() {
            return None;
        }
        let port = port_part.trim().parse::<u16>().ok()?;
        Some((host.trim().to_string(), port))
    }

    /// 返回不含凭据的基础代理 URL（如 `socks5h://127.0.0.1:7890`）。
    pub fn base_url(&self) -> UpdaterResult<String> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err(UpdaterError::InvalidConfig(String::from(
                "manual proxy host cannot be empty",
            )));
        }
        if self.port == 0 {
            return Err(UpdaterError::InvalidConfig(String::from(
                "manual proxy port must be in 1..=65535",
            )));
        }
        let formatted_host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        Ok(format!(
            "{}://{}:{}",
            self.protocol.scheme(),
            formatted_host,
            self.port
        ))
    }

    /// 返回用于日志与 UI 展示的脱敏端点字符串。
    #[must_use]
    pub fn redacted_display(&self) -> String {
        let host = self.host.trim();
        if host.is_empty() {
            return String::from("<unconfigured>");
        }
        let formatted_host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        match &self.auth {
            Some(auth) if auth.has_credentials() => format!(
                "{}://{}@{}:{}",
                self.protocol.scheme(),
                auth,
                formatted_host,
                self.port
            ),
            _ => format!(
                "{}://{}:{}",
                self.protocol.scheme(),
                formatted_host,
                self.port
            ),
        }
    }

    /// 返回剥离密码后的脱敏副本。
    #[must_use]
    pub fn redacted_clone(&self) -> Self {
        Self {
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            auth: self.auth.as_ref().map(ProxyAuth::redacted_clone),
        }
    }
}

/// 统一网络代理与超时配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkProxyConfig {
    /// 代理模式（`Auto` / `Manual` / `Direct`）。
    #[serde(default)]
    pub mode: ProxyMode,
    /// 手动代理端点（仅 `mode == ProxyMode::Manual` 时生效）。
    #[serde(default)]
    pub manual: ManualProxyEndpoint,
    /// 绕过代理的主机或后缀列表（如 `*.internal.example`、`10.0.0.0/8`）。
    ///
    /// 本地回环地址（`localhost`、`127.0.0.1`、`::1`）在传输层始终强制绕过，无需手动列出。
    #[serde(default)]
    pub no_proxy: Vec<String>,
    /// 单次 HTTP 请求超时秒数（自动钳制在 `5..=300`，默认 `30`）。
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

const fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

impl Default for NetworkProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::Auto,
            manual: ManualProxyEndpoint::default(),
            no_proxy: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

impl NetworkProxyConfig {
    /// 返回钳制到 `5..=300` 秒的合法超时 [`Duration`]。
    #[must_use]
    pub fn clamped_timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS))
    }

    /// 返回合并了无条件本地回环绕过项的完整 `no_proxy` 规则串（逗号分隔）。
    #[must_use]
    pub fn effective_no_proxy_string(&self) -> String {
        let mut entries: Vec<String> = FORCED_LOOPBACK_NO_PROXY
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for item in &self.no_proxy {
            let trimmed = item.trim();
            if !trimmed.is_empty() && !entries.iter().any(|e| e.eq_ignore_ascii_case(trimmed)) {
                entries.push(trimmed.to_string());
            }
        }
        entries.join(",")
    }

    /// 判断给定目标 URL 是否应绕过代理（包含无条件回环绕过与 `no_proxy` 规则匹配）。
    #[must_use]
    pub fn should_bypass_proxy(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let normalized = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if is_loopback_host(&normalized) {
            return true;
        }
        for rule in &self.no_proxy {
            let pattern = rule.trim().to_ascii_lowercase();
            if pattern.is_empty() {
                continue;
            }
            if pattern == "*" {
                return true;
            }
            let suffix = pattern.trim_start_matches('*');
            if let Some(domain) = suffix.strip_prefix('.') {
                if normalized == domain || normalized.ends_with(&format!(".{domain}")) {
                    return true;
                }
            } else if normalized == suffix {
                return true;
            }
        }
        false
    }

    /// 构造脱敏副本（剥离手动代理密码，供导出与共享模板使用）。
    #[must_use]
    pub fn redacted_clone(&self) -> Self {
        Self {
            mode: self.mode,
            manual: self.manual.redacted_clone(),
            no_proxy: self.no_proxy.clone(),
            timeout_secs: self.timeout_secs,
        }
    }

    /// 返回用于日志输出的安全脱敏摘要。
    #[must_use]
    pub fn redacted_summary(&self) -> String {
        match self.mode {
            ProxyMode::Auto => format!("auto (timeout={}s)", self.clamped_timeout().as_secs()),
            ProxyMode::Direct => format!("direct (timeout={}s)", self.clamped_timeout().as_secs()),
            ProxyMode::Manual => format!(
                "manual {} (timeout={}s, no_proxy={})",
                self.manual.redacted_display(),
                self.clamped_timeout().as_secs(),
                self.no_proxy.len()
            ),
        }
    }

    /// 校验配置合法性（在 `Manual` 模式下要求非空主机与非零端口）。
    pub fn validate(&self) -> UpdaterResult<()> {
        if self.mode == ProxyMode::Manual {
            let _ = self.manual.base_url()?;
        }
        Ok(())
    }
}

/// 判断主机名是否为本地回环地址。
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let lower = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    lower == "localhost"
        || lower == "127.0.0.1"
        || lower == "::1"
        || lower.ends_with(".localhost")
        || lower.starts_with("127.")
}

/// 系统探测到的代理摘要（所有 URL 中的鉴权密码均已脱敏）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DetectedSystemProxy {
    /// 探测到的 HTTPS 代理（脱敏）。
    pub https_proxy: Option<String>,
    /// 探测到的 HTTP 代理（脱敏）。
    pub http_proxy: Option<String>,
    /// 探测到的全局代理（如 `ALL_PROXY`，脱敏）。
    pub all_proxy: Option<String>,
    /// 探测到的 `NO_PROXY` 原始列表。
    pub no_proxy: Option<String>,
}

impl DetectedSystemProxy {
    /// 是否探测到任意有效代理端点。
    #[must_use]
    pub fn has_any_proxy(&self) -> bool {
        self.https_proxy.is_some() || self.http_proxy.is_some() || self.all_proxy.is_some()
    }
}

/// 将任意代理 URL 中的明文密码脱敏为 `[REDACTED]`。
#[must_use]
pub fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if parsed.password().is_some() {
            let _ = parsed.set_password(Some("REDACTED"));
        }
        return parsed.to_string();
    }
    // 兜底：若缺失协议前缀导致解析失败，避免直接泄露 `@` 之前的敏感凭据
    if let Some((_, right)) = trimmed.rsplit_once('@') {
        return format!("[REDACTED]@{right}");
    }
    trimmed.to_string()
}

/// 探测当前进程环境中的系统代理设置并返回脱敏摘要。
#[must_use]
pub fn detect_system_proxy() -> DetectedSystemProxy {
    let read_first = |keys: &[&str]| -> Option<String> {
        for key in keys {
            if let Ok(val) = env::var(key) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(redact_proxy_url(trimmed));
                }
            }
        }
        None
    };

    DetectedSystemProxy {
        https_proxy: read_first(&["HTTPS_PROXY", "https_proxy"]),
        http_proxy: read_first(&["HTTP_PROXY", "http_proxy"]),
        all_proxy: read_first(&["ALL_PROXY", "all_proxy"]),
        no_proxy: env::var("NO_PROXY")
            .ok()
            .or_else(|| env::var("no_proxy").ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_auth_debug_and_display_never_leak_password() {
        let auth = ProxyAuth::new("alice", "s3cr3t-p@ssw0rd");
        let debug_str = format!("{auth:?}");
        let display_str = format!("{auth}");
        assert!(!debug_str.contains("s3cr3t-p@ssw0rd"));
        assert!(debug_str.contains("[REDACTED]"));
        assert!(!display_str.contains("s3cr3t-p@ssw0rd"));
        assert!(display_str.contains("[REDACTED]"));

        let cfg = NetworkProxyConfig {
            mode: ProxyMode::Manual,
            manual: ManualProxyEndpoint {
                protocol: ProxyProtocol::Socks5,
                host: String::from("proxy.local"),
                port: 1080,
                auth: Some(auth),
            },
            no_proxy: vec![String::from("*.corp.internal")],
            timeout_secs: 45,
        };
        let cfg_debug = format!("{cfg:?}");
        assert!(!cfg_debug.contains("s3cr3t-p@ssw0rd"));
        let summary = cfg.redacted_summary();
        assert!(!summary.contains("s3cr3t-p@ssw0rd"));
        assert!(summary.contains("socks5h://"));
    }

    #[test]
    fn loopback_and_no_proxy_bypass_rules() {
        let cfg = NetworkProxyConfig {
            mode: ProxyMode::Manual,
            no_proxy: vec![
                String::from("*.internal.example"),
                String::from("exact.host"),
            ],
            ..NetworkProxyConfig::default()
        };
        assert!(cfg.should_bypass_proxy(&Url::parse("http://localhost:8080/a").unwrap()));
        assert!(cfg.should_bypass_proxy(&Url::parse("http://127.0.0.1:9999/b").unwrap()));
        assert!(cfg.should_bypass_proxy(&Url::parse("http://[::1]:8080/c").unwrap()));
        assert!(cfg.should_bypass_proxy(&Url::parse("https://api.internal.example/v1").unwrap()));
        assert!(cfg.should_bypass_proxy(&Url::parse("https://exact.host/file").unwrap()));
        assert!(!cfg.should_bypass_proxy(&Url::parse("https://public.example.org/file").unwrap()));
    }

    #[test]
    fn split_host_port_handles_ipv4_domain_and_ipv6() {
        assert_eq!(
            ManualProxyEndpoint::split_host_port("127.0.0.1:7890"),
            Some((String::from("127.0.0.1"), 7890))
        );
        assert_eq!(
            ManualProxyEndpoint::split_host_port("[::1]:1080"),
            Some((String::from("::1"), 1080))
        );
        assert_eq!(ManualProxyEndpoint::split_host_port("invalid"), None);
    }

    #[test]
    fn timeout_is_clamped_to_safe_bounds() {
        let low = NetworkProxyConfig {
            timeout_secs: 1,
            ..NetworkProxyConfig::default()
        };
        let high = NetworkProxyConfig {
            timeout_secs: 9999,
            ..NetworkProxyConfig::default()
        };
        assert_eq!(low.clamped_timeout(), Duration::from_secs(MIN_TIMEOUT_SECS));
        assert_eq!(
            high.clamped_timeout(),
            Duration::from_secs(MAX_TIMEOUT_SECS)
        );
    }

    #[test]
    fn redact_proxy_url_strips_embedded_secret() {
        let redacted = redact_proxy_url("http://user:topsecret@proxy.example.com:8080");
        assert!(!redacted.contains("topsecret"));
        assert!(redacted.contains("REDACTED"));
    }
}
