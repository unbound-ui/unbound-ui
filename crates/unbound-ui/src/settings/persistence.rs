//! Layer 2 格式无关原子持久化适配器（[`FileSettingsPersistence`]）与内存伪后端
//! （[`InMemorySettingsPersistence`]）。
//!
//! 严格遵循 ADR-0062 核心层零磁盘 I/O 红线：全部文件读写、原子落盘与备份保护均收敛于
//! `unbound-ui` 门面层，向上衔接 `unbound-settings-core` 的 [`SettingsStore`] 与
//! [`MigrationPipeline`]：
//! - 默认支持美化 JSON 编解码，开启可选 `toml` feature 后支持 TOML 无损往返；
//! - 原子写契约：同目录临时文件 → `File::sync_all()` → 原子 `rename`；
//! - 升版迁移前自动写入 `.bak` 备份；
//! - 解析或反序列化损坏时隔离至 `.corrupt` 并安全回退默认配置；
//! - 首次发现未知字段时写入 `.unknown-fields.bak` 备份并无损保留未知字段；
//! - 遇到磁盘高版本 `schema_version` 时立即触发明确拒写保护，绝不静默覆盖用户配置。

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use unbound_settings_core::{
    MigrationError, MigrationPipeline, MigrationReport, SettingsStore, StoreError,
};

/// 配置文件持久化格式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsFormat {
    /// 美化 JSON（默认内置，无需额外 feature）。
    #[default]
    Json,
    /// 美化 TOML（需启用 `toml` feature）。
    #[cfg(feature = "toml")]
    Toml,
}

impl SettingsFormat {
    /// 根据文件路径后缀推断持久化格式；未知后缀回退至 [`Self::Json`]。
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        #[cfg(feature = "toml")]
        if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && ext.eq_ignore_ascii_case("toml")
        {
            return Self::Toml;
        }
        let _ = path;
        Self::Json
    }

    /// 将 JSON 文档值编码为对应格式的文本字符串。
    ///
    /// # Errors
    /// 底层格式编码失败时返回 [`PersistenceError::Codec`]。
    pub fn encode_value(self, value: &Value) -> Result<String, PersistenceError> {
        match self {
            Self::Json => serde_json::to_string_pretty(value)
                .map_err(|err| PersistenceError::Codec(err.to_string())),
            #[cfg(feature = "toml")]
            Self::Toml => {
                let toml_val = json_to_toml_value(value).ok_or_else(|| {
                    PersistenceError::Codec("root settings document cannot be null".to_owned())
                })?;
                toml::to_string_pretty(&toml_val)
                    .map_err(|err| PersistenceError::Codec(err.to_string()))
            }
        }
    }

    /// 将格式文本解码为通用 JSON 文档值（供 [`MigrationPipeline`] 与 [`SettingsStore`] 消费）。
    ///
    /// # Errors
    /// 文本语法损坏或根节点不是对象/表时返回 [`PersistenceError::Codec`]。
    pub fn decode_value(self, raw: &str) -> Result<Value, PersistenceError> {
        let value = match self {
            Self::Json => serde_json::from_str::<Value>(raw)
                .map_err(|err| PersistenceError::Codec(err.to_string()))?,
            #[cfg(feature = "toml")]
            Self::Toml => {
                let parsed: toml::Value =
                    toml::from_str(raw).map_err(|err| PersistenceError::Codec(err.to_string()))?;
                toml_to_json_value(parsed)
            }
        };
        if !value.is_object() {
            return Err(PersistenceError::Codec(
                "settings document root must be an object/table".to_owned(),
            ));
        }
        Ok(value)
    }
}

/// 纯数据设置持久化快照（`Send + Sync`，可安全跨线程发送至后台防抖写盘线程）。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSnapshot {
    /// 快照对应的 [`SettingsStore::revision`] 版本号。
    pub revision: u64,
    /// 快照顶层 `schema_version`。
    pub schema_version: u32,
    /// 包含内置段、扩展命名空间与无损未知字段的完整 JSON 文档。
    pub document: Value,
    /// 快照中是否包含未知字段。
    pub has_unknown_fields: bool,
}

impl SettingsSnapshot {
    /// 从 [`SettingsStore`] 捕获一份用于落盘的纯数据快照。
    ///
    /// # Errors
    /// 核心存储序列化失败时返回 [`StoreError`]。
    pub fn from_store(store: &SettingsStore) -> Result<Self, StoreError> {
        let document = store.to_json_value()?;
        Ok(Self {
            revision: store.revision(),
            schema_version: store.schema_version(),
            document,
            has_unknown_fields: store.unknown_fields().has_unknown_fields(),
        })
    }
}

