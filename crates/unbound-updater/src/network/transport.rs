//! 统一出站 HTTP 传输客户端工厂（[`MirrorHttpClient`]）、302 链防环重写、
//! 认证头剥离与手动只读镜像探针测速。
//!
//! 本模块既服务于 `UpdateCoordinator` 增量下载，也可直接暴露给宿主应用的其他资产/扩展下载器，
//! 使全应用共享同一套 [`SharedNetworkProfile`] 代理与镜像策略：
//! - 严格禁用 `reqwest` 自动重定向，由本引擎显式驱动 302 重定向链以支持跳后镜像续配与防环；
//! - 只要发生镜像重写或跨域重定向，强制剥离 `Authorization`、`Cookie` 与 `Proxy-Authorization` 请求头；
//! - 仅对显式声明 `allow_mirror = true` 的公开只读请求启用镜像重写；
//! - 镜像测速仅由调用方手动触发，采用 `HEAD` 回退 `Range: bytes=0-0` `GET`，严禁后台静默轮询。

use std::collections::HashSet;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use reqwest::Method;
use reqwest::blocking::Client;
use reqwest::header::{
    AUTHORIZATION, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, PROXY_AUTHORIZATION,
    RANGE, USER_AGENT,
};
use reqwest::redirect::Policy;
use url::Url;

use crate::error::{UpdaterError, UpdaterResult};
use crate::network::mirror::{
    MirrorLatencyBand, MirrorProbeResult, UrlMirrorRule, build_rewrite_candidates, is_same_origin,
};
use crate::network::profile::SharedNetworkProfile;
use crate::network::proxy::{NetworkProxyConfig, ProxyMode};

/// 默认最大 HTTP 重定向跳数。
pub const DEFAULT_MAX_REDIRECTS: usize = 10;

/// 单次流式下载块进度回调：`(已下载字节, 可选总字节, 当前命中镜像名称)`。
pub type DownloadChunkCallback<'a> = &'a mut dyn FnMut(u64, Option<u64>, Option<&str>);

/// 单次出站请求控制选项。
#[derive(Debug, Clone)]
pub struct MirrorRequestOptions {
    /// 是否允许对该公开只读请求应用镜像重写（默认 `false`，必须显式开启）。
    pub allow_mirror: bool,
    /// 可选附加 HTTP 请求头（镜像重写或跨域跳转时将自动剥离敏感认证头）。
    pub headers: HeaderMap,
    /// 最大重定向跳数（默认 `10`）。
    pub max_redirects: usize,
    /// 可选取消令牌。
    pub cancel_flag: Option<Arc<AtomicBool>>,
}

impl Default for MirrorRequestOptions {
    fn default() -> Self {
        Self {
            allow_mirror: false,
            headers: HeaderMap::new(),
            max_redirects: DEFAULT_MAX_REDIRECTS,
            cancel_flag: None,
        }
    }
}

impl MirrorRequestOptions {
    /// 构造面向公开只读资源、允许镜像重写的请求选项。
    #[must_use]
    pub fn public_read_only() -> Self {
        Self {
            allow_mirror: true,
            ..Self::default()
        }
    }
}

/// 出站 HTTP 字节下载结果。
#[derive(Debug, Clone)]
pub struct HttpDownloadResponse {
    /// 最终响应体字节。
    pub bytes: Vec<u8>,
    /// 最终命中的 HTTP 状态码。
    pub status_code: u16,
    /// 最终实际请求的 URL。
    pub final_url: String,
    /// 最终命中的镜像规则名称（直连原站时为 `None`）。
    pub active_mirror_name: Option<String>,
}

/// 基于 [`SharedNetworkProfile`] 构造统一出站 `reqwest::blocking::Client` 的工厂与镜像传输执行器。
#[derive(Debug, Clone)]
pub struct MirrorHttpClient {
    profile: SharedNetworkProfile,
    user_agent: String,
    proxied_client: Client,
    direct_client: Client,
}

