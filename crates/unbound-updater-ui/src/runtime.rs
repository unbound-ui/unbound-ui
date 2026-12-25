//! 统一应用更新运行时（[`AppUpdaterRuntime`]）与设置事件桥接器（[`UpdateSettingsBridge`]）。
//!
//! 本模块位于 Layer 2（`unbound-updater`），向下单向依赖 `unbound-settings` 的纯内存状态与事件定义，
//! 向上向桌面宿主提供开箱即用的应用级更新闭环：
//! - 仅需注入 [`AppUpdaterConfig`] 即可托管后台检查/下载/本地包暂存线程、镜像测速与代理热重载；
//! - 统一处理启动 `auto_check` 触发与退出 `on_exit` 延迟交接；
//! - 将 [`UpdateCoordinator`] 与共享网络档案投影至 [`SettingsViewState`]、[`UpdateBannerSnapshot`] 与
//!   [`UpdateStatusBadgeSnapshot`]；
//! - 完整分发全部 `SettingsEvent::Network*` 与 `SettingsEvent::Update*` 意图事件，并严守三类安装权限边界
//!   （用户可写、Windows UAC 提权、Linux 只读受管目录阻断原地覆写并保留三联手动下载链接）。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use unbound_updater_core::{ManifestSignatureVerifier, SemVer, UpdateError};

use unbound_settings::{
    BuiltinSettingsModule, ConnectivityAlertLevel,
    DownloadConcurrencyMode as SettingsDownloadConcurrencyMode, MirrorProbeStatus,
    MirrorRewriteMode, MirrorRoutingMode as SettingsMirrorRoutingMode, MirrorRuleView,
    NetworkProfileMode as SettingsNetworkProfileMode, NetworkSettingsState,
    ProxyMode as SettingsProxyMode, ProxyProtocol as SettingsProxyProtocol, ProxySettingsView,
    ResolvedDateTimeFormat, SecondsOverride, SettingsEvent, SettingsStore, SettingsViewState,
    UpdateChannel, UpdateDeltaSummary, UpdateDownloadLinks as SettingsDownloadLinks,
    UpdateInstallCapability, UpdatePhaseState, UpdateSettingsState, UpdateVerificationLevel,
    apply_event, format_rfc3339_local_with, global_date_time_format, store_sync_network_section,
};
use unbound_updater::ReleaseChannel;
use unbound_updater::signature::Ed25519ManifestVerifier;

use unbound_updater::engine::{
    ArtifactFetcher, CoordinatorPhase, DEFAULT_MAX_CONCURRENT_FILES, IncrementalUpdateRequest,
    MAX_CONCURRENT_FILES, MirrorArtifactFetcher, UpdateCheckSummary, UpdateCoordinator,
    UpdateDeltaMetrics, UpdateDownloadLinks, version_staging_dir,
};
use unbound_updater::error::{UpdaterError, UpdaterResult};
use unbound_updater::handoff::{
    ExternalUpdaterLaunchPlan, InstallCapability, PendingUpdateHandoff, ProcessLauncher,
    SystemProcessLauncher, cleanup_legacy_updater_artifacts, commit_and_launch_updater,
    current_unix_secs, detect_install_capability,
};
use unbound_updater::local_package::{LocalPackageStageRequest, LocalPackageVerificationLevel};
use unbound_updater::network::{
    ConnectivityCheckResult, ConnectivityCheckStatus, DEFAULT_DOWNLOAD_CONNECTIONS,
    DetectedSystemProxy, DownloadConcurrencyMode, MAX_DOWNLOAD_CONNECTIONS, ManualProxyEndpoint,
    MirrorHttpClient, MirrorLatencyBand, MirrorProbeResult, MirrorRequestOptions,
    MirrorRoutingMode, MirrorRuleMode, MirrorRuleValidationCode, MirrorRuleValidationError,
    MirrorRuleValidationField, MirrorSourcePreset, NetworkDownloadConfig, NetworkProfileMode,
    NetworkProfileStore, ProxyAuth, ProxyMode, ProxyProtocol, SharedNetworkProfile, UrlMirrorRule,
    detect_system_proxy, format_detected_system_proxy, shared_mirror_race_cache,
    write_file_atomic_private,
};
use unbound_updater::progress::{
    ThrottledProgressReporter, UpdateProgressPhase, UpdateProgressSnapshot,
};

use crate::staging_hygiene::{
    StagedMeta, StagedValidationOutcome, UpdaterLockError, UpdaterProcessLock,
    cleanup_invalid_staged_update, cleanup_orphan_version_dirs, validate_and_cleanup_staged_update,
    validate_staged_update,
};

/// 默认只读受管安装目录的外部更新提示文案。
pub const DEFAULT_MANAGED_READONLY_HINT: &str =
    "Installed in a read-only or package-managed directory. Download the latest package manually.";

/// 后台自动下载可恢复错误的默认会话级退避延迟序列（首次重试 30 秒，第二次重试 120 秒，总计最多 3 次尝试）。
pub const DEFAULT_AUTO_DOWNLOAD_RETRY_DELAYS: [Duration; 2] =
    [Duration::from_secs(30), Duration::from_secs(120)];

/// 后台自动检查更新失败后的默认有界退避延迟序列（首次重试 30 秒，第二次 120 秒，第三次 600 秒）。
pub const DEFAULT_AUTO_CHECK_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];

/// 后台自动检查成功后的默认低频周期重查间隔（6 小时）。
pub const DEFAULT_PERIODIC_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// 发现高水位线持久化文件名（位于 `updates_dir` 下，按仓库隔离）。
pub const DISCOVERY_HIGH_WATER_FILENAME: &str = "discovery-high-water.json";

/// 单行 UI 展示文案默认字符上限（防止超长远端字段撑爆布局）。
const MAX_UI_TEXT_CHARS: usize = 512;
/// 外部 HTTP/HTTPS 链接最大字节长度。
const MAX_EXTERNAL_URL_BYTES: usize = 4096;

/// 判断字符是否属于 ASCII/C1 控制字符或 Unicode BiDi 双向欺骗控制符。
#[inline]
const fn is_unsafe_ui_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{0000}'..='\u{001F}'
            | '\u{007F}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// 清洗外部来源单行 UI 文案：剥离控制字符与 BiDi 注入符，将换行/制表折叠为空格并按字符边界安全截断。
fn sanitize_single_line_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars.saturating_mul(4)));
    let mut count = 0usize;
    let mut prev_space = true;
    for ch in raw.chars() {
        if count >= max_chars {
            break;
        }
        if matches!(ch, '\n' | '\r' | '\t') {
            if !prev_space {
                out.push(' ');
                count += 1;
                prev_space = true;
            }
            continue;
        }
        if is_unsafe_ui_control(ch) {
            continue;
        }
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
                count += 1;
                prev_space = true;
            }
        } else {
            out.push(ch);
            count += 1;
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// 校验并归一化外部可打开链接，仅允许含非空主机的 `http://` 与 `https://` 方案，阻断危险协议与控制符注入。
fn sanitize_external_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_EXTERNAL_URL_BYTES
        || trimmed.chars().any(is_unsafe_ui_control)
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// 将浮点下载进度比值安全转换为 `0..=100` 百分比；非有限值（`NaN`/`Inf`/`-Inf`）返回 `None`。
#[inline]
fn sanitize_progress_ratio(ratio: Option<f32>) -> Option<u8> {
    let value = ratio?;
    if !value.is_finite() {
        return None;
    }
    let clamped = value.clamp(0.0, 1.0);
    Some(((clamped * 100.0).round() as u8).min(100))
}

/// 将百分比值安全钳制在 `0..=100` 范围内。
#[inline]
fn clamp_progress_percent(percent: Option<u8>) -> Option<u8> {
    percent.map(|p| p.min(100))
}

/// 使用指定的 [`ResolvedDateTimeFormat`] 按本地时区格式化更新时间戳（RFC3339 / ISO-8601）；
/// 若输入为空或非标准格式则优雅回退至清洗后的原串（绝不 panic）。
#[must_use]
pub fn format_updater_timestamp_with(resolved: &ResolvedDateTimeFormat, raw: &str) -> String {
    format_rfc3339_local_with(resolved, raw, SecondsOverride::FollowPreference)
        .unwrap_or_else(|| sanitize_single_line_text(raw, 128))
}

/// 按全局当前生效格式与本地时区格式化更新时间戳（RFC3339 / ISO-8601）；
/// 解析失败时优雅回退至原串（绝不 panic）。
#[must_use]
pub fn format_updater_timestamp(raw: &str) -> String {
    let resolved = global_date_time_format();
    format_updater_timestamp_with(&resolved, raw)
}

/// 应用级更新运行时配置（下游宿主仅需填写此配置即可零样板接入完整更新闭环）。
#[derive(Clone)]
pub struct AppUpdaterConfig {
    /// 公开 GitHub 发布仓库（格式 `"owner/repo"`）。
    pub repo: String,
    /// 应用标识名称（用于 HTTP User-Agent 与网络档案命名空间）。
    pub app_name: String,
    /// 当前已安装语义化版本号（例如 `"0.1.0"`）。
    pub current_version: String,
    /// 初始订阅发布通道。
    pub channel: UpdateChannel,
    /// 同目录外部更新器可执行文件名（如 `"app-updater"` 或 `"app-updater.exe"`）。
    pub external_updater_name: String,
    /// 可选 Ed25519 清单签名校验器。
    pub signature_verifier: Option<Arc<dyn ManifestSignatureVerifier + Send + Sync>>,
    /// 编译期发布公钥缺失或非法时记录的 Fail-Closed 错误（`not(debug_assertions)` 下运行时拒绝启动）。
    signature_key_error: Option<String>,
    /// 可选目标平台标识覆盖（缺省按当前编译目标自动推导，如 `windows-x64` / `linux-x64`）。
    pub target_platform: Option<String>,
    /// 可选应用安装根目录覆盖（缺省取当前可执行文件父目录）。
    pub app_dir: Option<PathBuf>,
    /// 可选更新工作目录覆盖（缺省取 `app_dir/updates`）。
    pub updates_dir: Option<PathBuf>,
    /// 可选重拉主程序路径覆盖（缺省取 `std::env::current_exe()`）。
    pub relaunch_exe: Option<PathBuf>,
    /// 可选发布资产基址覆盖（未设置时通过 GitHub Releases 资产就绪发现动态解析目标 Tag 资产基址）。
    pub asset_base_url_override: Option<String>,
    /// 可选显式清单 URL 覆盖（便于自定义发布端点或离线测试）。
    pub manifest_url_override: Option<String>,
    /// 宿主配置的自定义静态通道索引 URL 列表（`update-channels.json`，走镜像池 + 直连）。
    pub channel_index_urls: Vec<String>,
    /// 可选签名远程镜像目录 URL（`mirrors.json`，必须配合 `signature_verifier` 验签后方可生效）。
    pub remote_mirrors_url: Option<String>,
    /// 可选共享网络档案命名空间覆盖。
    pub network_namespace: Option<String>,
    /// 可选本应用独立网络档案路径覆盖。
    pub app_network_profile_path: Option<PathBuf>,
    /// 可选安装权限形态覆盖（便于确定性测试三类权限边界）。
    pub install_capability_override: Option<InstallCapability>,
    /// 可选只读受管目录提示文案。
    pub managed_readonly_hint: Option<String>,
    /// 是否默认开启启动自动检查更新。
    pub auto_check: bool,
    /// 后台自动检查失败后的会话级有界退避延迟序列（默认 `[30s, 120s, 600s]`，单测可注入毫秒级延迟）。
    pub auto_check_retry_delays: Vec<Duration>,
    /// 后台自动检查成功后的低频周期重查间隔（默认 `Some(6h)`；`None` 表示关闭周期重查）。
    pub periodic_check_interval: Option<Duration>,
    /// 是否默认开启发现新版本后后台静默自动下载（默认 `false`）。
    pub auto_download: bool,
    /// 后台自动下载可恢复错误的会话级退避延迟序列（默认 `[30s, 120s]`，单测可注入毫秒级延迟）。
    pub auto_download_retry_delays: Vec<Duration>,
    /// 是否默认开启应用正常退出时自动交接已暂存更新。
    pub apply_on_exit: bool,
    /// 多文件增量更新最大并发下载线程数（默认 [`DEFAULT_MAX_CONCURRENT_FILES`]）。
    pub max_concurrent_downloads: usize,
    /// 单文件多线程 HTTP `Range` 分片最大并发连接数（默认 [`DEFAULT_DOWNLOAD_CONNECTIONS`]）。
    pub max_connections_per_file: usize,
    /// 后台线程状态变化时触发的唤醒回调（宿主可传入 `WakeHandle::wake()`）。
    pub on_wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for AppUpdaterConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppUpdaterConfig")
            .field("repo", &self.repo)
            .field("app_name", &self.app_name)
            .field("current_version", &self.current_version)
            .field("channel", &self.channel)
            .field("external_updater_name", &self.external_updater_name)
            .field("has_signature_verifier", &self.signature_verifier.is_some())
            .field(
                "has_signature_key_error",
                &self.signature_key_error.is_some(),
            )
            .field("channel_index_urls", &self.channel_index_urls)
            .field("target_platform", &self.target_platform)
            .field("app_dir", &self.app_dir)
            .field("updates_dir", &self.updates_dir)
            .field("auto_check", &self.auto_check)
            .field("auto_check_retry_delays", &self.auto_check_retry_delays)
            .field("periodic_check_interval", &self.periodic_check_interval)
            .field("auto_download", &self.auto_download)
            .field(
                "auto_download_retry_delays",
                &self.auto_download_retry_delays,
            )
            .field("apply_on_exit", &self.apply_on_exit)
            .finish_non_exhaustive()
    }
}

impl AppUpdaterConfig {
    /// 使用最核心的四个宿主参数构造默认应用更新配置。
    #[must_use]
    pub fn new(
        repo: impl Into<String>,
        app_name: impl Into<String>,
        current_version: impl Into<String>,
        external_updater_name: impl Into<String>,
    ) -> Self {
        let (signature_verifier, signature_key_error) =
            match Ed25519ManifestVerifier::from_configured_release_key() {
                Ok(Some(verifier)) => (
                    Some(Arc::new(verifier) as Arc<dyn ManifestSignatureVerifier + Send + Sync>),
                    None,
                ),
                Ok(None) => (None, None),
                Err(err) => (None, Some(err.to_string())),
            };
        Self {
            repo: repo.into(),
            app_name: app_name.into(),
            current_version: current_version.into(),
            channel: UpdateChannel::Stable,
            external_updater_name: external_updater_name.into(),
            signature_verifier,
            signature_key_error,
            target_platform: None,
            app_dir: None,
            updates_dir: None,
            relaunch_exe: None,
            asset_base_url_override: None,
            manifest_url_override: None,
            channel_index_urls: Vec::new(),
            remote_mirrors_url: None,
            network_namespace: None,
            app_network_profile_path: None,
            install_capability_override: None,
            managed_readonly_hint: None,
            auto_check: true,
            auto_check_retry_delays: DEFAULT_AUTO_CHECK_RETRY_DELAYS.to_vec(),
            periodic_check_interval: Some(DEFAULT_PERIODIC_CHECK_INTERVAL),
            auto_download: false,
            auto_download_retry_delays: DEFAULT_AUTO_DOWNLOAD_RETRY_DELAYS.to_vec(),
            apply_on_exit: true,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_FILES,
            max_connections_per_file: DEFAULT_DOWNLOAD_CONNECTIONS,
            on_wake: None,
        }
    }

    /// 设置初始发布通道。
    #[must_use]
    pub fn with_channel(mut self, channel: UpdateChannel) -> Self {
        self.channel = channel;
        self
    }

    /// 配置宿主自定义静态通道索引 URL 列表（`update-channels.json`）。
    #[must_use]
    pub fn with_channel_index_urls(mut self, urls: Vec<String>) -> Self {
        self.channel_index_urls = urls
            .into_iter()
            .map(|url| url.trim().to_string())
            .filter(|url| !url.is_empty())
            .collect();
        self
    }

    /// 配置签名远程镜像目录 URL（`mirrors.json`），用于动态刷新内置镜像池。
    #[must_use]
    pub fn with_remote_mirrors_url(mut self, url: impl Into<String>) -> Self {
        let trimmed = url.into().trim().to_string();
        self.remote_mirrors_url = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        self
    }

    /// 注入可选 Ed25519 清单签名校验器。
    #[must_use]
    pub fn with_signature_verifier(
        mut self,
        verifier: Arc<dyn ManifestSignatureVerifier + Send + Sync>,
    ) -> Self {
        self.signature_verifier = Some(verifier);
        self.signature_key_error = None;
        self
    }

    /// Configures the built-in Ed25519 manifest signature verifier from an optional
    /// 64-character hex public key.
    ///
    /// Invalid keys, empty strings, or the RFC 8032 all-zero seed public key clear
    /// the verifier (`None`) rather than trusting an invalid key.
    #[must_use]
    pub fn with_ed25519_public_key_hex(mut self, raw_hex: Option<&str>) -> Self {
        self.signature_verifier = Ed25519ManifestVerifier::from_public_key_hex(raw_hex)
            .map(|verifier| Arc::new(verifier) as Arc<dyn ManifestSignatureVerifier + Send + Sync>);
        self.signature_key_error = None;
        self
    }

    /// Explicitly disables manifest signature verification (primarily for tests or unsigned builds).
    #[must_use]
    pub fn without_signature_verifier(mut self) -> Self {
        self.signature_verifier = None;
        self.signature_key_error = None;
        self
    }

    /// 显式指定安装目录、更新工作目录与重拉主程序路径。
    #[must_use]
    pub fn with_paths(
        mut self,
        app_dir: PathBuf,
        updates_dir: PathBuf,
        relaunch_exe: PathBuf,
    ) -> Self {
        self.app_dir = Some(app_dir);
        self.updates_dir = Some(updates_dir);
        self.relaunch_exe = Some(relaunch_exe);
        self
    }

    /// 注入后台状态更新唤醒回调。
    #[must_use]
    pub fn with_wake(mut self, on_wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.on_wake = Some(on_wake);
        self
    }

    /// 覆盖自动探测到的安装目录权限形态（常用于跨平台集成测试）。
    #[must_use]
    pub const fn with_install_capability(mut self, capability: InstallCapability) -> Self {
        self.install_capability_override = Some(capability);
        self
    }

    /// 设置初始启动自动检查、后台自动下载与退出自动交接开关。
    #[must_use]
    pub const fn with_lifecycle_flags(
        mut self,
        auto_check: bool,
        auto_download: bool,
        apply_on_exit: bool,
    ) -> Self {
        self.auto_check = auto_check;
        self.auto_download = auto_download;
        self.apply_on_exit = apply_on_exit;
        self
    }

    /// 设置初始后台自动下载开关（默认 `false`）。
    #[must_use]
    pub const fn with_auto_download(mut self, auto_download: bool) -> Self {
        self.auto_download = auto_download;
        self
    }

    /// 注入后台自动下载可恢复错误的退避延迟序列（供单测注入毫秒级延迟以确定性运行）。
    #[must_use]
    pub fn with_auto_download_retry_delays(mut self, delays: Vec<Duration>) -> Self {
        self.auto_download_retry_delays = delays;
        self
    }

    /// 注入后台自动检查失败后的有界退避延迟序列（供单测注入毫秒级延迟以确定性运行）。
    #[must_use]
    pub fn with_auto_check_retry_delays(mut self, delays: Vec<Duration>) -> Self {
        self.auto_check_retry_delays = delays;
        self
    }

    /// 设置后台自动检查成功后的低频周期重查间隔（`None` 表示关闭周期重查）。
    #[must_use]
    pub const fn with_periodic_check_interval(mut self, interval: Option<Duration>) -> Self {
        self.periodic_check_interval = interval;
        self
    }

    /// 设置多线程并发下载参数（多文件并发线程数与单文件分片连接数，自动安全钳制）。
    #[must_use]
    pub fn with_download_concurrency(
        mut self,
        max_concurrent_downloads: usize,
        max_connections_per_file: usize,
    ) -> Self {
        self.max_concurrent_downloads = max_concurrent_downloads.clamp(1, MAX_CONCURRENT_FILES);
        self.max_connections_per_file = max_connections_per_file.clamp(1, MAX_DOWNLOAD_CONNECTIONS);
        self
    }

    /// 推导当前生效的目标平台标识（如 `windows-x64`、`linux-x64`、`macos-arm64`）。
    #[must_use]
    pub fn resolved_target_platform(&self) -> String {
        if let Some(ref explicit) = self.target_platform {
            return explicit.clone();
        }
        let os = match std::env::consts::OS {
            "windows" => "windows",
            "macos" => "macos",
            _ => "linux",
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            _ => "x64",
        };
        format!("{os}-{arch}")
    }

    /// 推导发布资产基址 URL（显式覆盖时返回自定义基址，否则返回仓库 Releases 根地址，
    /// 实际发布 Tag 资产基址由 `unbound-updater` 的资产就绪发现动态解析）。
    #[must_use]
    pub fn resolved_asset_base_url(&self) -> String {
        if let Some(ref explicit) = self.asset_base_url_override {
            return explicit.clone();
        }
        format!(
            "https://github.com/{}/releases",
            self.repo.trim_matches('/')
        )
    }