/// 持久化层错误。
#[derive(Debug)]
pub enum PersistenceError {
    /// 磁盘文件高于当前支持版本，明确拒绝加载覆写以保护用户数据。
    FutureSchemaVersion {
        /// 磁盘上发现的更高版本号。
        found: u32,
        /// 当前引擎支持的最高版本号。
        current: u32,
    },
    /// 编解码错误（JSON / TOML 语法或结构错误）。
    Codec(String),
    /// 迁移管线错误（除高版本外的注册/缺步/执行错误）。
    Migration(MigrationError),
    /// 底层文件系统 I/O 错误。
    Io(io::Error),
}

impl fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureSchemaVersion { found, current } => write!(
                f,
                "future schema version {found} exceeds supported version {current}; write rejected"
            ),
            Self::Codec(msg) => write!(f, "settings codec error: {msg}"),
            Self::Migration(err) => write!(f, "settings migration error: {err}"),
            Self::Io(err) => write!(f, "settings io error: {err}"),
        }
    }
}

impl std::error::Error for PersistenceError {}

impl From<io::Error> for PersistenceError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// 持久化加载状态分类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    /// 目标文件不存在，已回退为出厂默认 [`SettingsStore`]。
    CreatedDefault,
    /// 成功读取且未触发迁移或损坏恢复。
    Loaded,
    /// 成功读取并完成了有序版本迁移（已写入 `.bak` 升版前备份）。
    Migrated {
        /// 原始版本号。
        from_version: u32,
        /// 目标版本号。
        to_version: u32,
    },
    /// 文件损坏或反序列化失败，已隔离至 `.corrupt` 并回退为默认配置。
    RecoveredFromCorrupt {
        /// 隔离后的损坏文件备份路径。
        corrupt_backup_path: PathBuf,
        /// 触发隔离的原始错误信息。
        reason: String,
    },
}

/// 从持久化后端加载设置后的完整结果。
#[derive(Debug)]
pub struct PersistenceLoadResult {
    /// 已水合的设置存储实例。
    pub store: SettingsStore,
    /// 本次加载的状态分类。
    pub status: LoadStatus,
    /// 若执行了迁移校验，附带详细迁移报告。
    pub migration_report: Option<MigrationReport>,
    /// 本次加载过程中生成的全部备份文件路径（`.bak` / `.corrupt` / `.unknown-fields.bak`）。
    pub backup_paths: Vec<PathBuf>,
}

/// 单次持久化写入回执。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistenceWriteReport {
    /// 成功落盘的快照版本号。
    pub revision: u64,
    /// 写入字节数。
    pub bytes_written: usize,
}

/// 可插拔持久化后端契约（支持真实文件后端 [`FileSettingsPersistence`] 与内存伪后端
/// [`InMemorySettingsPersistence`]）。
pub trait SettingsPersistenceBackend: Send + Sync {
    /// 加载配置并按给定 [`MigrationPipeline`] 执行版本迁移与未知字段扫描。
    ///
    /// # Errors
    /// 遇到高版本 schema、不可恢复迁移错误或底层 I/O 失败时返回 [`PersistenceError`]。
    fn load(&self, pipeline: &MigrationPipeline)
    -> Result<PersistenceLoadResult, PersistenceError>;

    /// 将纯数据快照原子落盘。
    ///
    /// # Errors
    /// 处于高版本拒写保护状态、编解码失败或底层 I/O 失败时返回 [`PersistenceError`]。
    fn save_snapshot(
        &self,
        snapshot: &SettingsSnapshot,
    ) -> Result<PersistenceWriteReport, PersistenceError>;

    /// 当前后端是否已锁存高版本拒写保护。
    fn is_write_protected(&self) -> bool;
}

/// 基于目标路径追加同目录后缀（保留原文件名扩展，如 `settings.json` → `settings.json.bak`）。
#[must_use]
pub fn sibling_path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// 格式无关原子文件持久化适配器（默认 JSON，启用 `toml` feature 时支持 TOML）。
pub struct FileSettingsPersistence {
    path: PathBuf,
    format: SettingsFormat,
    future_version_guard: Mutex<Option<(u32, u32)>>,
}

impl fmt::Debug for FileSettingsPersistence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSettingsPersistence")
            .field("path", &self.path)
            .field("format", &self.format)
            .field("write_protected", &self.is_write_protected())
            .finish()
    }
}