impl MirrorHttpClient {
    /// 根据共享网络档案与 User-Agent 构造统一出站传输客户端。
    pub fn new(
        profile: SharedNetworkProfile,
        user_agent: impl Into<String>,
    ) -> UpdaterResult<Self> {
        profile.validate()?;
        let ua = user_agent.into();
        let proxied_client = build_reqwest_client(&profile.proxy, false, &ua)?;
        let direct_client = build_reqwest_client(&profile.proxy, true, &ua)?;
        Ok(Self {
            profile,
            user_agent: ua,
            proxied_client,
            direct_client,
        })
    }

    /// 导出底层遵循代理配置的 `reqwest::blocking::Client`（供宿主资产下载器复用）。
    #[must_use]
    pub fn raw_proxied_client(&self) -> &Client {
        &self.proxied_client
    }

    /// 导出底层强制直连（绕过代理）的 `reqwest::blocking::Client`。
    #[must_use]
    pub fn raw_direct_client(&self) -> &Client {
        &self.direct_client
    }

    /// 获取当前生效的网络档案引用。
    #[must_use]
    pub fn profile(&self) -> &SharedNetworkProfile {
        &self.profile
    }

    /// 获取当前配置的 User-Agent。
    #[must_use]
    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    /// 下载完整字节内容（支持镜像重写、302 链防环、认证头剥离、自动回退原站与流式进度回调）。
    pub fn get_bytes(
        &self,
        origin_url: &str,
        options: &MirrorRequestOptions,
        mut on_chunk: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse> {
        let parsed_origin = Url::parse(origin_url).map_err(|err| {
            UpdaterError::InvalidUrl(format!("failed to parse `{origin_url}`: {err}"))
        })?;
        self.execute_get(&parsed_origin, options, &mut on_chunk)
    }

    fn select_client(&self, target_url: &Url, bypass_proxy: bool) -> &Client {
        if bypass_proxy || self.profile.proxy.should_bypass_proxy(target_url) {
            &self.direct_client
        } else {
            &self.proxied_client
        }
    }

    fn execute_get(
        &self,
        origin_url: &Url,
        options: &MirrorRequestOptions,
        on_chunk: &mut Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<HttpDownloadResponse> {
        let mut current_origin = origin_url.clone();
        let mut current_headers = options.headers.clone();
        let mut attempted_rule_ids: HashSet<String> = HashSet::new();
        let mut visited_urls: HashSet<String> = HashSet::new();
        visited_urls.insert(current_origin.as_str().to_string());

        let max_hops = options.max_redirects.max(1);
        for _hop in 0..=max_hops {
            check_cancelled(options.cancel_flag.as_deref())?;

            struct TransportCandidate {
                target_url: Url,
                rule_id: Option<String>,
                mirror_name: Option<String>,
                bypass_proxy: bool,
                allow_fallback: bool,
            }

            // 为当前跳构建有序候选队列：[匹配镜像1, 匹配镜像2, ..., 原站]
            let mut candidates: Vec<TransportCandidate> = Vec::new();
            if options.allow_mirror {
                for cand in build_rewrite_candidates(
                    &self.profile.mirror_rules,
                    &current_origin,
                    &attempted_rule_ids,
                ) {
                    candidates.push(TransportCandidate {
                        target_url: cand.rewritten_url,
                        rule_id: Some(cand.rule_id),
                        mirror_name: Some(cand.rule_name),
                        bypass_proxy: cand.bypass_proxy,
                        allow_fallback: cand.fallback_to_origin,
                    });
                }
            }
            // 原站兜底候选
            candidates.push(TransportCandidate {
                target_url: current_origin.clone(),
                rule_id: None,
                mirror_name: None,
                bypass_proxy: false,
                allow_fallback: false,
            });

            let mut last_err: Option<UpdaterError> = None;
            let mut redirect_next: Option<(Url, Option<String>)> = None;

            for TransportCandidate {
                target_url,
                rule_id,
                mirror_name,
                bypass_proxy,
                allow_fallback,
            } in candidates
            {
                check_cancelled(options.cancel_flag.as_deref())?;

                let is_mirrored = rule_id.is_some();
                if let Some(ref rid) = rule_id {
                    attempted_rule_ids.insert(rid.clone());
                }

                let mut req_headers = current_headers.clone();
                if is_mirrored || !is_same_origin(origin_url, &target_url) {
                    strip_sensitive_auth_headers(&mut req_headers);
                }

                let client = self.select_client(&target_url, bypass_proxy);
                let send_result = client
                    .request(Method::GET, target_url.clone())
                    .headers(req_headers)
                    .send();

                match send_result {
                    Ok(mut resp) => {
                        let status = resp.status();
                        if status.is_redirection() {
                            let Some(location_val) = resp.headers().get(LOCATION) else {
                                let err = UpdaterError::network(
                                    "redirect response missing Location header",
                                    Some(status.as_u16()),
                                );
                                if is_mirrored && allow_fallback {
                                    last_err = Some(err);
                                    continue;
                                }
                                return Err(err);
                            };
                            let location_str = location_val.to_str().map_err(|_| {
                                UpdaterError::InvalidUrl(String::from(
                                    "redirect Location header is not valid UTF-8",
                                ))
                            })?;
                            let resolved = target_url.join(location_str).map_err(|err| {
                                UpdaterError::InvalidUrl(format!(
                                    "failed to resolve redirect `{location_str}`: {err}"
                                ))
                            })?;
                            if !visited_urls.insert(resolved.as_str().to_string()) {
                                return Err(UpdaterError::RedirectLoop(format!(
                                    "redirect loop detected at `{resolved}`"
                                )));
                            }
                            redirect_next = Some((resolved, mirror_name));
                            break;
                        }

                        if !status.is_success() {
                            let err = UpdaterError::network(
                                format!("unexpected HTTP status {status} from `{target_url}`"),
                                Some(status.as_u16()),
                            );
                            if is_mirrored && allow_fallback {
                                last_err = Some(err);
                                continue;
                            }
                            return Err(err);
                        }

                        let total = resp.content_length();
                        let mut body =
                            Vec::with_capacity(total.unwrap_or(0).min(16 * 1024 * 1024) as usize);
                        let mut buf = [0u8; 32 * 1024];
                        let mut downloaded: u64 = 0;

                        let read_res = loop {
                            check_cancelled(options.cancel_flag.as_deref())?;
                            match resp.read(&mut buf) {
                                Ok(0) => break Ok(()),
                                Ok(n) => {
                                    body.extend_from_slice(&buf[..n]);
                                    downloaded = downloaded.saturating_add(n as u64);
                                    if let Some(cb) = on_chunk.as_mut() {
                                        cb(downloaded, total, mirror_name.as_deref());
                                    }
                                }
                                Err(io_err) => {
                                    break Err(UpdaterError::network(
                                        format!("stream read interrupted: {io_err}"),
                                        None,
                                    ));
                                }
                            }
                        };

                        match read_res {
                            Ok(()) => {
                                return Ok(HttpDownloadResponse {
                                    bytes: body,
                                    status_code: status.as_u16(),
                                    final_url: target_url.to_string(),
                                    active_mirror_name: mirror_name,
                                });
                            }
                            Err(err) => {
                                if is_mirrored && allow_fallback {
                                    last_err = Some(err);
                                    continue;
                                }
                                return Err(err);
                            }
                        }
                    }
                    Err(req_err) => {
                        let err = UpdaterError::network(
                            format!("HTTP request failed: {}", sanitize_reqwest_error(&req_err)),
                            req_err.status().map(|s| s.as_u16()),
                        );
                        if is_mirrored && allow_fallback {
                            last_err = Some(err);
                            continue;
                        }
                        return Err(err);
                    }
                }
            }

            if let Some((next_url, _)) = redirect_next {
                if !is_same_origin(&current_origin, &next_url) {
                    strip_sensitive_auth_headers(&mut current_headers);
                }
                current_origin = next_url;
                continue;
            }

            return Err(last_err.unwrap_or_else(|| {
                UpdaterError::network("all mirror candidates and origin request failed", None)
            }));
        }

        Err(UpdaterError::RedirectLoop(format!(
            "exceeded maximum redirect limit ({max_hops})"
        )))
    }

    /// 手动只读探针测速单条镜像规则（`HEAD` 回退 `Range: bytes=0-0` `GET`）。
    ///
    /// 严禁由后台定时器自动调用；仅响应用户主动测速动作。
    #[must_use]
    pub fn probe_mirror_rule(
        &self,
        rule: &UrlMirrorRule,
        probe_origin_url: Option<&str>,
    ) -> MirrorProbeResult {
        let origin_url = probe_origin_url
            .and_then(|raw| Url::parse(raw).ok())
            .or_else(|| rule.default_probe_origin_url());

        let Some(origin) = origin_url else {
            return MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: String::new(),
                reachable: false,
                latency_ms: None,
                status_code: None,
                method_used: "HEAD",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(String::from("no valid probe origin URL available")),
            };
        };

        let Some(probed_url) = rule.rewrite_url(&origin) else {
            return MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: origin.to_string(),
                reachable: false,
                latency_ms: None,
                status_code: None,
                method_used: "HEAD",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(String::from(
                    "mirror target is empty or invalid for rewriting",
                )),
            };
        };

        let client = self.select_client(&probed_url, rule.bypass_proxy);
        let started = Instant::now();

        match client.request(Method::HEAD, probed_url.clone()).send() {
            Ok(resp) => {
                let status = resp.status();
                let elapsed_ms = started.elapsed().as_millis() as u64;
                // 若远端不支持 HEAD（405/501/403），回退至轻量 Range: bytes=0-0 GET
                if matches!(status.as_u16(), 403 | 405 | 501) {
                    return self.probe_with_range_get(rule, &probed_url, client);
                }
                let ok = status.is_success() || status.is_redirection();
                let latency = ok.then_some(elapsed_ms);
                MirrorProbeResult {
                    rule_id: rule.id.clone(),
                    probed_url: probed_url.to_string(),
                    reachable: ok,
                    latency_ms: latency,
                    status_code: Some(status.as_u16()),
                    method_used: "HEAD",
                    band: MirrorLatencyBand::from_latency(latency),
                    error: if ok {
                        None
                    } else {
                        Some(format!("HTTP {status}"))
                    },
                }
            }
            Err(err) => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: probed_url.to_string(),
                reachable: false,
                latency_ms: None,
                status_code: err.status().map(|s| s.as_u16()),
                method_used: "HEAD",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(sanitize_reqwest_error(&err)),
            },
        }
    }

    fn probe_with_range_get(
        &self,
        rule: &UrlMirrorRule,
        probed_url: &Url,
        client: &Client,
    ) -> MirrorProbeResult {
        let started = Instant::now();
        let req = client
            .request(Method::GET, probed_url.clone())
            .header(RANGE, HeaderValue::from_static("bytes=0-0"));
        match req.send() {
            Ok(resp) => {
                let status = resp.status();
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let ok = status.is_success() || status.is_redirection();
                let latency = ok.then_some(elapsed_ms);
                MirrorProbeResult {
                    rule_id: rule.id.clone(),
                    probed_url: probed_url.to_string(),
                    reachable: ok,
                    latency_ms: latency,
                    status_code: Some(status.as_u16()),
                    method_used: "GET(Range)",
                    band: MirrorLatencyBand::from_latency(latency),
                    error: if ok {
                        None
                    } else {
                        Some(format!("HTTP {status}"))
                    },
                }
            }
            Err(err) => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: probed_url.to_string(),
                reachable: false,
                latency_ms: None,
                status_code: err.status().map(|s| s.as_u16()),
                method_used: "GET(Range)",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(sanitize_reqwest_error(&err)),
            },
        }
    }
}

