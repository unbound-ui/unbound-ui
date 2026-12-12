//! URL 镜像重写规则（[`UrlMirrorRule`]）、受控内置 GitHub 镜像预设与会话降权防环路路由引擎。
//!
//! 安全与行为约束：
//! - [`UrlMirrorRule::builtin_github_mirrors`] 提供 2 条受控内置公开 HTTPS GitHub 镜像预设，
//!   严格限定主机白名单与 HTTPS-only，且仅对显式声明 `allow_mirror = true` 的公开只读请求生效；
//! - 发生镜像重写或跨域重定向时强制剥离敏感认证头，下载制品终态强制执行 SHA-256 校验；
//! - [`UrlMirrorRule::common_source_skeletons`] 仍保留空白骨架，供用户按需配置其他自定义镜像源；
//! - `PrefixWrap` 与 `HostReplace` 双模式均完整保留原始 `path` 与 `query`（含临时签名参数）；
//! - 每次请求维护已尝试规则 ID 集合，防止 302 重定向链引发重写环路，并结合 [`MirrorHealthTracker`]
//!   实现会话内失败降权与临时熔断自动回退。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::Url;

/// 内置 GitHub 公开镜像规则 ID 统一前缀。
pub const BUILTIN_GITHUB_MIRROR_ID_PREFIX: &str = "builtin-github-";

/// 内置 GitHub 公开镜像严格允许匹配的主机白名单。
pub const BUILTIN_GITHUB_MATCH_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "raw.githubusercontent.com",
];

/// GitHub 镜像规则默认只读回退探针 URL（避免探测被反代拦截的裸根路径 `https://github.com/`）。
pub const DEFAULT_GITHUB_PROBE_ORIGIN_URL: &str =
    "https://raw.githubusercontent.com/github/gitignore/main/README.md";

/// 会话内触发临时熔断的默认连续失败阈值。
pub const DEFAULT_MIRROR_FAILURE_THRESHOLD: u32 = 2;

/// 会话内临时熔断默认冷却时长（秒）。
pub const DEFAULT_MIRROR_COOLDOWN_SECS: u64 = 300;

/// 镜像 URL 重写模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorRuleMode {
    /// 前缀包裹模式：将镜像前缀直接拼接在完整原始 URL 之前。
    ///
    /// 示例：`target = "https://mirror.example/"` + `https://origin.example/a/b?sig=1`
    /// → `https://mirror.example/https://origin.example/a/b?sig=1`。
    #[default]
    PrefixWrap,
    /// 域名替换模式：仅替换原始 URL 的 scheme/host/port（及可选前缀路径），
    /// 完整保留原始 `path` 与 `query`。
    ///
    /// 示例：`target = "https://mirror.example"` + `https://origin.example/a/b?sig=1`
    /// → `https://mirror.example/a/b?sig=1`。
    HostReplace,
}

/// 单条 URL 镜像重写规则。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UrlMirrorRule {
    /// 规则唯一标识符（用于 302 链防环路追踪与排序持久化）。
    pub id: String,
    /// 用户可读规则名称。
    pub name: String,
    /// 是否启用该规则。
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 重写模式（`PrefixWrap` 或 `HostReplace`）。
    #[serde(default)]
    pub mode: MirrorRuleMode,
    /// 源域名或 URL 前缀匹配列表（支持精确主机、`*.domain` 通配或完整 `https://...` 前缀）。
    #[serde(default)]
    pub match_patterns: Vec<String>,
    /// 镜像目标前缀或目标域名。
    #[serde(default)]
    pub target: String,
    /// 优先级（数值越小越优先）。
    #[serde(default)]
    pub priority: i32,
    /// 命中该镜像时是否绕过系统/手动代理（默认 `true`）。
    #[serde(default = "default_true")]
    pub bypass_proxy: bool,
    /// 镜像失败或校验失败时是否允许回退至下一规则或原站（默认 `true`）。
    #[serde(default = "default_true")]
    pub fallback_to_origin: bool,
    /// 最近一次手动探针测速延迟（毫秒；未测速或失败时为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_latency_ms: Option<u64>,
    /// 是否为框架内置公开镜像预设（默认 `false`）。
    #[serde(default)]
    pub builtin: bool,
}

const fn default_true() -> bool {
    true
}

fn is_github_probe_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    BUILTIN_GITHUB_MATCH_HOSTS.iter().any(|gh| lower == *gh) || lower == "githubusercontent.com"
}

