//! 跨应用共享网络档案、代理配置、受控内置镜像重写引擎与统一出站传输客户端。

pub mod mirror;
pub mod profile;
pub mod proxy;
pub mod transport;

pub use mirror::{
    BUILTIN_GITHUB_MATCH_HOSTS, BUILTIN_GITHUB_MIRROR_ID_PREFIX, DEFAULT_MIRROR_COOLDOWN_SECS,
    DEFAULT_MIRROR_FAILURE_THRESHOLD, MirrorHealthRecord, MirrorHealthTier, MirrorHealthTracker,
    MirrorLatencyBand, MirrorProbeResult, MirrorRuleMode, RewrittenCandidate, UrlMirrorRule,
    build_rewrite_candidates, build_rewrite_candidates_with_health,
    build_rewrite_candidates_with_health_at, is_same_origin, sort_rules_by_latency,
};
pub use profile::{
    DEFAULT_NETWORK_NAMESPACE, ENV_NETWORK_NAMESPACE, ENV_NETWORK_PROFILE_PATH,
    NETWORK_PROFILE_FILE_NAME, NETWORK_PROFILE_SCHEMA_VERSION, NETWORK_PROFILE_SCHEMA_VERSION_V1,
    NETWORK_PROFILE_SCHEMA_VERSION_V2, NetworkProfileMode, NetworkProfileStore,
    SharedNetworkProfile, resolve_shared_profile_path, write_file_atomic_private,
};
pub use proxy::{
    DEFAULT_TIMEOUT_SECS, DetectedSystemProxy, FORCED_LOOPBACK_NO_PROXY, MAX_TIMEOUT_SECS,
    MIN_TIMEOUT_SECS, ManualProxyEndpoint, NetworkProxyConfig, ProxyAuth, ProxyMode, ProxyProtocol,
    WinInetProxySettings, detect_system_proxy, is_loopback_host, parse_wininet_proxy_settings,
    redact_proxy_url,
};
pub use transport::{
    BackoffSleeper, DEFAULT_CANDIDATE_MAX_RETRIES, DEFAULT_DOWNLOAD_CONNECTIONS,
    DEFAULT_MAX_REDIRECTS, DEFAULT_MIN_CHUNKED_BYTES, DEFAULT_RETRY_BASE_DELAY_MS,
    DEFAULT_RETRY_MAX_DELAY_MS, DownloadChunkCallback, FileDownloadResponse, HttpDownloadResponse,
    MAX_DOWNLOAD_CONNECTIONS, MirrorHttpClient, MirrorRequestOptions, ParsedContentRange,
    ResumableChunkMeta, ResumableDownloadRequest, ResumablePartMeta, RetryPolicy,
    build_reqwest_client, parse_content_range, parse_retry_after_header, part_file_path,
    part_meta_path, strip_sensitive_auth_headers,
};
