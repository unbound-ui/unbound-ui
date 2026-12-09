//! 跨应用共享网络档案（[`SharedNetworkProfile`]）、两层继承与惰性热重载存储。
//!
//! - 默认 OS 标准路径：
//!   - Windows：`%APPDATA%/<namespace>/network.toml`
//!   - Linux / macOS：`$XDG_CONFIG_HOME/<namespace>/network.toml` 或 `~/.config/<namespace>/network.toml`
//!   - 默认 `namespace = "unbound-ui"`，支持环境变量 `UNBOUND_UI_NETWORK_PROFILE`（直接路径覆写）
//!     与 `UNBOUND_UI_NETWORK_NAMESPACE`（命名空间覆写）；
//! - 写盘采用同目录临时文件 + `sync_all` + Unix `0600` 权限 + 原子 `rename`，杜绝多进程并发撕裂；
//! - 基于文件 `mtime` 惰性热重载，不常驻后台文件监听线程；
//! - 支持 TOML / JSON 导入导出，导出时默认剥离代理密码。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::error::{UpdaterError, UpdaterResult};
use crate::network::mirror::UrlMirrorRule;
use crate::network::proxy::NetworkProxyConfig;

/// 默认共享网络档案命名空间。
pub const DEFAULT_NETWORK_NAMESPACE: &str = "unbound-ui";
/// 共享网络档案默认文件名。
pub const NETWORK_PROFILE_FILE_NAME: &str = "network.toml";
/// 环境变量：直接覆写共享网络档案完整路径。
pub const ENV_NETWORK_PROFILE_PATH: &str = "UNBOUND_UI_NETWORK_PROFILE";
/// 环境变量：覆写共享网络档案默认命名空间。
pub const ENV_NETWORK_NAMESPACE: &str = "UNBOUND_UI_NETWORK_NAMESPACE";
/// 当前共享网络档案 Schema 版本号。
pub const NETWORK_PROFILE_SCHEMA_VERSION: u32 = 1;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 网络档案两层继承模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkProfileMode {
    /// 继承跨应用共享网络档案（默认）。
    #[default]
    InheritShared,
    /// 使用当前应用的独立覆盖档案。
    AppOverride,
}

/// 共享或应用独立覆盖的网络配置档案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedNetworkProfile {
    /// 档案格式版本号（固定为 `1`）。
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// 网络代理与超时配置。
    #[serde(default)]
    pub proxy: NetworkProxyConfig,
    /// URL 镜像重写规则列表（默认空，严禁内置第三方镜像域名）。
    #[serde(default)]
    pub mirror_rules: Vec<UrlMirrorRule>,
}

const fn default_schema_version() -> u32 {
    NETWORK_PROFILE_SCHEMA_VERSION
}

impl Default for SharedNetworkProfile {
    fn default() -> Self {
        Self {
            schema_version: NETWORK_PROFILE_SCHEMA_VERSION,
            proxy: NetworkProxyConfig::default(),
            mirror_rules: Vec::new(),
        }
    }
}

impl SharedNetworkProfile {
    /// 返回脱敏副本（导出配置时剥离代理密码，避免凭据随配置文件外泄）。
    #[must_use]
    pub fn redacted_for_export(&self) -> Self {
        Self {
            schema_version: self.schema_version,
            proxy: self.proxy.redacted_clone(),
            mirror_rules: self.mirror_rules.clone(),
        }
    }