    /// 推导用于 GitHub Releases 资产就绪发现的 `owner/repo` 标识。
    ///
    /// 若已显式配置 `asset_base_url_override` 或 `manifest_url_override`，返回 `None` 以尊重自定义源。
    #[must_use]
    pub fn resolved_github_repo(&self) -> Option<String> {
        if self.asset_base_url_override.is_some() || self.manifest_url_override.is_some() {
            return None;
        }
        let trimmed = self.repo.trim().trim_matches('/');
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    /// 推导符合 RFC 9110 可见 ASCII 规范的 HTTP User-Agent。
    #[must_use]
    pub fn user_agent(&self) -> String {
        unbound_updater::sanitize_http_user_agent(&format!(
            "{}/{}",
            self.app_name, self.current_version
        ))
    }

    /// 推导应用安装根目录。
    #[must_use]
    pub fn resolved_app_dir(&self) -> PathBuf {
        if let Some(ref dir) = self.app_dir {
            return dir.clone();
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// 推导更新工作目录（`updates/`）。
    #[must_use]
    pub fn resolved_updates_dir(&self) -> PathBuf {
        if let Some(ref dir) = self.updates_dir {
            return dir.clone();
        }
        self.resolved_app_dir().join("updates")
    }

    /// 推导重启拉起的主程序路径。
    #[must_use]
    pub fn resolved_relaunch_exe(&self) -> PathBuf {
        if let Some(ref exe) = self.relaunch_exe {
            return exe.clone();
        }
        std::env::current_exe().unwrap_or_else(|_| self.resolved_app_dir().join(&self.app_name))
    }

    /// 推导同目录外部更新器可执行文件路径。
    #[must_use]
    pub fn resolved_updater_binary(&self) -> PathBuf {
        let candidate = PathBuf::from(&self.external_updater_name);
        if candidate.is_absolute() {
            candidate
        } else {
            self.resolved_app_dir().join(candidate)
        }
    }
}

/// 面向全局 `UpdateBanner` 纯视图组件的无 I/O 状态快照投影。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateBannerSnapshot {
    /// 当前无需展示横幅（空闲、检查中、已是最新或已取消）。
    Hidden,
    /// 发现可用更新（或只读受管目录引导手动下载）。
    Available {
        /// 目标版本号。
        target_version: String,
        /// 预计下载字节数。
        download_bytes: u64,
        /// 等效整包字节数。
        full_package_bytes: u64,
        /// 是否走增量差分更新。
        is_incremental: bool,
        /// 是否处于只读受管目录（需要引导手动下载）。
        managed_readonly: bool,
    },
    /// 正在下载、暂停、校验或暂存更新。
    Downloading {
        /// 目标版本号。
        target_version: String,
        /// 真实下载进度百分比（`0..=100`，未知总长时为 `None`）。
        progress_percent: Option<u8>,
        /// 当前是否处于暂停态。
        paused: bool,
        /// 当前阶段细分文案。
        stage_detail: String,
    },
    /// 已暂存校验完成，等待重启交接。
    ReadyToRestart {
        /// 目标版本号。
        target_version: String,
        /// 是否需要管理员 UAC 提权。
        requires_elevation: bool,
    },
    /// 更新失败（保留网络故障与可续传标志）。
    Failed {
        /// 错误摘要。
        summary: String,
        /// 是否属于网络故障。
        is_network_related: bool,
        /// 是否可从断点继续下载。
        can_resume: bool,
    },
}

/// 面向导航栏/状态栏 `UpdateStatusBadge` 纯视图组件的无 I/O 徽标快照投影。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatusBadgeSnapshot {
    /// 无徽标提示。
    None,
    /// 有可用更新的红点提示。
    AvailableDot {
        /// 目标版本号。
        target_version: String,
    },
    /// 正在下载或暂停的进度徽标。
    Progress {
        /// 真实下载进度百分比（`0..=100`，未知总长时为 `None`）。
        progress_percent: Option<u8>,
        /// 当前是否已暂停。
        paused: bool,
    },
    /// 已就绪待重启的高亮徽标。
    ReadyToRestart {
        /// 是否需要 UAC 提权。
        requires_elevation: bool,
    },
    /// 更新失败警示徽标。
    Error,
}

/// 将 [`UpdateSettingsState`] 纯函数投影为 [`UpdateBannerSnapshot`]。
///
/// 静默启动失败抑制由 [`AppUpdaterRuntime::banner_snapshot`] 与 [`UpdateSettingsBridge`] 快照方法施加，
/// 直接调用本纯函数不应用静默抑制。
#[must_use]
pub fn project_banner_snapshot(updates: &UpdateSettingsState) -> UpdateBannerSnapshot {
    project_banner_snapshot_with_context(updates, false, false, None)
}

fn project_banner_snapshot_with_context(
    updates: &UpdateSettingsState,
    suppress_failure_alert: bool,
    is_background_download: bool,
    staged_ready: Option<&StagedReadyRecord>,
) -> UpdateBannerSnapshot {
    // ADR-0121 静默后台下载分层：后台下载/校验/暂存期抑制全宽横幅；
    // 若已有影子保底 staged_ready(v1.1)，维持就绪态横幅避免界面闪烁。
    if is_background_download
        && matches!(
            updates.phase,
            UpdatePhaseState::Checking
                | UpdatePhaseState::Available { .. }
                | UpdatePhaseState::Downloading { .. }
                | UpdatePhaseState::Verifying { .. }
                | UpdatePhaseState::Staging { .. }
        )
    {
        if let Some(staged) = staged_ready {
            return UpdateBannerSnapshot::ReadyToRestart {
                target_version: sanitize_single_line_text(&staged.target_version, 128),
                requires_elevation: staged.requires_elevation,
            };
        }
        return UpdateBannerSnapshot::Hidden;
    }

    match &updates.phase {
        UpdatePhaseState::Checking => {
            if let Some(staged) = staged_ready {
                UpdateBannerSnapshot::ReadyToRestart {
                    target_version: sanitize_single_line_text(&staged.target_version, 128),
                    requires_elevation: staged.requires_elevation,
                }
            } else {
                UpdateBannerSnapshot::Hidden
            }
        }
        UpdatePhaseState::Idle | UpdatePhaseState::UpToDate | UpdatePhaseState::Cancelled => {
            UpdateBannerSnapshot::Hidden
        }
        UpdatePhaseState::Available {
            target_version,
            delta,
            ..
        } => UpdateBannerSnapshot::Available {
            target_version: sanitize_single_line_text(target_version, 128),
            download_bytes: delta.download_bytes,
            full_package_bytes: delta.full_package_bytes,
            is_incremental: delta.is_incremental,
            managed_readonly: updates.install_capability
                == UpdateInstallCapability::ManagedReadOnly,
        },
        UpdatePhaseState::ExternallyManaged { .. } => {
            if updates.download_links.has_any() {
                UpdateBannerSnapshot::Available {
                    target_version: sanitize_single_line_text(&updates.current_version, 128),
                    download_bytes: updates.active_delta.map_or(0, |delta| delta.download_bytes),
                    full_package_bytes: updates
                        .active_delta
                        .map_or(0, |delta| delta.full_package_bytes),
                    is_incremental: false,
                    managed_readonly: true,
                }
            } else {
                UpdateBannerSnapshot::Hidden
            }
        }
        UpdatePhaseState::Downloading {
            target_version,
            progress_percent,
            stage_detail,
            ..
        } => UpdateBannerSnapshot::Downloading {
            target_version: sanitize_single_line_text(target_version, 128),
            progress_percent: clamp_progress_percent(*progress_percent),
            paused: false,
            stage_detail: sanitize_single_line_text(stage_detail, MAX_UI_TEXT_CHARS),
        },
        UpdatePhaseState::Paused {
            target_version,
            progress_percent,
            ..
        } => UpdateBannerSnapshot::Downloading {
            target_version: sanitize_single_line_text(target_version, 128),
            progress_percent: clamp_progress_percent(*progress_percent),
            paused: true,
            stage_detail: String::from("paused"),
        },
        UpdatePhaseState::Verifying { target_version } => UpdateBannerSnapshot::Downloading {
            target_version: sanitize_single_line_text(target_version, 128),
            progress_percent: Some(100),
            paused: false,
            stage_detail: String::from("verifying"),
        },
        UpdatePhaseState::Staging { target_version } => UpdateBannerSnapshot::Downloading {
            target_version: sanitize_single_line_text(target_version, 128),
            progress_percent: Some(100),
            paused: false,
            stage_detail: String::from("staging"),
        },
        UpdatePhaseState::ReadyToRestart {
            target_version,
            requires_elevation,
        } => UpdateBannerSnapshot::ReadyToRestart {
            target_version: sanitize_single_line_text(target_version, 128),
            requires_elevation: *requires_elevation,
        },
        UpdatePhaseState::Failed {
            summary,
            is_network_related,
            can_resume,
            ..
        } => {
            if suppress_failure_alert {
                UpdateBannerSnapshot::Hidden
            } else {
                UpdateBannerSnapshot::Failed {
                    summary: sanitize_single_line_text(summary, MAX_UI_TEXT_CHARS),
                    is_network_related: *is_network_related,
                    can_resume: *can_resume,
                }
            }
        }
    }
}

/// 将 [`UpdateSettingsState`] 纯函数投影为 [`UpdateStatusBadgeSnapshot`]。
///
/// 静默启动失败抑制由 [`AppUpdaterRuntime::badge_snapshot`] 与 [`UpdateSettingsBridge`] 快照方法施加，
/// 直接调用本纯函数不应用静默抑制。
#[must_use]
pub fn project_badge_snapshot(updates: &UpdateSettingsState) -> UpdateStatusBadgeSnapshot {
    project_badge_snapshot_with_context(updates, false, None)
}

fn project_badge_snapshot_with_context(
    updates: &UpdateSettingsState,
    suppress_failure_alert: bool,
    silent_failure_fallback_version: Option<&str>,
) -> UpdateStatusBadgeSnapshot {
    match &updates.phase {
        UpdatePhaseState::Idle
        | UpdatePhaseState::Checking
        | UpdatePhaseState::UpToDate
        | UpdatePhaseState::Cancelled => UpdateStatusBadgeSnapshot::None,
        UpdatePhaseState::Available { target_version, .. } => {
            UpdateStatusBadgeSnapshot::AvailableDot {
                target_version: sanitize_single_line_text(target_version, 128),
            }
        }
        UpdatePhaseState::ExternallyManaged { .. } => {
            if updates.download_links.has_any() {
                UpdateStatusBadgeSnapshot::AvailableDot {
                    target_version: sanitize_single_line_text(&updates.current_version, 128),
                }
            } else {
                UpdateStatusBadgeSnapshot::None
            }
        }
        UpdatePhaseState::Downloading {
            progress_percent, ..
        } => UpdateStatusBadgeSnapshot::Progress {
            progress_percent: clamp_progress_percent(*progress_percent),
            paused: false,
        },
        UpdatePhaseState::Paused {
            progress_percent, ..
        } => UpdateStatusBadgeSnapshot::Progress {
            progress_percent: clamp_progress_percent(*progress_percent),
            paused: true,
        },
        UpdatePhaseState::Verifying { .. } | UpdatePhaseState::Staging { .. } => {
            UpdateStatusBadgeSnapshot::Progress {
                progress_percent: Some(100),
                paused: false,
            }
        }
        UpdatePhaseState::ReadyToRestart {
            requires_elevation, ..
        } => UpdateStatusBadgeSnapshot::ReadyToRestart {
            requires_elevation: *requires_elevation,
        },
        UpdatePhaseState::Failed { .. } => {
            if suppress_failure_alert {
                if let Some(version) = silent_failure_fallback_version {
                    UpdateStatusBadgeSnapshot::AvailableDot {
                        target_version: sanitize_single_line_text(version, 128),
                    }
                } else {
                    UpdateStatusBadgeSnapshot::None
                }
            } else {
                UpdateStatusBadgeSnapshot::Error
            }
        }
    }
}

/// 映射安装目录权限形态到 `unbound-settings` 视图枚举。
#[must_use]
pub const fn map_install_capability(capability: InstallCapability) -> UpdateInstallCapability {
    match capability {
        InstallCapability::WritableUserOrPortable => {
            UpdateInstallCapability::WritableUserOrPortable
        }
        InstallCapability::RequiresElevationUac => UpdateInstallCapability::RequiresElevationUac,
        InstallCapability::ManagedReadOnly => UpdateInstallCapability::ManagedReadOnly,
    }
}

/// 映射手动下载链接集合到 `unbound-settings` 视图结构（仅放行合法 `http://` / `https://` 链接）。
#[must_use]
pub fn map_download_links(links: &UpdateDownloadLinks) -> SettingsDownloadLinks {
    SettingsDownloadLinks {
        mirror_url: links
            .mirror_url
            .as_deref()
            .and_then(sanitize_external_http_url),
        direct_url: links
            .direct_url
            .as_deref()
            .and_then(sanitize_external_http_url),
        release_page_url: links
            .release_page_url
            .as_deref()
            .and_then(sanitize_external_http_url),
    }
}

/// 映射增量下载指标到 `unbound-settings` 视图结构。
#[must_use]
pub const fn map_delta_metrics(delta: &UpdateDeltaMetrics) -> UpdateDeltaSummary {
    UpdateDeltaSummary {
        download_bytes: delta.download_bytes,
        full_package_bytes: delta.full_package_bytes,
        skipped_components: delta.skipped_components,
        is_incremental: delta.is_incremental,
    }
}

/// 将共享网络档案转换为 `unbound-settings` 的 [`NetworkSettingsState`] 视图态。
#[must_use]
pub fn profile_to_network_settings(
    profile: &SharedNetworkProfile,
    mode: NetworkProfileMode,
) -> NetworkSettingsState {
    let profile_mode = match mode {
        NetworkProfileMode::InheritShared => SettingsNetworkProfileMode::Shared,
        NetworkProfileMode::AppOverride => SettingsNetworkProfileMode::Independent,
    };
    let proxy_mode = match profile.proxy.mode {
        ProxyMode::Auto => SettingsProxyMode::System,
        ProxyMode::Manual => SettingsProxyMode::Manual,
        ProxyMode::Direct => SettingsProxyMode::Direct,
    };
    let ep = &profile.proxy.manual;
    let protocol = match ep.protocol {
        ProxyProtocol::Http => SettingsProxyProtocol::Http,
        ProxyProtocol::Https => SettingsProxyProtocol::Https,
        ProxyProtocol::Socks5 => SettingsProxyProtocol::Socks5,
    };
    let (username, password_set) = match &ep.auth {
        Some(auth) => (
            auth.username.clone(),
            auth.password.as_deref().is_some_and(|p| !p.is_empty()),
        ),
        None => (String::new(), false),
    };
    let host = ep.host.clone();
    let port = ep.port;

    let mirror_rules = profile
        .mirror_rules
        .iter()
        .map(rule_to_mirror_view)
        .collect();

    let mirror_routing_mode = match profile.mirror_routing_mode {
        MirrorRoutingMode::Auto => SettingsMirrorRoutingMode::Auto,
        MirrorRoutingMode::DirectOnly => SettingsMirrorRoutingMode::DirectOnly,
        MirrorRoutingMode::MirrorFirst => SettingsMirrorRoutingMode::MirrorFirst,
    };

    let download = profile.download.normalize();
    let download_concurrency_mode = match download.mode {
        DownloadConcurrencyMode::Manual => SettingsDownloadConcurrencyMode::Manual,
        DownloadConcurrencyMode::Adaptive => SettingsDownloadConcurrencyMode::Adaptive,
    };

    NetworkSettingsState {
        profile_mode,
        proxy: ProxySettingsView {
            mode: proxy_mode,
            protocol,
            host,
            port,
            username,
            password_set,
            password_draft: String::new(),
            bypass_list: profile.proxy.no_proxy.clone(),
            timeout_secs: u16::try_from(profile.proxy.timeout_secs).unwrap_or(u16::MAX),
            detected_system_proxy: None,
        },
        mirror_routing_mode,
        download_concurrency_mode,
        download_manual_threads: download.manual_threads,
        download_adaptive_max_threads: download.adaptive_max_threads,
        mirror_rules,
        is_dirty: false,
        connectivity_status: None,
        connectivity_detail: None,
        connectivity_level: None,
        probing_all: false,
    }
}

/// 将 `unbound-settings` 的网络表单草稿写回 [`SharedNetworkProfile`]（保留未改动的已存代理密码）。
#[must_use]
pub fn network_settings_to_profile(
    view: &NetworkSettingsState,
    existing: &SharedNetworkProfile,
) -> SharedNetworkProfile {
    let mut profile = existing.clone();
    profile.mirror_routing_mode = match view.mirror_routing_mode {
        SettingsMirrorRoutingMode::Auto => MirrorRoutingMode::Auto,
        SettingsMirrorRoutingMode::DirectOnly => MirrorRoutingMode::DirectOnly,
        SettingsMirrorRoutingMode::MirrorFirst => MirrorRoutingMode::MirrorFirst,
    };
    profile.download = NetworkDownloadConfig {
        mode: match view.download_concurrency_mode {
            SettingsDownloadConcurrencyMode::Manual => DownloadConcurrencyMode::Manual,
            SettingsDownloadConcurrencyMode::Adaptive => DownloadConcurrencyMode::Adaptive,
        },
        manual_threads: view.download_manual_threads,
        adaptive_max_threads: view.download_adaptive_max_threads,
    }
    .normalize();
    profile.proxy.mode = match view.proxy.mode {
        SettingsProxyMode::System => ProxyMode::Auto,
        SettingsProxyMode::Manual => ProxyMode::Manual,
        SettingsProxyMode::Direct => ProxyMode::Direct,
    };
    profile.proxy.timeout_secs = u64::from(view.proxy.clamped_timeout_secs());
    profile.proxy.no_proxy = view.proxy.bypass_list.clone();

    if view.proxy.host.trim().is_empty() {
        profile.proxy.manual = ManualProxyEndpoint::default();
    } else {
        let protocol = match view.proxy.protocol {
            SettingsProxyProtocol::Http => ProxyProtocol::Http,
            SettingsProxyProtocol::Https => ProxyProtocol::Https,
            SettingsProxyProtocol::Socks5 => ProxyProtocol::Socks5,
        };
        let existing_password = existing
            .proxy
            .manual
            .auth
            .as_ref()
            .and_then(|a| a.password.clone())
            .unwrap_or_default();
        let password = if !view.proxy.password_draft.is_empty() {
            view.proxy.password_draft.clone()
        } else if view.proxy.password_set {
            existing_password
        } else {
            String::new()
        };
        let auth = if view.proxy.username.trim().is_empty() && password.is_empty() {
            None
        } else {
            Some(ProxyAuth::new(view.proxy.username.trim(), password))
        };
        profile.proxy.manual = ManualProxyEndpoint {
            protocol,
            host: view.proxy.host.trim().to_string(),
            port: view.proxy.port,
            auth,
        };
    }

    profile.mirror_rules = view.mirror_rules.iter().map(mirror_view_to_rule).collect();

    profile
}

/// 应用更新运行时后端策略接缝（隔离真实 HTTP、镜像测速、系统代理探测与外部进程拉起）。
pub trait UpdaterBackend: Send + Sync {
    /// 基于当前生效的网络档案构造制品下载器。
    fn build_fetcher(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>>;

    /// 对单条镜像规则执行主动探针测速。
    fn probe_mirror(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
    ) -> MirrorProbeResult;

    /// 对单条镜像规则执行带指定原始探针 URL 的主动测速。
    ///
    /// 默认实现委托至 [`Self::probe_mirror`]，确保仅实现旧接口的下游替身零破坏兼容。
    fn probe_mirror_with_origin(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
        _probe_origin_url: Option<&str>,
    ) -> MirrorProbeResult {
        self.probe_mirror(profile, user_agent, rule)
    }

    /// 使用当前网络档案执行连通性自检，返回面向用户的脱敏摘要。
    fn test_connectivity(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        probe_url: &str,
    ) -> Result<String, String>;

    /// 使用分层连通性自检 API 探测目标 URL，并在 HTTP 404 时回退默认探针区分
    /// 「网络与镜像可达但清单 404」与「网络/TLS 不可达」。
    fn check_connectivity(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        probe_url: &str,
    ) -> ConnectivityCheckResult {
        match self.test_connectivity(profile, user_agent, probe_url) {
            Ok(summary) => ConnectivityCheckResult {
                status: ConnectivityCheckStatus::Reachable,
                latency_ms: None,
                primary_url: probe_url.to_string(),
                primary_status_code: None,
                primary_error: None,
                fallback_url: None,
                fallback_status_code: None,
                fallback_error: None,
                active_mirror_name: None,
                final_url: Some(summary),
                api_probe: None,
                mirror_probe: None,
                custom_discovery_probe: None,
            },
            Err(err) => ConnectivityCheckResult {
                status: ConnectivityCheckStatus::NetworkUnreachable,
                latency_ms: None,
                primary_url: probe_url.to_string(),
                primary_status_code: None,
                primary_error: Some(err),
                fallback_url: None,
                fallback_status_code: None,
                fallback_error: None,
                active_mirror_name: None,
                final_url: None,
                api_probe: None,
                mirror_probe: None,
                custom_discovery_probe: None,
            },
        }
    }

    /// 探测当前操作系统代理配置。
    fn detect_system_proxy(&self) -> DetectedSystemProxy;

    /// 从用户指定 URL 拉取镜像规则文本（TOML / JSON）。
    fn fetch_rules_document(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        url: &str,
    ) -> UpdaterResult<String>;

    /// 从签名远程镜像目录 URL 拉取并应用镜像目录，返回合并后的网络档案与实际应用条数。
    ///
    /// 默认委托 [`MirrorHttpClient::fetch_signed_mirror_catalog`]，测试后端可覆写以离线验证静默刷新流程。
    fn fetch_and_apply_signed_mirrors(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        url: &str,
        verifier: &dyn ManifestSignatureVerifier,
    ) -> UpdaterResult<(SharedNetworkProfile, usize)> {
        let client = MirrorHttpClient::new(profile.clone(), user_agent)?;
        let catalog = client.fetch_signed_mirror_catalog(url, verifier)?;
        let mut merged = profile.clone();
        let applied_count = merged.apply_signed_mirror_catalog(&catalog)?;
        Ok((merged, applied_count))
    }

    /// 返回外部更新器进程启动器。
    fn process_launcher(&self) -> Arc<dyn ProcessLauncher>;

    /// 将已暂存交接元数据原子写入 `updates/staged-meta.json`（默认委托 [`StagedMeta::write_from_handoff`]，
    /// 测试后端可覆写以确定性注入落盘失败并验证原子回滚）。
    fn write_staged_meta(
        &self,
        updates_dir: &Path,
        channel: &UpdateChannel,
        handoff: &PendingUpdateHandoff,
    ) -> UpdaterResult<StagedMeta> {
        StagedMeta::write_from_handoff(updates_dir, channel, handoff)
    }
}

/// 生产环境默认更新后端实现（委托 [`MirrorHttpClient`] 与 [`SystemProcessLauncher`]）。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultUpdaterBackend;

impl UpdaterBackend for DefaultUpdaterBackend {
    fn build_fetcher(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
    ) -> UpdaterResult<Arc<dyn ArtifactFetcher>> {
        let client = MirrorHttpClient::new(profile.clone(), user_agent)?
            .with_race_cache(shared_mirror_race_cache());
        Ok(Arc::new(MirrorArtifactFetcher::new(client)))
    }

    fn probe_mirror(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
    ) -> MirrorProbeResult {
        self.probe_mirror_with_origin(profile, user_agent, rule, None)
    }

    fn probe_mirror_with_origin(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        rule: &UrlMirrorRule,
        probe_origin_url: Option<&str>,
    ) -> MirrorProbeResult {
        match MirrorHttpClient::new(profile.clone(), user_agent) {
            Ok(client) => client.probe_mirror_rule(rule, probe_origin_url),
            Err(err) => MirrorProbeResult {
                rule_id: rule.id.clone(),
                probed_url: rule.target.clone(),
                reachable: false,
                latency_ms: None,
                status_code: None,
                method_used: "NONE",
                band: MirrorLatencyBand::SlowOrFailed,
                error: Some(err.to_string()),
            },
        }
    }

    fn test_connectivity(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        probe_url: &str,
    ) -> Result<String, String> {
        let result = self.check_connectivity(profile, user_agent, probe_url);
        let diagnostic = format_connectivity_diagnostic(&result);
        if result.is_network_reachable() {
            Ok(diagnostic.summary)
        } else {
            Err(diagnostic.summary)
        }
    }

    fn check_connectivity(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        probe_url: &str,
    ) -> ConnectivityCheckResult {
        match MirrorHttpClient::new(profile.clone(), user_agent) {
            Ok(client) => {
                client.check_connectivity(probe_url, &MirrorRequestOptions::public_read_only())
            }
            Err(err) => ConnectivityCheckResult {
                status: ConnectivityCheckStatus::NetworkUnreachable,
                latency_ms: None,
                primary_url: probe_url.to_string(),
                primary_status_code: None,
                primary_error: Some(format!("failed to build HTTP client: {err}")),
                fallback_url: None,
                fallback_status_code: None,
                fallback_error: None,
                active_mirror_name: None,
                final_url: None,
                api_probe: None,
                mirror_probe: None,
                custom_discovery_probe: None,
            },
        }
    }

    fn detect_system_proxy(&self) -> DetectedSystemProxy {
        detect_system_proxy()
    }

    fn fetch_rules_document(
        &self,
        profile: &SharedNetworkProfile,
        user_agent: &str,
        url: &str,
    ) -> UpdaterResult<String> {
        let client = MirrorHttpClient::new(profile.clone(), user_agent)?;
        let resp = client.get_bytes(url, &MirrorRequestOptions::public_read_only(), None)?;
        String::from_utf8(resp.bytes).map_err(|err| {
            UpdaterError::InvalidConfig(format!("imported mirror rules are not valid UTF-8: {err}"))
        })
    }

    fn process_launcher(&self) -> Arc<dyn ProcessLauncher> {
        Arc::new(SystemProcessLauncher)
    }
}

/// 分层连通性自检的面向用户摘要与可复制技术诊断详情。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectivityDiagnostic {
    /// 分层判定状态。
    pub status: ConnectivityCheckStatus,
    /// 面向用户的分类摘要（用于主提示正文）。
    pub summary: String,
    /// 可复制的完整技术诊断详情（保留状态码、探针 URL、镜像与底层错误）。
    pub technical_detail: String,
}

/// 面向设置页局部编辑单条镜像规则的补丁结构。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MirrorRulePatch {
    /// 可选更新规则名称。
    pub name: Option<String>,
    /// 可选更新启用状态。
    pub enabled: Option<bool>,
    /// 可选更新重写模式（支持 `PrefixWrap` / `HostReplace` / `PathTemplate`）。
    pub mode: Option<MirrorRuleMode>,
    /// 可选更新匹配源域名/前缀列表。
    pub match_patterns: Option<Vec<String>>,
    /// 可选更新目标地址或路径模板。
    pub target: Option<String>,
    /// 可选更新绕过代理开关。
    pub bypass_proxy: Option<bool>,
    /// 可选更新失败回退开关。
    pub fallback_to_origin: Option<bool>,
}

/// 删除单条镜像规则时的可撤销快照（供设置页撤销恢复使用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedMirrorRuleSnapshot {
    /// 被删除的完整镜像规则。
    pub rule: UrlMirrorRule,
    /// 删除前在列表中的原始索引位置。
    pub original_index: usize,
}

/// 独立维护的已校验暂存就绪真源（影子保底记录）。
///
/// 与当前瞬态 UI 阶段解耦：当已存在有效 `staged_ready(v1.1)` 且后台追新 `v1.2` 失败、被取消或
/// 关闭自动下载开关时，运行时据此无损回退展示 `ReadyToRestart(v1.1)`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedReadyRecord {
    /// 已校验就绪的目标版本号。
    pub target_version: String,
    /// 交接安装是否需要管理员提权（UAC）。
    pub requires_elevation: bool,
    /// 暂存包所属发布通道。
    pub channel: UpdateChannel,
}

struct RuntimeSharedState {
    updates: UpdateSettingsState,
    network: NetworkSettingsState,
    probe_overrides: BTreeMap<String, MirrorProbeStatus>,
    last_deleted_mirror: Option<DeletedMirrorRuleSnapshot>,
    last_check: Option<UpdateCheckSummary>,
    last_connectivity_diagnostic: Option<ConnectivityDiagnostic>,
    auto_check_started: bool,
    auto_check_succeeded: bool,
    auto_check_retry_attempt: usize,
    auto_check_retry_gen: u64,
    auto_check_retry_pending: bool,
    last_check_success_at: Option<Instant>,
    remote_mirrors_refreshed: bool,
    active_target_version: Option<String>,
    active_mirror_name: Option<String>,
    active_source_count: Option<usize>,
    suppress_failure_alert: bool,
    silent_failure_fallback_version: Option<String>,
    staged_ready: Option<StagedReadyRecord>,
    is_background_download: bool,
    dismissed_auto_download_version: Option<String>,
    retry_exhausted_version: Option<String>,
    backoff_generation: u64,
    active_download_gen: u64,
    waiting_for_retry_backoff: bool,
    bg_cancel_restore_available: bool,
    /// 当前安装目录的更新权限形态（延迟水合完成后由后台线程回填）。
    install_capability: InstallCapability,
    /// 是否已完成冷启动磁盘状态水合（同步构造路径为 `true`）。
    hydrated: bool,
    /// 是否已启动后台水合任务（确保幂等触发）。
    hydration_started: bool,
}