impl UrlMirrorRule {
    /// 生成内置的 2 条通用公开 HTTPS GitHub 镜像预设。
    ///
    /// 所有内置规则均固定为 `PrefixWrap`、`enabled = true`、`bypass_proxy = true`、
    /// `fallback_to_origin = true`、`builtin = true`，并严格限定匹配
    /// [`BUILTIN_GITHUB_MATCH_HOSTS`] 与 HTTPS-only。
    #[must_use]
    pub fn builtin_github_mirrors() -> Vec<Self> {
        let match_patterns: Vec<String> = BUILTIN_GITHUB_MATCH_HOSTS
            .iter()
            .map(|host| String::from(*host))
            .collect();

        vec![
            Self {
                id: format!("{BUILTIN_GITHUB_MIRROR_ID_PREFIX}gh-proxy"),
                name: String::from("GitHub Mirror (gh-proxy.com)"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: match_patterns.clone(),
                target: String::from("https://gh-proxy.com/"),
                priority: 10,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: true,
            },
            Self {
                id: format!("{BUILTIN_GITHUB_MIRROR_ID_PREFIX}ghfast"),
                name: String::from("GitHub Mirror (ghfast.top)"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns,
                target: String::from("https://ghfast.top/"),
                priority: 20,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: true,
            },
        ]
    }

    /// 判断当前规则是否为内置 GitHub 镜像预设。
    #[must_use]
    pub fn is_builtin_github_mirror(&self) -> bool {
        self.builtin || self.id.starts_with(BUILTIN_GITHUB_MIRROR_ID_PREFIX)
    }

    /// 生成常见开源托管源空白骨架（不含第三方目标地址）。
    ///
    /// 所有骨架的 `target` 均为 `""` 且 `enabled = false`，由用户按需填入自己的镜像地址后启用。
    #[must_use]
    pub fn common_source_skeletons() -> Vec<Self> {
        vec![
            Self {
                id: String::from("skeleton-github-releases"),
                name: String::from("GitHub Releases Mirror"),
                enabled: false,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: vec![
                    String::from("github.com"),
                    String::from("objects.githubusercontent.com"),
                    String::from("release-assets.githubusercontent.com"),
                ],
                target: String::new(),
                priority: 10,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: false,
            },
            Self {
                id: String::from("skeleton-github-raw"),
                name: String::from("GitHub Raw Assets Mirror"),
                enabled: false,
                mode: MirrorRuleMode::HostReplace,
                match_patterns: vec![String::from("raw.githubusercontent.com")],
                target: String::new(),
                priority: 20,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: false,
            },
            Self {
                id: String::from("skeleton-generic-https"),
                name: String::from("Custom HTTPS Mirror"),
                enabled: false,
                mode: MirrorRuleMode::HostReplace,
                match_patterns: vec![String::from("https://")],
                target: String::new(),
                priority: 30,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: false,
            },
        ]
    }

    /// 规则是否处于可执行状态（已启用、目标地址非空且满足内置 HTTPS-only 约束）。
    #[must_use]
    pub fn is_active(&self) -> bool {
        let target = self.target.trim();
        if !self.enabled || target.is_empty() || self.match_patterns.is_empty() {
            return false;
        }
        if self.is_builtin_github_mirror() {
            let Ok(target_url) = Url::parse(target) else {
                return false;
            };
            if !target_url.scheme().eq_ignore_ascii_case("https") {
                return false;
            }
        }
        true
    }

    /// 判断给定原始 URL 是否匹配当前规则的任意源模式。
    ///
    /// 内置 GitHub 镜像预设额外强制 `origin` 必须使用 `https` 协议。
    #[must_use]
    pub fn matches_url(&self, origin: &Url) -> bool {
        if self.is_builtin_github_mirror() && !origin.scheme().eq_ignore_ascii_case("https") {
            return false;
        }

        let raw_url = origin.as_str();
        let host = origin.host_str().unwrap_or_default().to_ascii_lowercase();

        for raw_pattern in &self.match_patterns {
            let pattern = raw_pattern.trim();
            if pattern.is_empty() {
                continue;
            }
            if pattern.contains("://") {
                if raw_url
                    .to_ascii_lowercase()
                    .starts_with(&pattern.to_ascii_lowercase())
                {
                    return true;
                }
            } else if let Some(suffix) = pattern.strip_prefix("*.") {
                let lower_suffix = suffix.to_ascii_lowercase();
                if host == lower_suffix || host.ends_with(&format!(".{lower_suffix}")) {
                    return true;
                }
            } else if host == pattern.to_ascii_lowercase() {
                return true;
            }
        }
        false
    }

    /// 对原始 URL 执行镜像重写，完整保留原始 `path` 与 `query`。
    ///
    /// 若目标地址为空、目标 URL 非法、违反内置 HTTPS-only 约束或与原始 URL 相同，则返回 `None`。
    #[must_use]
    pub fn rewrite_url(&self, origin: &Url) -> Option<Url> {
        let target_raw = self.target.trim();
        if target_raw.is_empty() {
            return None;
        }

        let target_url = Url::parse(target_raw).ok()?;
        if self.is_builtin_github_mirror() {
            if !origin.scheme().eq_ignore_ascii_case("https")
                || !target_url.scheme().eq_ignore_ascii_case("https")
            {
                return None;
            }
        } else if !matches!(target_url.scheme(), "http" | "https") {
            return None;
        }

        let rewritten = match self.mode {
            MirrorRuleMode::PrefixWrap => {
                // 若目标不含尾斜杠，自动补齐 `/` 以便拼装 `https://mirror.example/https://...`
                let prefix = if target_raw.ends_with('/') {
                    target_raw.to_string()
                } else {
                    format!("{target_raw}/")
                };
                // 避免对已包裹同一前缀的 URL 重复包裹
                if origin
                    .as_str()
                    .to_ascii_lowercase()
                    .starts_with(&prefix.to_ascii_lowercase())
                {
                    return None;
                }
                Url::parse(&format!("{prefix}{}", origin.as_str())).ok()?
            }
            MirrorRuleMode::HostReplace => {
                let mut next = target_url.clone();
                let base_path = target_url.path().trim_end_matches('/');
                let origin_path = origin.path();
                let merged_path = if base_path.is_empty() {
                    origin_path.to_string()
                } else if origin_path.starts_with('/') {
                    format!("{base_path}{origin_path}")
                } else {
                    format!("{base_path}/{origin_path}")
                };
                next.set_path(&merged_path);
                next.set_query(origin.query());
                next.set_fragment(origin.fragment());
                next
            }
        };

        if rewritten.as_str() == origin.as_str() {
            None
        } else {
            Some(rewritten)
        }
    }

    /// 构造默认只读探针 URL（当宿主未提供专属探针地址时，尝试使用首个匹配源）。
    ///
    /// 对匹配 GitHub 主机的规则统一回退至稳定公开只读静态资源
    /// [`DEFAULT_GITHUB_PROBE_ORIGIN_URL`]，避免裸根路径 `https://github.com/` 被反代拦截；
    /// 非 GitHub 自定义规则保持 `https://{host}/`。
    #[must_use]
    pub fn default_probe_origin_url(&self) -> Option<Url> {
        for raw in &self.match_patterns {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains("://") {
                if let Ok(url) = Url::parse(trimmed)
                    && let Some(host) = url.host_str()
                {
                    if is_github_probe_host(host) && (url.path().is_empty() || url.path() == "/") {
                        return Url::parse(DEFAULT_GITHUB_PROBE_ORIGIN_URL).ok();
                    }
                    return Some(url);
                }
            } else {
                let host = trimmed.trim_start_matches("*.");
                if !host.is_empty() {
                    if is_github_probe_host(host) {
                        return Url::parse(DEFAULT_GITHUB_PROBE_ORIGIN_URL).ok();
                    }
                    if let Ok(url) = Url::parse(&format!("https://{host}/")) {
                        return Some(url);
                    }
                }
            }
        }
        None
    }
}

/// 单条镜像重写候选结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewrittenCandidate {
    /// 命中的镜像规则 ID。
    pub rule_id: String,
    /// 命中的镜像规则名称。
    pub rule_name: String,
    /// 重写后的目标 URL。
    pub rewritten_url: Url,
    /// 是否对该次镜像请求绕过代理。
    pub bypass_proxy: bool,
    /// 失败后是否允许继续回退下一候选或原站。
    pub fallback_to_origin: bool,
}

/// 镜像探针延迟等级（对应 UI 红/黄/绿徽标）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorLatencyBand {
    /// 延迟 `< 300ms`（绿色）。
    Fast,
    /// 延迟 `300..1000ms`（黄色）。
    Moderate,
    /// 延迟 `>= 1000ms` 或探测失败（红色）。
    SlowOrFailed,
}

