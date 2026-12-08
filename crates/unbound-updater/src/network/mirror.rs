//! URL 镜像重写规则（[`UrlMirrorRule`]）与防环路重写引擎。
//!
//! 严守零硬编码第三方镜像域名原则：
//! - 默认规则列表为空；
//! - [`UrlMirrorRule::common_source_skeletons`] 仅预填常见开源托管源匹配模式，
//!   `target` 严格留空且默认禁用，由用户按需自行填入镜像地址；
//! - `PrefixWrap` 与 `HostReplace` 双模式均完整保留原始 `path` 与 `query`（含临时签名参数）；
//! - 每次请求维护已尝试规则 ID 集合，防止 302 重定向链引发重写环路。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use url::Url;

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
    /// 镜像目标前缀或目标域名（默认留空，严禁硬编码第三方镜像域名）。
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
}

const fn default_true() -> bool {
    true
}

impl UrlMirrorRule {
    /// 生成零硬编码第三方域名的常见开源托管源空白骨架。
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
            },
        ]
    }

    /// 规则是否处于可执行状态（已启用且目标地址非空）。
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && !self.target.trim().is_empty() && !self.match_patterns.is_empty()
    }

    /// 判断给定原始 URL 是否匹配当前规则的任意源模式。
    #[must_use]
    pub fn matches_url(&self, origin: &Url) -> bool {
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
    /// 若目标地址为空、目标 URL 非法或与原始 URL 相同，则返回 `None`。
    #[must_use]
    pub fn rewrite_url(&self, origin: &Url) -> Option<Url> {
        let target_raw = self.target.trim();
        if target_raw.is_empty() {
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
                let target_url = Url::parse(target_raw).ok()?;
                if !matches!(target_url.scheme(), "http" | "https") {
                    return None;
                }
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
    #[must_use]
    pub fn default_probe_origin_url(&self) -> Option<Url> {
        for raw in &self.match_patterns {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains("://") {
                if let Ok(url) = Url::parse(trimmed)
                    && url.host_str().is_some()
                {
                    return Some(url);
                }
            } else {
                let host = trimmed.trim_start_matches("*.");
                if !host.is_empty()
                    && let Ok(url) = Url::parse(&format!("https://{host}/"))
                {
                    return Some(url);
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

/// 无状态 URL 镜像重写候选生成器。
///
/// 按 `priority` 升序筛选匹配且未在 `attempted_rule_ids` 中出现过的启用规则，
/// 保证初始请求与 302 重定向链均不会重复命中同一规则造成环路。
#[must_use]
pub fn build_rewrite_candidates(
    rules: &[UrlMirrorRule],
    origin: &Url,
    attempted_rule_ids: &HashSet<String>,
) -> Vec<RewrittenCandidate> {
    let mut active: Vec<&UrlMirrorRule> = rules
        .iter()
        .filter(|rule| rule.is_active() && !attempted_rule_ids.contains(&rule.id))
        .collect();
    active.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));

    let mut out = Vec::new();
    for rule in active {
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
    fn skeletons_have_empty_targets_and_are_disabled() {
        let skeletons = UrlMirrorRule::common_source_skeletons();
        assert!(!skeletons.is_empty());
        for rule in skeletons {
            assert!(rule.target.is_empty());
            assert!(!rule.enabled);
            assert!(!rule.is_active());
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
}