/// 统一应用级更新与网络设置运行时。
///
/// 封装全部后台线程调度、代理热重载、镜像测速、权限三分类边界、启动 `auto_check`、后台自动下载与退出 `on_exit` 交接。
pub struct AppUpdaterRuntime {
    config: AppUpdaterConfig,
    coordinator: Arc<UpdateCoordinator>,
    backend: Arc<dyn UpdaterBackend>,
    profile_store: Arc<Mutex<NetworkProfileStore>>,
    active_profile: Arc<Mutex<SharedNetworkProfile>>,
    shared: Arc<Mutex<RuntimeSharedState>>,
    retry_cvar: Arc<Condvar>,
    auto_check_retry_cvar: Arc<Condvar>,
    inflight_workers: Arc<AtomicUsize>,
}

impl std::fmt::Debug for AppUpdaterRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppUpdaterRuntime")
            .field("config", &self.config)
            .field("install_capability", &self.install_capability())
            .field(
                "inflight_workers",
                &self.inflight_workers.load(Ordering::Relaxed),
            )
            .finish_non_exhaustive()
    }
}

impl AppUpdaterRuntime {
    /// 使用生产默认后端初始化应用更新运行时。
    pub fn new(config: AppUpdaterConfig) -> UpdaterResult<Self> {
        Self::with_backend(config, Arc::new(DefaultUpdaterBackend))
    }

    /// 使用生产默认后端以延迟水合模式初始化运行时（构造期零磁盘 I/O）。
    pub fn new_deferred(config: AppUpdaterConfig) -> UpdaterResult<Self> {
        Self::with_backend_deferred(config, Arc::new(DefaultUpdaterBackend))
    }

