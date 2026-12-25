//! 统一网络代理与文件下载客户端（`UnifiedDownloadClient`）。
//!
//! 供外部宿主应用（如 `unbound-engine-hub`）在拉取远端清单、下载游戏/Demo 资源包或普通 HTTP 请求时，
//! 直接复用 `unbound-ui` 内置「设置 -> 网络与代理」的代理模式、绕过列表、超时、镜像路由与并发策略，
//! 避免业务层各自维护 `reqwest` 客户端或重复实现代理/断点续传逻辑。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use unbound_settings::{
    DownloadConcurrencyMode as SettingsDownloadConcurrencyMode, ProxyMode as SettingsProxyMode,
    ProxyProtocol as SettingsProxyProtocol, SettingsStore,
};
use unbound_updater::{
    DownloadChunkCallback, DownloadConcurrencyMode, FileDownloadResponse, HttpDownloadResponse,
    ManualProxyEndpoint, MirrorHttpClient, MirrorRequestOptions, MirrorRuleMode,
    NetworkDownloadConfig, ProxyAuth, ProxyMode, ProxyProtocol, ResumableDownloadRequest,
    SharedNetworkProfile, UpdaterError, UpdaterResult, UrlMirrorRule, shared_mirror_race_cache,
};

use crate::runtime::{AppUpdaterRuntime, UpdateSettingsBridge};