/// 强制剥离跨镜像/跨域场景下的敏感认证请求头。
pub fn strip_sensitive_auth_headers(headers: &mut HeaderMap) {
    headers.remove(AUTHORIZATION);
    headers.remove(COOKIE);
    headers.remove(PROXY_AUTHORIZATION);
    // 防御性移除常见自定义令牌头大小写变体
    let custom_auth = HeaderName::from_static("x-api-key");
    headers.remove(custom_auth);
}

/// 根据 [`NetworkProxyConfig`] 构建统一出站 `reqwest::blocking::Client`。
pub fn build_reqwest_client(
    proxy_cfg: &NetworkProxyConfig,
    force_direct: bool,
    user_agent: &str,
) -> UpdaterResult<Client> {
    let mut default_headers = HeaderMap::new();
    let ua_val = HeaderValue::from_str(user_agent).map_err(|err| {
        UpdaterError::InvalidConfig(format!("invalid User-Agent header value: {err}"))
    })?;
    default_headers.insert(USER_AGENT, ua_val);

    let mut builder = Client::builder()
        .timeout(proxy_cfg.clamped_timeout())
        .redirect(Policy::none())
        .default_headers(default_headers);

    if force_direct || proxy_cfg.mode == ProxyMode::Direct {
        builder = builder.no_proxy();
    } else if proxy_cfg.mode == ProxyMode::Manual {
        let base_url = proxy_cfg.manual.base_url()?;
        let mut proxy = reqwest::Proxy::all(&base_url).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to configure manual proxy: {err}"))
        })?;
        if let Some(auth) = &proxy_cfg.manual.auth
            && auth.has_credentials()
        {
            proxy = proxy.basic_auth(&auth.username, auth.password.as_deref().unwrap_or(""));
        }
        let no_proxy_str = proxy_cfg.effective_no_proxy_string();
        proxy = proxy.no_proxy(reqwest::NoProxy::from_string(&no_proxy_str));
        builder = builder.proxy(proxy);
    }

    builder.build().map_err(|err| {
        UpdaterError::InvalidConfig(format!("failed to construct HTTP client: {err}"))
    })
}