impl MirrorLatencyBand {
    /// 根据探测延迟毫秒数归类等级。
    #[must_use]
    pub const fn from_latency(latency_ms: Option<u64>) -> Self {
        match latency_ms {
            Some(ms) if ms < 300 => Self::Fast,
            Some(ms) if ms < 1000 => Self::Moderate,
            _ => Self::SlowOrFailed,
        }
    }
}

/// 单条镜像规则的手动只读探针测速结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorProbeResult {
    /// 对应镜像规则 ID。
    pub rule_id: String,
    /// 实际探测的重写后 URL。
    pub probed_url: String,
    /// 是否探测可达。
    pub reachable: bool,
    /// 往返延迟（毫秒）。
    pub latency_ms: Option<u64>,
    /// HTTP 状态码（若有）。
    pub status_code: Option<u16>,
    /// 实际采用的探测方式（`"HEAD"` 或 `"GET(Range)"`）。
    pub method_used: &'static str,
    /// 延迟等级。
    pub band: MirrorLatencyBand,
    /// 失败诊断信息（成功时为 `None`）。
    pub error: Option<String>,
}

/// 镜像规则在当前会话中的健康分级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MirrorHealthTier {
    /// 健康（无近期失败，或熔断冷却期已满并自动恢复参与路由）。
    Healthy = 0,
    /// 已降权（存在未达熔断阈值的近期失败，排在健康镜像之后）。
    Demoted = 1,
    /// 临时熔断中（冷却期内暂时跳过，待冷却期满后自动恢复）。
    CircuitOpen = 2,
}