/// 从 `SettingsStore` 的内置网络分节直接构造 [`SharedNetworkProfile`]。
///
/// 适用于尚未创建 [`AppUpdaterRuntime`]、但希望直接读取「设置 -> 网络与代理」配置构建统一客户端的场景；
/// 若未显式配置自定义镜像规则，自动保留 `SharedNetworkProfile::default()` 的内置镜像池。
#[must_use]
pub fn network_profile_from_settings_store(store: &SettingsStore) -> SharedNetworkProfile {
    let section = &store.builtin().network;
    let mut profile = SharedNetworkProfile::default();

    profile.proxy.mode = match section.proxy_mode {
        SettingsProxyMode::System => ProxyMode::Auto,
        SettingsProxyMode::Manual => ProxyMode::Manual,
        SettingsProxyMode::Direct => ProxyMode::Direct,
    };
    profile.proxy.timeout_secs = u64::from(section.timeout_secs.clamp(1, 300));
    profile.proxy.no_proxy = section
        .proxy_bypass
        .split([',', ';', '\n', '\r'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect();

    if section.proxy_host.trim().is_empty() {
        profile.proxy.manual = ManualProxyEndpoint::default();
    } else {
        let protocol = match section.proxy_protocol {
            SettingsProxyProtocol::Http => ProxyProtocol::Http,
            SettingsProxyProtocol::Https => ProxyProtocol::Https,
            SettingsProxyProtocol::Socks5 => ProxyProtocol::Socks5,
        };
        let auth = if section.proxy_username.trim().is_empty() && section.proxy_password.is_empty()
        {
            None
        } else {
            Some(ProxyAuth::new(
                section.proxy_username.trim(),
                section.proxy_password.clone(),
            ))
        };
        profile.proxy.manual = ManualProxyEndpoint {
            protocol,
            host: section.proxy_host.trim().to_owned(),
            port: section.proxy_port,
            auth,
        };
    }

    profile.download = NetworkDownloadConfig {
        mode: match section.download_concurrency_mode {
            SettingsDownloadConcurrencyMode::Manual => DownloadConcurrencyMode::Manual,
            SettingsDownloadConcurrencyMode::Adaptive => DownloadConcurrencyMode::Adaptive,
        },
        manual_threads: section.download_manual_threads,
        adaptive_max_threads: section.download_adaptive_max_threads,
    }
    .normalize();

    if !section.mirrors.is_empty() {
        profile.mirror_rules = section
            .mirrors
            .iter()
            .enumerate()
            .map(|(idx, rule)| {
                let target = rule.target_template.trim().to_owned();
                let mode = if target.contains("{url}")
                    || target.contains("{path}")
                    || target.contains("{host}")
                {
                    MirrorRuleMode::PathTemplate
                } else {
                    MirrorRuleMode::PrefixWrap
                };
                UrlMirrorRule {
                    id: rule.id.clone(),
                    name: rule.name.clone(),
                    enabled: rule.enabled,
                    match_patterns: rule.hosts.clone(),
                    mode,
                    target,
                    priority: i32::try_from(idx.saturating_add(1).saturating_mul(10))
                        .unwrap_or(i32::MAX),
                    bypass_proxy: false,
                    fallback_to_origin: true,
                    last_latency_ms: None,
                    builtin: false,
                }
            })
            .collect();
    }

    profile
}

/// 面向宿主应用的统一 HTTP 与断点续传下载客户端。
///
/// 内部复用 [`MirrorHttpClient`] 与进程级镜像竞速缓存，自动继承框架设置中心的代理、超时、
/// 镜像重写规则与自适应并发下载策略。
#[derive(Debug, Clone)]
pub struct UnifiedDownloadClient {
    client: MirrorHttpClient,
}

impl UnifiedDownloadClient {
    /// 从显式 [`SharedNetworkProfile`] 构造统一客户端。
    pub fn from_profile(
        profile: SharedNetworkProfile,
        user_agent: impl Into<String>,
    ) -> UpdaterResult<Self> {
        let client =
            MirrorHttpClient::new(profile, user_agent)?.with_race_cache(shared_mirror_race_cache());
        Ok(Self { client })
    }

    /// 从 [`SettingsStore`] 当前生效的网络与代理设置构造统一客户端。
    pub fn from_settings_store(
        store: &SettingsStore,
        user_agent: impl Into<String>,
    ) -> UpdaterResult<Self> {
        let profile = network_profile_from_settings_store(store);
        Self::from_profile(profile, user_agent)
    }

    /// 从正在运行的 [`AppUpdaterRuntime`] 构造共享同一网络档案与 User-Agent 的统一客户端。
    pub fn from_runtime(runtime: &AppUpdaterRuntime) -> UpdaterResult<Self> {
        Self::from_profile(runtime.active_profile(), runtime.config().user_agent())
    }

    /// 从 [`UpdateSettingsBridge`] 构造共享同一网络档案与 User-Agent 的统一客户端。
    pub fn from_bridge(bridge: &UpdateSettingsBridge) -> UpdaterResult<Self> {
        Self::from_runtime(bridge.runtime())
    }

    /// 访问底层 [`MirrorHttpClient`] 以执行更精细的请求或诊断操作。
    #[must_use]
    pub const fn client(&self) -> &MirrorHttpClient {
        &self.client
    }

    /// 返回当前客户端绑定的 [`SharedNetworkProfile`]。
    #[must_use]
    pub fn profile(&self) -> &SharedNetworkProfile {
        self.client.profile()
    }

    /// 拉取远程二进制载荷（自动遵循框架代理配置，可选启用镜像池重写）。
    pub fn fetch_bytes(
        &self,
        url: &str,
        allow_mirror: bool,
    ) -> UpdaterResult<HttpDownloadResponse> {
        let options = if allow_mirror {
            MirrorRequestOptions::public_read_only()
        } else {
            MirrorRequestOptions::default()
        };
        self.client.get_bytes(url, &options, None)
    }

    /// 拉取并按 UTF-8 解码远程文本（适用于 JSON 清单、Release 元数据或索引文件）。
    pub fn fetch_text(&self, url: &str, allow_mirror: bool) -> UpdaterResult<String> {
        let response = self.fetch_bytes(url, allow_mirror)?;
        String::from_utf8(response.bytes).map_err(|err| {
            UpdaterError::network(
                format!("response body from `{url}` is not valid UTF-8: {err}"),
                None,
            )
        })
    }

    /// 执行磁盘断点续传下载（自动应用代理、镜像回退、自适应并发与可选 SHA-256 校验）。
    pub fn download_to_file(
        &self,
        url: &str,
        dest_path: impl Into<PathBuf>,
        expected_sha256: Option<String>,
        allow_mirror: bool,
        cancel_flag: Option<Arc<AtomicBool>>,
        on_progress: Option<DownloadChunkCallback<'_>>,
    ) -> UpdaterResult<FileDownloadResponse> {
        let mut req = ResumableDownloadRequest::public_read_only(dest_path.into())
            .with_concurrency(self.profile().download.resolve_concurrency());
        req.expected_sha256 = expected_sha256;
        req.options.allow_mirror = allow_mirror;
        req.options.cancel_flag = cancel_flag;
        self.client
            .download_to_file_resumable(url, &req, on_progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_settings::{BuiltinModuleId, SettingsStore};

    #[test]
    fn network_profile_from_settings_store_maps_proxy_and_concurrency() {
        let mut store = SettingsStore::default();
        store.update_builtin(BuiltinModuleId::Network, |builtin| {
            let net = &mut builtin.network;
            net.proxy_mode = SettingsProxyMode::Manual;
            net.proxy_protocol = SettingsProxyProtocol::Socks5;
            net.proxy_host = "127.0.0.1".to_owned();
            net.proxy_port = 10808;
            net.proxy_bypass = "localhost, 127.0.0.1\n*.internal".to_owned();
            net.timeout_secs = 45;
            net.download_concurrency_mode = SettingsDownloadConcurrencyMode::Manual;
            net.download_manual_threads = 6;
        });

        let profile = network_profile_from_settings_store(&store);
        assert_eq!(profile.proxy.mode, ProxyMode::Manual);
        assert_eq!(profile.proxy.manual.protocol, ProxyProtocol::Socks5);
        assert_eq!(profile.proxy.manual.host, "127.0.0.1");
        assert_eq!(profile.proxy.manual.port, 10808);
        assert_eq!(profile.proxy.timeout_secs, 45);
        assert_eq!(
            profile.proxy.no_proxy,
            vec!["localhost", "127.0.0.1", "*.internal"]
        );
        assert_eq!(profile.download.mode, DownloadConcurrencyMode::Manual);
        assert_eq!(profile.download.manual_threads, 6);

        let client = UnifiedDownloadClient::from_settings_store(&store, "unbound-test/1.0")
            .expect("unified download client must construct from SettingsStore");
        assert_eq!(client.profile().proxy.manual.port, 10808);
    }
}
