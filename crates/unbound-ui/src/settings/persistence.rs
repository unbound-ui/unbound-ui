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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsFormat {
    #[default]
    Json,
    #[cfg(feature = "toml")]
    Toml,
}

impl SettingsFormat {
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

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSnapshot {
    pub revision: u64,
    pub schema_version: u32,
    pub document: Value,
    pub has_unknown_fields: bool,
}

impl SettingsSnapshot {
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

#[derive(Debug)]
pub enum PersistenceError {
    FutureSchemaVersion { found: u32, current: u32 },
    Codec(String),
    Migration(MigrationError),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    CreatedDefault,
    Loaded,
    Migrated {
        from_version: u32,
        to_version: u32,
    },
    RecoveredFromCorrupt {
        corrupt_backup_path: PathBuf,
        reason: String,
    },
}

#[derive(Debug)]
pub struct PersistenceLoadResult {
    pub store: SettingsStore,
    pub status: LoadStatus,
    pub migration_report: Option<MigrationReport>,
    pub backup_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistenceWriteReport {
    pub revision: u64,
    pub bytes_written: usize,
}

pub trait SettingsPersistenceBackend: Send + Sync {
    fn load(&self, pipeline: &MigrationPipeline)
    -> Result<PersistenceLoadResult, PersistenceError>;

    fn save_snapshot(
        &self,
        snapshot: &SettingsSnapshot,
    ) -> Result<PersistenceWriteReport, PersistenceError>;

    fn is_write_protected(&self) -> bool;
}

#[must_use]
pub fn sibling_path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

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

    #[must_use]
    pub fn with_format(path: impl Into<PathBuf>, format: SettingsFormat) -> Self {
        Self {
            path: path.into(),
            format,
            future_version_guard: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub const fn format(&self) -> SettingsFormat {
        self.format
    }

    #[must_use]
    pub fn migration_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".bak")
    }

    #[must_use]
    pub fn corrupt_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".corrupt")
    }

    #[must_use]
    pub fn unknown_fields_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".unknown-fields.bak")
    }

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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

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

    pub fn set_future_version_guard(&self, guard: Option<(u32, u32)>) {
        if let Ok(mut state) = self.inner.lock() {
            state.future_version_guard = guard;
        }
    }

    pub fn inject_next_io_error(&self, message: impl Into<String>) {
        if let Ok(mut state) = self.inner.lock() {
            state.injected_io_error = Some(message.into());
        }
    }

    #[must_use]
    pub fn write_count(&self) -> usize {
        self.inner.lock().map_or(0, |s| s.writes.len())
    }

    #[must_use]
    pub fn recorded_writes(&self) -> Vec<SettingsSnapshot> {
        self.inner
            .lock()
            .map_or_else(|_| Vec::new(), |s| s.writes.clone())
    }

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