    /// 导出为脱敏 TOML 文本（已剥离代理密码）。
    pub fn export_toml_redacted(&self) -> UpdaterResult<String> {
        toml::to_string_pretty(&self.redacted_for_export()).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to serialize profile as TOML: {err}"))
        })
    }

    /// 导出为脱敏 JSON 文本（已剥离代理密码）。
    pub fn export_json_redacted(&self) -> UpdaterResult<String> {
        serde_json::to_string_pretty(&self.redacted_for_export()).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to serialize profile as JSON: {err}"))
        })
    }

    /// 序列化为用于本地 `0600` 受保护磁盘持久化的完整 TOML 文本。
    pub fn to_toml_persisted(&self) -> UpdaterResult<String> {
        toml::to_string_pretty(self).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to serialize profile for disk: {err}"))
        })
    }

    /// 从 TOML 文本解析网络档案。
    pub fn from_toml_str(raw: &str) -> UpdaterResult<Self> {
        let profile: Self = toml::from_str(raw).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to parse TOML network profile: {err}"))
        })?;
        profile.validate()?;
        Ok(profile)
    }

    /// 从 JSON 文本解析网络档案。
    pub fn from_json_str(raw: &str) -> UpdaterResult<Self> {
        let profile: Self = serde_json::from_str(raw).map_err(|err| {
            UpdaterError::InvalidConfig(format!("failed to parse JSON network profile: {err}"))
        })?;
        profile.validate()?;
        Ok(profile)
    }

    /// 自动识别 JSON 或 TOML 格式并导入网络档案。
    pub fn import_from_str(raw: &str) -> UpdaterResult<Self> {
        let trimmed = raw.trim();
        if trimmed.starts_with('{') {
            Self::from_json_str(trimmed)
        } else {
            Self::from_toml_str(trimmed)
        }
    }

    /// 校验网络档案版本号与代理配置合法性。
    pub fn validate(&self) -> UpdaterResult<()> {
        if self.schema_version == 0 || self.schema_version > NETWORK_PROFILE_SCHEMA_VERSION {
            return Err(UpdaterError::InvalidConfig(format!(
                "unsupported network profile schema_version: {}",
                self.schema_version
            )));
        }
        self.proxy.validate()
    }
}

/// 解析共享网络档案的 OS 标准路径。
///
/// 优先级：
/// 1. 环境变量 `UNBOUND_UI_NETWORK_PROFILE`（直接文件路径覆写）；
/// 2. 显式 `namespace` 参数 > 环境变量 `UNBOUND_UI_NETWORK_NAMESPACE` > 默认 `"unbound-ui"`；
/// 3. Windows 使用 `%APPDATA%/<namespace>/network.toml`，
///    Linux/macOS 优先 `$XDG_CONFIG_HOME/<namespace>/network.toml`，回退 `$HOME/.config/<namespace>/network.toml`。
#[must_use]
pub fn resolve_shared_profile_path(namespace_override: Option<&str>) -> PathBuf {
    if let Ok(explicit) = env::var(ENV_NETWORK_PROFILE_PATH) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let namespace = namespace_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            env::var(ENV_NETWORK_NAMESPACE)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| String::from(DEFAULT_NETWORK_NAMESPACE));

    config_root_dir()
        .join(namespace)
        .join(NETWORK_PROFILE_FILE_NAME)
}

fn config_root_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = env::var("APPDATA") {
            let trimmed = appdata.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if let Ok(profile) = env::var("USERPROFILE") {
            let trimmed = profile.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("AppData").join("Roaming");
            }
        }
        env::temp_dir()
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if let Ok(home) = env::var("HOME") {
            let trimmed = home.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join(".config");
            }
        }
        env::temp_dir()
    }
}