/// 单条镜像规则的会话内健康度记录。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirrorHealthRecord {
    /// 当前连续失败次数（成功或冷却期满后重置/失效）。
    pub consecutive_failures: u32,
    /// 会话内累计失败次数。
    pub total_failures: u32,
    /// 最近一次失败时刻。
    pub last_failure_at: Option<Instant>,
    /// 临时熔断冷却截止时刻（若处于熔断期）。
    pub cooldown_until: Option<Instant>,
    /// 最近一次成功时刻。
    pub last_success_at: Option<Instant>,
}

/// 会话内镜像健康度追踪器（支持失败降权与临时熔断冷却自动恢复）。
///
/// 仅在当前进程会话内存活，不持久化到磁盘，也不引入任何后台静默轮询。
#[derive(Debug, Clone)]
pub struct MirrorHealthTracker {
    records: HashMap<String, MirrorHealthRecord>,
    failure_threshold: u32,
    cooldown_duration: Duration,
}

impl Default for MirrorHealthTracker {
    fn default() -> Self {
        Self::new(
            DEFAULT_MIRROR_FAILURE_THRESHOLD,
            Duration::from_secs(DEFAULT_MIRROR_COOLDOWN_SECS),
        )
    }
}

impl MirrorHealthTracker {
    /// 构造指定连续失败阈值与临时熔断冷却时长的会话健康度追踪器。
    #[must_use]
    pub fn new(failure_threshold: u32, cooldown_duration: Duration) -> Self {
        Self {
            records: HashMap::new(),
            failure_threshold: failure_threshold.max(1),
            cooldown_duration,
        }
    }

    /// 返回触发临时熔断的连续失败阈值。
    #[must_use]
    pub const fn failure_threshold(&self) -> u32 {
        self.failure_threshold
    }

    /// 返回临时熔断冷却时长。
    #[must_use]
    pub const fn cooldown_duration(&self) -> Duration {
        self.cooldown_duration
    }

    /// 记录指定镜像规则本次请求成功，清除其降权与熔断状态。
    pub fn record_success(&mut self, rule_id: &str) {
        self.record_success_at(rule_id, Instant::now());
    }

    /// 在指定时刻记录镜像规则成功（便于离线确定性单测注入时钟）。
    pub fn record_success_at(&mut self, rule_id: &str, now: Instant) {
        let entry = self.records.entry(rule_id.to_string()).or_default();
        entry.consecutive_failures = 0;
        entry.cooldown_until = None;
        entry.last_success_at = Some(now);
    }

    /// 记录指定镜像规则本次请求失败；达到阈值时触发临时熔断。
    pub fn record_failure(&mut self, rule_id: &str) {
        self.record_failure_at(rule_id, Instant::now());
    }

    /// 在指定时刻记录镜像规则失败（便于离线确定性单测注入时钟）。
    pub fn record_failure_at(&mut self, rule_id: &str, now: Instant) {
        let entry = self.records.entry(rule_id.to_string()).or_default();
        // 若此前处于熔断且冷却期已过，重新从 1 次失败起计，避免一次试探失败立即永久锁死
        if entry.cooldown_until.is_some_and(|until| now >= until) {
            entry.consecutive_failures = 0;
            entry.cooldown_until = None;
        }
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        entry.total_failures = entry.total_failures.saturating_add(1);
        entry.last_failure_at = Some(now);
        if entry.consecutive_failures >= self.failure_threshold {
            entry.cooldown_until = Some(now.checked_add(self.cooldown_duration).unwrap_or(now));
        }
    }

    /// 查询指定镜像规则在当前时刻的健康分级。
    #[must_use]
    pub fn health_tier(&self, rule_id: &str) -> MirrorHealthTier {
        self.health_tier_at(rule_id, Instant::now())
    }

    /// 查询指定镜像规则在给定时刻的健康分级。
    #[must_use]
    pub fn health_tier_at(&self, rule_id: &str, now: Instant) -> MirrorHealthTier {
        let Some(rec) = self.records.get(rule_id) else {
            return MirrorHealthTier::Healthy;
        };
        if let Some(until) = rec.cooldown_until {
            if now < until {
                return MirrorHealthTier::CircuitOpen;
            }
            // 冷却期已过，自动恢复为健康态参与路由
            return MirrorHealthTier::Healthy;
        }
        if rec.consecutive_failures > 0 {
            MirrorHealthTier::Demoted
        } else {
            MirrorHealthTier::Healthy
        }
    }