    /// 使用自定义 [`UpdaterBackend`] 接缝初始化运行时（供确定性离线测试使用）。
    pub fn with_backend(
        config: AppUpdaterConfig,
        backend: Arc<dyn UpdaterBackend>,
    ) -> UpdaterResult<Self> {
        if let Some(ref err_msg) = config.signature_key_error {
            return Err(UpdaterError::CoreUpdate(UpdateError::Signature(
                err_msg.clone(),
            )));
        }
        let app_dir = config.resolved_app_dir();
        let updates_dir = config.resolved_updates_dir();
        let _ = cleanup_legacy_updater_artifacts(&updates_dir, Some(&app_dir), None);
        let install_capability = config
            .install_capability_override
            .unwrap_or_else(|| detect_install_capability(&app_dir));

        let shared_profile_path = unbound_updater::network::resolve_shared_profile_path(
            config.network_namespace.as_deref(),
        );
        let mut store = NetworkProfileStore::new(
            shared_profile_path,
            config.app_network_profile_path.clone(),
            NetworkProfileMode::InheritShared,
        );
        let initial_profile = match store.reload_if_changed() {
            Ok((profile, _)) => profile.clone(),
            Err(_) => SharedNetworkProfile::default(),
        };

        let mut updates = UpdateSettingsState {
            channel: config.channel.clone(),
            auto_check: config.auto_check,
            auto_download: config.auto_download,
            apply_on_exit: config.apply_on_exit,
            current_version: config.current_version.clone(),
            install_capability: map_install_capability(install_capability),
            allowed_release_repo: Some(config.repo.clone()),
            ..UpdateSettingsState::default()
        };
        let mut staged_ready: Option<StagedReadyRecord> = None;
        let mut active_target_version: Option<String> = None;

        if install_capability == InstallCapability::ManagedReadOnly {
            updates.phase = UpdatePhaseState::ExternallyManaged {
                manager_hint: config
                    .managed_readonly_hint
                    .clone()
                    .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
            };
        } else {
            // 冷启动同源 5 步快速完整性水合：
            // 仅在非阻塞获取 `.updater.lock` 成功时执行失效清理与孤儿目录回收；
            // 拿锁失败（另一实例正在写入窗口）时仅执行只读校验，绝不删除磁盘暂存文件。
            let (outcome, maybe_lock) = validate_staged_with_optional_lock(
                &updates_dir,
                &config.current_version,
                &config.channel,
                current_unix_secs(),
            );
            let keep_version = match outcome {
                StagedValidationOutcome::Valid(validated) => {
                    let requires_elevation = validated.handoff.requires_elevation
                        || install_capability.requires_elevation();
                    let target_version = validated.handoff.target_version;
                    staged_ready = Some(StagedReadyRecord {
                        target_version: target_version.clone(),
                        requires_elevation,
                        channel: config.channel.clone(),
                    });
                    active_target_version = Some(target_version.clone());
                    updates.staged_verification_level = UpdateVerificationLevel::Verified;
                    updates.phase = UpdatePhaseState::ReadyToRestart {
                        target_version: target_version.clone(),
                        requires_elevation,
                    };
                    Some(target_version)
                }
                StagedValidationOutcome::NonePending | StagedValidationOutcome::Invalid { .. } => {
                    updates.phase = UpdatePhaseState::Idle;
                    None
                }
            };
            if let Some(lock) = maybe_lock {
                let _ = cleanup_orphan_version_dirs(&lock, &updates_dir, keep_version.as_deref());
            }
        }

        let network =
            profile_to_network_settings(&initial_profile, NetworkProfileMode::InheritShared);

        let shared = Arc::new(Mutex::new(RuntimeSharedState {
            updates,
            network,
            probe_overrides: BTreeMap::new(),
            last_deleted_mirror: None,
            last_check: None,
            last_connectivity_diagnostic: None,
            auto_check_started: false,
            auto_check_succeeded: false,
            auto_check_retry_attempt: 0,
            auto_check_retry_gen: 0,
            auto_check_retry_pending: false,
            last_check_success_at: None,
            remote_mirrors_refreshed: false,
            active_target_version,
            active_mirror_name: None,
            active_source_count: None,
            suppress_failure_alert: false,
            silent_failure_fallback_version: None,
            staged_ready,
            is_background_download: false,
            dismissed_auto_download_version: None,
            retry_exhausted_version: None,
            backoff_generation: 0,
            active_download_gen: 0,
            waiting_for_retry_backoff: false,
            bg_cancel_restore_available: false,
            install_capability,
            hydrated: true,
            hydration_started: true,
        }));

        let shared_for_progress = Arc::clone(&shared);
        let wake_for_progress = config.on_wake.clone();
        let reporter = ThrottledProgressReporter::new(Arc::new(move |snap| {
            apply_progress_snapshot(&shared_for_progress, &snap);
            if let Some(ref wake) = wake_for_progress {
                wake();
            }
        }));
        let coordinator = Arc::new(UpdateCoordinator::new(reporter));

        Ok(Self {
            config,
            coordinator,
            backend,
            profile_store: Arc::new(Mutex::new(store)),
            active_profile: Arc::new(Mutex::new(initial_profile)),
            shared,
            retry_cvar: Arc::new(Condvar::new()),
            auto_check_retry_cvar: Arc::new(Condvar::new()),
            inflight_workers: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// 使用自定义 [`UpdaterBackend`] 接缝以延迟水合模式初始化运行时（构造期零磁盘 I/O）。
    ///
    /// 调用方应在首帧渲染完成后调用 [`Self::hydrate_in_background`] 执行磁盘清理、权限探测、
    /// 网络档案读取与已暂存包校验，并将结果无损回填至共享状态。
    pub fn with_backend_deferred(
        config: AppUpdaterConfig,
        backend: Arc<dyn UpdaterBackend>,
    ) -> UpdaterResult<Self> {
        if let Some(ref err_msg) = config.signature_key_error {
            return Err(UpdaterError::CoreUpdate(UpdateError::Signature(
                err_msg.clone(),
            )));
        }
        let install_capability = config
            .install_capability_override
            .unwrap_or(InstallCapability::WritableUserOrPortable);

        let shared_profile_path = unbound_updater::network::resolve_shared_profile_path(
            config.network_namespace.as_deref(),
        );
        let store = NetworkProfileStore::new(
            shared_profile_path,
            config.app_network_profile_path.clone(),
            NetworkProfileMode::InheritShared,
        );
        let initial_profile = SharedNetworkProfile::default();

        let mut updates = UpdateSettingsState {
            channel: config.channel.clone(),
            auto_check: config.auto_check,
            auto_download: config.auto_download,
            apply_on_exit: config.apply_on_exit,
            current_version: config.current_version.clone(),
            install_capability: map_install_capability(install_capability),
            allowed_release_repo: Some(config.repo.clone()),
            ..UpdateSettingsState::default()
        };
        if install_capability == InstallCapability::ManagedReadOnly {
            updates.phase = UpdatePhaseState::ExternallyManaged {
                manager_hint: config
                    .managed_readonly_hint
                    .clone()
                    .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
            };
        } else {
            updates.phase = UpdatePhaseState::Idle;
        }

        let network =
            profile_to_network_settings(&initial_profile, NetworkProfileMode::InheritShared);

        let shared = Arc::new(Mutex::new(RuntimeSharedState {
            updates,
            network,
            probe_overrides: BTreeMap::new(),
            last_deleted_mirror: None,
            last_check: None,
            last_connectivity_diagnostic: None,
            auto_check_started: false,
            auto_check_succeeded: false,
            auto_check_retry_attempt: 0,
            auto_check_retry_gen: 0,
            auto_check_retry_pending: false,
            last_check_success_at: None,
            remote_mirrors_refreshed: false,
            active_target_version: None,
            active_mirror_name: None,
            active_source_count: None,
            suppress_failure_alert: false,
            silent_failure_fallback_version: None,
            staged_ready: None,
            is_background_download: false,
            dismissed_auto_download_version: None,
            retry_exhausted_version: None,
            backoff_generation: 0,
            active_download_gen: 0,
            waiting_for_retry_backoff: false,
            bg_cancel_restore_available: false,
            install_capability,
            hydrated: false,
            hydration_started: false,
        }));

        let shared_for_progress = Arc::clone(&shared);
        let wake_for_progress = config.on_wake.clone();
        let reporter = ThrottledProgressReporter::new(Arc::new(move |snap| {
            apply_progress_snapshot(&shared_for_progress, &snap);
            if let Some(ref wake) = wake_for_progress {
                wake();
            }
        }));
        let coordinator = Arc::new(UpdateCoordinator::new(reporter));

        Ok(Self {
            config,
            coordinator,
            backend,
            profile_store: Arc::new(Mutex::new(store)),
            active_profile: Arc::new(Mutex::new(initial_profile)),
            shared,
            retry_cvar: Arc::new(Condvar::new()),
            auto_check_retry_cvar: Arc::new(Condvar::new()),
            inflight_workers: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// 返回是否已完成冷启动磁盘状态水合。
    #[must_use]
    pub fn is_hydrated(&self) -> bool {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.hydrated
    }

    /// 在后台线程中幂等执行冷启动 4 项磁盘 I/O 水合并回填共享状态。
    ///
    /// 若已完成水合或已启动后台水合线程，则直接返回 `false`。
    /// 写回阶段不会覆盖用户已发起的检查更新、下载或网络配置变更。
    pub fn hydrate_in_background(&self) -> bool {
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.hydrated || guard.hydration_started {
                return false;
            }
            guard.hydration_started = true;
        }

        let config = self.config.clone();
        let profile_store = Arc::clone(&self.profile_store);
        let active_profile = Arc::clone(&self.active_profile);
        let shared = Arc::clone(&self.shared);
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        let spawn_res = thread::Builder::new()
            .name(String::from("unbound-updater-hydrate"))
            .spawn(move || {
                let _guard = worker_guard;
                let app_dir = config.resolved_app_dir();
                let updates_dir = config.resolved_updates_dir();
                let _ = cleanup_legacy_updater_artifacts(&updates_dir, Some(&app_dir), None);
                let install_capability = config
                    .install_capability_override
                    .unwrap_or_else(|| detect_install_capability(&app_dir));

                let reloaded_profile = {
                    let mut store = profile_store.lock().unwrap_or_else(PoisonError::into_inner);
                    match store.reload_if_changed() {
                        Ok((profile, _)) => Some(profile.clone()),
                        Err(_) => None,
                    }
                };
                if let Some(ref profile) = reloaded_profile {
                    let mut active = active_profile
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    *active = profile.clone();
                }

                let staged_record = if install_capability == InstallCapability::ManagedReadOnly {
                    None
                } else {
                    let (outcome, maybe_lock) = validate_staged_with_optional_lock(
                        &updates_dir,
                        &config.current_version,
                        &config.channel,
                        current_unix_secs(),
                    );
                    let (record, keep) = match outcome {
                        StagedValidationOutcome::Valid(validated) => {
                            let requires_elevation = validated.handoff.requires_elevation
                                || install_capability.requires_elevation();
                            let target_version = validated.handoff.target_version;
                            (
                                Some(StagedReadyRecord {
                                    target_version: target_version.clone(),
                                    requires_elevation,
                                    channel: config.channel.clone(),
                                }),
                                Some(target_version),
                            )
                        }
                        StagedValidationOutcome::NonePending
                        | StagedValidationOutcome::Invalid { .. } => (None, None),
                    };
                    if let Some(lock) = maybe_lock {
                        let _ = cleanup_orphan_version_dirs(&lock, &updates_dir, keep.as_deref());
                    }
                    record
                };

                {
                    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.install_capability = install_capability;
                    guard.updates.install_capability = map_install_capability(install_capability);

                    if let Some(ref profile) = reloaded_profile {
                        let default_network = profile_to_network_settings(
                            &SharedNetworkProfile::default(),
                            NetworkProfileMode::InheritShared,
                        );
                        if guard.network == default_network {
                            guard.network = profile_to_network_settings(
                                profile,
                                NetworkProfileMode::InheritShared,
                            );
                        }
                    }

                    if install_capability == InstallCapability::ManagedReadOnly {
                        if matches!(guard.updates.phase, UpdatePhaseState::Idle) {
                            guard.updates.phase = UpdatePhaseState::ExternallyManaged {
                                manager_hint: config
                                    .managed_readonly_hint
                                    .clone()
                                    .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
                            };
                        }
                    } else if let Some(record) = staged_record {
                        if guard.staged_ready.is_none() {
                            guard.staged_ready = Some(record.clone());
                        }
                        // 仅当用户尚未发起检查更新/下载时才回填 ReadyToRestart，避免竞态覆盖活跃操作。
                        if matches!(guard.updates.phase, UpdatePhaseState::Idle) {
                            guard.active_target_version = Some(record.target_version.clone());
                            guard.updates.staged_verification_level =
                                UpdateVerificationLevel::Verified;
                            guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                target_version: record.target_version,
                                requires_elevation: record.requires_elevation,
                            };
                        }
                    }

                    guard.hydrated = true;
                }

                notify_wake(&wake);
            });

        if spawn_res.is_err() {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.hydration_started = false;
            return false;
        }
        true
    }

    /// 返回当前生效的运行时配置引用。
    #[must_use]
    pub fn config(&self) -> &AppUpdaterConfig {
        &self.config
    }

    /// 返回底层 [`UpdateCoordinator`] 引用。
    #[must_use]
    pub fn coordinator(&self) -> &Arc<UpdateCoordinator> {
        &self.coordinator
    }

    /// 返回当前安装目录的更新权限形态。
    #[must_use]
    pub fn install_capability(&self) -> InstallCapability {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.install_capability
    }

    /// 返回当前是否正在执行后台静默自动下载（含退避等待期）。
    #[must_use]
    pub fn is_background_download(&self) -> bool {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.is_background_download || guard.waiting_for_retry_backoff
    }

    /// 返回当前已校验通过的影子保底暂存记录（若存在）。
    #[must_use]
    pub fn staged_ready(&self) -> Option<StagedReadyRecord> {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.staged_ready.clone()
    }

    /// 返回经防抖后的主导下载源名称（直连原站或空闲时为 `None`）。
    #[must_use]
    pub fn active_mirror_name(&self) -> Option<String> {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.active_mirror_name.clone()
    }

    /// 返回当前活跃传输源数量（直连原站计为独立源；非下载或未统计时为 `None`）。
    #[must_use]
    pub fn active_source_count(&self) -> Option<usize> {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.active_source_count
    }

    /// 返回最近一次分层连通性自检的结构化诊断（含面向用户摘要与可复制技术详情）。
    #[must_use]
    pub fn last_connectivity_diagnostic(&self) -> Option<ConnectivityDiagnostic> {
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.last_connectivity_diagnostic.clone()
    }

    /// 返回当前生效的共享网络档案快照。
    #[must_use]
    pub fn active_profile(&self) -> SharedNetworkProfile {
        self.active_profile
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// 基于当前生效的网络/代理/镜像档案构造统一 [`MirrorHttpClient`]，供宿主应用复用同一网络栈。
    pub fn build_http_client(&self, user_agent: Option<&str>) -> UpdaterResult<MirrorHttpClient> {
        let ua = user_agent
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.config.user_agent());
        let client = MirrorHttpClient::new(self.active_profile(), ua)?
            .with_race_cache(shared_mirror_race_cache());
        Ok(client)
    }

    /// 构造绑定当前更新运行时网络与代理配置的 [`crate::UnifiedDownloadClient`]。
    pub fn build_download_client(&self) -> UpdaterResult<crate::UnifiedDownloadClient> {
        crate::UnifiedDownloadClient::from_runtime(self)
    }

    /// 在应用启动阶段按 `auto_check` 偏好触发后台更新检查，并在成功检查后按 `periodic_check_interval` 触发低频周期重查。
    ///
    /// 启动检查失败后不再永久锁死：后台会自动按 `auto_check_retry_delays` 有界退避重试，
    /// 宿主亦可在网络恢复时调用 [`Self::notify_network_recovered`] 立即触发重查。
    ///
    /// 返回 `true` 表示本次调用成功启动了后台检查；否则返回 `false`。
    pub fn maybe_trigger_startup_auto_check(&self) -> bool {
        let should_run = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if !guard.updates.auto_check {
                false
            } else if !guard.auto_check_started {
                guard.auto_check_started = true;
                guard.auto_check_retry_attempt = 0;
                true
            } else if guard.auto_check_succeeded {
                matches!(
                    (
                        self.config.periodic_check_interval,
                        guard.last_check_success_at,
                    ),
                    (Some(interval), Some(last_ok)) if last_ok.elapsed() >= interval
                )
            } else {
                false
            }
        };
        if should_run {
            self.check_for_updates_with_mode(true)
        } else {
            false
        }
    }

    /// 通知运行时网络已恢复：若启动/后台自动检查尚未成功且已开启 `auto_check`，立即中断退避等待并触发一次静默重查。
    ///
    /// 返回 `true` 表示成功拉起了重查线程；若未开启 `auto_check`、检查已成功或当前协调器忙碌则返回 `false`。
    pub fn notify_network_recovered(&self) -> bool {
        let should_run = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if !guard.updates.auto_check || guard.auto_check_succeeded {
                false
            } else {
                guard.auto_check_started = true;
                guard.auto_check_retry_attempt = 0;
                guard.auto_check_retry_pending = false;
                guard.auto_check_retry_gen = guard.auto_check_retry_gen.wrapping_add(1);
                true
            }
        };
        self.auto_check_retry_cvar.notify_all();
        if should_run {
            self.check_for_updates_with_mode(true)
        } else {
            false
        }
    }

    /// 在后台线程中检查远端增量更新清单（只读预检，不写入安装目录）。
    pub fn check_for_updates(&self) -> bool {
        // 手动检查立即中断后台自动检查退避等待
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.auto_check_retry_pending = false;
            guard.auto_check_retry_gen = guard.auto_check_retry_gen.wrapping_add(1);
        }
        self.auto_check_retry_cvar.notify_all();
        self.check_for_updates_with_mode(false)
    }

    fn check_for_updates_with_mode(&self, is_background_check: bool) -> bool {
        if self.coordinator.is_busy() {
            return false;
        }
        let coordinator = Arc::clone(&self.coordinator);
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let profile_store = Arc::clone(&self.profile_store);
        let active_profile_cell = Arc::clone(&self.active_profile);
        let retry_cvar = Arc::clone(&self.retry_cvar);
        let auto_check_retry_cvar = Arc::clone(&self.auto_check_retry_cvar);
        let initial_profile = self.active_profile();
        let req = self.build_incremental_request();
        let user_agent = self.config.user_agent();
        let capability = self.install_capability();
        let retry_delays = self.config.auto_download_retry_delays.clone();
        let check_retry_delays = self.config.auto_check_retry_delays.clone();
        let remote_mirrors_url = self
            .config
            .remote_mirrors_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let signature_verifier = self.config.signature_verifier.clone();
        let managed_hint = self
            .config
            .managed_readonly_hint
            .clone()
            .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT));
        let wake = self.config.on_wake.clone();
        let inflight_workers = Arc::clone(&self.inflight_workers);
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&inflight_workers));

        let (check_channel, should_refresh_mirrors) = {
            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.updates.phase = UpdatePhaseState::Checking;
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            let do_refresh = is_background_check
                && !guard.remote_mirrors_refreshed
                && remote_mirrors_url.is_some()
                && signature_verifier.is_some();
            if do_refresh {
                guard.remote_mirrors_refreshed = true;
            }
            (guard.updates.channel.clone(), do_refresh)
        };
        notify_wake(&wake);

        thread::spawn(move || {
            let mut active_worker_guard = Some(worker_guard);
            let mut profile = initial_profile;

            // 若配置了签名远程镜像目录与验签器，在后台检查前静默尝试刷新一次（失败不影响主更新流程）。
            if should_refresh_mirrors
                && let (Some(url), Some(verifier)) =
                    (remote_mirrors_url.as_deref(), signature_verifier.as_deref())
                && let Ok((merged, _applied)) =
                    backend.fetch_and_apply_signed_mirrors(&profile, &user_agent, url, verifier)
            {
                let mode = {
                    let mut store = profile_store.lock().unwrap_or_else(PoisonError::into_inner);
                    let _ = store.save_active(&merged);
                    if store.active_path() == store.shared_path() {
                        NetworkProfileMode::InheritShared
                    } else {
                        NetworkProfileMode::AppOverride
                    }
                };
                {
                    let mut active = active_profile_cell
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    *active = merged.clone();
                }
                {
                    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.network = profile_to_network_settings(&merged, mode);
                }
                profile = merged;
            }

            let mut attempt_channel = check_channel;
            loop {
                let fetcher = match backend.build_fetcher(&profile, &user_agent) {
                    Ok(f) => f,
                    Err(err) => {
                        handle_check_failure(&shared, &coordinator, &err, is_background_check);
                        notify_wake(&wake);
                        // 退避等待期间释放活跃工作线程计数，避免 wait_for_idle 与退出流程阻塞 30s+。
                        drop(active_worker_guard.take());
                        if !wait_for_auto_check_retry(
                            &shared,
                            &auto_check_retry_cvar,
                            &err,
                            is_background_check,
                            &check_retry_delays,
                        ) {
                            return;
                        }
                        active_worker_guard =
                            Some(WorkerCounterGuard::enter(Arc::clone(&inflight_workers)));
                        attempt_channel = {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            if !guard.updates.auto_check || coordinator.is_busy() {
                                return;
                            }
                            guard.updates.phase = UpdatePhaseState::Checking;
                            guard.updates.channel.clone()
                        };
                        notify_wake(&wake);
                        continue;
                    }
                };

                let check_result =
                    coordinator.check_incremental_update(fetcher.as_ref(), &req, None);
                let chain_auto_download: Option<(u64, u64, UpdateChannel, String)> =
                    match check_result {
                        Ok(summary) => {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            // 若检查期间用户切换了通道，放弃过期检查结果避免串味。
                            if guard.updates.channel != attempt_channel {
                                None
                            } else {
                                guard.auto_check_succeeded = true;
                                guard.auto_check_retry_attempt = 0;
                                guard.auto_check_retry_pending = false;
                                guard.auto_check_retry_gen =
                                    guard.auto_check_retry_gen.wrapping_add(1);
                                guard.last_check_success_at = Some(Instant::now());
                                guard.suppress_failure_alert = false;
                                guard.silent_failure_fallback_version = None;
                                let delta = map_delta_metrics(&summary.delta);
                                guard.updates.download_links =
                                    map_download_links(&summary.download_links);
                                guard.updates.active_delta = Some(delta);
                                let formatted_published_at =
                                    format_updater_timestamp(&summary.published_at);
                                if !formatted_published_at.is_empty() {
                                    guard.updates.last_checked_display =
                                        Some(formatted_published_at.clone());
                                }
                                guard.active_target_version = Some(summary.target_version.clone());

                                let mut should_auto_download: Option<(
                                    u64,
                                    u64,
                                    UpdateChannel,
                                    String,
                                )> = None;

                                if !summary.update_available {
                                    if let Some(staged) = guard.staged_ready.clone() {
                                        guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                            target_version: staged.target_version,
                                            requires_elevation: staged.requires_elevation,
                                        };
                                    } else {
                                        guard.updates.phase =
                                            if capability == InstallCapability::ManagedReadOnly {
                                                UpdatePhaseState::ExternallyManaged {
                                                    manager_hint: managed_hint.clone(),
                                                }
                                            } else {
                                                UpdatePhaseState::UpToDate
                                            };
                                    }
                                } else if capability == InstallCapability::ManagedReadOnly {
                                    guard.updates.phase = UpdatePhaseState::ExternallyManaged {
                                        manager_hint: managed_hint.clone(),
                                    };
                                    guard.updates.manual_download_expanded = Some(true);
                                } else if let Some(staged) = guard
                                    .staged_ready
                                    .clone()
                                    .filter(|s| s.channel == attempt_channel)
                                {
                                    // 已存在有效影子保底 staged_ready：同版本或更旧直接复用 ReadyToRestart，绝不重复下载。
                                    if !is_strictly_newer_version(
                                        &summary.target_version,
                                        &staged.target_version,
                                    ) {
                                        guard.active_target_version =
                                            Some(staged.target_version.clone());
                                        guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                            target_version: staged.target_version,
                                            requires_elevation: staged.requires_elevation,
                                        };
                                    } else {
                                        let suppressed =
                                            guard.dismissed_auto_download_version.as_deref()
                                                == Some(summary.target_version.as_str())
                                                || guard.retry_exhausted_version.as_deref()
                                                    == Some(summary.target_version.as_str());
                                        if guard.updates.auto_download && !suppressed {
                                            guard.is_background_download = true;
                                            guard.bg_cancel_restore_available = false;
                                            guard.active_download_gen =
                                                guard.active_download_gen.wrapping_add(1);
                                            let backoff_gen = guard.backoff_generation;
                                            let worker_gen = guard.active_download_gen;
                                            should_auto_download = Some((
                                                backoff_gen,
                                                worker_gen,
                                                attempt_channel.clone(),
                                                summary.target_version.clone(),
                                            ));
                                        }
                                        // 保底阶段维持 ReadyToRestart(v1.1)，直到追新 v1.2 下载进度接管或原子切换完成。
                                        guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                            target_version: staged.target_version,
                                            requires_elevation: staged.requires_elevation,
                                        };
                                    }
                                } else {
                                    guard.updates.phase = build_available_phase(&summary);
                                    let suppressed =
                                        guard.dismissed_auto_download_version.as_deref()
                                            == Some(summary.target_version.as_str())
                                            || guard.retry_exhausted_version.as_deref()
                                                == Some(summary.target_version.as_str());
                                    if guard.updates.auto_download && !suppressed {
                                        guard.is_background_download = true;
                                        guard.bg_cancel_restore_available = false;
                                        guard.active_download_gen =
                                            guard.active_download_gen.wrapping_add(1);
                                        let backoff_gen = guard.backoff_generation;
                                        let worker_gen = guard.active_download_gen;
                                        should_auto_download = Some((
                                            backoff_gen,
                                            worker_gen,
                                            attempt_channel.clone(),
                                            summary.target_version.clone(),
                                        ));
                                    }
                                }

                                guard.last_check = Some(summary);
                                should_auto_download
                            }
                        }
                        Err(err) if err.is_not_found() => {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            if guard.updates.channel == attempt_channel {
                                guard.suppress_failure_alert = false;
                                guard.silent_failure_fallback_version = None;
                                if let Some(staged) = guard.staged_ready.clone() {
                                    guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                        target_version: staged.target_version,
                                        requires_elevation: staged.requires_elevation,
                                    };
                                } else {
                                    guard.updates.phase =
                                        if capability == InstallCapability::ManagedReadOnly {
                                            UpdatePhaseState::ExternallyManaged {
                                                manager_hint: managed_hint.clone(),
                                            }
                                        } else {
                                            UpdatePhaseState::UpToDate
                                        };
                                }
                            }
                            None
                        }
                        Err(err) => {
                            handle_check_failure(&shared, &coordinator, &err, is_background_check);
                            notify_wake(&wake);
                            // 退避等待期间释放活跃工作线程计数，避免 wait_for_idle 与退出流程阻塞 30s+。
                            drop(active_worker_guard.take());
                            if wait_for_auto_check_retry(
                                &shared,
                                &auto_check_retry_cvar,
                                &err,
                                is_background_check,
                                &check_retry_delays,
                            ) {
                                active_worker_guard =
                                    Some(WorkerCounterGuard::enter(Arc::clone(&inflight_workers)));
                                attempt_channel = {
                                    let mut guard =
                                        shared.lock().unwrap_or_else(PoisonError::into_inner);
                                    if !guard.updates.auto_check || coordinator.is_busy() {
                                        return;
                                    }
                                    guard.updates.phase = UpdatePhaseState::Checking;
                                    guard.updates.channel.clone()
                                };
                                notify_wake(&wake);
                                continue;
                            }
                            None
                        }
                    };
                auto_check_retry_cvar.notify_all();
                notify_wake(&wake);

                // 若满足自动下载条件，在同一工作线程内无缝衔接后台下载与有界退避，消除 wait_for_idle 竞态空隙。
                if let Some((expected_gen, worker_gen, expected_channel, target_version)) =
                    chain_auto_download
                {
                    run_download_worker(DownloadWorkerContext {
                        coordinator,
                        backend,
                        shared,
                        retry_cvar,
                        profile,
                        req,
                        user_agent,
                        capability,
                        wake,
                        is_background: true,
                        retry_delays,
                        expected_gen,
                        worker_gen,
                        expected_channel,
                        target_version_hint: Some(target_version),
                    });
                }
                break;
            }
        });

        true
    }

    /// 在后台线程中执行增量下载、校验与隔离暂存（支持断点续传；只读受管目录直接阻断并引导手动下载）。
    ///
    /// 用户显式发起的前台下载会清零当前会话退避抑制并展示完整横幅反馈。
    pub fn download_update(&self) -> bool {
        self.spawn_download_with_mode(false)
    }

    fn trigger_background_download(&self) -> bool {
        self.spawn_download_with_mode(true)
    }

    fn spawn_download_with_mode(&self, is_background: bool) -> bool {
        let capability = self.install_capability();
        if capability == InstallCapability::ManagedReadOnly {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.updates.phase = UpdatePhaseState::ExternallyManaged {
                manager_hint: self
                    .config
                    .managed_readonly_hint
                    .clone()
                    .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
            };
            guard.updates.manual_download_expanded = Some(true);
            drop(guard);
            notify_wake(&self.config.on_wake);
            return false;
        }
        if self.coordinator.is_busy() {
            return false;
        }

        let (expected_gen, worker_gen, expected_channel, target_version_hint) = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if !is_background {
                // 用户手动触发/重试：立即中断在途后台退避等待、清零抑制并切回前台显式模式。
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                guard.dismissed_auto_download_version = None;
                guard.retry_exhausted_version = None;
                guard.suppress_failure_alert = false;
                guard.silent_failure_fallback_version = None;
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
            } else {
                if guard.waiting_for_retry_backoff {
                    return false;
                }
                guard.is_background_download = true;
                guard.bg_cancel_restore_available = false;
            }
            guard.active_download_gen = guard.active_download_gen.wrapping_add(1);
            let target_hint = guard
                .last_check
                .as_ref()
                .filter(|c| c.update_available)
                .map(|c| c.target_version.clone())
                .or_else(|| guard.active_target_version.clone());
            if let Some(ref target) = target_hint {
                guard.active_target_version = Some(target.clone());
            }
            (
                guard.backoff_generation,
                guard.active_download_gen,
                guard.updates.channel.clone(),
                target_hint,
            )
        };
        if !is_background {
            self.retry_cvar.notify_all();
        }

        let coordinator = Arc::clone(&self.coordinator);
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let retry_cvar = Arc::clone(&self.retry_cvar);
        let profile = self.active_profile();
        let req = self.build_incremental_request();
        let user_agent = self.config.user_agent();
        let retry_delays = self.config.auto_download_retry_delays.clone();
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        thread::spawn(move || {
            let _guard = worker_guard;
            run_download_worker(DownloadWorkerContext {
                coordinator,
                backend,
                shared,
                retry_cvar,
                profile,
                req,
                user_agent,
                capability,
                wake,
                is_background,
                retry_delays,
                expected_gen,
                worker_gen,
                expected_channel,
                target_version_hint,
            });
        });

        true
    }

    /// 暂停当前正在进行的下载或后台退避任务（保留磁盘 `.part` 与下载缓存以支持续传，
    /// 并抑制本会话对该版本的自动恢复）。
    pub fn pause_download(&self) -> bool {
        let interrupted_backoff = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.waiting_for_retry_backoff {
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                let target_version = guard
                    .active_target_version
                    .clone()
                    .unwrap_or_else(|| guard.updates.current_version.clone());
                guard.dismissed_auto_download_version = Some(target_version.clone());
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
                guard.suppress_failure_alert = false;
                guard.silent_failure_fallback_version = None;
                let mirror = guard.active_mirror_name.clone();
                guard.updates.phase = UpdatePhaseState::Paused {
                    target_version,
                    downloaded_bytes: 0,
                    total_bytes: None,
                    progress_percent: None,
                    active_mirror_name: mirror,
                };
                true
            } else {
                false
            }
        };
        if interrupted_backoff {
            self.retry_cvar.notify_all();
            notify_wake(&self.config.on_wake);
            return true;
        }

        if self.coordinator.pause_active().is_some() {
            {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                if let Some(ver) = guard.active_target_version.clone() {
                    guard.dismissed_auto_download_version = Some(ver);
                }
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
            }
            self.retry_cvar.notify_all();
            true
        } else {
            false
        }
    }

    /// 从磁盘断点恢复或重试下载任务（显式切回前台模式并清零会话退避抑制）。
    pub fn resume_download(&self) -> bool {
        self.download_update()
    }

    /// 取消当前正在进行的检查、下载或后台退避任务（记入本会话 `dismissed_auto_download_version` 抑制自动重拉；
    /// 若存在 `staged_ready` 保底则无损回退展示就绪态）。
    pub fn cancel_active(&self) -> bool {
        let interrupted_backoff = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.waiting_for_retry_backoff {
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                if let Some(ver) = guard.active_target_version.clone() {
                    guard.dismissed_auto_download_version = Some(ver);
                }
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
                guard.suppress_failure_alert = false;
                guard.silent_failure_fallback_version = None;
                if let Some(staged) = guard.staged_ready.clone() {
                    guard.active_target_version = Some(staged.target_version.clone());
                    guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                        target_version: staged.target_version,
                        requires_elevation: staged.requires_elevation,
                    };
                } else {
                    guard.updates.phase = UpdatePhaseState::Cancelled;
                }
                true
            } else {
                false
            }
        };
        if interrupted_backoff {
            self.retry_cvar.notify_all();
            notify_wake(&self.config.on_wake);
            return true;
        }

        if self.coordinator.cancel_active().is_some() {
            {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                if let Some(ver) = guard.active_target_version.clone() {
                    guard.dismissed_auto_download_version = Some(ver);
                }
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
            }
            self.retry_cvar.notify_all();
            true
        } else {
            false
        }
    }

    /// 在后台线程中校验并暂存用户选择的本地离线安装包。
    pub fn stage_local_package(&self, path: PathBuf, expected_sha256: Option<String>) -> bool {
        let capability = self.install_capability();
        if capability == InstallCapability::ManagedReadOnly {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.updates.phase = UpdatePhaseState::ExternallyManaged {
                manager_hint: self
                    .config
                    .managed_readonly_hint
                    .clone()
                    .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
            };
            drop(guard);
            notify_wake(&self.config.on_wake);
            return false;
        }
        if self.coordinator.is_busy() {
            return false;
        }

        let expected_channel = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
            guard.active_download_gen = guard.active_download_gen.wrapping_add(1);
            guard.is_background_download = false;
            guard.updates.channel.clone()
        };
        self.retry_cvar.notify_all();

        let coordinator = Arc::clone(&self.coordinator);
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        let relaunch_exe = self.config.resolved_relaunch_exe();
        let expected_executable_name = relaunch_exe
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| self.config.app_name.clone(), str::to_owned);

        let updates_dir = self.config.resolved_updates_dir();
        let req = LocalPackageStageRequest {
            archive_path: path,
            expected_executable_name,
            target_version: None,
            app_dir: self.config.resolved_app_dir(),
            updates_dir: updates_dir.clone(),
            updater_binary: self.config.resolved_updater_binary(),
            relaunch_exe,
            expected_sha256: expected_sha256.filter(|s| !s.trim().is_empty()),
            signature_verifier: self.config.signature_verifier.clone(),
        };

        thread::spawn(move || {
            let _guard = worker_guard;
            let lock = match UpdaterProcessLock::try_acquire(&updates_dir) {
                Ok(lock) => lock,
                Err(lock_err) => {
                    let err = map_manual_lock_error(lock_err);
                    record_runtime_failure_with_context(&shared, &err, false, false, 0, None, None);
                    notify_wake(&wake);
                    return;
                }
            };
            let previous_pending_bytes = snapshot_pending_handoff_bytes(&updates_dir);
            match coordinator.stage_local_package(&req, None) {
                Ok(report) => {
                    if let Err(meta_err) =
                        backend.write_staged_meta(&updates_dir, &expected_channel, &report.handoff)
                    {
                        let preserve_version = {
                            let guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            guard
                                .staged_ready
                                .as_ref()
                                .map(|s| s.target_version.clone())
                        };
                        let restored = rollback_failed_meta_write(
                            &updates_dir,
                            previous_pending_bytes.as_deref(),
                            &report.handoff,
                            preserve_version.as_deref(),
                        );
                        if !restored {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            guard.staged_ready = None;
                        }
                        record_runtime_failure_with_context(
                            &shared, &meta_err, false, false, 0, None, None,
                        );
                        notify_wake(&wake);
                        return;
                    }
                    let requires_elevation =
                        report.handoff.requires_elevation || capability.requires_elevation();
                    {
                        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.suppress_failure_alert = false;
                        guard.silent_failure_fallback_version = None;
                        guard.staged_ready = Some(StagedReadyRecord {
                            target_version: report.target_version.clone(),
                            requires_elevation,
                            channel: expected_channel,
                        });
                        guard.updates.staged_verification_level = match report.verification_level {
                            LocalPackageVerificationLevel::SignedManifest
                            | LocalPackageVerificationLevel::HashVerified => {
                                UpdateVerificationLevel::Verified
                            }
                            LocalPackageVerificationLevel::LocalUnverified => {
                                UpdateVerificationLevel::LocalUnverified
                            }
                        };
                        guard.active_target_version = Some(report.target_version.clone());
                        guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                            target_version: report.target_version.clone(),
                            requires_elevation,
                        };
                    }
                    let _ = cleanup_orphan_version_dirs(
                        &lock,
                        &updates_dir,
                        Some(report.target_version.as_str()),
                    );
                }
                Err(err) => {
                    let (_, retry_count, active_mirror_name) =
                        extract_coordinator_failure_context(&coordinator);
                    record_runtime_failure_with_context(
                        &shared,
                        &err,
                        false,
                        false,
                        retry_count,
                        active_mirror_name,
                        None,
                    );
                }
            }
            notify_wake(&wake);
        });

        true
    }

    fn cancel_background_download_for_handoff(&self) {
        let should_cancel = {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.is_background_download
                || guard.waiting_for_retry_backoff
                || self.coordinator.is_busy()
                || self.inflight_workers.load(Ordering::Acquire) > 0
            {
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                guard.active_download_gen = guard.active_download_gen.wrapping_add(1);
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
                true
            } else {
                false
            }
        };
        if should_cancel {
            self.retry_cvar.notify_all();
            let _ = self.coordinator.cancel_active();
            let _ = self.wait_for_idle(Duration::from_secs(2));
        }
    }

    /// 显式提交已暂存更新并拉起外部更新器进程（Windows 受保护目录自动走 UAC 提权）。
    ///
    /// 若后台正在追新更高版本（如 `v1.2`），先取消在途后台下载再执行与冷启动同源的 5 步快速完整性复验，
    /// 复验通过后安全交接已就绪版本（如 `v1.1`）；若暂存现场已被破坏，自动清理并返回可恢复错误。
    pub fn commit_and_restart(&self) -> UpdaterResult<ExternalUpdaterLaunchPlan> {
        let capability = self.install_capability();
        if capability == InstallCapability::ManagedReadOnly {
            return Err(UpdaterError::ManagedReadOnlyInstall {
                target_dir: self
                    .config
                    .resolved_app_dir()
                    .to_string_lossy()
                    .into_owned(),
            });
        }
        self.cancel_background_download_for_handoff();

        let channel = {
            let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.updates.channel.clone()
        };
        let updates_dir = self.config.resolved_updates_dir();
        let (outcome, maybe_lock) = validate_staged_with_optional_lock(
            &updates_dir,
            &self.config.current_version,
            &channel,
            current_unix_secs(),
        );
        let lock_acquired = maybe_lock.is_some();
        drop(maybe_lock);
        let validated = match outcome {
            StagedValidationOutcome::Valid(validated) => validated,
            StagedValidationOutcome::NonePending => {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.staged_ready = None;
                if matches!(guard.updates.phase, UpdatePhaseState::ReadyToRestart { .. }) {
                    guard.updates.phase = UpdatePhaseState::Idle;
                }
                drop(guard);
                notify_wake(&self.config.on_wake);
                return Err(UpdaterError::Handoff(String::from(
                    "no staged update ready to apply",
                )));
            }
            StagedValidationOutcome::Invalid { reason, .. } => {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.staged_ready = None;
                if matches!(guard.updates.phase, UpdatePhaseState::ReadyToRestart { .. }) {
                    guard.updates.phase = UpdatePhaseState::Idle;
                }
                drop(guard);
                notify_wake(&self.config.on_wake);
                let msg = if lock_acquired {
                    format!("staged update failed integrity check and was cleaned up: {reason}")
                } else {
                    format!(
                        "staged update failed integrity check while another instance holds the updater lock: {reason}"
                    )
                };
                return Err(UpdaterError::Handoff(msg));
            }
        };

        let launcher = self.backend.process_launcher();
        commit_and_launch_updater(
            &validated.handoff,
            &updates_dir,
            launcher.as_ref(),
            Some(capability),
        )
    }

    /// 宿主正常退出钩子：若开启了 `apply_on_exit` 且存在通过同源 5 步快速完整性复验的已暂存更新，
    /// 则先取消在途后台追新下载并在退出临界区拉起外部更新器进程；若暂存已失效则清理并安全跳过。
    pub fn on_exit(&self) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
        self.cancel_background_download_for_handoff();

        let (apply_on_exit, channel, hydrated, capability) = {
            let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            (
                guard.updates.apply_on_exit,
                guard.updates.channel.clone(),
                guard.hydrated,
                guard.install_capability,
            )
        };
        if !apply_on_exit || !hydrated || capability == InstallCapability::ManagedReadOnly {
            return Ok(None);
        }

        let updates_dir = self.config.resolved_updates_dir();
        let (outcome, maybe_lock) = validate_staged_with_optional_lock(
            &updates_dir,
            &self.config.current_version,
            &channel,
            current_unix_secs(),
        );
        drop(maybe_lock);
        match outcome {
            StagedValidationOutcome::Valid(_) => {}
            StagedValidationOutcome::NonePending | StagedValidationOutcome::Invalid { .. } => {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.staged_ready = None;
                if matches!(guard.updates.phase, UpdatePhaseState::ReadyToRestart { .. }) {
                    guard.updates.phase = UpdatePhaseState::Idle;
                }
                return Ok(None);
            }
        }

        let launcher = self.backend.process_launcher();
        self.coordinator
            .on_exit(&updates_dir, launcher.as_ref(), Some(capability))
    }

    /// 保存网络配置草稿至活跃档案并立即热重载生效。
    pub fn save_network_settings(&self, draft: &NetworkSettingsState) -> UpdaterResult<()> {
        let existing = self.active_profile();
        let updated = network_settings_to_profile(draft, &existing);
        updated.validate()?;

        let mode = match draft.profile_mode {
            SettingsNetworkProfileMode::Shared => NetworkProfileMode::InheritShared,
            SettingsNetworkProfileMode::Independent => NetworkProfileMode::AppOverride,
        };
        {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store.set_mode(mode);
            store.save_active(&updated)?;
        }
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = updated.clone();
        }
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = profile_to_network_settings(&updated, mode);
            guard.network.is_dirty = false;
            guard.last_deleted_mirror = None;
        }
        notify_wake(&self.config.on_wake);
        Ok(())
    }

    /// 将单条视图规则无损还原为完整的 [`UrlMirrorRule`]。
    #[must_use]
    pub fn resolve_mirror_rule_from_view(&self, view: &MirrorRuleView) -> UrlMirrorRule {
        mirror_view_to_rule(view)
    }

    /// 批量校验网络设置草稿中的全部镜像规则并返回 `(rule_id, error)` 列表。
    #[must_use]
    pub fn validate_network_draft(
        &self,
        draft: &NetworkSettingsState,
    ) -> Vec<(String, MirrorRuleValidationError)> {
        let mut errors = Vec::new();
        for view in &draft.mirror_rules {
            let rule = mirror_view_to_rule(view);
            if let Err(err) = rule.validate_for_save() {
                errors.push((rule.id, err));
            }
        }
        errors
    }

    /// 放弃未保存的网络设置草稿并恢复为当前已持久化的网络档案快照。
    #[must_use]
    pub fn discard_network_draft(&self) -> NetworkSettingsState {
        let (profile, mode) = {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mode = if store.active_path() == store.shared_path() {
                NetworkProfileMode::InheritShared
            } else {
                NetworkProfileMode::AppOverride
            };
            let profile = match store.reload_if_changed() {
                Ok((p, _)) => p.clone(),
                Err(_) => store.cached().clone(),
            };
            (profile, mode)
        };
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = profile.clone();
        }
        let view = profile_to_network_settings(&profile, mode);
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = view.clone();
            guard.last_deleted_mirror = None;
        }
        view
    }

    /// 切换网络档案模式（共享档案 / 应用独立覆盖）并加载对应档案。
    pub fn set_network_profile_mode(
        &self,
        mode: SettingsNetworkProfileMode,
    ) -> NetworkSettingsState {
        let target_mode = match mode {
            SettingsNetworkProfileMode::Shared => NetworkProfileMode::InheritShared,
            SettingsNetworkProfileMode::Independent => NetworkProfileMode::AppOverride,
        };
        let profile = {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store.set_mode(target_mode);
            match store.reload_if_changed() {
                Ok((p, _)) => p.clone(),
                Err(_) => store.cached().clone(),
            }
        };
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = profile.clone();
        }
        let view = profile_to_network_settings(&profile, target_mode);
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = view.clone();
            guard.last_deleted_mirror = None;
        }
        view
    }

    /// 异步探测操作系统代理配置并写回状态。
    pub fn detect_system_proxy_async(&self) {
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        thread::spawn(move || {
            let _guard = worker_guard;
            let detected = backend.detect_system_proxy();
            let summary = format_detected_system_proxy(&detected);
            {
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.network.proxy.detected_system_proxy = Some(summary);
            }
            notify_wake(&wake);
        });
    }

    /// 使用当前生效配置异步执行网络连通性自检。
    pub fn test_connectivity_async(&self) {
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let profile = self.active_profile();
        let user_agent = self.config.user_agent();
        let probe_url = self.build_incremental_request().manifest_url();
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        {
            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network.connectivity_status = Some(String::from("Testing connectivity..."));
            guard.network.connectivity_detail = None;
            guard.network.connectivity_level = Some(ConnectivityAlertLevel::Info);
            guard.last_connectivity_diagnostic = None;
        }
        notify_wake(&wake);

        thread::spawn(move || {
            let _guard = worker_guard;
            let result = backend.check_connectivity(&profile, &user_agent, &probe_url);
            let diagnostic = format_connectivity_diagnostic(&result);
            let level = match diagnostic.status {
                ConnectivityCheckStatus::Reachable => ConnectivityAlertLevel::Success,
                ConnectivityCheckStatus::NetworkReachableManifestNotFound => {
                    ConnectivityAlertLevel::Warning
                }
                ConnectivityCheckStatus::NetworkUnreachable => ConnectivityAlertLevel::Error,
            };
            {
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.network.connectivity_status = Some(diagnostic.summary.clone());
                guard.network.connectivity_detail = Some(diagnostic.technical_detail.clone());
                guard.network.connectivity_level = Some(level);
                guard.last_connectivity_diagnostic = Some(diagnostic);
            }
            notify_wake(&wake);
        });
    }

    /// 异步对全部启用镜像规则执行探针测速。
    pub fn probe_all_mirrors_async(&self) {
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let profile = self.active_profile();
        let user_agent = self.config.user_agent();
        let manifest_url = self.build_incremental_request().manifest_url();
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        let rules: Vec<UrlMirrorRule> = profile
            .mirror_rules
            .iter()
            .filter(|r| r.is_active())
            .cloned()
            .collect();

        {
            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network.probing_all = true;
            for rule in &rules {
                guard
                    .probe_overrides
                    .insert(rule.id.clone(), MirrorProbeStatus::Probing);
            }
            let state = &mut *guard;
            apply_probe_overrides(&mut state.network, &state.probe_overrides);
        }
        notify_wake(&wake);

        thread::spawn(move || {
            let _guard = worker_guard;
            for rule in &rules {
                let probe_origin = resolve_probe_origin_for_rule(rule, &manifest_url);
                let result =
                    backend.probe_mirror_with_origin(&profile, &user_agent, rule, probe_origin);
                let status = map_probe_result(&result);
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.probe_overrides.insert(rule.id.clone(), status);
                let state = &mut *guard;
                apply_probe_overrides(&mut state.network, &state.probe_overrides);
                drop(guard);
                notify_wake(&wake);
            }
            {
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.network.probing_all = false;
            }
            notify_wake(&wake);
        });
    }

    /// 异步对指定 ID 的单条镜像规则执行探针测速。
    pub fn probe_single_mirror_async(&self, rule_id: String) {
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let profile = self.active_profile();
        let user_agent = self.config.user_agent();
        let manifest_url = self.build_incremental_request().manifest_url();
        let wake = self.config.on_wake.clone();

        let Some(rule) = profile
            .mirror_rules
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
        else {
            return;
        };

        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));
        {
            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard
                .probe_overrides
                .insert(rule_id.clone(), MirrorProbeStatus::Probing);
            let state = &mut *guard;
            apply_probe_overrides(&mut state.network, &state.probe_overrides);
        }
        notify_wake(&wake);

        thread::spawn(move || {
            let _guard = worker_guard;
            let probe_origin = resolve_probe_origin_for_rule(&rule, &manifest_url);
            let result =
                backend.probe_mirror_with_origin(&profile, &user_agent, &rule, probe_origin);
            let status = map_probe_result(&result);
            {
                let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.probe_overrides.insert(rule_id, status);
                let state = &mut *guard;
                apply_probe_overrides(&mut state.network, &state.probe_overrides);
            }
            notify_wake(&wake);
        });
    }

    /// 恢复内置公开 HTTPS GitHub 镜像预设并热重载保存。
    pub fn restore_builtin_mirrors(&self) -> UpdaterResult<NetworkSettingsState> {
        let mut profile = self.active_profile();
        let _ = profile.restore_builtin_github_mirrors();
        let mode = {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store.save_active(&profile)?;
            if store.active_path() == store.shared_path() {
                NetworkProfileMode::InheritShared
            } else {
                NetworkProfileMode::AppOverride
            }
        };
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = profile.clone();
        }
        let view = profile_to_network_settings(&profile, mode);
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = view.clone();
            guard.last_deleted_mirror = None;
        }
        notify_wake(&self.config.on_wake);
        Ok(view)
    }

    /// 从 TOML / JSON 文本导入网络档案并热重载生效。
    pub fn import_network_profile_str(&self, raw: &str) -> UpdaterResult<NetworkSettingsState> {
        let imported = SharedNetworkProfile::import_from_str(raw)?;
        imported.validate()?;
        let mode = {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store.save_active(&imported)?;
            if store.active_path() == store.shared_path() {
                NetworkProfileMode::InheritShared
            } else {
                NetworkProfileMode::AppOverride
            }
        };
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = imported.clone();
        }
        let view = profile_to_network_settings(&imported, mode);
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = view.clone();
        }
        notify_wake(&self.config.on_wake);
        Ok(view)
    }

    /// 导出脱敏后的当前网络档案 TOML 文本（默认剥离代理密码）。
    pub fn export_network_profile_toml(&self) -> UpdaterResult<String> {
        self.active_profile().export_toml_redacted()
    }

    /// 从配置的 `remote_mirrors_url` 拉取并验证 Ed25519 签名远程镜像目录，更新内置镜像节点池。
    ///
    /// 严格 Fail-Closed：若未配置 `signature_verifier` 或 `remote_mirrors_url`，直接拒绝执行。
    pub fn refresh_signed_mirrors_from_remote(&self) -> UpdaterResult<usize> {
        let Some(ref verifier) = self.config.signature_verifier else {
            return Err(UpdaterError::InvalidConfig(
                "cannot refresh remote mirrors without an Ed25519 signature verifier".to_string(),
            ));
        };
        let Some(url) = self
            .config
            .remote_mirrors_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(UpdaterError::InvalidConfig(
                "remote_mirrors_url is not configured".to_string(),
            ));
        };

        let profile = self.active_profile();
        let (merged, applied_count) = self.backend.fetch_and_apply_signed_mirrors(
            &profile,
            &self.config.user_agent(),
            url,
            verifier.as_ref(),
        )?;

        let mode = {
            let mut store = self
                .profile_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            store.save_active(&merged)?;
            if store.active_path() == store.shared_path() {
                NetworkProfileMode::InheritShared
            } else {
                NetworkProfileMode::AppOverride
            }
        };
        {
            let mut active = self
                .active_profile
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *active = merged.clone();
        }
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.network = profile_to_network_settings(&merged, mode);
        }
        notify_wake(&self.config.on_wake);
        Ok(applied_count)
    }

    /// 从用户指定 URL 异步导入镜像规则集并更新当前档案（仅允许合法 `http://` / `https://` URL）。
    pub fn import_mirror_rules_from_url_async(&self, url: String) {
        let Some(safe_url) = sanitize_external_http_url(&url) else {
            {
                let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
                guard.network.connectivity_status = Some(String::from(
                    "Invalid rules URL: only http:// and https:// links are allowed",
                ));
            }
            notify_wake(&self.config.on_wake);
            return;
        };
        let backend = Arc::clone(&self.backend);
        let shared = Arc::clone(&self.shared);
        let profile_store = Arc::clone(&self.profile_store);
        let active_profile = Arc::clone(&self.active_profile);
        let profile = self.active_profile();
        let user_agent = self.config.user_agent();
        let wake = self.config.on_wake.clone();
        let worker_guard = WorkerCounterGuard::enter(Arc::clone(&self.inflight_workers));

        thread::spawn(move || {
            let _guard = worker_guard;
            match backend.fetch_rules_document(&profile, &user_agent, &safe_url) {
                Ok(raw) => match SharedNetworkProfile::import_from_str(&raw) {
                    Ok(imported) => {
                        let mut merged = profile;
                        merged.mirror_rules = imported.mirror_rules;
                        if let Err(err) = merged.validate() {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            guard.network.connectivity_status =
                                Some(format!("Imported rules invalid: {err}"));
                            notify_wake(&wake);
                            return;
                        }
                        let mode = {
                            let mut store =
                                profile_store.lock().unwrap_or_else(PoisonError::into_inner);
                            let _ = store.save_active(&merged);
                            if store.active_path() == store.shared_path() {
                                NetworkProfileMode::InheritShared
                            } else {
                                NetworkProfileMode::AppOverride
                            }
                        };
                        {
                            let mut active = active_profile
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            *active = merged.clone();
                        }
                        {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            guard.network = profile_to_network_settings(&merged, mode);
                            guard.network.connectivity_status = Some(format!(
                                "Imported {} mirror rule(s)",
                                merged.mirror_rules.len()
                            ));
                        }
                    }
                    Err(err) => {
                        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.network.connectivity_status =
                            Some(format!("Failed to parse imported rules: {err}"));
                    }
                },
                Err(err) => {
                    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.network.connectivity_status =
                        Some(format!("Failed to download rules from URL: {err}"));
                }
            }
            notify_wake(&wake);
        });
    }

    /// 将更新偏好变更同步到运行时（通道、启动自动检查、后台自动下载、退出自动交接）。
    ///
    /// - 切换通道：立即取消在途后台下载/退避、清理旧通道暂存与 `staged_ready` 并持锁回收孤儿目录后归位 `Idle`；
    /// - 关闭 `auto_download`：仅取消在途后台自动下载或退避等待，绝不打断用户手动发起的下载；
    /// - 开启 `auto_download`：清零本会话抑制，并在 `Available` 或存在更新版本时立即拉起后台下载（受 `ManagedReadOnly` 门控）。
    pub fn update_preferences(
        &self,
        channel: UpdateChannel,
        auto_check: bool,
        auto_download: bool,
        apply_on_exit: bool,
    ) {
        let mut should_cancel_active_for_channel = false;
        let mut should_cancel_bg_for_toggle_off = false;
        let mut should_trigger_bg_for_toggle_on = false;
        let mut channel_changed = false;

        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            let prev_channel = guard.updates.channel.clone();
            let prev_auto_download = guard.updates.auto_download;

            guard.updates.channel = channel.clone();
            guard.updates.auto_check = auto_check;
            guard.updates.auto_download = auto_download;
            guard.updates.apply_on_exit = apply_on_exit;

            if prev_channel != channel {
                channel_changed = true;
                guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                guard.active_download_gen = guard.active_download_gen.wrapping_add(1);
                should_cancel_active_for_channel = guard.is_background_download
                    || guard.waiting_for_retry_backoff
                    || self.coordinator.is_busy()
                    || self.inflight_workers.load(Ordering::Acquire) > 0;
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
                guard.dismissed_auto_download_version = None;
                guard.retry_exhausted_version = None;
                guard.suppress_failure_alert = false;
                guard.silent_failure_fallback_version = None;
                guard.last_check = None;
                guard.active_target_version = None;
                guard.staged_ready = None;
                guard.updates.phase =
                    if guard.install_capability == InstallCapability::ManagedReadOnly {
                        UpdatePhaseState::ExternallyManaged {
                            manager_hint: self
                                .config
                                .managed_readonly_hint
                                .clone()
                                .unwrap_or_else(|| String::from(DEFAULT_MANAGED_READONLY_HINT)),
                        }
                    } else {
                        UpdatePhaseState::Idle
                    };
            } else if prev_auto_download && !auto_download {
                if guard.is_background_download || guard.waiting_for_retry_backoff {
                    guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
                    should_cancel_bg_for_toggle_off = true;
                    guard.bg_cancel_restore_available = true;
                    let was_waiting_backoff = guard.waiting_for_retry_backoff;
                    guard.is_background_download = false;
                    if was_waiting_backoff {
                        restore_fallback_or_available_phase(&mut guard);
                    }
                }
            } else if !prev_auto_download && auto_download {
                guard.dismissed_auto_download_version = None;
                guard.retry_exhausted_version = None;
                if guard.install_capability != InstallCapability::ManagedReadOnly
                    && !self.coordinator.is_busy()
                    && !guard.waiting_for_retry_backoff
                {
                    let has_available_phase =
                        matches!(guard.updates.phase, UpdatePhaseState::Available { .. });
                    let has_newer_than_staged = guard.last_check.as_ref().is_some_and(|check| {
                        check.update_available
                            && guard.staged_ready.as_ref().is_none_or(|staged| {
                                is_strictly_newer_version(
                                    &check.target_version,
                                    &staged.target_version,
                                )
                            })
                    });
                    if has_available_phase || has_newer_than_staged {
                        should_trigger_bg_for_toggle_on = true;
                    }
                }
            }
        }

        if channel_changed {
            self.retry_cvar.notify_all();
            if should_cancel_active_for_channel || self.coordinator.is_busy() {
                let _ = self.coordinator.cancel_active();
                let _ = self.wait_for_idle(Duration::from_secs(2));
            }
            // 渠道切换后清空已验签清单内存缓存，避免往返切换命中旧渠道缓存。
            self.coordinator.invalidate_manifest_cache();
            let updates_dir = self.config.resolved_updates_dir();
            if let Ok(lock) = UpdaterProcessLock::try_acquire(&updates_dir) {
                let _ = cleanup_invalid_staged_update(&updates_dir, None, false);
                let _ = cleanup_orphan_version_dirs(&lock, &updates_dir, None);
            }
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.install_capability != InstallCapability::ManagedReadOnly {
                guard.staged_ready = None;
                guard.updates.phase = UpdatePhaseState::Idle;
            }
            drop(guard);
            notify_wake(&self.config.on_wake);
        } else if should_cancel_bg_for_toggle_off {
            self.retry_cvar.notify_all();
            let _ = self.coordinator.cancel_active();
            notify_wake(&self.config.on_wake);
        } else if should_trigger_bg_for_toggle_on {
            let _ = self.trigger_background_download();
        }
    }

    /// 当底层 [`UpdateCoordinator`] 已进入下载阶段但首个分块回调尚未到达时，
    /// 及时将 `Checking` / `Available` 过渡态推进至 `Downloading`，避免首字节前残留陈旧投影。
    fn sync_active_downloading_from_coordinator(&self) {
        if let CoordinatorPhase::Downloading { target_version, .. } = self.coordinator.phase() {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if matches!(
                guard.updates.phase,
                UpdatePhaseState::Checking | UpdatePhaseState::Available { .. }
            ) {
                let total_bytes = guard.updates.active_delta.map(|d| d.download_bytes);
                guard.active_target_version = Some(target_version.clone());
                guard.suppress_failure_alert = false;
                guard.silent_failure_fallback_version = None;
                guard.updates.phase = UpdatePhaseState::Downloading {
                    target_version,
                    downloaded_bytes: 0,
                    total_bytes,
                    bytes_per_sec: 0,
                    progress_percent: Some(0),
                    stage_detail: String::from("downloading"),
                    active_mirror_name: guard.active_mirror_name.clone(),
                    active_source_count: guard.active_source_count,
                };
            }
        }
    }

    /// 将运行时权威状态投影同步至 [`SettingsViewState`]（保留用户尚未保存的网络草稿编辑）。
    pub fn sync_to_settings(&self, view_state: &mut SettingsViewState) {
        self.sync_active_downloading_from_coordinator();
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);

        // 同步更新状态（保留用户 UI 折叠与输入框缓冲状态，使用 `mem::take` 避免冗余克隆）
        let prev_notes_expanded = view_state.updates_runtime.release_notes_expanded;
        let prev_manual_expanded = view_state.updates_runtime.manual_download_expanded;
        let prev_local_path = std::mem::take(&mut view_state.updates_runtime.local_package_path);
        let prev_local_sha = std::mem::take(&mut view_state.updates_runtime.local_package_sha256);

        view_state.updates_runtime = guard.updates.clone();
        if let Some(ref last_check) = guard.last_check {
            let formatted = format_updater_timestamp(&last_check.published_at);
            view_state.updates_runtime.last_checked_display = Some(formatted.clone());
            if let UpdatePhaseState::Available {
                ref mut published_date,
                ..
            } = view_state.updates_runtime.phase
            {
                *published_date = Some(formatted);
            }
        }
        view_state.updates_runtime.release_notes_expanded = prev_notes_expanded;
        if prev_manual_expanded.is_some() {
            view_state.updates_runtime.manual_download_expanded = prev_manual_expanded;
        }
        view_state.updates_runtime.local_package_path = prev_local_path;
        view_state.updates_runtime.local_package_sha256 = prev_local_sha;

        // 同步网络状态：若用户正在编辑未保存草稿，仅同步测速、连通性与系统代理探测结果
        if view_state.network_draft.is_dirty {
            view_state.network_draft.probing_all = guard.network.probing_all;
            view_state.network_draft.connectivity_status =
                guard.network.connectivity_status.clone();
            view_state.network_draft.connectivity_detail =
                guard.network.connectivity_detail.clone();
            view_state.network_draft.connectivity_level = guard.network.connectivity_level;
            view_state.network_draft.proxy.detected_system_proxy =
                guard.network.proxy.detected_system_proxy.clone();
            apply_probe_overrides(&mut view_state.network_draft, &guard.probe_overrides);
        } else {
            view_state.network_draft = guard.network.clone();
        }
    }

    /// 获取当前面向 `UpdateBanner` 的纯数据状态快照。
    #[must_use]
    pub fn banner_snapshot(&self) -> UpdateBannerSnapshot {
        self.sync_active_downloading_from_coordinator();
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        project_banner_snapshot_with_context(
            &guard.updates,
            guard.suppress_failure_alert,
            guard.is_background_download || guard.waiting_for_retry_backoff,
            guard.staged_ready.as_ref(),
        )
    }

    /// 获取当前面向 `UpdateStatusBadge` 的纯数据状态快照。
    #[must_use]
    pub fn badge_snapshot(&self) -> UpdateStatusBadgeSnapshot {
        self.sync_active_downloading_from_coordinator();
        let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        project_badge_snapshot_with_context(
            &guard.updates,
            guard.suppress_failure_alert,
            guard.silent_failure_fallback_version.as_deref(),
        )
    }

    /// 等待所有后台工作线程完成（主要用于集成测试确定性同步）。
    pub fn wait_for_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.inflight_workers.load(Ordering::Acquire) == 0 && !self.coordinator.is_busy() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.inflight_workers.load(Ordering::Acquire) == 0 && !self.coordinator.is_busy()
    }

    fn build_incremental_request(&self) -> IncrementalUpdateRequest {
        let channel = {
            let guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            map_update_channel_to_release_channel(&guard.updates.channel)
        };
        let updates_dir = self.config.resolved_updates_dir();
        let discovery_high_water_path = Some(updates_dir.join(DISCOVERY_HIGH_WATER_FILENAME));
        IncrementalUpdateRequest {
            target_platform: self.config.resolved_target_platform(),
            asset_base_url: self.config.resolved_asset_base_url(),
            manifest_url_override: self.config.manifest_url_override.clone(),
            current_version: self.config.current_version.clone(),
            app_dir: self.config.resolved_app_dir(),
            updates_dir,
            updater_binary: self.config.resolved_updater_binary(),
            relaunch_exe: self.config.resolved_relaunch_exe(),
            signature_verifier: self.config.signature_verifier.clone(),
            full_package_fallback: None,
            max_concurrent_downloads: self.config.max_concurrent_downloads,
            max_connections_per_file: self.config.max_connections_per_file,
            concurrency: None,
            github_repo: self.config.resolved_github_repo(),
            channel,
            channel_index_urls: self.config.channel_index_urls.clone(),
            discovery_high_water_path,
        }
    }
}