impl FileSettingsPersistence {
    /// 创建持久化适配器，并按文件后缀自动推断编解码格式（`.toml` 在启用 `toml` feature 时为 TOML，
    /// 其余默认为 JSON）。
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let format = SettingsFormat::from_path(&path);
        Self {
            path,
            format,
            future_version_guard: Mutex::new(None),
        }
    }

    /// 使用显式指定的 [`SettingsFormat`] 创建持久化适配器。
    #[must_use]
    pub fn with_format(path: impl Into<PathBuf>, format: SettingsFormat) -> Self {
        Self {
            path: path.into(),
            format,
            future_version_guard: Mutex::new(None),
        }
    }

    /// 返回目标配置文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 返回当前使用的持久化格式。
    #[must_use]
    pub const fn format(&self) -> SettingsFormat {
        self.format
    }

    /// 返回升版前备份文件路径（`<path>.bak`）。
    #[must_use]
    pub fn migration_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".bak")
    }

    /// 返回损坏隔离备份文件路径（`<path>.corrupt`）。
    #[must_use]
    pub fn corrupt_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".corrupt")
    }

    /// 返回未知字段首次备份文件路径（`<path>.unknown-fields.bak`）。
    #[must_use]
    pub fn unknown_fields_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".unknown-fields.bak")
    }

    /// 便捷方法：直接捕获 [`SettingsStore`] 快照并原子落盘。
    ///
    /// # Errors
    /// 序列化、高版本拒写保护或磁盘写入失败时返回 [`PersistenceError`]。
    pub fn save_store(
        &self,
        store: &SettingsStore,
    ) -> Result<PersistenceWriteReport, PersistenceError> {
        let snapshot = SettingsSnapshot::from_store(store)
            .map_err(|err| PersistenceError::Codec(err.to_string()))?;
        self.save_snapshot(&snapshot)
    }

    fn latch_future_version(&self, found: u32, current: u32) {
        if let Ok(mut guard) = self.future_version_guard.lock() {
            *guard = Some((found, current));
        }
    }

    fn check_future_version_guard(&self) -> Result<(), PersistenceError> {
        if let Ok(guard) = self.future_version_guard.lock()
            && let Some((found, current)) = *guard
        {
            return Err(PersistenceError::FutureSchemaVersion { found, current });
        }
        Ok(())
    }

    fn verify_existing_disk_version(&self, max_supported: u32) -> Result<(), PersistenceError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Ok(()),
        };
        let Ok(doc) = self.format.decode_value(&raw) else {
            return Ok(());
        };
        if let Some(root) = doc.as_object()
            && let Ok(found) = MigrationPipeline::read_version(root)
            && found > max_supported
        {
            self.latch_future_version(found, max_supported);
            return Err(PersistenceError::FutureSchemaVersion {
                found,
                current: max_supported,
            });
        }
        Ok(())
    }

    fn quarantine_corrupt_file(&self, raw: &str, reason: String) -> io::Result<LoadStatus> {
        let corrupt_path = self.corrupt_backup_path();
        if fs::rename(&self.path, &corrupt_path).is_err() {
            write_bytes_atomic(&corrupt_path, raw.as_bytes())?;
            let _ = fs::remove_file(&self.path);
        }
        Ok(LoadStatus::RecoveredFromCorrupt {
            corrupt_backup_path: corrupt_path,
            reason,
        })
    }
}