/// 将内容以同目录临时文件 + `sync_all` + Unix `0600` 权限 + 原子 `rename` 写入目标路径。
pub fn write_file_atomic_private(path: &Path, content: &[u8]) -> UpdaterResult<()> {
    let parent = path.parent().ok_or_else(|| {
        UpdaterError::InvalidConfig(format!(
            "cannot resolve parent directory for `{}`",
            path.display()
        ))
    })?;
    fs::create_dir_all(parent)?;

    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(NETWORK_PROFILE_FILE_NAME);
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));

    let write_res = (|| -> UpdaterResult<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Windows 上 fs::rename 目标存在时可能返回 AlreadyExists，做兼容原子替换
    #[cfg(windows)]
    {
        if let Err(rename_err) = fs::rename(&tmp_path, path) {
            if path.exists() {
                let _ = fs::remove_file(path);
                if let Err(retry_err) = fs::rename(&tmp_path, path) {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(UpdaterError::Io(retry_err));
                }
            } else {
                let _ = fs::remove_file(&tmp_path);
                return Err(UpdaterError::Io(rename_err));
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(UpdaterError::Io(err));
        }
    }

    Ok(())
}

/// 支持两层继承与 `mtime` 惰性热重载的网络档案存储管理器。
///
/// 不启动任何常驻文件监听线程；在打开网络设置页或发起出站请求前调用
/// [`NetworkProfileStore::reload_if_changed`] 即可按需检测并热重载。
#[derive(Debug, Clone)]
pub struct NetworkProfileStore {
    shared_path: PathBuf,
    app_override_path: Option<PathBuf>,
    mode: NetworkProfileMode,
    cached_profile: SharedNetworkProfile,
    cached_mtime: Option<SystemTime>,
    cached_source_path: Option<PathBuf>,
}

impl NetworkProfileStore {
    /// 使用指定共享路径、可选应用覆盖路径与初始继承模式构造存储管理器。
    #[must_use]
    pub fn new(
        shared_path: PathBuf,
        app_override_path: Option<PathBuf>,
        mode: NetworkProfileMode,
    ) -> Self {
        Self {
            shared_path,
            app_override_path,
            mode,
            cached_profile: SharedNetworkProfile::default(),
            cached_mtime: None,
            cached_source_path: None,
        }
    }

    /// 使用 OS 默认共享路径（`unbound-ui/network.toml`）构造存储管理器。
    #[must_use]
    pub fn with_default_shared(app_override_path: Option<PathBuf>) -> Self {
        Self::new(
            resolve_shared_profile_path(None),
            app_override_path,
            NetworkProfileMode::InheritShared,
        )
    }

    /// 获取当前继承模式。
    #[must_use]
    pub const fn mode(&self) -> NetworkProfileMode {
        self.mode
    }

    /// 切换继承模式（`InheritShared` 或 `AppOverride`），并失效当前缓存以便下次读取生效。
    pub fn set_mode(&mut self, mode: NetworkProfileMode) {
        if self.mode != mode {
            self.mode = mode;
            self.cached_mtime = None;
            self.cached_source_path = None;
        }
    }

    /// 返回当前生效档案对应的磁盘文件路径。
    #[must_use]
    pub fn active_path(&self) -> &Path {
        match self.mode {
            NetworkProfileMode::InheritShared => &self.shared_path,
            NetworkProfileMode::AppOverride => self
                .app_override_path
                .as_deref()
                .unwrap_or(&self.shared_path),
        }
    }

    /// 返回共享档案路径。
    #[must_use]
    pub fn shared_path(&self) -> &Path {
        &self.shared_path
    }

    /// 返回应用独立覆盖档案路径（若有）。
    #[must_use]
    pub fn app_override_path(&self) -> Option<&Path> {
        self.app_override_path.as_deref()
    }

    /// 获取最近一次缓存的网络档案快照（不触发磁盘读取）。
    #[must_use]
    pub fn cached(&self) -> &SharedNetworkProfile {
        &self.cached_profile
    }

    /// 基于文件 `mtime` 惰性热重载当前生效档案。
    ///
    /// 返回 `(当前生效档案引用, 本次是否实际触发了磁盘重载)`：
    /// - 若目标文件不存在，返回默认档案并重置缓存；
    /// - 若路径与 `mtime` 均未变化，直接复用内存缓存，零磁盘读取。
    pub fn reload_if_changed(&mut self) -> UpdaterResult<(&SharedNetworkProfile, bool)> {
        let active = self.active_path().to_path_buf();
        let metadata = match fs::metadata(&active) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let changed = self.cached_source_path.as_deref() != Some(active.as_path())
                    || self.cached_mtime.is_some();
                if changed {
                    self.cached_profile = SharedNetworkProfile::default();
                    self.cached_mtime = None;
                    self.cached_source_path = Some(active);
                }
                return Ok((&self.cached_profile, changed));
            }
            Err(err) => return Err(UpdaterError::Io(err)),
        };

        let mtime = metadata.modified().ok();
        let same_source = self.cached_source_path.as_deref() == Some(active.as_path());
        if same_source && mtime.is_some() && self.cached_mtime == mtime {
            return Ok((&self.cached_profile, false));
        }

        let raw = fs::read_to_string(&active)?;
        let parsed = SharedNetworkProfile::from_toml_str(&raw)?;
        self.cached_profile = parsed;
        self.cached_mtime = mtime;
        self.cached_source_path = Some(active);
        Ok((&self.cached_profile, true))
    }

    /// 原子保存网络档案至当前生效路径（受 `mode` 控制写入共享档案或应用覆盖档案）。
    pub fn save_active(&mut self, profile: &SharedNetworkProfile) -> UpdaterResult<()> {
        profile.validate()?;
        let active = self.active_path().to_path_buf();
        let serialized = profile.to_toml_persisted()?;
        write_file_atomic_private(&active, serialized.as_bytes())?;
        self.cached_profile = profile.clone();
        self.cached_mtime = fs::metadata(&active)
            .ok()
            .and_then(|meta| meta.modified().ok());
        self.cached_source_path = Some(active);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::mirror::MirrorRuleMode;
    use crate::network::proxy::{ManualProxyEndpoint, ProxyAuth, ProxyMode, ProxyProtocol};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "unbound-updater-profile-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_save_sets_unix_0600_and_hot_reloads_on_mtime_change() {
        let dir = unique_temp_dir("atomic-reload");
        let shared = dir.join("network.toml");
        let override_path = dir.join("app-network.toml");

        let mut store = NetworkProfileStore::new(
            shared.clone(),
            Some(override_path.clone()),
            NetworkProfileMode::InheritShared,
        );

        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Manual;
        profile.proxy.manual = ManualProxyEndpoint {
            protocol: ProxyProtocol::Socks5,
            host: String::from("127.0.0.1"),
            port: 1080,
            auth: Some(ProxyAuth::new("tester", "secret-pass")),
        };
        profile.mirror_rules.push(UrlMirrorRule {
            id: String::from("m1"),
            name: String::from("Mirror 1"),
            enabled: true,
            mode: MirrorRuleMode::PrefixWrap,
            match_patterns: vec![String::from("origin.example")],
            target: String::from("https://mirror.example/"),
            priority: 10,
            bypass_proxy: true,
            fallback_to_origin: true,
            last_latency_ms: None,
        });

        store.save_active(&profile).unwrap();
        assert!(shared.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&shared).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o600,
                "shared profile must be created with 0600 perms"
            );
        }

        // 紧接着调用 reload_if_changed 应命中缓存不重复读盘
        let (_, reloaded_immediately) = store.reload_if_changed().unwrap();
        assert!(!reloaded_immediately);

        // 模拟另一进程更新磁盘文件（显式推进 mtime 或延时后覆写）
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut external_profile = profile.clone();
        external_profile.proxy.timeout_secs = 90;
        let toml_text = external_profile.to_toml_persisted().unwrap();
        write_file_atomic_private(&shared, toml_text.as_bytes()).unwrap();

        let (reloaded_profile, reloaded) = store.reload_if_changed().unwrap();
        assert!(reloaded);
        assert_eq!(reloaded_profile.proxy.timeout_secs, 90);

        // 切换至 AppOverride 应读取独立覆盖档案（不存在时回退默认）
        store.set_mode(NetworkProfileMode::AppOverride);
        let (override_profile, _) = store.reload_if_changed().unwrap();
        assert_eq!(override_profile.proxy.mode, ProxyMode::Auto);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_toml_and_json_strip_proxy_password_and_roundtrip() {
        let mut profile = SharedNetworkProfile::default();
        profile.proxy.mode = ProxyMode::Manual;
        profile.proxy.manual = ManualProxyEndpoint {
            protocol: ProxyProtocol::Http,
            host: String::from("proxy.example.com"),
            port: 8080,
            auth: Some(ProxyAuth::new("alice", "never-export-me")),
        };

        let toml_out = profile.export_toml_redacted().unwrap();
        let json_out = profile.export_json_redacted().unwrap();
        assert!(!toml_out.contains("never-export-me"));
        assert!(!json_out.contains("never-export-me"));
        assert!(toml_out.contains("alice"));
        assert!(json_out.contains("alice"));

        let parsed_toml = SharedNetworkProfile::import_from_str(&toml_out).unwrap();
        let parsed_json = SharedNetworkProfile::import_from_str(&json_out).unwrap();
        assert_eq!(parsed_toml, parsed_json);
        assert_eq!(
            parsed_json.proxy.manual.auth.as_ref().unwrap().password,
            None
        );
    }
}