impl Drop for AppUpdaterRuntime {
    fn drop(&mut self) {
        {
            let mut guard = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
            guard.auto_check_retry_pending = false;
            guard.auto_check_retry_gen = guard.auto_check_retry_gen.wrapping_add(1);
            guard.backoff_generation = guard.backoff_generation.wrapping_add(1);
        }
        self.auto_check_retry_cvar.notify_all();
        self.retry_cvar.notify_all();
    }
}

/// 需要宿主平台壳层配合执行的边界动作（剪贴板、系统浏览器、原生文件框、应用退出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeHostAction {
    /// 将指定链接写入系统剪贴板。
    CopyToClipboard(String),
    /// 使用系统默认浏览器打开指定 URL。
    OpenExternalUrl(String),
    /// 弹出系统文件选择框以选择本地离线安装包。
    BrowseLocalPackageFile,
    /// 弹出系统文件选择框以导入外部网络档案。
    ImportNetworkProfileFile,
    /// 弹出系统保存对话框以导出脱敏网络档案 TOML。
    ExportNetworkProfileFile {
        /// 已脱敏的 TOML 文本内容。
        suggested_toml: String,
    },
    /// 已成功拉起外部更新器，宿主应立即优雅退出整个主进程。
    ///
    /// 多窗口宿主应调用 `AppContext::exit_app()`（发出 `WindowCommand::ExitApp`）而非单窗
    /// `WindowCommand::Close`，确保关闭全部标准窗/浮窗并注销托管系统托盘，避免外部更新器
    /// 等待主进程 PID 退出时超时卡死。
    RequestAppExitAfterHandoff(ExternalUpdaterLaunchPlan),
}

/// [`UpdateSettingsBridge::handle_event`] 的分发结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeEventOutcome {
    /// 事件已由更新/网络桥接器内部消费处理。
    Handled,
    /// 非更新/网络事件，交由宿主常规设置归约流程处理。
    Ignored,
    /// 已完成内部状态处理，并请求宿主执行特定平台动作。
    HostAction(BridgeHostAction),
}

/// 面向 `unbound-settings` 的统一事件桥接器。
///
/// 宿主在事件循环中直接将 [`SettingsEvent`] 交给 [`UpdateSettingsBridge::handle_event`]，
/// 并在渲染前调用 [`UpdateSettingsBridge::sync`] 即可零样板打通全部 `Network*` 与 `Update*` 事件。
#[derive(Debug, Clone)]
pub struct UpdateSettingsBridge {
    runtime: Arc<AppUpdaterRuntime>,
}

impl UpdateSettingsBridge {
    /// 使用 [`AppUpdaterRuntime`] 构造设置事件桥接器。
    #[must_use]
    pub fn new(runtime: Arc<AppUpdaterRuntime>) -> Self {
        Self { runtime }
    }

    /// 便捷构造：直接通过 [`AppUpdaterConfig`] 初始化运行时与桥接器。
    pub fn from_config(config: AppUpdaterConfig) -> UpdaterResult<Self> {
        let runtime = Arc::new(AppUpdaterRuntime::new(config)?);
        Ok(Self::new(runtime))
    }

    /// 便捷构造：以延迟水合模式初始化运行时与桥接器（构造期零磁盘 I/O）。
    pub fn from_config_deferred(config: AppUpdaterConfig) -> UpdaterResult<Self> {
        let runtime = Arc::new(AppUpdaterRuntime::new_deferred(config)?);
        Ok(Self::new(runtime))
    }

    /// 返回底层 [`AppUpdaterRuntime`] 引用。
    #[must_use]
    pub fn runtime(&self) -> &Arc<AppUpdaterRuntime> {
        &self.runtime
    }

    /// 返回当前生效的共享网络档案快照（代理、超时、镜像与下载并发策略）。
    #[must_use]
    pub fn active_profile(&self) -> SharedNetworkProfile {
        self.runtime.active_profile()
    }

    /// 基于当前设置中心的网络与代理档案构造统一 [`MirrorHttpClient`]。
    pub fn build_http_client(&self, user_agent: Option<&str>) -> UpdaterResult<MirrorHttpClient> {
        self.runtime.build_http_client(user_agent)
    }

    /// 构造绑定当前设置中心网络与代理配置的 [`crate::UnifiedDownloadClient`]。
    pub fn build_download_client(&self) -> UpdaterResult<crate::UnifiedDownloadClient> {
        self.runtime.build_download_client()
    }

    /// 在后台线程中幂等执行冷启动磁盘状态水合。
    pub fn hydrate_in_background(&self) -> bool {
        self.runtime.hydrate_in_background()
    }

    /// 启动阶段按 `auto_check` 触发一次自动更新检查。
    pub fn maybe_trigger_startup_auto_check(&self) -> bool {
        self.runtime.maybe_trigger_startup_auto_check()
    }

