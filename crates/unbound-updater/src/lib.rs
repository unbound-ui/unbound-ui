//! `unbound-updater` —— `unbound-ui` Layer 2 可选增量更新与共享网络/镜像传输层。
//!
//! 本 crate 通过 `unbound-ui` 的可选 `feature = "updater"`（默认关闭）暴露，
//! 严守 `unbound-app` 零磁盘/网络 I/O 边界，并向宿主应用统一提供三大能力：
//! 1. [`network`]：跨应用共享网络档案（[`SharedNetworkProfile`]，v2 一次性播种不覆写用户配置）、
//!    代理配置（[`NetworkProxyConfig`]）、受控内置公开 HTTPS GitHub 镜像预设与会话降权防环路
//!    URL 镜像重写引擎（[`UrlMirrorRule`]、[`MirrorHealthTracker`]，强制认证头剥离与终态 SHA-256 校验）
//!    及出站 `reqwest` 传输客户端工厂（[`MirrorHttpClient`]）；
//! 2. [`engine`]：基于 `pengj-updater` 的严格单槽防重入增量更新协调器（[`UpdateCoordinator`]），
//!    支持 `immutable` 组件跳过、`.pjdelta` 差分还原、单文件归档回退、整包兜底（排除 `.portable`）、
//!    SHA-256 与可选 Ed25519 验签及隔离暂存；
//! 3. [`handoff`]：延迟重启交接协议（[`PendingUpdateHandoff`]）、三类安装目录权限边界判定
//!    （[`InstallCapability`]）与退出临界区外部更新器拉起器（Windows 受保护目录走 UAC 提权）。

pub mod engine;
pub mod error;
pub mod handoff;
pub mod network;
pub mod progress;

pub use engine::{
    ActiveJobHandle, ArtifactFetcher, CoordinatorPhase, FullPackageFallback,
    IncrementalUpdateRequest, JobTerminalState, MirrorArtifactFetcher, StagedUpdateReport,
    UpdateCheckSummary, UpdateCoordinator, UpdateDeltaMetrics,
};
pub use error::{UpdaterError, UpdaterResult};
pub use handoff::{
    DEFAULT_HANDOFF_TTL_SECS, DEFAULT_UPDATER_LOG_FILE_NAME, DEFAULT_WAIT_TIMEOUT_MS,
    ExternalUpdaterLaunchPlan, HANDOFF_SCHEMA_VERSION, InstallCapability,
    PENDING_HANDOFF_FILE_NAME, PORTABLE_MARKER_FILE_NAME, PendingUpdateHandoff, ProcessLauncher,
    STAGED_MANIFEST_FILE_NAME, StagedReplacementEntry, StagedTransactionManifest,
    SystemProcessLauncher, classify_install_capability, commit_and_launch_updater,
    current_unix_secs, detect_install_capability, format_windows_command_line,
    prepare_external_updater_launch, run_exit_handoff,
};
pub use network::{
    BUILTIN_GITHUB_MATCH_HOSTS, BUILTIN_GITHUB_MIRROR_ID_PREFIX, DEFAULT_MAX_REDIRECTS,
    DEFAULT_MIRROR_COOLDOWN_SECS, DEFAULT_MIRROR_FAILURE_THRESHOLD, DEFAULT_NETWORK_NAMESPACE,
    DEFAULT_TIMEOUT_SECS, DetectedSystemProxy, DownloadChunkCallback, ENV_NETWORK_NAMESPACE,
    ENV_NETWORK_PROFILE_PATH, FORCED_LOOPBACK_NO_PROXY, HttpDownloadResponse, MAX_TIMEOUT_SECS,
    MIN_TIMEOUT_SECS, ManualProxyEndpoint, MirrorHealthRecord, MirrorHealthTier,
    MirrorHealthTracker, MirrorHttpClient, MirrorLatencyBand, MirrorProbeResult,
    MirrorRequestOptions, MirrorRuleMode, NETWORK_PROFILE_FILE_NAME,
    NETWORK_PROFILE_SCHEMA_VERSION, NETWORK_PROFILE_SCHEMA_VERSION_V1, NetworkProfileMode,
    NetworkProfileStore, NetworkProxyConfig, ProxyAuth, ProxyMode, ProxyProtocol,
    RewrittenCandidate, SharedNetworkProfile, UrlMirrorRule, build_reqwest_client,
    build_rewrite_candidates, build_rewrite_candidates_with_health,
    build_rewrite_candidates_with_health_at, detect_system_proxy, is_loopback_host, is_same_origin,
    redact_proxy_url, resolve_shared_profile_path, sort_rules_by_latency,
    strip_sensitive_auth_headers, write_file_atomic_private,
};
pub use progress::{
    DEFAULT_PROGRESS_MIN_DELTA, DEFAULT_PROGRESS_THROTTLE_INTERVAL, ProgressSink,
    ThrottledProgressReporter, UpdateProgressPhase, UpdateProgressSnapshot,
};

// 重导出 pengj-updater 核心清单与版本类型，便于宿主实现签名校验与版本策略
pub use pengj_updater::{
    ManifestSignatureVerifier, ReleaseChannel, SemVer, UpdateManifest, VersionPolicy,
};