fn check_cancelled(cancel_flag: Option<&AtomicBool>) -> UpdaterResult<()> {
    if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err(UpdaterError::Cancelled)
    } else {
        Ok(())
    }
}

fn sanitize_reqwest_error(err: &reqwest::Error) -> String {
    // 仅保留脱敏后的错误类型与状态描述，避免把代理 URL 凭据输出到日志
    if err.is_timeout() {
        String::from("request timed out")
    } else if err.is_connect() {
        String::from("connection failed")
    } else if let Some(status) = err.status() {
        format!("HTTP status {status}")
    } else {
        String::from("HTTP transport error")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::thread;

    use crate::network::mirror::MirrorRuleMode;

    /// 启动本地一次性/有限次数回环 HTTP 测试桩，记录收到的请求头。
    fn spawn_loopback_server<F>(max_requests: usize, handler: F) -> (String, thread::JoinHandle<()>)
    where
        F: Fn(&str, &[(String, String)]) -> String + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let handle = thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let mut lines = req_text.lines();
                let request_line = lines.next().unwrap_or_default().to_string();
                let mut headers = Vec::new();
                for line in lines {
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                    }
                }
                let response = handler(&request_line, &headers);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (base_url, handle)
    }

    #[test]
    fn mirror_rewrite_strips_auth_and_cookie_headers_and_preserves_query() {
        let seen_req = Arc::new(Mutex::new((String::new(), Vec::<(String, String)>::new())));
        let seen_clone = Arc::clone(&seen_req);

        let (mirror_base, mirror_handle) = spawn_loopback_server(1, move |req_line, headers| {
            let mut guard = seen_clone.lock().unwrap();
            *guard = (req_line.to_string(), headers.to_vec());
            let body = "mirrored-ok";
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
        });

        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Direct;
        profile.mirror_rules.push(UrlMirrorRule {
            id: String::from("m-local"),
            name: String::from("Local Test Mirror"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![String::from("origin.invalid")],
            target: mirror_base,
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: false,
            last_latency_ms: None,
            builtin: false,
        });

        let client = MirrorHttpClient::new(profile, "unbound-updater-test/0.1").unwrap();
        let mut opts = MirrorRequestOptions::public_read_only();
        opts.headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer secret-token"),
        );
        opts.headers
            .insert(COOKIE, HeaderValue::from_static("session=xyz"));

        let resp = client
            .get_bytes(
                "http://origin.invalid/releases/v1/pkg.bin?sig=abc&exp=42",
                &opts,
                None,
            )
            .unwrap();
        mirror_handle.join().unwrap();

        assert_eq!(resp.bytes, b"mirrored-ok");
        assert_eq!(
            resp.active_mirror_name.as_deref(),
            Some("Local Test Mirror")
        );

        let (req_line, headers) = seen_req.lock().unwrap().clone();
        assert!(req_line.contains("/releases/v1/pkg.bin?sig=abc&exp=42"));
        assert!(!headers.iter().any(|(k, _)| k == "authorization"));
        assert!(!headers.iter().any(|(k, _)| k == "cookie"));
    }

    #[test]
    fn mirror_failure_falls_back_to_origin_and_cross_origin_302_strips_auth() {
        // 1. 故障镜像始终返回 503
        let (bad_mirror, bad_handle) = spawn_loopback_server(1, |_, _| {
            String::from(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
        });

        // 2. 跨域目标服务器检查 Authorization 是否已被剥离
        let seen_target_headers = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let seen_target_clone = Arc::clone(&seen_target_headers);
        let (target_base, target_handle) = spawn_loopback_server(1, move |_, headers| {
            *seen_target_clone.lock().unwrap() = headers.to_vec();
            let body = "origin-final";
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
        });

        // 3. 原站返回 302 指向跨域目标（不同端口即跨域）
        let redirect_loc = format!("{target_base}/final.bin?ok=1");
        let (origin_base, origin_handle) = spawn_loopback_server(1, move |_, _| {
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {redirect_loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        });

        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Direct;
        profile.mirror_rules.push(UrlMirrorRule {
            id: String::from("bad-m"),
            name: String::from("Bad Mirror"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![origin_base.clone()],
            target: bad_mirror,
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        });

        let client = MirrorHttpClient::new(profile, "unbound-updater-test/0.1").unwrap();
        let mut opts = MirrorRequestOptions::public_read_only();
        opts.headers
            .insert(AUTHORIZATION, HeaderValue::from_static("Bearer topsecret"));

        let resp = client
            .get_bytes(&format!("{origin_base}/start"), &opts, None)
            .unwrap();
        bad_handle.join().unwrap();
        origin_handle.join().unwrap();
        target_handle.join().unwrap();

        assert_eq!(resp.bytes, b"origin-final");
        let final_headers = seen_target_headers.lock().unwrap();
        assert!(!final_headers.iter().any(|(k, _)| k == "authorization"));
    }

    #[test]
    fn redirect_loop_is_detected_and_rejected() {
        let (loop_base, handle) = spawn_loopback_server(1, |_, _| {
            String::from(
                "HTTP/1.1 302 Found\r\nLocation: /self\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
        });
        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Direct;
        let client = MirrorHttpClient::new(profile, "unbound-updater-test/0.1").unwrap();
        let err = client
            .get_bytes(
                &format!("{loop_base}/self"),
                &MirrorRequestOptions::public_read_only(),
                None,
            )
            .unwrap_err();
        handle.join().unwrap();
        assert!(matches!(err, UpdaterError::RedirectLoop(_)));
    }

    #[test]
    fn manual_probe_falls_back_from_head_405_to_range_get() {
        let (probe_base, handle) = spawn_loopback_server(2, |req_line, headers| {
            if req_line.starts_with("HEAD ") {
                String::from(
                    "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
            } else {
                let has_range = headers
                    .iter()
                    .any(|(k, v)| k == "range" && v == "bytes=0-0");
                if has_range {
                    String::from(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx",
                    )
                } else {
                    String::from(
                        "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                }
            }
        });

        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Direct;
        let rule = UrlMirrorRule {
            id: String::from("probe-r"),
            name: String::from("Probe Rule"),
            enabled: true,
            mode: MirrorRuleMode::HostReplace,
            match_patterns: vec![String::from("origin.invalid")],
            target: probe_base,
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
            builtin: false,
        };
        let client = MirrorHttpClient::new(profile, "unbound-updater-test/0.1").unwrap();
        let result = client.probe_mirror_rule(&rule, Some("http://origin.invalid/health"));
        handle.join().unwrap();

        assert!(result.reachable);
        assert_eq!(result.method_used, "GET(Range)");
        assert_eq!(result.status_code, Some(206));
        assert!(result.latency_ms.is_some());
    }
}