    /// 查询指定镜像规则当前是否处于临时熔断冷却期。
    #[must_use]
    pub fn is_circuit_open(&self, rule_id: &str) -> bool {
        self.is_circuit_open_at(rule_id, Instant::now())
    }

    /// 查询指定镜像规则在给定时刻是否处于临时熔断冷却期。
    #[must_use]
    pub fn is_circuit_open_at(&self, rule_id: &str, now: Instant) -> bool {
        self.health_tier_at(rule_id, now) == MirrorHealthTier::CircuitOpen
    }

    /// 查询指定镜像规则在给定时刻的有效连续失败次数（冷却期已过视为 0）。
    #[must_use]
    pub fn effective_consecutive_failures_at(&self, rule_id: &str, now: Instant) -> u32 {
        let Some(rec) = self.records.get(rule_id) else {
            return 0;
        };
        if rec.cooldown_until.is_some_and(|until| now >= until) {
            0
        } else {
            rec.consecutive_failures
        }
    }

    /// 读取指定镜像规则的健康记录快照（若存在）。
    #[must_use]
    pub fn record(&self, rule_id: &str) -> Option<&MirrorHealthRecord> {
        self.records.get(rule_id)
    }

    /// 清空全部会话健康记录。
    pub fn clear(&mut self) {
        self.records.clear();
    }
}

/// 无状态 URL 镜像重写候选生成器。
///
/// 按 `priority` 与已有测速延迟升序筛选匹配且未在 `attempted_rule_ids` 中出现过的启用规则，
/// 保证初始请求与 302 重定向链均不会重复命中同一规则造成环路。
#[must_use]
pub fn build_rewrite_candidates(
    rules: &[UrlMirrorRule],
    origin: &Url,
    attempted_rule_ids: &HashSet<String>,
) -> Vec<RewrittenCandidate> {
    build_rewrite_candidates_with_health(rules, origin, attempted_rule_ids, None)
}

/// 结合会话内健康度追踪器的 URL 镜像重写候选生成器。
///
/// 排序规则（确定性）：
/// 1. 处于临时熔断冷却期（[`MirrorHealthTier::CircuitOpen`]）的镜像暂时跳过；
/// 2. 健康镜像（[`MirrorHealthTier::Healthy`]）优先于降权镜像（[`MirrorHealthTier::Demoted`]）；
/// 3. 同健康分级内按有效连续失败次数、规则 `priority`、已有 `last_latency_ms`（有延迟优于未测速）
///    及规则 `id` 升序排列。
#[must_use]
pub fn build_rewrite_candidates_with_health(
    rules: &[UrlMirrorRule],
    origin: &Url,
    attempted_rule_ids: &HashSet<String>,
    health: Option<&MirrorHealthTracker>,
) -> Vec<RewrittenCandidate> {
    build_rewrite_candidates_with_health_at(
        rules,
        origin,
        attempted_rule_ids,
        health,
        Instant::now(),
    )
}