impl SettingsPersistenceBackend for FileSettingsPersistence {
    fn load(
        &self,
        pipeline: &MigrationPipeline,
    ) -> Result<PersistenceLoadResult, PersistenceError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok(PersistenceLoadResult {
                    store: SettingsStore::new(),
                    status: LoadStatus::CreatedDefault,
                    migration_report: None,
                    backup_paths: Vec::new(),
                });
            }
            Err(err) => return Err(PersistenceError::Io(err)),
        };

        let doc = match self.format.decode_value(&raw) {
            Ok(val) => val,
            Err(err) => {
                let status = self.quarantine_corrupt_file(&raw, err.to_string())?;
                let backup_paths = match &status {
                    LoadStatus::RecoveredFromCorrupt {
                        corrupt_backup_path,
                        ..
                    } => vec![corrupt_backup_path.clone()],
                    _ => Vec::new(),
                };
                return Ok(PersistenceLoadResult {
                    store: SettingsStore::new(),
                    status,
                    migration_report: None,
                    backup_paths,
                });
            }
        };

        let load_outcome = match SettingsStore::from_json_value_with_migrations(doc, pipeline) {
            Ok(outcome) => outcome,
            Err(StoreError::Migration(MigrationError::FutureSchemaVersion { found, current })) => {
                self.latch_future_version(found, current);
                return Err(PersistenceError::FutureSchemaVersion { found, current });
            }
            Err(StoreError::Serialization(reason)) => {
                let status = self.quarantine_corrupt_file(&raw, reason)?;
                let backup_paths = match &status {
                    LoadStatus::RecoveredFromCorrupt {
                        corrupt_backup_path,
                        ..
                    } => vec![corrupt_backup_path.clone()],
                    _ => Vec::new(),
                };
                return Ok(PersistenceLoadResult {
                    store: SettingsStore::new(),
                    status,
                    migration_report: None,
                    backup_paths,
                });
            }
            Err(StoreError::Migration(err)) => return Err(PersistenceError::Migration(err)),
            Err(other) => return Err(PersistenceError::Codec(other.to_string())),
        };

        let mut backup_paths = Vec::new();
        let status = if load_outcome.migration_report.was_migrated() {
            let bak_path = self.migration_backup_path();
            write_bytes_atomic(&bak_path, raw.as_bytes())?;
            backup_paths.push(bak_path);
            LoadStatus::Migrated {
                from_version: load_outcome.migration_report.initial_version,
                to_version: load_outcome.migration_report.final_version,
            }
        } else {
            LoadStatus::Loaded
        };

        if load_outcome.store.unknown_fields().has_unknown_fields() {
            let unknown_bak_path = self.unknown_fields_backup_path();
            if !unknown_bak_path.exists() {
                write_bytes_atomic(&unknown_bak_path, raw.as_bytes())?;
                backup_paths.push(unknown_bak_path);
            }
        }

        Ok(PersistenceLoadResult {
            store: load_outcome.store,
            status,
            migration_report: Some(load_outcome.migration_report),
            backup_paths,
        })
    }

    fn save_snapshot(
        &self,
        snapshot: &SettingsSnapshot,
    ) -> Result<PersistenceWriteReport, PersistenceError> {
        self.check_future_version_guard()?;
        self.verify_existing_disk_version(snapshot.schema_version)?;

        let encoded = self.format.encode_value(&snapshot.document)?;
        let bytes = encoded.as_bytes();
        write_bytes_atomic(&self.path, bytes)?;
        Ok(PersistenceWriteReport {
            revision: snapshot.revision,
            bytes_written: bytes.len(),
        })
    }

    fn is_write_protected(&self) -> bool {
        self.future_version_guard
            .lock()
            .is_ok_and(|guard| guard.is_some())
    }
}

/// 同目录临时文件 + `File::sync_all()` + 原子 `rename` 写入原语。
///
/// # Errors
/// 创建父目录、写临时文件、刷盘同步或原子重命名失败时返回底层 [`io::Error`]。
pub fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let raw_file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("settings");
    // 防止超长文件名叠加临时后缀超过 255 字节文件系统限制。
    let file_name = if raw_file_name.len() > 200 {
        "settings"
    } else {
        raw_file_name
    };
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".{file_name}.tmp.{}.{seq}", std::process::id());
    let tmp_path = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };

    let write_res = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// 纯内存伪持久化后端（供无头测试与 [`crate::settings::SettingsController`] 协调单测使用）。
#[derive(Debug, Default)]
pub struct InMemorySettingsPersistence {
    inner: Mutex<InMemoryState>,
}

#[derive(Debug, Default)]
struct InMemoryState {
    document: Option<Value>,
    writes: Vec<SettingsSnapshot>,
    future_version_guard: Option<(u32, u32)>,
    injected_io_error: Option<String>,
}

impl InMemorySettingsPersistence {
    /// 创建空白内存伪持久化后端。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 预置初始 JSON 文档。
    #[must_use]
    pub fn with_initial_document(doc: Value) -> Self {
        Self {
            inner: Mutex::new(InMemoryState {
                document: Some(doc),
                writes: Vec::new(),
                future_version_guard: None,
                injected_io_error: None,
            }),
        }
    }

    /// 模拟高版本拒写保护。
    pub fn set_future_version_guard(&self, guard: Option<(u32, u32)>) {
        if let Ok(mut state) = self.inner.lock() {
            state.future_version_guard = guard;
        }
    }

    /// 注入下一次写入的模拟 I/O 错误（消费后自动清空）。
    pub fn inject_next_io_error(&self, message: impl Into<String>) {
        if let Ok(mut state) = self.inner.lock() {
            state.injected_io_error = Some(message.into());
        }
    }

    /// 返回累计成功写入次数。
    #[must_use]
    pub fn write_count(&self) -> usize {
        self.inner.lock().map_or(0, |s| s.writes.len())
    }

