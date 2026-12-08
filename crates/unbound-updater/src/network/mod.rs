//! 跨应用共享网络档案、代理配置、URL 镜像重写引擎与统一出站传输客户端。

pub mod mirror;
pub mod profile;
pub mod proxy;
pub mod transport;

pub use mirror::{
    MirrorLatencyBand, MirrorProbeResult, MirrorRuleMode, RewrittenCandidate, UrlMirrorRule,
    build_rewrite_candidates, is_same_origin, sort_rules_by_latency,
};
pub use profile::{
    DEFAULT_NETWORK_NAMESPACE, ENV_NETWORK_NAMESPACE, ENV_NETWORK_PROFILE_PATH,
    NETWORK_PROFILE_FILE_NAME, NETWORK_PROFILE_SCHEMA_VERSION, NetworkProfileMode,
    NetworkProfileStore, SharedNetworkProfile, resolve_shared_profile_path,
    write_file_atomic_private,
};
pub use proxy::{
    DEFAULT_TIMEOUT_SECS, DetectedSystemProxy, FORCED_LOOPBACK_NO_PROXY, MAX_TIMEOUT_SECS,
    MIN_TIMEOUT_SECS, ManualProxyEndpoint, NetworkProxyConfig, ProxyAuth, ProxyMode, ProxyProtocol,
    detect_system_proxy, is_loopback_host, redact_proxy_url,
};
pub use transport::{
    DEFAULT_MAX_REDIRECTS, DownloadChunkCallback, HttpDownloadResponse, MirrorHttpClient,
    MirrorRequestOptions, build_reqwest_client, strip_sensitive_auth_headers,
};