/// 在指定时刻构建结合会话健康度的 URL 镜像重写候选列表（便于离线确定性单测）。
#[must_use]
pub fn build_rewrite_candidates_with_health_at(
    rules: &[UrlMirrorRule],
    origin: &Url,
    attempted_rule_ids: &HashSet<String>,
    health: Option<&MirrorHealthTracker>,
    now: Instant,
) -> Vec<RewrittenCandidate> {
    let mut active: Vec<(&UrlMirrorRule, MirrorHealthTier, u32)> = rules
        .iter()
        .filter(|rule| rule.is_active() && !attempted_rule_ids.contains(&rule.id))
        .filter_map(|rule| {
            let (tier, failures) = match health {
                Some(tracker) => (
                    tracker.health_tier_at(&rule.id, now),
                    tracker.effective_consecutive_failures_at(&rule.id, now),
                ),
                None => (MirrorHealthTier::Healthy, 0),
            };
            if tier == MirrorHealthTier::CircuitOpen {
                None
            } else {
                Some((rule, tier, failures))
            }
        })
        .collect();

    active.sort_by(|(a, tier_a, fail_a), (b, tier_b, fail_b)| {
        let lat_a = a.last_latency_ms.unwrap_or(u64::MAX);
        let lat_b = b.last_latency_ms.unwrap_or(u64::MAX);
        tier_a
            .cmp(tier_b)
            .then_with(|| fail_a.cmp(fail_b))
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| lat_a.cmp(&lat_b))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut out = Vec::new();
    for (rule, _, _) in active {
        if !rule.matches_url(origin) {
            continue;
        }
        if let Some(rewritten_url) = rule.rewrite_url(origin) {
            out.push(RewrittenCandidate {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                rewritten_url,
                bypass_proxy: rule.bypass_proxy,
                fallback_to_origin: rule.fallback_to_origin,
            });
        }
    }
    out
}

/// 按探针测速延迟升序重排镜像规则，并重算连续优先级（10, 20, 30...）。
///
/// 可达规则排在前列并按延迟升序排列；未测速或不可达规则保留相对顺序排在后列。
pub fn sort_rules_by_latency(rules: &mut [UrlMirrorRule]) {
    rules.sort_by(|a, b| match (a.last_latency_ms, b.last_latency_ms) {
        (Some(la), Some(lb)) => la.cmp(&lb).then_with(|| a.priority.cmp(&b.priority)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.priority.cmp(&b.priority),
    });
    for (idx, rule) in rules.iter_mut().enumerate() {
        rule.priority = ((idx as i32) + 1) * 10;
    }
}

/// 判断两个 URL 是否同源（scheme、host、有效端口完全一致）。
#[must_use]
pub fn is_same_origin(a: &Url, b: &Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
        && a.port_or_known_default() == b.port_or_known_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_github_mirrors_are_https_only_and_strictly_host_whitelisted() {
        let builtins = UrlMirrorRule::builtin_github_mirrors();
        assert_eq!(builtins.len(), 2);

        let expected_targets = ["https://gh-proxy.com/", "https://ghfast.top/"];
        for (rule, expected_target) in builtins.iter().zip(expected_targets) {
            assert!(rule.builtin);
            assert!(rule.is_builtin_github_mirror());
            assert!(rule.id.starts_with(BUILTIN_GITHUB_MIRROR_ID_PREFIX));
            assert!(rule.enabled);
            assert!(rule.is_active());
            assert_eq!(rule.mode, MirrorRuleMode::PrefixWrap);
            assert!(rule.bypass_proxy);
            assert!(rule.fallback_to_origin);
            assert_eq!(rule.target, expected_target);
            assert_eq!(
                rule.match_patterns,
                BUILTIN_GITHUB_MATCH_HOSTS
                    .iter()
                    .map(|h| String::from(*h))
                    .collect::<Vec<_>>()
            );
        }

        // 所有白名单主机在 HTTPS 下均应命中并完整保留 path 与 query
        let allowed_urls = [
            "https://github.com/org/repo/releases/download/v1.0.0/app.zip?sig=1",
            "https://objects.githubusercontent.com/github-production-release-asset/123?X-Amz-Signature=abc",
            "https://release-assets.githubusercontent.com/assets/456?token=xyz",
            "https://raw.githubusercontent.com/org/repo/main/manifest.json",
        ];
        let attempted = HashSet::new();
        for raw in allowed_urls {
            let origin = Url::parse(raw).unwrap();
            let candidates = build_rewrite_candidates(&builtins, &origin, &attempted);
            assert_eq!(candidates.len(), 2, "expected 2 candidates for {raw}");
            assert_eq!(
                candidates[0].rewritten_url.as_str(),
                format!("https://gh-proxy.com/{raw}")
            );
        }

        // 非白名单域名与非 HTTPS 原始链接严禁命中内置镜像
        let rejected_urls = [
            "http://github.com/org/repo/releases/download/v1.0.0/app.zip",
            "https://api.github.com/repos/org/repo/releases/latest",
            "https://evil-github.com/org/repo/app.zip",
            "https://github.com.evil.example/org/repo/app.zip",
            "https://example.com/app.zip",
        ];
        for raw in rejected_urls {
            let origin = Url::parse(raw).unwrap();
            let candidates = build_rewrite_candidates(&builtins, &origin, &attempted);
            assert!(
                candidates.is_empty(),
                "builtin mirrors must not match {raw}"
            );
        }

        // 若内置规则目标被篡改为非 HTTPS，应自动失活且拒绝重写
        let mut tampered = builtins[0].clone();
        tampered.target = String::from("http://gh-proxy.com/");
        assert!(!tampered.is_active());
        let origin = Url::parse("https://github.com/org/repo/releases/latest").unwrap();
        assert!(tampered.rewrite_url(&origin).is_none());
    }

    #[test]
    fn skeletons_have_empty_targets_and_are_disabled() {
        let skeletons = UrlMirrorRule::common_source_skeletons();
        assert!(!skeletons.is_empty());
        for rule in skeletons {
            assert!(rule.target.is_empty());
            assert!(!rule.enabled);
            assert!(!rule.is_active());
            assert!(!rule.builtin);
            assert!(rule.bypass_proxy);
            assert!(rule.fallback_to_origin);
        }
    }

    #[test]
    fn prefix_wrap_preserves_full_path_and_signed_query() {
        let rule = UrlMirrorRule {
            id: String::from("r1"),
            name: String::from("Prefix Mirror"),
            enabled: true,
            mode: MirrorRuleMode::PrefixWrap,
            match_patterns: vec![String::from("origin.example.org")],
            target: String::from("https://mirror.example.net"),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        };
        let origin = Url::parse(
            "https://origin.example.org/org/repo/releases/download/v1.0.0/app.zip?X-Amz-Signature=abc123&expires=999",
        )
        .unwrap();
        assert!(rule.matches_url(&origin));
        let rewritten = rule.rewrite_url(&origin).unwrap();
        assert_eq!(
            rewritten.as_str(),
            "https://mirror.example.net/https://origin.example.org/org/repo/releases/download/v1.0.0/app.zip?X-Amz-Signature=abc123&expires=999"
        );
    }

    #[test]
    fn host_replace_preserves_path_and_query() {
        let rule = UrlMirrorRule {
            id: String::from("r2"),
            name: String::from("Host Replace Mirror"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![String::from("*.example.org")],
            target: String::from("https://cdn.example.net/mirror"),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        };
        let origin =
            Url::parse("https://assets.example.org/v2/file.pjdelta?token=xyz&part=1").unwrap();
        assert!(rule.matches_url(&origin));
        let rewritten = rule.rewrite_url(&origin).unwrap();
        assert_eq!(
            rewritten.as_str(),
            "https://cdn.example.net/mirror/v2/file.pjdelta?token=xyz&part=1"
        );
    }

    #[test]
    fn attempted_rule_set_prevents_rewrite_loops() {
        let rule = UrlMirrorRule {
            id: String::from("loop-rule"),
            name: String::from("Loop Rule"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![String::from("a.example"), String::from("b.example")],
            target: String::from("https://b.example"),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        };
        let origin = Url::parse("https://a.example/item").unwrap();
        let mut attempted = HashSet::new();
        let first = build_rewrite_candidates(std::slice::from_ref(&rule), &origin, &attempted);
        assert_eq!(first.len(), 1);
        attempted.insert(first[0].rule_id.clone());

        let second = build_rewrite_candidates(&[rule], &first[0].rewritten_url, &attempted);
        assert!(second.is_empty());
    }

    #[test]
    fn health_tracker_demotes_failures_opens_circuit_and_recovers_after_cooldown() {
        let rules = vec![
            UrlMirrorRule {
                id: String::from("m-a"),
                name: String::from("Mirror A"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: vec![String::from("github.com")],
                target: String::from("https://mirror-a.example/"),
                priority: 10,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: Some(200),
                builtin: false,
            },
            UrlMirrorRule {
                id: String::from("m-b"),
                name: String::from("Mirror B"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: vec![String::from("github.com")],
                target: String::from("https://mirror-b.example/"),
                priority: 20,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: Some(180),
                builtin: false,
            },
            UrlMirrorRule {
                id: String::from("m-c"),
                name: String::from("Mirror C"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: vec![String::from("github.com")],
                target: String::from("https://mirror-c.example/"),
                priority: 20,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: Some(60),
                builtin: false,
            },
        ];

        let origin =
            Url::parse("https://github.com/org/repo/releases/download/v1/app.zip").unwrap();
        let attempted = HashSet::new();
        let t0 = Instant::now();
        let mut tracker = MirrorHealthTracker::new(2, Duration::from_secs(60));

        // 初始全部健康：按 priority 升序，同 priority 按 last_latency_ms 升序 -> m-a, m-c, m-b
        let initial: Vec<String> = build_rewrite_candidates_with_health_at(
            &rules,
            &origin,
            &attempted,
            Some(&tracker),
            t0,
        )
        .into_iter()
        .map(|c| c.rule_id)
        .collect();
        assert_eq!(initial, vec!["m-a", "m-c", "m-b"]);

        // m-a 失败 1 次（未达熔断阈值 2）：降权排到健康镜像之后 -> m-c, m-b, m-a
        tracker.record_failure_at("m-a", t0);
        assert_eq!(tracker.health_tier_at("m-a", t0), MirrorHealthTier::Demoted);
        let after_one_fail: Vec<String> = build_rewrite_candidates_with_health_at(
            &rules,
            &origin,
            &attempted,
            Some(&tracker),
            t0,
        )
        .into_iter()
        .map(|c| c.rule_id)
        .collect();
        assert_eq!(after_one_fail, vec!["m-c", "m-b", "m-a"]);

        // m-a 连续失败 2 次：触发临时熔断，冷却期内跳过 -> m-c, m-b
        let t1 = t0 + Duration::from_secs(5);
        tracker.record_failure_at("m-a", t1);
        assert!(tracker.is_circuit_open_at("m-a", t1));
        let during_cooldown: Vec<String> = build_rewrite_candidates_with_health_at(
            &rules,
            &origin,
            &attempted,
            Some(&tracker),
            t1,
        )
        .into_iter()
        .map(|c| c.rule_id)
        .collect();
        assert_eq!(during_cooldown, vec!["m-c", "m-b"]);

        // 冷却期满后（t1 + 60s）：自动恢复参与路由 -> m-a, m-c, m-b
        let t_recovered = t1 + Duration::from_secs(60);
        assert!(!tracker.is_circuit_open_at("m-a", t_recovered));
        assert_eq!(
            tracker.health_tier_at("m-a", t_recovered),
            MirrorHealthTier::Healthy
        );
        let after_cooldown: Vec<String> = build_rewrite_candidates_with_health_at(
            &rules,
            &origin,
            &attempted,
            Some(&tracker),
            t_recovered,
        )
        .into_iter()
        .map(|c| c.rule_id)
        .collect();
        assert_eq!(after_cooldown, vec!["m-a", "m-c", "m-b"]);

        // 降权后一次成功即可立刻恢复健康
        tracker.record_failure_at("m-c", t_recovered);
        assert_eq!(
            tracker.health_tier_at("m-c", t_recovered),
            MirrorHealthTier::Demoted
        );
        tracker.record_success_at("m-c", t_recovered + Duration::from_secs(1));
        assert_eq!(
            tracker.health_tier_at("m-c", t_recovered + Duration::from_secs(1)),
            MirrorHealthTier::Healthy
        );
    }

    #[test]
    fn sort_rules_by_latency_orders_reachable_first() {
        let mut rules = vec![
            UrlMirrorRule {
                id: String::from("slow"),
                name: String::from("Slow"),
                enabled: true,
                mode: MirrorRuleMode::HostReplace,
                match_patterns: vec![String::from("origin.example")],
                target: String::from("https://slow.example"),
                priority: 10,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: Some(1200),
                builtin: false,
            },
            UrlMirrorRule {
                id: String::from("unprobed"),
                name: String::from("Unprobed"),
                enabled: true,
                mode: MirrorRuleMode::HostReplace,
                match_patterns: vec![String::from("origin.example")],
                target: String::from("https://unprobed.example"),
                priority: 5,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: false,
            },
            UrlMirrorRule {
                id: String::from("fast"),
                name: String::from("Fast"),
                enabled: true,
                mode: MirrorRuleMode::HostReplace,
                match_patterns: vec![String::from("origin.example")],
                target: String::from("https://fast.example"),
                priority: 30,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: Some(85),
                builtin: false,
            },
        ];

        sort_rules_by_latency(&mut rules);
        assert_eq!(rules[0].id, "fast");
        assert_eq!(rules[0].priority, 10);
        assert_eq!(rules[1].id, "slow");
        assert_eq!(rules[1].priority, 20);
        assert_eq!(rules[2].id, "unprobed");
        assert_eq!(rules[2].priority, 30);
    }

    #[test]
    fn default_probe_origin_url_uses_stable_github_readonly_asset_and_preserves_custom_hosts() {
        let expected_github_probe =
            "https://raw.githubusercontent.com/github/gitignore/main/README.md";

        // 1. 内置 GitHub 镜像预设全部回退到稳定公开只读静态资源
        for rule in UrlMirrorRule::builtin_github_mirrors() {
            assert_eq!(
                rule.default_probe_origin_url().unwrap().as_str(),
                expected_github_probe
            );
        }

        // 2. 任意匹配 GitHub 主机的自定义规则均回退到稳定公开只读静态资源
        for pattern in [
            "github.com",
            "raw.githubusercontent.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
            "*.githubusercontent.com",
            "https://github.com/",
        ] {
            let rule = UrlMirrorRule {
                id: String::from("gh-custom"),
                name: String::from("GitHub Custom"),
                enabled: true,
                mode: MirrorRuleMode::PrefixWrap,
                match_patterns: vec![String::from(pattern)],
                target: String::from("https://mirror.example/"),
                priority: 10,
                bypass_proxy: true,
                fallback_to_origin: true,
                last_latency_ms: None,
                builtin: false,
            };
            assert_eq!(
                rule.default_probe_origin_url().unwrap().as_str(),
                expected_github_probe,
                "pattern `{pattern}` should map to stable GitHub readonly probe"
            );
        }

        // 3. 非 GitHub 自定义规则保持 https://{host}/
        let custom_rule = UrlMirrorRule {
            id: String::from("custom-cdn"),
            name: String::from("Custom CDN"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![String::from("*.assets.example.org")],
            target: String::from("https://mirror.example.net"),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        };
        assert_eq!(
            custom_rule.default_probe_origin_url().unwrap().as_str(),
            "https://assets.example.org/"
        );
    }
}