    /// 返回已写入的全部快照历史（按写入先后排序）。
    #[must_use]
    pub fn recorded_writes(&self) -> Vec<SettingsSnapshot> {
        self.inner
            .lock()
            .map_or_else(|_| Vec::new(), |s| s.writes.clone())
    }

    /// 返回最新一次成功写入的快照。
    #[must_use]
    pub fn latest_snapshot(&self) -> Option<SettingsSnapshot> {
        self.inner
            .lock()
            .ok()
            .and_then(|s| s.writes.last().cloned())
    }
}

impl SettingsPersistenceBackend for InMemorySettingsPersistence {
    fn load(
        &self,
        pipeline: &MigrationPipeline,
    ) -> Result<PersistenceLoadResult, PersistenceError> {
        let doc = {
            let state = self
                .inner
                .lock()
                .map_err(|_| PersistenceError::Io(io::Error::other("in-memory lock poisoned")))?;
            state.document.clone()
        };

        let Some(doc) = doc else {
            return Ok(PersistenceLoadResult {
                store: SettingsStore::new(),
                status: LoadStatus::CreatedDefault,
                migration_report: None,
                backup_paths: Vec::new(),
            });
        };

        match SettingsStore::from_json_value_with_migrations(doc, pipeline) {
            Ok(outcome) => {
                let status = if outcome.migration_report.was_migrated() {
                    LoadStatus::Migrated {
                        from_version: outcome.migration_report.initial_version,
                        to_version: outcome.migration_report.final_version,
                    }
                } else {
                    LoadStatus::Loaded
                };
                Ok(PersistenceLoadResult {
                    store: outcome.store,
                    status,
                    migration_report: Some(outcome.migration_report),
                    backup_paths: Vec::new(),
                })
            }
            Err(StoreError::Migration(MigrationError::FutureSchemaVersion { found, current })) => {
                self.set_future_version_guard(Some((found, current)));
                Err(PersistenceError::FutureSchemaVersion { found, current })
            }
            Err(StoreError::Migration(err)) => Err(PersistenceError::Migration(err)),
            Err(other) => Err(PersistenceError::Codec(other.to_string())),
        }
    }

    fn save_snapshot(
        &self,
        snapshot: &SettingsSnapshot,
    ) -> Result<PersistenceWriteReport, PersistenceError> {
        let mut state = self
            .inner
            .lock()
            .map_err(|_| PersistenceError::Io(io::Error::other("in-memory lock poisoned")))?;
        if let Some((found, current)) = state.future_version_guard {
            return Err(PersistenceError::FutureSchemaVersion { found, current });
        }
        if let Some(msg) = state.injected_io_error.take() {
            return Err(PersistenceError::Io(io::Error::other(msg)));
        }
        let encoded_len = serde_json::to_vec(&snapshot.document).map_or(0, |v| v.len());
        state.document = Some(snapshot.document.clone());
        state.writes.push(snapshot.clone());
        Ok(PersistenceWriteReport {
            revision: snapshot.revision,
            bytes_written: encoded_len,
        })
    }

    fn is_write_protected(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|s| s.future_version_guard.is_some())
    }
}

#[cfg(feature = "toml")]
fn json_to_toml_value(value: &Value) -> Option<toml::Value> {
    match value {
        Value::Null => None,
        Value::Bool(b) => Some(toml::Value::Boolean(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(toml::Value::Integer(i))
            } else if let Some(u) = n.as_u64() {
                if let Ok(i) = i64::try_from(u) {
                    Some(toml::Value::Integer(i))
                } else {
                    Some(toml::Value::Float(u as f64))
                }
            } else {
                n.as_f64().map(toml::Value::Float)
            }
        }
        Value::String(s) => Some(toml::Value::String(s.clone())),
        Value::Array(items) => {
            let converted: Vec<toml::Value> = items.iter().filter_map(json_to_toml_value).collect();
            Some(toml::Value::Array(converted))
        }
        Value::Object(map) => {
            let mut table = toml::map::Map::new();
            for (k, v) in map {
                if let Some(converted) = json_to_toml_value(v) {
                    table.insert(k.clone(), converted);
                }
            }
            Some(toml::Value::Table(table))
        }
    }
}

#[cfg(feature = "toml")]
fn toml_to_json_value(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::from(i),
        toml::Value::Float(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(dt) => Value::String(dt.to_string()),
        toml::Value::Array(items) => {
            Value::Array(items.into_iter().map(toml_to_json_value).collect())
        }
        toml::Value::Table(table) => {
            let mut map = serde_json::Map::new();
            for (k, v) in table {
                map.insert(k, toml_to_json_value(v));
            }
            Value::Object(map)
        }
    }
}