    /// 应用退出钩子：交接已暂存待应用的更新事务。
    pub fn on_exit(&self) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
        self.runtime.on_exit()
    }

    /// 将最新运行时状态同步投影至 [`SettingsViewState`]。
    pub fn sync(&self, view_state: &mut SettingsViewState) {
        self.runtime.sync_to_settings(view_state);
    }

    /// 获取当前 `UpdateBanner` 纯数据状态快照。
    #[must_use]
    pub fn banner_snapshot(&self) -> UpdateBannerSnapshot {
        self.runtime.banner_snapshot()
    }

    /// 获取当前 `UpdateStatusBadge` 纯数据状态快照。
    #[must_use]
    pub fn badge_snapshot(&self) -> UpdateStatusBadgeSnapshot {
        self.runtime.badge_snapshot()
    }

    /// 返回当前是否正在执行后台静默自动下载（含退避等待期）。
    #[must_use]
    pub fn is_background_download(&self) -> bool {
        self.runtime.is_background_download()
    }

    /// 返回经防抖后的主导下载源名称（直连原站或空闲时为 `None`）。
    #[must_use]
    pub fn active_mirror_name(&self) -> Option<String> {
        self.runtime.active_mirror_name()
    }

    /// 返回当前活跃传输源数量（直连原站计为独立源；非下载或未统计时为 `None`）。
    #[must_use]
    pub fn active_source_count(&self) -> Option<usize> {
        self.runtime.active_source_count()
    }

    /// 返回最近一次分层连通性自检的结构化诊断（含面向用户摘要与可复制技术详情）。
    #[must_use]
    pub fn last_connectivity_diagnostic(&self) -> Option<ConnectivityDiagnostic> {
        self.runtime.last_connectivity_diagnostic()
    }

    /// 返回面向设置界面的多源/多版本内置镜像预设库。
    #[must_use]
    pub fn mirror_source_presets(&self) -> Vec<MirrorSourcePreset> {
        UrlMirrorRule::multi_source_presets()
    }

    /// 基于预设 ID 一键构造不冲突的新镜像规则，写入草稿并标记 `is_dirty = true`。
    pub fn add_mirror_rule_from_preset(
        &self,
        preset_id: &str,
        view_state: &mut SettingsViewState,
    ) -> UpdaterResult<UrlMirrorRule> {
        let preset = UrlMirrorRule::preset_by_id(preset_id).ok_or_else(|| {
            UpdaterError::InvalidConfig(format!("unknown mirror preset id `{preset_id}`"))
        })?;
        let existing_ids: HashSet<String> = view_state
            .network_draft
            .mirror_rules
            .iter()
            .map(|r| r.id.clone())
            .collect();
        let next_priority = next_rule_priority(&view_state.network_draft.mirror_rules);
        let rule = preset.instantiate_rule(&existing_ids, next_priority);
        self.add_custom_mirror_rule(rule, view_state)
    }

    /// 向当前设置草稿新增一条自定义镜像规则（自动保证 ID 唯一并记录完整重写模式）。
    pub fn add_custom_mirror_rule(
        &self,
        mut rule: UrlMirrorRule,
        view_state: &mut SettingsViewState,
    ) -> UpdaterResult<UrlMirrorRule> {
        if rule.id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(String::from(
                "mirror rule id must not be empty",
            )));
        }
        let existing_ids: HashSet<String> = view_state
            .network_draft
            .mirror_rules
            .iter()
            .map(|r| r.id.clone())
            .collect();
        if existing_ids.contains(&rule.id) {
            let base = rule.id.clone();
            let mut suffix = 2u32;
            loop {
                let candidate = format!("{base}-{suffix}");
                if !existing_ids.contains(&candidate) {
                    rule.id = candidate;
                    break;
                }
                suffix = suffix.saturating_add(1);
            }
        }
        if rule.priority <= 0 {
            rule.priority = next_rule_priority(&view_state.network_draft.mirror_rules);
        }
        view_state
            .network_draft
            .mirror_rules
            .push(rule_to_mirror_view(&rule));
        view_state.network_draft.is_dirty = true;
        Ok(rule)
    }

    /// 按规则 ID 局部编辑镜像规则的名称、匹配域名、重写模式、目标地址/模板及开关，返回更新后的完整规则。
    pub fn edit_mirror_rule(
        &self,
        rule_id: &str,
        patch: MirrorRulePatch,
        view_state: &mut SettingsViewState,
    ) -> UpdaterResult<UrlMirrorRule> {
        let Some(view) = view_state
            .network_draft
            .mirror_rules
            .iter_mut()
            .find(|r| r.id == rule_id)
        else {
            return Err(UpdaterError::InvalidConfig(format!(
                "mirror rule `{rule_id}` not found"
            )));
        };

        let mut rule = self.runtime.resolve_mirror_rule_from_view(view);
        if let Some(name) = patch.name {
            rule.name = name;
        }
        if let Some(enabled) = patch.enabled {
            rule.enabled = enabled;
        }
        if let Some(mode) = patch.mode {
            rule.mode = mode;
        }
        if let Some(match_patterns) = patch.match_patterns {
            rule.match_patterns = match_patterns;
        }
        if let Some(target) = patch.target {
            rule.target = target;
        }
        if let Some(bypass_proxy) = patch.bypass_proxy {
            rule.bypass_proxy = bypass_proxy;
        }
        if let Some(fallback_to_origin) = patch.fallback_to_origin {
            rule.fallback_to_origin = fallback_to_origin;
        }

        *view = rule_to_mirror_view(&rule);
        view_state.network_draft.is_dirty = true;
        Ok(rule)
    }

    /// 查询当前草稿中指定镜像规则的完整重写模式（准确区分 `PrefixWrap` / `HostReplace` / `PathTemplate`）。
    #[must_use]
    pub fn mirror_rule_mode(
        &self,
        rule_id: &str,
        view_state: &SettingsViewState,
    ) -> Option<MirrorRuleMode> {
        let view = view_state
            .network_draft
            .mirror_rules
            .iter()
            .find(|r| r.id == rule_id)?;
        Some(self.runtime.resolve_mirror_rule_from_view(view).mode)
    }

    /// 严格校验单条镜像规则（名称/匹配域名/重写模式/目标地址或路径模板）。
    pub fn validate_mirror_rule(
        &self,
        rule: &UrlMirrorRule,
    ) -> Result<(), MirrorRuleValidationError> {
        rule.validate()
    }

    /// 校验当前草稿中指定 ID 的镜像规则，返回可供设置页展示的结构化错误。
    pub fn validate_mirror_rule_in_draft(
        &self,
        rule_id: &str,
        view_state: &SettingsViewState,
    ) -> Result<(), MirrorRuleValidationError> {
        let Some(view) = view_state
            .network_draft
            .mirror_rules
            .iter()
            .find(|r| r.id == rule_id)
        else {
            return Err(MirrorRuleValidationError::with_detail(
                MirrorRuleValidationField::Name,
                MirrorRuleValidationCode::InvalidTargetUrl,
                format!("Mirror rule `{rule_id}` does not exist."),
                rule_id,
            ));
        };
        let rule = self.runtime.resolve_mirror_rule_from_view(view);
        rule.validate()
    }

    /// 批量校验网络设置草稿中的全部镜像规则并返回 `(rule_id, error)` 列表。
    #[must_use]
    pub fn validate_network_draft(
        &self,
        draft: &NetworkSettingsState,
    ) -> Vec<(String, MirrorRuleValidationError)> {
        self.runtime.validate_network_draft(draft)
    }

    /// 对指定规则执行纯内存重写预览（未传 `sample_url` 时自动使用规则默认探针 URL）。
    pub fn preview_mirror_rewrite(
        &self,
        rule: &UrlMirrorRule,
        sample_url: Option<&str>,
    ) -> Result<String, MirrorRuleValidationError> {
        let fallback_sample;
        let sample = match sample_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => explicit,
            None => {
                fallback_sample = rule
                    .default_probe_origin_url()
                    .map(String::from)
                    .unwrap_or_else(|| {
                        String::from(
                            "https://github.com/unbound-ui/unbound-ui/releases/download/v1.0.0/app.zip",
                        )
                    });
                &fallback_sample
            }
        };
        rule.preview_rewrite_checked(sample)
    }

    /// 对当前草稿中指定 ID 的规则执行实时重写预览，失败时返回结构化校验错误。
    pub fn preview_mirror_rule_in_draft(
        &self,
        rule_id: &str,
        sample_url: Option<&str>,
        view_state: &SettingsViewState,
    ) -> Result<String, MirrorRuleValidationError> {
        let Some(view) = view_state
            .network_draft
            .mirror_rules
            .iter()
            .find(|r| r.id == rule_id)
        else {
            return Err(MirrorRuleValidationError::with_detail(
                MirrorRuleValidationField::Name,
                MirrorRuleValidationCode::InvalidTargetUrl,
                format!("Mirror rule `{rule_id}` does not exist."),
                rule_id,
            ));
        };
        let rule = self.runtime.resolve_mirror_rule_from_view(view);
        self.preview_mirror_rewrite(&rule, sample_url)
    }

    /// 从当前草稿中移除指定 ID 的镜像规则并写入撤销槽位（供设置页提供防误删撤销）。
    pub fn remove_mirror_rule(
        &self,
        rule_id: &str,
        view_state: &mut SettingsViewState,
    ) -> Option<DeletedMirrorRuleSnapshot> {
        let idx = view_state
            .network_draft
            .mirror_rules
            .iter()
            .position(|r| r.id == rule_id)?;
        let view = view_state.network_draft.mirror_rules.remove(idx);
        let rule = self.runtime.resolve_mirror_rule_from_view(&view);
        let snapshot = DeletedMirrorRuleSnapshot {
            rule,
            original_index: idx,
        };
        {
            let mut guard = self
                .runtime
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.last_deleted_mirror = Some(snapshot.clone());
        }
        resequence_mirror_view_priorities(&mut view_state.network_draft.mirror_rules);
        view_state.network_draft.is_dirty = true;
        Some(snapshot)
    }

    /// 撤销最近一次删除的镜像规则，将其恢复至原始索引位置并重新编号优先级。
    pub fn undo_remove_mirror_rule(
        &self,
        view_state: &mut SettingsViewState,
    ) -> Option<UrlMirrorRule> {
        let snapshot = {
            let mut guard = self
                .runtime
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.last_deleted_mirror.take()?
        };
        let insert_idx = snapshot
            .original_index
            .min(view_state.network_draft.mirror_rules.len());
        view_state
            .network_draft
            .mirror_rules
            .insert(insert_idx, rule_to_mirror_view(&snapshot.rule));
        resequence_mirror_view_priorities(&mut view_state.network_draft.mirror_rules);
        view_state.network_draft.is_dirty = true;
        Some(snapshot.rule)
    }

    /// 查询当前是否存在可撤销恢复的最近删除镜像规则快照。
    #[must_use]
    pub fn last_deleted_mirror_rule(&self) -> Option<DeletedMirrorRuleSnapshot> {
        let guard = self
            .runtime
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.last_deleted_mirror.clone()
    }

    /// 统一处理全部 `SettingsEvent::Network*` 与 `SettingsEvent::Update*` 事件。
    pub fn handle_event(
        &self,
        event: &SettingsEvent,
        store: &mut SettingsStore,
        view_state: &mut SettingsViewState,
    ) -> BridgeEventOutcome {
        match event {
            // ── 更新模块：纯内存偏好、重置回推与折叠状态 ──
            SettingsEvent::UpdateSettingsChanged {
                channel,
                auto_check,
                auto_download,
                apply_on_exit,
            } => {
                apply_event(store, view_state, event);
                self.runtime.update_preferences(
                    channel.clone(),
                    *auto_check,
                    *auto_download,
                    *apply_on_exit,
                );
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::ResetRequested(None)
            | SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Updates))
            | SettingsEvent::ResetAllConfirmed => {
                apply_event(store, view_state, event);
                let defaults = UpdateSettingsState::default();
                self.runtime.update_preferences(
                    defaults.channel,
                    defaults.auto_check,
                    defaults.auto_download,
                    defaults.apply_on_exit,
                );
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::ResetDomainConfirmed(domain)
                if domain == BuiltinSettingsModule::Updates.id() =>
            {
                apply_event(store, view_state, event);
                let defaults = UpdateSettingsState::default();
                self.runtime.update_preferences(
                    defaults.channel,
                    defaults.auto_check,
                    defaults.auto_download,
                    defaults.apply_on_exit,
                );
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::DeclarativeItemResetRequested(key) if key.starts_with("updates.") => {
                apply_event(store, view_state, event);
                let updates = &store.builtin().updates;
                self.runtime.update_preferences(
                    updates.channel.clone(),
                    updates.auto_check,
                    updates.auto_download,
                    updates.apply_on_exit,
                );
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateReleaseNotesToggled(_)
            | SettingsEvent::UpdateManualDownloadToggled(_)
            | SettingsEvent::UpdateLocalPackagePathChanged(_)
            | SettingsEvent::UpdateLocalPackageSha256Changed(_) => {
                apply_event(store, view_state, event);
                BridgeEventOutcome::Handled
            }

            // ── 更新模块：异步操作意图 ──
            SettingsEvent::UpdateCheckRequested => {
                let _ = self.runtime.check_for_updates();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateDownloadRequested => {
                let _ = self.runtime.download_update();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdatePauseRequested => {
                let _ = self.runtime.pause_download();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateResumeRequested => {
                let _ = self.runtime.resume_download();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateCancelConfirmRequested => {
                apply_event(store, view_state, event);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateCancelRequested | SettingsEvent::UpdateCancelConfirmed => {
                apply_event(store, view_state, event);
                let _ = self.runtime.cancel_active();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::UpdateRestartNowRequested => match self.runtime.commit_and_restart() {
                Ok(plan) => BridgeEventOutcome::HostAction(
                    BridgeHostAction::RequestAppExitAfterHandoff(plan),
                ),
                Err(err) => {
                    record_runtime_failure_with_context(
                        &self.runtime.shared,
                        &err,
                        false,
                        false,
                        0,
                        None,
                        None,
                    );
                    self.runtime.sync_to_settings(view_state);
                    BridgeEventOutcome::Handled
                }
            },
            SettingsEvent::UpdateCopyDownloadLinkRequested(url) => {
                BridgeEventOutcome::HostAction(BridgeHostAction::CopyToClipboard(url.clone()))
            }
            SettingsEvent::UpdateOpenDownloadLinkRequested(url) => {
                if let Some(safe_url) = sanitize_external_http_url(url) {
                    BridgeEventOutcome::HostAction(BridgeHostAction::OpenExternalUrl(safe_url))
                } else {
                    record_runtime_failure_with_context(
                        &self.runtime.shared,
                        &UpdaterError::InvalidUrl(String::from(
                            "external download link must use http:// or https://",
                        )),
                        false,
                        false,
                        0,
                        None,
                        None,
                    );
                    self.runtime.sync_to_settings(view_state);
                    BridgeEventOutcome::Handled
                }
            }
            SettingsEvent::UpdateBrowseLocalPackageRequested => {
                BridgeEventOutcome::HostAction(BridgeHostAction::BrowseLocalPackageFile)
            }
            SettingsEvent::UpdateInstallLocalPackageRequested {
                path,
                expected_sha256,
            } => {
                let trimmed = path.trim();
                if trimmed.is_empty() {
                    record_runtime_failure_with_context(
                        &self.runtime.shared,
                        &UpdaterError::InvalidConfig(String::from(
                            "local package path must not be empty",
                        )),
                        false,
                        false,
                        0,
                        None,
                        None,
                    );
                } else {
                    let _ = self
                        .runtime
                        .stage_local_package(PathBuf::from(trimmed), expected_sha256.clone());
                }
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }

            // ── 网络模块：纯内存草稿归约（仅在显式保存时同步至 live SettingsStore）──
            SettingsEvent::NetworkProfileModeChanged(mode) => {
                let mut loaded = self.runtime.set_network_profile_mode(*mode);
                loaded.is_dirty = true;
                view_state.network_draft = loaded;
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkSettingsDraftChanged(_)
            | SettingsEvent::MirrorRuleReordered { .. }
            | SettingsEvent::MirrorRulesSortedByLatency => {
                apply_event(store, view_state, event);
                BridgeEventOutcome::Handled
            }

            // ── 网络模块：异步操作意图 ──
            SettingsEvent::NetworkSaveRequested => {
                match self
                    .runtime
                    .save_network_settings(&view_state.network_draft)
                {
                    Ok(()) => {
                        view_state.network_draft.is_dirty = false;
                        store_sync_network_section(store, &view_state.network_draft);
                        self.runtime.sync_to_settings(view_state);
                    }
                    Err(err) => {
                        view_state.network_draft.connectivity_status =
                            Some(format!("Failed to save network profile: {err}"));
                    }
                }
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkDiscardDraftRequested => {
                view_state.network_draft = self.runtime.discard_network_draft();
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkDetectSystemProxyRequested => {
                self.runtime.detect_system_proxy_async();
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkTestConnectivityRequested => {
                self.runtime.test_connectivity_async();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkProbeMirrorsRequested => {
                self.runtime.probe_all_mirrors_async();
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkProbeSingleMirrorRequested(rule_id) => {
                self.runtime.probe_single_mirror_async(rule_id.clone());
                self.runtime.sync_to_settings(view_state);
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkImportProfileRequested => {
                BridgeEventOutcome::HostAction(BridgeHostAction::ImportNetworkProfileFile)
            }
            SettingsEvent::NetworkExportProfileRequested => {
                match self.runtime.export_network_profile_toml() {
                    Ok(suggested_toml) => {
                        BridgeEventOutcome::HostAction(BridgeHostAction::ExportNetworkProfileFile {
                            suggested_toml,
                        })
                    }
                    Err(err) => {
                        view_state.network_draft.connectivity_status =
                            Some(format!("Failed to export network profile: {err}"));
                        BridgeEventOutcome::Handled
                    }
                }
            }
            SettingsEvent::NetworkImportRulesFromUrlRequested(url) => {
                self.runtime.import_mirror_rules_from_url_async(url.clone());
                BridgeEventOutcome::Handled
            }
            SettingsEvent::NetworkRestoreBuiltinMirrorsRequested => {
                match self.runtime.restore_builtin_mirrors() {
                    Ok(view) => {
                        view_state.network_draft = view;
                        store_sync_network_section(store, &view_state.network_draft);
                    }
                    Err(err) => {
                        view_state.network_draft.connectivity_status =
                            Some(format!("Failed to restore builtin mirrors: {err}"));
                    }
                }
                BridgeEventOutcome::Handled
            }

            _ => BridgeEventOutcome::Ignored,
        }
    }
}

struct WorkerCounterGuard {
    counter: Arc<AtomicUsize>,
}

impl WorkerCounterGuard {
    fn enter(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self { counter }
    }
}

impl Drop for WorkerCounterGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 在尝试非阻塞获取跨进程锁的前提下执行同源 5 步快速完整性校验：
/// - 拿锁成功时在持锁状态下执行失效清理，并返回 `(outcome, Some(lock))`；
/// - 拿锁失败（另一实例正处于写入窗口）时仅执行只读校验，严禁删除任何磁盘文件。
fn validate_staged_with_optional_lock(
    updates_dir: &Path,
    current_version: &str,
    expected_channel: &UpdateChannel,
    now_unix_secs: u64,
) -> (StagedValidationOutcome, Option<UpdaterProcessLock>) {
    if let Ok(lock) = UpdaterProcessLock::try_acquire(updates_dir) {
        let (outcome, _cleanup) = validate_and_cleanup_staged_update(
            updates_dir,
            current_version,
            expected_channel,
            now_unix_secs,
        );
        (outcome, Some(lock))
    } else {
        let outcome = validate_staged_update(
            updates_dir,
            current_version,
            expected_channel,
            now_unix_secs,
        );
        (outcome, None)
    }
}

/// 读取当前 `updates/pending-update.json` 原始字节快照（不存在时返回 `None`），
/// 供 `StagedMeta::write_from_handoff` 失败时原子回滚恢复旧保底交接文件。
fn snapshot_pending_handoff_bytes(updates_dir: &Path) -> Option<Vec<u8>> {
    let path = PendingUpdateHandoff::file_path(updates_dir);
    std::fs::read(&path).ok()
}

/// 在 `StagedMeta::write_from_handoff` 失败后，清理本次失败的新版本暂存目录，
/// 并原子还原旧 `pending-update.json`。
///
/// 返回 `true` 表示磁盘状态已与既有 `staged_ready` 保持一致（存在旧快照且还原成功）；
/// 返回 `false` 表示不存在旧快照或还原失败（调用方应清空内存 `staged_ready` 避免假就绪态）。
fn rollback_failed_meta_write(
    updates_dir: &Path,
    previous_pending_bytes: Option<&[u8]>,
    failed_handoff: &PendingUpdateHandoff,
    preserve_version: Option<&str>,
) -> bool {
    let should_remove_failed_staging = preserve_version
        .map(str::trim)
        .is_none_or(|keep| keep != failed_handoff.target_version.trim());
    if should_remove_failed_staging {
        let failed_staging_dir = version_staging_dir(updates_dir, &failed_handoff.target_version);
        if failed_staging_dir.exists() {
            let _ = std::fs::remove_dir_all(&failed_staging_dir);
        }
    }

    let pending_path = PendingUpdateHandoff::file_path(updates_dir);
    match previous_pending_bytes {
        Some(prev_bytes) => write_file_atomic_private(&pending_path, prev_bytes).is_ok(),
        None => {
            let _ = std::fs::remove_file(&pending_path);
            false
        }
    }
}

fn notify_wake(wake: &Option<Arc<dyn Fn() + Send + Sync>>) {
    if let Some(cb) = wake {
        cb();
    }
}

struct DownloadWorkerContext {
    coordinator: Arc<UpdateCoordinator>,
    backend: Arc<dyn UpdaterBackend>,
    shared: Arc<Mutex<RuntimeSharedState>>,
    retry_cvar: Arc<Condvar>,
    profile: SharedNetworkProfile,
    req: IncrementalUpdateRequest,
    user_agent: String,
    capability: InstallCapability,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    is_background: bool,
    retry_delays: Vec<Duration>,
    expected_gen: u64,
    worker_gen: u64,
    expected_channel: UpdateChannel,
    target_version_hint: Option<String>,
}

fn run_download_worker(ctx: DownloadWorkerContext) {
    let mut attempt: usize = 0;

    loop {
        // 每轮尝试前检查退避代数、工作代际、开关与通道是否已被外部动作失效。
        {
            let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
            let superseded = guard.active_download_gen != ctx.worker_gen;
            let aborted = superseded
                || guard.backoff_generation != ctx.expected_gen
                || guard.updates.channel != ctx.expected_channel
                || (ctx.is_background && !guard.updates.auto_download);
            if aborted {
                let should_wake = if superseded {
                    false
                } else {
                    let restore_avail = std::mem::take(&mut guard.bg_cancel_restore_available);
                    guard.is_background_download = false;
                    if restore_avail {
                        restore_fallback_or_available_phase(&mut guard);
                    }
                    true
                };
                drop(guard);
                if should_wake {
                    notify_wake(&ctx.wake);
                }
                return;
            }
        }

        // 1. 尝试获取 OS 级跨进程非阻塞独占文件锁（updates/.updater.lock）。
        let lock = match UpdaterProcessLock::try_acquire(&ctx.req.updates_dir) {
            Ok(lock) => lock,
            Err(lock_err) => {
                if ctx.is_background && lock_err.is_locked_by_other_instance() {
                    // 后台自动下载拿锁失败：静默跳过，不报错、不消耗退避次数。
                    let should_wake = {
                        let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                        if guard.active_download_gen != ctx.worker_gen {
                            false
                        } else {
                            guard.is_background_download = false;
                            restore_fallback_or_available_phase(&mut guard);
                            true
                        }
                    };
                    if should_wake {
                        notify_wake(&ctx.wake);
                    }
                    return;
                }
                let err = map_manual_lock_error(lock_err);
                let is_current_worker = {
                    let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if guard.active_download_gen != ctx.worker_gen {
                        false
                    } else {
                        guard.is_background_download = false;
                        true
                    }
                };
                if is_current_worker {
                    record_runtime_failure_with_context(
                        &ctx.shared,
                        &err,
                        false,
                        false,
                        0,
                        None,
                        None,
                    );
                    notify_wake(&ctx.wake);
                }
                return;
            }
        };

        // 2. 构造制品拉取器。
        let fetcher = match ctx.backend.build_fetcher(&ctx.profile, &ctx.user_agent) {
            Ok(f) => f,
            Err(err) => {
                drop(lock);
                handle_download_attempt_failure(&ctx, &err, attempt, false, 0, None);
                notify_wake(&ctx.wake);
                return;
            }
        };

        // 3. 在上游覆写 pending-update.json 前备份旧字节快照，执行增量下载、校验与隔离暂存。
        let previous_pending_bytes = snapshot_pending_handoff_bytes(&ctx.req.updates_dir);
        match ctx
            .coordinator
            .stage_incremental_update(fetcher.as_ref(), &ctx.req, None)
        {
            Ok(report) => {
                // 若下载期间用户已切换通道或已被新任务接管，放弃旧产物不覆写状态。
                let still_active = {
                    let guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.updates.channel == ctx.expected_channel
                        && guard.active_download_gen == ctx.worker_gen
                };
                if !still_active {
                    let _ = cleanup_invalid_staged_update(
                        &ctx.req.updates_dir,
                        Some(&report.handoff),
                        false,
                    );
                    drop(lock);
                    notify_wake(&ctx.wake);
                    return;
                }

                // 原子落盘 updates/staged-meta.json（含 channel + target_version + file_sizes）；
                // 若落盘失败则原子回滚旧 pending-update.json 并清理本次失败暂存目录，维系影子保底磁盘一致性。
                if let Err(meta_err) = ctx.backend.write_staged_meta(
                    &ctx.req.updates_dir,
                    &ctx.expected_channel,
                    &report.handoff,
                ) {
                    let preserve_version = {
                        let guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                        guard
                            .staged_ready
                            .as_ref()
                            .map(|s| s.target_version.clone())
                    };
                    let restored = rollback_failed_meta_write(
                        &ctx.req.updates_dir,
                        previous_pending_bytes.as_deref(),
                        &report.handoff,
                        preserve_version.as_deref(),
                    );
                    if !restored {
                        let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                        if guard.active_download_gen == ctx.worker_gen {
                            guard.staged_ready = None;
                        }
                    }
                    drop(lock);
                    handle_download_attempt_failure(&ctx, &meta_err, attempt, false, 0, None);
                    notify_wake(&ctx.wake);
                    return;
                }

                let requires_elevation =
                    report.handoff.requires_elevation || ctx.capability.requires_elevation();
                // 先原子升级 staged_ready 至新版本，再在持锁条件下清理旧版本 staging/* 与 downloads/*。
                {
                    let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.is_background_download = false;
                    guard.bg_cancel_restore_available = false;
                    guard.suppress_failure_alert = false;
                    guard.silent_failure_fallback_version = None;
                    guard.retry_exhausted_version = None;
                    guard.staged_ready = Some(StagedReadyRecord {
                        target_version: report.target_version.clone(),
                        requires_elevation,
                        channel: ctx.expected_channel.clone(),
                    });
                    guard.updates.active_delta = Some(map_delta_metrics(&report.delta));
                    guard.updates.staged_verification_level = UpdateVerificationLevel::Verified;
                    guard.active_target_version = Some(report.target_version.clone());
                    guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                        target_version: report.target_version.clone(),
                        requires_elevation,
                    };
                }
                let _ = cleanup_orphan_version_dirs(
                    &lock,
                    &ctx.req.updates_dir,
                    Some(report.target_version.as_str()),
                );
                drop(lock);
                notify_wake(&ctx.wake);
                return;
            }
            Err(UpdaterError::Paused) => {
                drop(lock);
                let is_current_worker = {
                    let guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.active_download_gen == ctx.worker_gen
                };
                if !is_current_worker {
                    return;
                }
                sync_phase_from_coordinator(&ctx.shared, &ctx.coordinator);
                {
                    let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if guard.active_download_gen != ctx.worker_gen {
                        return;
                    }
                    guard.is_background_download = false;
                    guard.bg_cancel_restore_available = false;
                    if let Some(ver) = ctx
                        .target_version_hint
                        .clone()
                        .or_else(|| guard.active_target_version.clone())
                    {
                        guard.dismissed_auto_download_version = Some(ver);
                    }
                }
                notify_wake(&ctx.wake);
                return;
            }
            Err(UpdaterError::Cancelled) => {
                drop(lock);
                let should_wake = {
                    let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if guard.active_download_gen != ctx.worker_gen {
                        // 已被新启动的下载/暂存任务接管：旧代际线程静默退出，绝不覆写新任务状态。
                        false
                    } else {
                        let restore_avail = std::mem::take(&mut guard.bg_cancel_restore_available);
                        guard.is_background_download = false;
                        guard.suppress_failure_alert = false;
                        guard.silent_failure_fallback_version = None;
                        if guard.updates.channel != ctx.expected_channel {
                            // 通道已切换：保留由 update_preferences 设置的 Idle/ExternallyManaged 态。
                        } else if let Some(staged) = guard.staged_ready.clone() {
                            // 影子保底不变量：取消追新 v1.2 时无损回退展示 ReadyToRestart(v1.1)。
                            guard.active_target_version = Some(staged.target_version.clone());
                            guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                                target_version: staged.target_version,
                                requires_elevation: staged.requires_elevation,
                            };
                        } else if restore_avail {
                            restore_fallback_or_available_phase(&mut guard);
                        } else {
                            guard.updates.phase = UpdatePhaseState::Cancelled;
                        }
                        true
                    }
                };
                if should_wake {
                    notify_wake(&ctx.wake);
                }
                return;
            }
            Err(err) => {
                // 退避等待期间释放进程锁，避免阻塞其他实例。
                drop(lock);
                let (can_resume, coord_retry_count, coord_mirror_name) =
                    extract_coordinator_failure_context(&ctx.coordinator);

                if ctx.is_background
                    && is_retryable_auto_download_error(&err)
                    && attempt < ctx.retry_delays.len()
                {
                    let delay = ctx.retry_delays[attempt];
                    let interrupted = wait_interruptible_backoff(
                        &ctx.shared,
                        &ctx.retry_cvar,
                        ctx.expected_gen,
                        delay,
                    );
                    if interrupted {
                        let should_wake = {
                            let mut guard =
                                ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
                            if guard.active_download_gen != ctx.worker_gen {
                                false
                            } else {
                                let restore_avail =
                                    std::mem::take(&mut guard.bg_cancel_restore_available);
                                guard.is_background_download = false;
                                if restore_avail {
                                    restore_fallback_or_available_phase(&mut guard);
                                }
                                true
                            }
                        };
                        if should_wake {
                            notify_wake(&ctx.wake);
                        }
                        return;
                    }
                    attempt += 1;
                    continue;
                }

                handle_download_attempt_failure(
                    &ctx,
                    &err,
                    attempt,
                    can_resume,
                    coord_retry_count,
                    coord_mirror_name,
                );
                notify_wake(&ctx.wake);
                return;
            }
        }
    }
}

fn handle_download_attempt_failure(
    ctx: &DownloadWorkerContext,
    err: &UpdaterError,
    attempt: usize,
    can_resume: bool,
    coord_retry_count: u32,
    coord_mirror_name: Option<String>,
) {
    let total_retries = u32::try_from(attempt)
        .unwrap_or(u32::MAX)
        .saturating_add(coord_retry_count);

    if ctx.is_background {
        let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.active_download_gen != ctx.worker_gen {
            return;
        }
        guard.is_background_download = false;
        guard.bg_cancel_restore_available = false;
        let target_ver = ctx
            .target_version_hint
            .clone()
            .or_else(|| guard.active_target_version.clone());
        guard.retry_exhausted_version = target_ver.clone();

        // 若存在影子保底 staged_ready(v1.1)，追新 v1.2 失败无损回退 ReadyToRestart(v1.1)。
        if let Some(staged) = guard.staged_ready.clone() {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.active_target_version = Some(staged.target_version.clone());
            guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                target_version: staged.target_version,
                requires_elevation: staged.requires_elevation,
            };
            return;
        }
        let mirror = coord_mirror_name.or_else(|| guard.active_mirror_name.clone());
        drop(guard);
        // 无保底时进入静默失败：横幅 Hidden、侧栏徽标降级 AvailableDot，设置页保留脱敏诊断与手动重试。
        record_runtime_failure_with_context(
            &ctx.shared,
            err,
            can_resume,
            true,
            total_retries,
            mirror,
            target_ver,
        );
    } else {
        let Some(mirror) = ({
            let mut guard = ctx.shared.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.active_download_gen != ctx.worker_gen {
                None
            } else {
                guard.is_background_download = false;
                guard.bg_cancel_restore_available = false;
                Some(coord_mirror_name.or_else(|| guard.active_mirror_name.clone()))
            }
        }) else {
            return;
        };
        record_runtime_failure_with_context(
            &ctx.shared,
            err,
            can_resume,
            false,
            total_retries,
            mirror,
            None,
        );
    }
}

fn handle_check_failure(
    shared: &Arc<Mutex<RuntimeSharedState>>,
    coordinator: &UpdateCoordinator,
    err: &UpdaterError,
    is_background_check: bool,
) {
    let (_, retry_count, coord_mirror) = extract_coordinator_failure_context(coordinator);
    let fallback_mirror = {
        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(staged) = is_background_check
            .then(|| guard.staged_ready.clone())
            .flatten()
        {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.active_target_version = Some(staged.target_version.clone());
            guard.updates.phase = UpdatePhaseState::ReadyToRestart {
                target_version: staged.target_version,
                requires_elevation: staged.requires_elevation,
            };
            return;
        }
        coord_mirror.or_else(|| guard.active_mirror_name.clone())
    };
    record_runtime_failure_with_context(
        shared,
        err,
        false,
        is_background_check,
        retry_count,
        fallback_mirror,
        None,
    );
}

/// 按 `retry_delays` 执行后台自动检查的可中断有界退避等待。
///
/// 返回 `true` 表示退避到期且未被中断、应继续执行下一次重试；返回 `false` 表示不可重试、已耗尽或被主动中断。
fn wait_for_auto_check_retry(
    shared: &Arc<Mutex<RuntimeSharedState>>,
    auto_check_retry_cvar: &Condvar,
    err: &UpdaterError,
    is_background_check: bool,
    retry_delays: &[Duration],
) -> bool {
    if !is_background_check || !err.is_retryable() {
        return false;
    }
    let (delay, expected_gen) = {
        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
        if !guard.updates.auto_check || guard.auto_check_succeeded {
            return false;
        }
        let Some(&delay) = retry_delays.get(guard.auto_check_retry_attempt) else {
            return false;
        };
        guard.auto_check_retry_attempt = guard.auto_check_retry_attempt.saturating_add(1);
        guard.auto_check_retry_gen = guard.auto_check_retry_gen.wrapping_add(1);
        guard.auto_check_retry_pending = true;
        (delay, guard.auto_check_retry_gen)
    };

    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let deadline = Instant::now() + delay;
    while guard.auto_check_retry_gen == expected_gen
        && guard.updates.auto_check
        && !guard.auto_check_succeeded
    {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        let (next_guard, wait_result) = auto_check_retry_cvar
            .wait_timeout(guard, remaining)
            .unwrap_or_else(PoisonError::into_inner);
        guard = next_guard;
        if wait_result.timed_out() {
            break;
        }
    }
    let should_retry = guard.auto_check_retry_gen == expected_gen
        && guard.updates.auto_check
        && !guard.auto_check_succeeded;
    if guard.auto_check_retry_gen == expected_gen {
        guard.auto_check_retry_pending = false;
    }
    should_retry
}

fn wait_interruptible_backoff(
    shared: &Arc<Mutex<RuntimeSharedState>>,
    retry_cvar: &Condvar,
    expected_gen: u64,
    delay: Duration,
) -> bool {
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.backoff_generation != expected_gen {
        return true;
    }
    guard.waiting_for_retry_backoff = true;
    let deadline = Instant::now() + delay;
    let mut interrupted = false;

    while guard.backoff_generation == expected_gen {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        let (next_guard, wait_result) = retry_cvar
            .wait_timeout(guard, remaining)
            .unwrap_or_else(PoisonError::into_inner);
        guard = next_guard;
        if guard.backoff_generation != expected_gen {
            interrupted = true;
            break;
        }
        if wait_result.timed_out() {
            break;
        }
    }
    if guard.backoff_generation != expected_gen {
        interrupted = true;
    }
    guard.waiting_for_retry_backoff = false;
    interrupted
}

fn is_retryable_auto_download_error(err: &UpdaterError) -> bool {
    if err.is_network_related() {
        return true;
    }
    match err {
        UpdaterError::Io(io_err) | UpdaterError::CoreUpdate(UpdateError::Io(io_err)) => matches!(
            io_err.kind(),
            std::io::ErrorKind::Interrupted
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::UnexpectedEof
        ),
        _ => false,
    }
}

fn map_manual_lock_error(lock_err: UpdaterLockError) -> UpdaterError {
    match lock_err {
        UpdaterLockError::LockedByOtherInstance { .. } => UpdaterError::Handoff(String::from(
            "Another instance is currently downloading an update. Please wait and try again.",
        )),
        UpdaterLockError::Io(io_err) => UpdaterError::Io(io_err),
    }
}

fn is_strictly_newer_version(candidate: &str, baseline: &str) -> bool {
    match (SemVer::parse(candidate), SemVer::parse(baseline)) {
        (Ok(cand_sem), Ok(base_sem)) => cand_sem > base_sem,
        _ => {
            let cand = candidate.trim();
            let base = baseline.trim();
            !cand.is_empty() && cand != base
        }
    }
}

fn build_available_phase(summary: &UpdateCheckSummary) -> UpdatePhaseState {
    let delta = map_delta_metrics(&summary.delta);
    let formatted_published_at = format_updater_timestamp(&summary.published_at);
    UpdatePhaseState::Available {
        target_version: summary.target_version.clone(),
        published_date: Some(formatted_published_at),
        delta,
        release_notes: Vec::new(),
        raw_release_notes: None,
    }
}

fn restore_fallback_or_available_phase(guard: &mut RuntimeSharedState) {
    guard.suppress_failure_alert = false;
    guard.silent_failure_fallback_version = None;
    if let Some(staged) = guard.staged_ready.clone() {
        guard.active_target_version = Some(staged.target_version.clone());
        guard.updates.phase = UpdatePhaseState::ReadyToRestart {
            target_version: staged.target_version,
            requires_elevation: staged.requires_elevation,
        };
    } else if let Some(check) = guard.last_check.as_ref().filter(|c| c.update_available) {
        guard.active_target_version = Some(check.target_version.clone());
        guard.updates.phase = build_available_phase(check);
    } else {
        guard.updates.phase = UpdatePhaseState::Idle;
    }
}

fn extract_coordinator_failure_context(
    coordinator: &UpdateCoordinator,
) -> (bool, u32, Option<String>) {
    match coordinator.phase() {
        CoordinatorPhase::Failed {
            can_resume,
            retry_count,
            active_mirror_name,
            ..
        } => (can_resume, retry_count, active_mirror_name),
        _ => (false, 0, None),
    }
}

fn apply_progress_snapshot(shared: &Arc<Mutex<RuntimeSharedState>>, snap: &UpdateProgressSnapshot) {
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if snap.active_source_count.is_some() {
        guard
            .active_mirror_name
            .clone_from(&snap.active_mirror_name);
        guard.active_source_count = snap.active_source_count;
    } else if let Some(ref mirror) = snap.active_mirror_name {
        guard.active_mirror_name = Some(mirror.clone());
    }
    let target_version = guard
        .active_target_version
        .clone()
        .unwrap_or_else(|| guard.updates.current_version.clone());
    let progress_percent = sanitize_progress_ratio(snap.progress);

    match snap.phase {
        UpdateProgressPhase::Checking => {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.active_source_count = None;
            guard.updates.phase = UpdatePhaseState::Checking;
        }
        UpdateProgressPhase::Downloading => {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.updates.phase = UpdatePhaseState::Downloading {
                target_version,
                downloaded_bytes: snap.downloaded_bytes,
                total_bytes: snap.total_bytes,
                bytes_per_sec: snap.bytes_per_sec,
                progress_percent,
                stage_detail: sanitize_single_line_text(&snap.stage_detail, MAX_UI_TEXT_CHARS),
                active_mirror_name: snap
                    .active_mirror_name
                    .as_deref()
                    .map(|m| sanitize_single_line_text(m, 128)),
                active_source_count: snap.active_source_count,
            };
        }
        UpdateProgressPhase::Paused => {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.updates.phase = UpdatePhaseState::Paused {
                target_version,
                downloaded_bytes: snap.downloaded_bytes,
                total_bytes: snap.total_bytes,
                progress_percent,
                active_mirror_name: snap
                    .active_mirror_name
                    .as_deref()
                    .map(|m| sanitize_single_line_text(m, 128)),
            };
        }
        UpdateProgressPhase::Verifying => {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.active_source_count = None;
            guard.updates.phase = UpdatePhaseState::Verifying { target_version };
        }
        UpdateProgressPhase::Staging => {
            guard.suppress_failure_alert = false;
            guard.silent_failure_fallback_version = None;
            guard.active_source_count = None;
            guard.updates.phase = UpdatePhaseState::Staging { target_version };
        }
        UpdateProgressPhase::UpToDate
        | UpdateProgressPhase::ReadyToRestart
        | UpdateProgressPhase::Failed
        | UpdateProgressPhase::Cancelled => {
            // 终态由任务完成分支写入完整元数据（含 requires_elevation、delta 与诊断摘要）
            guard.active_source_count = None;
        }
    }
}

fn sync_phase_from_coordinator(
    shared: &Arc<Mutex<RuntimeSharedState>>,
    coordinator: &UpdateCoordinator,
) {
    let phase = coordinator.phase();
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if let CoordinatorPhase::Paused {
        target_version,
        downloaded_bytes,
        total_bytes,
        active_mirror_name,
    } = phase
    {
        if let Some(ref mirror) = active_mirror_name {
            guard.active_mirror_name = Some(mirror.clone());
        }
        let progress_percent = sanitize_progress_ratio(UpdateProgressSnapshot::compute_ratio(
            downloaded_bytes,
            total_bytes,
        ));
        guard.suppress_failure_alert = false;
        guard.silent_failure_fallback_version = None;
        guard.updates.phase = UpdatePhaseState::Paused {
            target_version,
            downloaded_bytes,
            total_bytes,
            progress_percent,
            active_mirror_name,
        };
    }
}

fn map_update_channel_to_release_channel(channel: &UpdateChannel) -> ReleaseChannel {
    match channel {
        UpdateChannel::Stable => ReleaseChannel::Stable,
        UpdateChannel::Preview | UpdateChannel::Custom(_) => ReleaseChannel::Preview,
    }
}

/// 将分层连通性自检结果格式化为面向用户的分类摘要与可复制的技术诊断详情。
#[must_use]
pub fn format_connectivity_diagnostic(result: &ConnectivityCheckResult) -> ConnectivityDiagnostic {
    use std::fmt::Write as _;

    let summary = match result.status {
        ConnectivityCheckStatus::Reachable => {
            let via_sanitized = result
                .active_mirror_name
                .as_deref()
                .map(|m| sanitize_single_line_text(m, 128))
                .filter(|m| !m.is_empty());
            let via = via_sanitized.as_deref().unwrap_or("direct");
            match (result.primary_status_code, result.latency_ms) {
                (Some(code), Some(ms)) => format!("Reachable via {via} (HTTP {code}, {ms} ms)"),
                (Some(code), None) => format!("Reachable via {via} (HTTP {code})"),
                (None, Some(ms)) => format!("Reachable via {via} ({ms} ms)"),
                (None, None) => format!("Reachable via {via}"),
            }
        }
        ConnectivityCheckStatus::NetworkReachableManifestNotFound => String::from(
            "Network and mirrors are reachable, but the update manifest URL returned HTTP 404. Check the update channel or release configuration.",
        ),
        ConnectivityCheckStatus::NetworkUnreachable => {
            let detail = result
                .fallback_error
                .as_deref()
                .or(result.primary_error.as_deref())
                .unwrap_or("");
            classify_network_error_summary(
                detail,
                result.fallback_status_code.or(result.primary_status_code),
            )
        }
    };

    let diag = result.diagnostic_summary();
    let mut technical_detail = String::with_capacity(diag.len() + result.primary_url.len() + 128);
    technical_detail.push_str(&diag);
    let _ = write!(technical_detail, "\nprimary_url={}", result.primary_url);
    if let Some(code) = result.primary_status_code {
        let _ = write!(technical_detail, "\nprimary_status={code}");
    }
    if let Some(ref fb_url) = result.fallback_url {
        let _ = write!(technical_detail, "\nfallback_url={fb_url}");
    }
    if let Some(code) = result.fallback_status_code {
        let _ = write!(technical_detail, "\nfallback_status={code}");
    }
    if let Some(ref err) = result.primary_error {
        let _ = write!(technical_detail, "\nprimary_error={err}");
    }
    if let Some(ref err) = result.fallback_error {
        let _ = write!(technical_detail, "\nfallback_error={err}");
    }

    ConnectivityDiagnostic {
        status: result.status,
        summary,
        technical_detail,
    }
}

/// 将 [`UpdaterError`] 映射为面向用户的分类友好摘要（默认英文），避免将原始 Rust Debug 文本暴露至主提示正文。
#[must_use]
pub fn format_friendly_error_summary(err: &UpdaterError) -> String {
    format_friendly_error_summary_for_locale(err, unbound_settings::Locale::EnUs)
}

/// 将 [`UpdaterError`] 映射为指定语种（7 语种编译期词典）的分类友好摘要，底层原始错误应保存在诊断详情中供复制。
#[must_use]
pub fn format_friendly_error_summary_for_locale(
    err: &UpdaterError,
    locale: unbound_settings::Locale,
) -> String {
    let strings = crate::i18n::UpdaterUiStrings::for_locale(locale);
    match err {
        UpdaterError::RateLimited { .. }
        | UpdaterError::Network {
            status_code: Some(429),
            ..
        } => String::from(strings.error_rate_limited),
        UpdaterError::SuspectedHijack { .. } => String::from(strings.error_suspected_hijack),
        UpdaterError::Network {
            status_code: Some(404),
            ..
        } => String::from(strings.error_network_not_found),
        UpdaterError::Network {
            message,
            status_code,
            ..
        } => classify_network_error_summary_for_locale(message, *status_code, locale),
        UpdaterError::RedirectLoop(_) => String::from(strings.error_redirect_loop),
        UpdaterError::InvalidConfig(_) | UpdaterError::InvalidUrl(_) => {
            String::from(strings.error_invalid_config)
        }
        UpdaterError::AlreadyInProgress { .. } => String::from(strings.error_already_in_progress),
        UpdaterError::Paused => String::from(strings.error_paused),
        UpdaterError::Cancelled => String::from(strings.error_cancelled),
        UpdaterError::ManagedReadOnlyInstall { .. } => {
            String::from(strings.error_managed_readonly_install)
        }
        UpdaterError::Handoff(msg) if msg.contains("Another instance") => msg.clone(),
        UpdaterError::Handoff(_) => String::from(strings.error_handoff_launch_failed),
        UpdaterError::CoreUpdate(UpdateError::Transport(msg)) => {
            classify_network_error_summary_for_locale(msg, None, locale)
        }
        UpdaterError::CoreUpdate(_) => String::from(strings.error_core_update_verify_failed),
        UpdaterError::Io(_) => String::from(strings.error_io_failed),
    }
}

fn classify_network_error_summary(raw: &str, status_code: Option<u16>) -> String {
    classify_network_error_summary_for_locale(raw, status_code, unbound_settings::Locale::EnUs)
}

fn classify_network_error_summary_for_locale(
    raw: &str,
    status_code: Option<u16>,
    locale: unbound_settings::Locale,
) -> String {
    let strings = crate::i18n::UpdaterUiStrings::for_locale(locale);
    if status_code == Some(404) {
        return String::from(strings.error_network_not_found);
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("certificate")
        || lower.contains("cert ")
        || lower.contains("handshake")
    {
        return String::from(strings.error_network_tls);
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return String::from(strings.error_network_timeout);
    }
    if lower.contains("dns")
        || lower.contains("lookup address")
        || lower.contains("failed to lookup")
        || lower.contains("name or service not known")
        || lower.contains("no such host")
        || lower.contains("resolve")
    {
        return String::from(strings.error_network_dns);
    }
    if let Some(code) = status_code {
        return strings.fmt_error_network_http_status(code);
    }
    if lower.contains("connection refused") || lower.contains("refused") {
        return String::from(strings.error_network_refused);
    }
    String::from(strings.error_network_generic)
}

fn record_runtime_failure_with_context(
    shared: &Arc<Mutex<RuntimeSharedState>>,
    err: &UpdaterError,
    can_resume: bool,
    suppress_global_alert: bool,
    retry_count: u32,
    active_mirror_name: Option<String>,
    silent_failure_fallback_version: Option<String>,
) {
    let is_network_related = err.is_network_related();
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    guard.suppress_failure_alert = suppress_global_alert;
    guard.silent_failure_fallback_version = if suppress_global_alert {
        silent_failure_fallback_version
    } else {
        None
    };
    guard.active_source_count = None;
    let resolved_mirror = active_mirror_name.or_else(|| guard.active_mirror_name.clone());
    guard.updates.phase = UpdatePhaseState::Failed {
        summary: format_friendly_error_summary(err),
        diagnostic_detail: Some(format!("{err:?}")),
        is_network_related,
        can_resume,
        retry_count,
        active_mirror_name: resolved_mirror,
    };
}

fn resolve_probe_origin_for_rule<'a>(
    rule: &UrlMirrorRule,
    manifest_url: &'a str,
) -> Option<&'a str> {
    let parsed = url::Url::parse(manifest_url).ok()?;
    rule.matches_url(&parsed).then_some(manifest_url)
}

fn map_probe_result(result: &MirrorProbeResult) -> MirrorProbeStatus {
    if result.reachable {
        MirrorProbeStatus::Reachable {
            latency_ms: u32::try_from(result.latency_ms.unwrap_or(0)).unwrap_or(u32::MAX),
        }
    } else {
        MirrorProbeStatus::Failed {
            reason: result
                .error
                .clone()
                .unwrap_or_else(|| String::from("unreachable")),
        }
    }
}

fn rule_to_mirror_view(rule: &UrlMirrorRule) -> MirrorRuleView {
    MirrorRuleView {
        id: rule.id.clone(),
        name: rule.name.clone(),
        enabled: rule.enabled,
        source_hosts: rule.match_patterns.clone(),
        mode: match rule.mode {
            MirrorRuleMode::PrefixWrap => MirrorRewriteMode::PrefixWrap,
            MirrorRuleMode::HostReplace => MirrorRewriteMode::HostReplace,
            MirrorRuleMode::PathTemplate => MirrorRewriteMode::PathTemplate,
        },
        target: rule.target.clone(),
        priority: u32::try_from(rule.priority).unwrap_or(0),
        bypass_proxy: rule.bypass_proxy,
        fallback_to_origin: rule.fallback_to_origin,
        builtin: rule.is_builtin_github_mirror(),
        probe_status: match rule.last_latency_ms {
            Some(latency_ms) => MirrorProbeStatus::Reachable {
                latency_ms: u32::try_from(latency_ms).unwrap_or(u32::MAX),
            },
            None => MirrorProbeStatus::Idle,
        },
    }
}

fn mirror_view_to_rule(view: &MirrorRuleView) -> UrlMirrorRule {
    let mode = match view.mode {
        MirrorRewriteMode::PrefixWrap => MirrorRuleMode::PrefixWrap,
        MirrorRewriteMode::HostReplace => MirrorRuleMode::HostReplace,
        MirrorRewriteMode::PathTemplate => MirrorRuleMode::PathTemplate,
    };
    UrlMirrorRule {
        id: view.id.clone(),
        name: view.name.clone(),
        enabled: view.enabled,
        match_patterns: view.source_hosts.clone(),
        mode,
        target: view.target.clone(),
        priority: i32::try_from(view.priority).unwrap_or(i32::MAX),
        bypass_proxy: view.bypass_proxy,
        fallback_to_origin: view.fallback_to_origin,
        last_latency_ms: match view.probe_status {
            MirrorProbeStatus::Reachable { latency_ms } => Some(u64::from(latency_ms)),
            _ => None,
        },
        builtin: view.builtin,
    }
}

fn next_rule_priority(rules: &[MirrorRuleView]) -> i32 {
    let max_priority = rules.iter().map(|r| r.priority).max().unwrap_or(0);
    i32::try_from(max_priority.saturating_add(10)).unwrap_or(i32::MAX)
}

fn resequence_mirror_view_priorities(rules: &mut [MirrorRuleView]) {
    for (idx, rule) in rules.iter_mut().enumerate() {
        rule.priority = u32::try_from(idx.saturating_add(1))
            .unwrap_or(u32::MAX)
            .saturating_mul(10);
    }
}

fn apply_probe_overrides(
    network: &mut NetworkSettingsState,
    overrides: &BTreeMap<String, MirrorProbeStatus>,
) {
    for rule in &mut network.mirror_rules {
        if let Some(status) = overrides.get(&rule.id) {
            rule.probe_status = status.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_updater_config_ed25519_builder_handles_valid_zero_and_clear() {
        let valid_pub_hex = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
        let zero_pub_hex = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";

        let cfg_valid = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_ed25519_public_key_hex(Some(valid_pub_hex));
        assert!(cfg_valid.signature_verifier.is_some());

        let cfg_cleared = cfg_valid.without_signature_verifier();
        assert!(cfg_cleared.signature_verifier.is_none());

        let cfg_zero = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_ed25519_public_key_hex(Some(zero_pub_hex));
        assert!(cfg_zero.signature_verifier.is_none());
    }

    #[test]
    fn mirror_routing_mode_round_trips_between_profile_and_settings() {
        for (profile_mode, settings_mode) in [
            (MirrorRoutingMode::Auto, SettingsMirrorRoutingMode::Auto),
            (
                MirrorRoutingMode::DirectOnly,
                SettingsMirrorRoutingMode::DirectOnly,
            ),
            (
                MirrorRoutingMode::MirrorFirst,
                SettingsMirrorRoutingMode::MirrorFirst,
            ),
        ] {
            let profile = SharedNetworkProfile {
                mirror_routing_mode: profile_mode,
                ..SharedNetworkProfile::default()
            };
            let view = profile_to_network_settings(&profile, NetworkProfileMode::InheritShared);
            assert_eq!(view.mirror_routing_mode, settings_mode);

            let back = network_settings_to_profile(&view, &SharedNetworkProfile::default());
            assert_eq!(back.mirror_routing_mode, profile_mode);
        }
    }

    #[test]
    fn mirror_rule_mode_round_trips_losslessly_between_profile_and_settings() {
        let cases = [
            (
                "rule-prefix",
                MirrorRuleMode::PrefixWrap,
                MirrorRewriteMode::PrefixWrap,
                "https://mirror.example.com/",
            ),
            (
                "rule-host",
                MirrorRuleMode::HostReplace,
                MirrorRewriteMode::HostReplace,
                "https://mirror.example.com",
            ),
            (
                "rule-template",
                MirrorRuleMode::PathTemplate,
                MirrorRewriteMode::PathTemplate,
                "https://mirror.example.com/{host}/{path_trim}?{query}",
            ),
        ];

        let rules: Vec<UrlMirrorRule> = cases
            .iter()
            .enumerate()
            .map(|(idx, (id, mode, _, target))| UrlMirrorRule {
                id: String::from(*id),
                name: format!("Rule {idx}"),
                enabled: true,
                match_patterns: vec![String::from("crates.io")],
                mode: *mode,
                target: String::from(*target),
                priority: i32::try_from(idx + 1).unwrap() * 10,
                bypass_proxy: false,
                fallback_to_origin: true,
                last_latency_ms: Some(42),
                builtin: false,
            })
            .collect();

        for (rule, (_, expected_rule_mode, expected_view_mode, _)) in rules.iter().zip(cases.iter())
        {
            let view = rule_to_mirror_view(rule);
            assert_eq!(view.mode, *expected_view_mode);
            let back = mirror_view_to_rule(&view);
            assert_eq!(back.mode, *expected_rule_mode);
        }

        let profile = SharedNetworkProfile {
            mirror_rules: rules,
            ..SharedNetworkProfile::default()
        };
        let mut settings_view =
            profile_to_network_settings(&profile, NetworkProfileMode::InheritShared);
        assert_eq!(settings_view.mirror_rules.len(), 3);
        assert_eq!(
            settings_view.mirror_rules[0].mode,
            MirrorRewriteMode::PrefixWrap
        );
        assert_eq!(
            settings_view.mirror_rules[1].mode,
            MirrorRewriteMode::HostReplace
        );
        assert_eq!(
            settings_view.mirror_rules[2].mode,
            MirrorRewriteMode::PathTemplate
        );

        let restored =
            network_settings_to_profile(&settings_view, &SharedNetworkProfile::default());
        assert_eq!(restored.mirror_rules[0].mode, MirrorRuleMode::PrefixWrap);
        assert_eq!(restored.mirror_rules[1].mode, MirrorRuleMode::HostReplace);
        assert_eq!(restored.mirror_rules[2].mode, MirrorRuleMode::PathTemplate);

        // Switching mode in the UI view must persist directly without stale fallback heuristics.
        settings_view.mirror_rules[2].mode = MirrorRewriteMode::HostReplace;
        settings_view.mirror_rules[2].target = String::from("https://mirror.example.com");
        settings_view.mirror_rules[1].mode = MirrorRewriteMode::PathTemplate;
        settings_view.mirror_rules[1].target =
            String::from("https://mirror.example.com/{host}/{path_trim}");
        let switched = network_settings_to_profile(&settings_view, &profile);
        assert_eq!(switched.mirror_rules[2].mode, MirrorRuleMode::HostReplace);
        assert_eq!(switched.mirror_rules[1].mode, MirrorRuleMode::PathTemplate);
    }

    #[test]
    fn refresh_signed_mirrors_fails_closed_without_signature_verifier() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound-updater-remote-mirrors-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let cfg = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_paths(tmp.clone(), tmp.join("updates"), tmp.join("app"))
            .with_remote_mirrors_url("https://example.invalid/mirrors.json")
            .without_signature_verifier();
        let runtime = AppUpdaterRuntime::new(cfg).unwrap();
        let err = runtime
            .refresh_signed_mirrors_from_remote()
            .expect_err("must fail closed when signature verifier is absent");
        assert!(err.to_string().contains("signature verifier"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn updater_timestamp_formats_iso_and_rfc3339_with_graceful_fallback() {
        use unbound_settings::{
            DateFormatPreference, DateTimeFormatSettings, DateTimeRegionPolicy, Locale,
            SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference,
            local_date_time_from_unix_secs,
        };

        let resolved = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: DateFormatPreference::DmyDot,
                clock_format: TimeClockPreference::Hour24,
                seconds_display: TimeSecondsPreference::Hide,
            },
            Locale::DeDe,
            SystemDateTimeFormat::from_locale(Locale::DeDe),
        );

        // 纯 ISO 日期按生效日期格式输出。
        assert_eq!(
            format_updater_timestamp_with(&resolved, "2026-12-16"),
            "16.12.2026"
        );
        // 无时区偏移壁钟时间按生效日期时间格式输出。
        assert_eq!(
            format_updater_timestamp_with(&resolved, "2026-12-16T14:30:05"),
            "16.12.2026 14:30"
        );
        // 带 UTC 时区偏移的 RFC3339 换算至本地时区后格式化。
        let expected_utc = local_date_time_from_unix_secs(1_765_843_200)
            .map(|parts| {
                resolved
                    .formatter()
                    .format_date_time(parts, SecondsOverride::FollowPreference)
            })
            .expect("local conversion should succeed");
        assert_eq!(
            format_updater_timestamp_with(&resolved, "2025-12-16T00:00:00Z"),
            expected_utc
        );
        // 非标准或空字符串安全回退原串，绝不 panic。
        assert_eq!(
            format_updater_timestamp_with(&resolved, "not-a-date"),
            "not-a-date"
        );
        assert_eq!(format_updater_timestamp_with(&resolved, ""), "");
    }

    #[test]
    fn build_incremental_request_reads_channel_and_repo_without_latest_download_hardcode() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound-updater-channel-req-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let cfg = AppUpdaterConfig::new("unbound-ui/unbound-ui", "App", "1.0.0", "app-updater")
            .with_paths(tmp.clone(), tmp.join("updates"), tmp.join("app"))
            .with_channel_index_urls(vec![
                String::from("  https://example.org/channels/update-channels.json  "),
                String::from("   "),
            ]);
        let runtime = AppUpdaterRuntime::new(cfg).unwrap();

        let stable_req = runtime.build_incremental_request();
        assert_eq!(stable_req.channel, ReleaseChannel::Stable);
        assert_eq!(
            stable_req.github_repo.as_deref(),
            Some("unbound-ui/unbound-ui")
        );
        assert_eq!(
            stable_req.channel_index_urls,
            vec![String::from(
                "https://example.org/channels/update-channels.json"
            )]
        );
        assert_eq!(
            stable_req.discovery_high_water_path,
            Some(tmp.join("updates").join(DISCOVERY_HIGH_WATER_FILENAME))
        );
        assert!(
            !stable_req.asset_base_url.contains("latest/download"),
            "must not hardcode /releases/latest/download: {}",
            stable_req.asset_base_url
        );

        runtime.update_preferences(UpdateChannel::Preview, true, false, true);
        let preview_req = runtime.build_incremental_request();
        assert_eq!(preview_req.channel, ReleaseChannel::Preview);
        assert_eq!(
            preview_req.github_repo.as_deref(),
            Some("unbound-ui/unbound-ui")
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn app_updater_config_user_agent_sanitizes_non_ascii_app_name() {
        let chahu = AppUpdaterConfig::new(
            "ChahuProject/chahu-releases",
            "茶壶渲染调试器",
            "0.1.0",
            "chahu-updater.exe",
        );
        assert_eq!(chahu.user_agent(), "unbound-updater/0.1.0");

        let dunting = AppUpdaterConfig::new(
            "DuntingProject/dunting-releases",
            "Dunting",
            "0.1.67",
            "dunting-updater.exe",
        );
        assert_eq!(dunting.user_agent(), "Dunting/0.1.67");
    }

    #[test]
    fn apply_progress_snapshot_forwards_active_source_count_and_direct_origin_switch() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound-updater-source-count-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let cfg = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater").with_paths(
            tmp.clone(),
            tmp.join("updates"),
            tmp.join("app"),
        );
        let runtime = AppUpdaterRuntime::new(cfg).unwrap();

        assert_eq!(runtime.active_mirror_name(), None);
        assert_eq!(runtime.active_source_count(), None);

        // 并发下载阶段：透传防抖主导源与活跃源计数
        let multi = UpdateProgressSnapshot::new(
            1,
            UpdateProgressPhase::Downloading,
            512,
            Some(1024),
            128_000,
            "downloading bundle",
            Some(String::from("Mirror Alpha")),
        )
        .with_active_source_count(Some(3));
        apply_progress_snapshot(&runtime.shared, &multi);
        assert_eq!(
            runtime.active_mirror_name().as_deref(),
            Some("Mirror Alpha")
        );
        assert_eq!(runtime.active_source_count(), Some(3));

        // 统计器激活状态下主导源切换为直连原站（None）时必须覆盖旧镜像名
        let direct = UpdateProgressSnapshot::new(
            1,
            UpdateProgressPhase::Downloading,
            768,
            Some(1024),
            200_000,
            "downloading bundle",
            None,
        )
        .with_active_source_count(Some(1));
        apply_progress_snapshot(&runtime.shared, &direct);
        assert_eq!(runtime.active_mirror_name(), None);
        assert_eq!(runtime.active_source_count(), Some(1));

        // 进入校验阶段时清空活跃源计数
        let verifying = UpdateProgressSnapshot::new(
            1,
            UpdateProgressPhase::Verifying,
            1024,
            Some(1024),
            0,
            "verifying",
            None,
        );
        apply_progress_snapshot(&runtime.shared, &verifying);
        assert_eq!(runtime.active_source_count(), None);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn friendly_error_summary_classifies_common_errors_without_raw_debug() {
        let tls = UpdaterError::network("TLS certificate verify failed: self-signed", None);
        let tls_summary = format_friendly_error_summary(&tls);
        assert!(tls_summary.contains("TLS/certificate"));
        assert!(!tls_summary.contains("self-signed"));
        assert!(!tls_summary.contains("Network {"));

        let timeout = UpdaterError::network("request timed out after 30s", None);
        assert!(format_friendly_error_summary(&timeout).contains("timed out"));

        let dns = UpdaterError::network("failed to lookup address information", None);
        assert!(format_friendly_error_summary(&dns).contains("DNS lookup failed"));

        let not_found = UpdaterError::http_status("missing manifest", 404);
        assert!(format_friendly_error_summary(&not_found).contains("HTTP 404"));

        let server_err = UpdaterError::http_status("bad gateway", 502);
        assert!(format_friendly_error_summary(&server_err).contains("HTTP 502"));

        // 中文 locale 下输出中文错误摘要，不暴露原始英文调试文本
        assert!(
            format_friendly_error_summary_for_locale(&tls, unbound_settings::Locale::ZhCn)
                .contains("TLS/证书校验失败") // lang-ok: localized zh error summary
        );
        assert!(
            format_friendly_error_summary_for_locale(&timeout, unbound_settings::Locale::ZhCn)
                .contains("连接超时") // lang-ok: localized zh error summary
        );
        assert!(
            format_friendly_error_summary_for_locale(&dns, unbound_settings::Locale::ZhCn)
                .contains("DNS 解析失败") // lang-ok: localized zh error summary
        );
        assert!(
            format_friendly_error_summary_for_locale(&not_found, unbound_settings::Locale::ZhCn)
                .contains("HTTP 404")
        );
        assert!(
            format_friendly_error_summary_for_locale(&server_err, unbound_settings::Locale::ZhCn)
                .contains("HTTP 502")
        );
        let generic_err = UpdaterError::network("socket hang up", None);
        assert!(
            format_friendly_error_summary_for_locale(&generic_err, unbound_settings::Locale::ZhCn)
                .contains("网络连接失败") // lang-ok: localized zh error summary
        );
        assert!(
            format_friendly_error_summary_for_locale(&generic_err, unbound_settings::Locale::EnUs)
                .contains("Network connection failed")
        );

        // record_runtime_failure_with_context 必须将原始 Debug 隔离在 diagnostic_detail
        let tmp = std::env::temp_dir().join(format!(
            "unbound-updater-error-layer-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let cfg = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater").with_paths(
            tmp.clone(),
            tmp.join("updates"),
            tmp.join("app"),
        );
        let runtime = AppUpdaterRuntime::new(cfg).unwrap();
        record_runtime_failure_with_context(&runtime.shared, &tls, true, false, 1, None, None);

        let mut view = SettingsViewState::default();
        runtime.sync_to_settings(&mut view);
        match view.updates_runtime.phase {
            UpdatePhaseState::Failed {
                summary,
                diagnostic_detail,
                is_network_related,
                ..
            } => {
                assert!(is_network_related);
                assert!(summary.contains("TLS/certificate"));
                assert!(!summary.contains("Network {"));
                let detail = diagnostic_detail.expect("technical diagnostic detail must exist");
                assert!(detail.contains("Network {"));
                assert!(detail.contains("self-signed"));
            }
            other => panic!("expected Failed phase, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn format_connectivity_diagnostic_distinguishes_manifest_404_from_unreachable() {
        let manifest_404 = ConnectivityCheckResult {
            status: ConnectivityCheckStatus::NetworkReachableManifestNotFound,
            latency_ms: Some(120),
            primary_url: String::from("https://example.com/update-manifest.json"),
            primary_status_code: Some(404),
            primary_error: Some(String::from("HTTP 404 Not Found")),
            fallback_url: Some(String::from(
                "https://github.com/unbound-ui/unbound-updater",
            )),
            fallback_status_code: Some(200),
            fallback_error: None,
            active_mirror_name: Some(String::from("v4.gh-proxy.org")),
            final_url: Some(String::from("https://v4.gh-proxy.org/probe")),
            api_probe: None,
            mirror_probe: None,
            custom_discovery_probe: None,
        };
        let diag_404 = format_connectivity_diagnostic(&manifest_404);
        assert_eq!(
            diag_404.status,
            ConnectivityCheckStatus::NetworkReachableManifestNotFound
        );
        assert!(diag_404.summary.contains("reachable"));
        assert!(diag_404.summary.contains("HTTP 404"));
        assert!(diag_404.technical_detail.contains("primary_status=404"));
        assert!(diag_404.technical_detail.contains("fallback_status=200"));

        let unreachable = ConnectivityCheckResult {
            status: ConnectivityCheckStatus::NetworkUnreachable,
            latency_ms: None,
            primary_url: String::from("https://example.com/update-manifest.json"),
            primary_status_code: None,
            primary_error: Some(String::from("TLS handshake failed")),
            fallback_url: None,
            fallback_status_code: None,
            fallback_error: None,
            active_mirror_name: None,
            final_url: None,
            api_probe: None,
            mirror_probe: None,
            custom_discovery_probe: None,
        };
        let diag_unreach = format_connectivity_diagnostic(&unreachable);
        assert_eq!(
            diag_unreach.status,
            ConnectivityCheckStatus::NetworkUnreachable
        );
        assert!(diag_unreach.summary.contains("TLS/certificate"));
        assert!(
            diag_unreach
                .technical_detail
                .contains("TLS handshake failed")
        );
    }

    #[test]
    fn deferred_runtime_skips_sync_io_and_hydrates_in_background() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound_updater_deferred_hydrate_{}",
            std::process::id()
        ));
        let app_dir = tmp.join("app");
        let updates_dir = tmp.join("updates");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&app_dir).expect("create app_dir");
        std::fs::create_dir_all(&updates_dir).expect("create updates_dir");

        // 预先放入一个旧版遗留目录/文件，验证延迟构造期不会同步清理，后台水合后才执行。
        let legacy_file = updates_dir.join("legacy-artifact.tmp");
        std::fs::write(&legacy_file, b"legacy").expect("write legacy file");

        let woken = Arc::new(AtomicUsize::new(0));
        let woken_cb = Arc::clone(&woken);
        let config = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_paths(
                app_dir.clone(),
                updates_dir.clone(),
                app_dir.join("app-bin"),
            )
            .with_lifecycle_flags(false, false, true)
            .with_wake(Arc::new(move || {
                woken_cb.fetch_add(1, Ordering::Relaxed);
            }));

        let runtime = AppUpdaterRuntime::new_deferred(config).expect("deferred init");
        assert!(!runtime.is_hydrated());
        assert_eq!(runtime.on_exit().expect("on_exit before hydration"), None);
        assert_eq!(runtime.banner_snapshot(), UpdateBannerSnapshot::Hidden);

        assert!(runtime.hydrate_in_background());
        // 幂等性：重复调用不得拉起第二个后台水合线程。
        assert!(!runtime.hydrate_in_background());
        assert!(runtime.wait_for_idle(Duration::from_secs(5)));
        assert!(runtime.is_hydrated());
        assert!(woken.load(Ordering::Relaxed) >= 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn deferred_runtime_hydration_does_not_clobber_active_phase() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound_updater_deferred_race_{}",
            std::process::id()
        ));
        let app_dir = tmp.join("app");
        let updates_dir = tmp.join("updates");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&app_dir).expect("create app_dir");
        std::fs::create_dir_all(&updates_dir).expect("create updates_dir");

        let config = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_paths(
                app_dir.clone(),
                updates_dir.clone(),
                app_dir.join("app-bin"),
            )
            .with_install_capability(InstallCapability::ManagedReadOnly)
            .with_lifecycle_flags(false, false, true);

        let runtime =
            AppUpdaterRuntime::with_backend_deferred(config, Arc::new(DefaultUpdaterBackend))
                .expect("deferred init");
        {
            let mut guard = runtime
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.updates.phase = UpdatePhaseState::Checking;
        }
        assert!(runtime.hydrate_in_background());
        assert!(runtime.wait_for_idle(Duration::from_secs(5)));
        assert!(runtime.is_hydrated());
        let phase = {
            let guard = runtime
                .shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.updates.phase.clone()
        };
        assert_eq!(phase, UpdatePhaseState::Checking);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn deferred_runtime_with_backend_keeps_sync_compatibility() {
        let tmp = std::env::temp_dir().join(format!(
            "unbound_updater_sync_compat_{}",
            std::process::id()
        ));
        let app_dir = tmp.join("app");
        let updates_dir = tmp.join("updates");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&app_dir).expect("create app_dir");
        std::fs::create_dir_all(&updates_dir).expect("create updates_dir");

        let config = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater").with_paths(
            app_dir.clone(),
            updates_dir,
            app_dir.join("app-bin"),
        );

        let runtime = AppUpdaterRuntime::with_backend(config, Arc::new(DefaultUpdaterBackend))
            .expect("sync init");
        assert!(runtime.is_hydrated());
        assert!(!runtime.hydrate_in_background());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sanitize_progress_and_project_snapshots_handle_non_finite_and_out_of_range() {
        assert_eq!(sanitize_progress_ratio(None), None);
        assert_eq!(sanitize_progress_ratio(Some(f32::NAN)), None);
        assert_eq!(sanitize_progress_ratio(Some(f32::INFINITY)), None);
        assert_eq!(sanitize_progress_ratio(Some(f32::NEG_INFINITY)), None);
        assert_eq!(sanitize_progress_ratio(Some(-0.25)), Some(0));
        assert_eq!(sanitize_progress_ratio(Some(0.0)), Some(0));
        assert_eq!(sanitize_progress_ratio(Some(0.496)), Some(50));
        assert_eq!(sanitize_progress_ratio(Some(1.8)), Some(100));

        let updates = UpdateSettingsState {
            phase: UpdatePhaseState::Downloading {
                target_version: String::from("1.2.3\u{202E}evil\r\n"),
                downloaded_bytes: 200,
                total_bytes: Some(100),
                bytes_per_sec: 10,
                progress_percent: Some(250),
                stage_detail: String::from("downloading\x00\u{2066}\tchunk"),
                active_mirror_name: None,
                active_source_count: None,
            },
            ..Default::default()
        };
        let banner = project_banner_snapshot(&updates);
        assert_eq!(
            banner,
            UpdateBannerSnapshot::Downloading {
                target_version: String::from("1.2.3evil"),
                progress_percent: Some(100),
                paused: false,
                stage_detail: String::from("downloading chunk"),
            }
        );
        let badge = project_badge_snapshot(&updates);
        assert_eq!(
            badge,
            UpdateStatusBadgeSnapshot::Progress {
                progress_percent: Some(100),
                paused: false,
            }
        );
    }

    #[test]
    fn external_url_validation_blocks_unsafe_schemes_and_control_chars() {
        let links = UpdateDownloadLinks {
            mirror_url: Some(String::from("https://mirror.example.org/app.zip")),
            direct_url: Some(String::from("javascript:alert(1)")),
            release_page_url: Some(String::from("file:///etc/passwd")),
        };
        let mapped = map_download_links(&links);
        assert_eq!(
            mapped.mirror_url.as_deref(),
            Some("https://mirror.example.org/app.zip")
        );
        assert_eq!(mapped.direct_url, None);
        assert_eq!(mapped.release_page_url, None);

        assert_eq!(
            sanitize_external_http_url("https://example.org/a\u{202E}b"),
            None
        );
        assert_eq!(sanitize_external_http_url("ftp://example.org/a.zip"), None);
        assert_eq!(sanitize_external_http_url("https://"), None);
        assert_eq!(
            sanitize_external_http_url("  http://localhost:8080/release  ").as_deref(),
            Some("http://localhost:8080/release")
        );

        let sanitized_ts = format_updater_timestamp("2026\r\n\u{202E}bad\x07");
        assert_eq!(sanitized_ts, "2026 bad");
        assert!(!is_strictly_newer_version("   ", "1.0.0"));
    }

    #[test]
    fn bridge_rejects_non_http_open_download_link_and_invalid_rules_url() {
        let tmp =
            std::env::temp_dir().join(format!("unbound_updater_url_guard_{}", std::process::id()));
        let app_dir = tmp.join("app");
        let updates_dir = tmp.join("updates");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&app_dir).expect("create app_dir");
        std::fs::create_dir_all(&updates_dir).expect("create updates_dir");

        let config = AppUpdaterConfig::new("owner/repo", "App", "0.1.0", "app-updater")
            .with_paths(app_dir.clone(), updates_dir, app_dir.join("app-bin"))
            .with_lifecycle_flags(false, false, false);
        let bridge = UpdateSettingsBridge::from_config_deferred(config).expect("bridge init");
        let mut store = SettingsStore::default();
        let mut view_state = SettingsViewState::default();

        let outcome = bridge.handle_event(
            &SettingsEvent::UpdateOpenDownloadLinkRequested(String::from("file:///bin/sh")),
            &mut store,
            &mut view_state,
        );
        assert!(matches!(outcome, BridgeEventOutcome::Handled));
        assert!(matches!(
            view_state.updates_runtime.phase,
            UpdatePhaseState::Failed { .. }
        ));

        bridge
            .runtime()
            .import_mirror_rules_from_url_async(String::from("javascript:void(0)"));
        bridge.sync(&mut view_state);
        assert!(
            view_state
                .network_draft
                .connectivity_status
                .as_deref()
                .is_some_and(|s| s.contains("Invalid rules URL"))
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn staged_meta_rejects_oversized_json_payload() {
        let oversized = " ".repeat(2 * 1024 * 1024 + 16);
        let err = StagedMeta::from_json_str(&oversized).expect_err("oversized meta must fail");
        assert!(err.contains("exceeds maximum allowed"));
    }
}
