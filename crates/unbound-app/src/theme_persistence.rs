use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use unbound_theme::{
    CURRENT_THEME_SCHEMA_VERSION, DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION, DiagnosticSeverity,
    ThemeDiagnostic, ThemeDiagnostics, ThemeDirtyFlags, ThemeEditorSession, ThemeMigrationError,
    ThemeRevision, ThemeSet, ThemeStore, ThemeStoreError, sanitize_theme_file_for_import,
};

pub const DEFAULT_THEME_SAVE_DEBOUNCE_MS: u64 = 300;
pub const DIAG_THEME_PERSISTENCE_NOT_FOUND: &str = "THEME_PERSISTENCE_NOT_FOUND";
pub const DIAG_THEME_PERSISTENCE_IO_ERROR: &str = "THEME_PERSISTENCE_IO_ERROR";
pub const DIAG_THEME_PERSISTENCE_CORRUPT_QUARANTINED: &str =
    "THEME_PERSISTENCE_CORRUPT_QUARANTINED";

#[derive(Debug)]
pub enum ThemePersistenceError {
    FutureVersionWriteProtected { found: u32, max_supported: u32 },
    Store(ThemeStoreError),
    Io(io::Error),
}

impl fmt::Display for ThemePersistenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureVersionWriteProtected {
                found,
                max_supported,
            } => write!(
                f,
                "theme file uses future schema_version {found} (max supported {max_supported}); write blocked to prevent data loss"
            ),
            Self::Store(err) => write!(f, "theme store error: {err}"),
            Self::Io(err) => write!(f, "theme persistence I/O error: {err}"),
        }
    }
}

impl std::error::Error for ThemePersistenceError {}

impl From<ThemeStoreError> for ThemePersistenceError {
    fn from(value: ThemeStoreError) -> Self {
        Self::Store(value)
    }
}

impl From<io::Error> for ThemePersistenceError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeLoadStatus {
    MissingFallbackSafe,
    Loaded,
    FallbackCorrupt {
        corrupt_backup_path: Option<PathBuf>,
        reason: String,
    },
    FallbackFutureVersion {
        found: u32,
        max_supported: u32,
    },
    FallbackReadError {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeLoadOutcome {
    pub status: ThemeLoadStatus,
    pub revision: ThemeRevision,
    pub dirty_flags: ThemeDirtyFlags,
    pub diagnostics: ThemeDiagnostics,
    pub write_protected: bool,
    pub was_clamped: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ThemeSaveReport {
    pub revision: ThemeRevision,
    pub bytes_written: usize,
}

#[must_use]
pub fn sibling_path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub fn write_theme_json_atomic(target: &Path, json: &str) -> io::Result<usize> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let raw_file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("theme");
    let file_name = if raw_file_name.len() > 200 {
        "theme"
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

    let bytes = json.as_bytes();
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
    Ok(bytes.len())
}

#[derive(Clone, Debug)]
pub struct ThemePersistenceBridge {
    path: PathBuf,
    debounce_ms: u64,
    pending_revision: Option<ThemeRevision>,
    last_change_ms: Option<u64>,
    last_saved_revision: Option<ThemeRevision>,
    future_version_guard: Option<(u32, u32)>,
}

impl ThemePersistenceBridge {
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, debounce_ms: u64) -> Self {
        Self {
            path: path.into(),
            debounce_ms,
            pending_revision: None,
            last_change_ms: None,
            last_saved_revision: None,
            future_version_guard: None,
        }
    }

    #[must_use]
    pub fn with_default_debounce(path: impl Into<PathBuf>) -> Self {
        Self::new(path, DEFAULT_THEME_SAVE_DEBOUNCE_MS)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn corrupt_backup_path(&self) -> PathBuf {
        sibling_path_with_suffix(&self.path, ".corrupt")
    }

    #[must_use]
    pub const fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    #[must_use]
    pub const fn has_pending_save(&self) -> bool {
        self.pending_revision.is_some()
    }

    #[must_use]
    pub const fn last_saved_revision(&self) -> Option<ThemeRevision> {
        self.last_saved_revision
    }

    #[must_use]
    pub const fn is_write_protected(&self) -> bool {
        self.future_version_guard.is_some()
    }

    pub fn clear_write_protection(&mut self) {
        self.future_version_guard = None;
    }

    pub fn load_into_store(&mut self, store: &ThemeStore) -> ThemeLoadOutcome {
        self.pending_revision = None;
        self.last_change_ms = None;

        match fs::read_to_string(&self.path) {
            Ok(raw) => match store.hydrate_theme_json(&raw) {
                Ok(outcome) => {
                    self.future_version_guard = None;
                    let mut revision = outcome.revision;
                    let mut dirty_flags = outcome.dirty_flags;
                    let mut diagnostics = outcome.diagnostics;
                    let mut was_clamped = false;

                    if let (Ok(loaded_file), Ok(resolve_ctx)) =
                        (store.current_file(), store.resolve_context())
                    {
                        let (sanitized, sanitize_diagnostics, clamped) =
                            sanitize_theme_file_for_import(
                                &loaded_file,
                                &ThemeSet::default_set(),
                                resolve_ctx,
                            );
                        if clamped {
                            was_clamped = true;
                            if let Ok(replaced) = store.replace_file(sanitized, None) {
                                revision = replaced.revision;
                                dirty_flags |= replaced.dirty_flags;
                            }
                            for item in sanitize_diagnostics.items {
                                if !diagnostics.items.contains(&item) {
                                    diagnostics.push(item);
                                }
                            }
                        }
                    }

                    self.last_saved_revision = Some(revision);
                    ThemeLoadOutcome {
                        status: ThemeLoadStatus::Loaded,
                        revision,
                        dirty_flags,
                        diagnostics,
                        write_protected: false,
                        was_clamped,
                    }
                }
                Err(ThemeStoreError::Migration(
                    ThemeMigrationError::UnsupportedFutureVersion {
                        found,
                        max_supported,
                    },
                )) => {
                    self.future_version_guard = Some((found, max_supported));
                    let fallback = match store.hydrate_theme_json_or_safe_fallback(&raw) {
                        Ok(out) => out,
                        Err(err) => {
                            let mut diagnostics = ThemeDiagnostics::new();
                            diagnostics.push(ThemeDiagnostic::new(
                                DiagnosticSeverity::Error,
                                DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION,
                                "schema_version",
                                format!(
                                    "future schema_version {found} (> {max_supported}) and fallback store error: {err}"
                                ),
                                None,
                            ));
                            return ThemeLoadOutcome {
                                status: ThemeLoadStatus::FallbackFutureVersion {
                                    found,
                                    max_supported,
                                },
                                revision: ThemeRevision::INITIAL,
                                dirty_flags: ThemeDirtyFlags::NONE,
                                diagnostics,
                                write_protected: true,
                                was_clamped: false,
                            };
                        }
                    };
                    self.last_saved_revision = Some(fallback.revision);
                    ThemeLoadOutcome {
                        status: ThemeLoadStatus::FallbackFutureVersion {
                            found,
                            max_supported,
                        },
                        revision: fallback.revision,
                        dirty_flags: fallback.dirty_flags,
                        diagnostics: fallback.diagnostics,
                        write_protected: true,
                        was_clamped: false,
                    }
                }
                Err(err) => {
                    self.future_version_guard = None;
                    let reason = err.to_string();
                    let corrupt_backup_path = self.quarantine_corrupt_file(&raw);
                    let mut diagnostics = ThemeDiagnostics::new();
                    if let Some(ref backup) = corrupt_backup_path {
                        diagnostics.push(ThemeDiagnostic::new(
                            DiagnosticSeverity::Info,
                            DIAG_THEME_PERSISTENCE_CORRUPT_QUARANTINED,
                            "$",
                            format!("quarantined invalid theme file to {}", backup.display()),
                            None,
                        ));
                    }
                    match store.hydrate_theme_json_or_safe_fallback(&raw) {
                        Ok(fallback) => {
                            diagnostics.extend(fallback.diagnostics);
                            self.last_saved_revision = Some(fallback.revision);
                            ThemeLoadOutcome {
                                status: ThemeLoadStatus::FallbackCorrupt {
                                    corrupt_backup_path,
                                    reason,
                                },
                                revision: fallback.revision,
                                dirty_flags: fallback.dirty_flags,
                                diagnostics,
                                write_protected: false,
                                was_clamped: false,
                            }
                        }
                        Err(store_err) => {
                            diagnostics.push(ThemeDiagnostic::new(
                                DiagnosticSeverity::Error,
                                DIAG_THEME_PERSISTENCE_IO_ERROR,
                                "$",
                                format!(
                                    "failed to hydrate safe theme fallback after corrupt load: {store_err}"
                                ),
                                None,
                            ));
                            ThemeLoadOutcome {
                                status: ThemeLoadStatus::FallbackCorrupt {
                                    corrupt_backup_path,
                                    reason,
                                },
                                revision: ThemeRevision::INITIAL,
                                dirty_flags: ThemeDirtyFlags::NONE,
                                diagnostics,
                                write_protected: false,
                                was_clamped: false,
                            }
                        }
                    }
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.future_version_guard = None;
                let mut diagnostics = ThemeDiagnostics::new();
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Info,
                    DIAG_THEME_PERSISTENCE_NOT_FOUND,
                    "$",
                    format!(
                        "theme file {} does not exist; using built-in safe theme",
                        self.path.display()
                    ),
                    None,
                ));
                match store.reset_to_safe_theme(None) {
                    Ok(reset) => {
                        diagnostics.extend(reset.diagnostics);
                        self.last_saved_revision = Some(reset.revision);
                        ThemeLoadOutcome {
                            status: ThemeLoadStatus::MissingFallbackSafe,
                            revision: reset.revision,
                            dirty_flags: reset.dirty_flags,
                            diagnostics,
                            write_protected: false,
                            was_clamped: false,
                        }
                    }
                    Err(store_err) => {
                        diagnostics.push(ThemeDiagnostic::new(
                            DiagnosticSeverity::Error,
                            DIAG_THEME_PERSISTENCE_IO_ERROR,
                            "$",
                            format!("failed to reset store to safe theme: {store_err}"),
                            None,
                        ));
                        ThemeLoadOutcome {
                            status: ThemeLoadStatus::MissingFallbackSafe,
                            revision: ThemeRevision::INITIAL,
                            dirty_flags: ThemeDirtyFlags::NONE,
                            diagnostics,
                            write_protected: false,
                            was_clamped: false,
                        }
                    }
                }
            }
            Err(err) => {
                self.future_version_guard = None;
                let reason = err.to_string();
                let mut diagnostics = ThemeDiagnostics::new();
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Error,
                    DIAG_THEME_PERSISTENCE_IO_ERROR,
                    "$",
                    format!(
                        "failed to read theme file {}: {reason}; fell back to built-in safe theme",
                        self.path.display()
                    ),
                    Some("check file permissions and path validity".to_owned()),
                ));
                match store.reset_to_safe_theme(None) {
                    Ok(reset) => {
                        diagnostics.extend(reset.diagnostics);
                        self.last_saved_revision = Some(reset.revision);
                        ThemeLoadOutcome {
                            status: ThemeLoadStatus::FallbackReadError { reason },
                            revision: reset.revision,
                            dirty_flags: reset.dirty_flags,
                            diagnostics,
                            write_protected: false,
                            was_clamped: false,
                        }
                    }
                    Err(store_err) => {
                        diagnostics.push(ThemeDiagnostic::new(
                            DiagnosticSeverity::Error,
                            DIAG_THEME_PERSISTENCE_IO_ERROR,
                            "$",
                            format!("failed to reset store to safe theme: {store_err}"),
                            None,
                        ));
                        ThemeLoadOutcome {
                            status: ThemeLoadStatus::FallbackReadError { reason },
                            revision: ThemeRevision::INITIAL,
                            dirty_flags: ThemeDirtyFlags::NONE,
                            diagnostics,
                            write_protected: false,
                            was_clamped: false,
                        }
                    }
                }
            }
        }
    }

    pub fn notify_store_changed(&mut self, store: &ThemeStore, now_ms: u64) -> bool {
        let Ok(rev) = store.revision() else {
            return false;
        };
        if self.last_saved_revision == Some(rev) || self.pending_revision == Some(rev) {
            return false;
        }
        self.pending_revision = Some(rev);
        self.last_change_ms = Some(now_ms);
        true
    }

    pub fn poll_save(
        &mut self,
        store: &ThemeStore,
        now_ms: u64,
    ) -> Result<Option<ThemeSaveReport>, ThemePersistenceError> {
        let Some(last_change_ms) = self.last_change_ms else {
            return Ok(None);
        };
        if now_ms.saturating_sub(last_change_ms) < self.debounce_ms {
            return Ok(None);
        }
        self.flush_save(store)
    }

    pub fn flush_save(
        &mut self,
        store: &ThemeStore,
    ) -> Result<Option<ThemeSaveReport>, ThemePersistenceError> {
        if self.pending_revision.is_none() {
            return Ok(None);
        }
        let report = self.save_now(store)?;
        Ok(Some(report))
    }

    pub fn save_now(
        &mut self,
        store: &ThemeStore,
    ) -> Result<ThemeSaveReport, ThemePersistenceError> {
        self.check_write_protection()?;
        let current_file = store.current_file()?;
        if current_file.schema_version > CURRENT_THEME_SCHEMA_VERSION {
            return Err(ThemePersistenceError::FutureVersionWriteProtected {
                found: current_file.schema_version,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            });
        }
        self.verify_existing_disk_version(CURRENT_THEME_SCHEMA_VERSION)?;
        let revision = store.revision()?;
        let json = store.export_theme_json()?;
        let bytes_written = write_theme_json_atomic(&self.path, &json)?;
        self.pending_revision = None;
        self.last_change_ms = None;
        self.last_saved_revision = Some(revision);
        Ok(ThemeSaveReport {
            revision,
            bytes_written,
        })
    }

    pub fn commit_and_save_session(
        &mut self,
        store: &ThemeStore,
        session: &mut ThemeEditorSession,
    ) -> Result<ThemeSaveReport, ThemePersistenceError> {
        self.check_write_protection()?;
        let draft = session.draft();
        if draft.schema_version > CURRENT_THEME_SCHEMA_VERSION {
            return Err(ThemePersistenceError::FutureVersionWriteProtected {
                found: draft.schema_version,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            });
        }
        self.verify_existing_disk_version(CURRENT_THEME_SCHEMA_VERSION)?;

        let json = draft
            .to_json_string_pretty()
            .map_err(ThemeStoreError::from)?;
        let bytes_written = write_theme_json_atomic(&self.path, &json)?;
        let outcome = store.replace_file(draft.clone(), None)?;
        let _ = session.apply();
        self.pending_revision = None;
        self.last_change_ms = None;
        self.last_saved_revision = Some(outcome.revision);
        Ok(ThemeSaveReport {
            revision: outcome.revision,
            bytes_written,
        })
    }

    fn check_write_protection(&self) -> Result<(), ThemePersistenceError> {
        if let Some((found, max_supported)) = self.future_version_guard {
            return Err(ThemePersistenceError::FutureVersionWriteProtected {
                found,
                max_supported,
            });
        }
        Ok(())
    }

    fn verify_existing_disk_version(
        &mut self,
        max_supported: u32,
    ) -> Result<(), ThemePersistenceError> {
        let raw = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Ok(()),
        };
        let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
            return Ok(());
        };
        if let Some(found_u64) = doc.get("schema_version").and_then(Value::as_u64)
            && let Ok(found) = u32::try_from(found_u64)
            && found > max_supported
        {
            self.future_version_guard = Some((found, max_supported));
            return Err(ThemePersistenceError::FutureVersionWriteProtected {
                found,
                max_supported,
            });
        }
        Ok(())
    }

    fn quarantine_corrupt_file(&self, raw: &str) -> Option<PathBuf> {
        let corrupt_path = self.corrupt_backup_path();
        if fs::rename(&self.path, &corrupt_path).is_ok() {
            return Some(corrupt_path);
        }
        if write_theme_json_atomic(&corrupt_path, raw).is_ok() {
            let _ = fs::remove_file(&self.path);
            return Some(corrupt_path);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use unbound_theme::{
        CURRENT_THEME_SCHEMA_VERSION, DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION,
        DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON, FloatingTintPreset, ThemeKind, safe_theme_file,
    };

    use super::*;

    fn unique_test_dir(tag: &str) -> PathBuf {
        static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "unbound_theme_persistence_test_{tag}_{}_{seq}",
            std::process::id()
        ))
    }

    #[test]
    fn atomic_save_and_debounced_coalescing_roundtrip_without_tmp_leftovers() {
        let dir = unique_test_dir("atomic_debounce");
        let path = dir.join("nested").join("theme.json");
        let _ = fs::remove_dir_all(&dir);

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut bridge = ThemePersistenceBridge::new(&path, 300);

        let missing = bridge.load_into_store(&store);
        assert_eq!(missing.status, ThemeLoadStatus::MissingFallbackSafe);
        assert!(!bridge.has_pending_save());
        assert!(!bridge.notify_store_changed(&store, 1000));

        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(28.0);
            })
            .expect("first change");
        assert!(bridge.notify_store_changed(&store, 1000));
        assert!(bridge.has_pending_save());
        assert_eq!(bridge.poll_save(&store, 1200).expect("not ready yet"), None);

        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(34.0);
                f.intents.tint_preset = Some(FloatingTintPreset::CoolSlate);
            })
            .expect("second change");
        assert!(bridge.notify_store_changed(&store, 1200));
        assert_eq!(
            bridge.poll_save(&store, 1499).expect("still debouncing"),
            None
        );

        let saved = bridge
            .poll_save(&store, 1500)
            .expect("debounced flush succeeds")
            .expect("report present");
        assert_eq!(saved.revision, store.revision().expect("rev"));
        assert!(saved.bytes_written > 0);
        assert!(!bridge.has_pending_save());
        assert_eq!(bridge.last_saved_revision(), Some(saved.revision));

        let parent = path.parent().expect("parent dir");
        let leftover_tmp = fs::read_dir(parent)
            .expect("read parent dir")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains(".tmp."));
        assert!(!leftover_tmp, "atomic write must leave no .tmp files");

        let reloaded_store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut reload_bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let loaded = reload_bridge.load_into_store(&reloaded_store);
        assert_eq!(loaded.status, ThemeLoadStatus::Loaded);
        assert!(!loaded.write_protected);
        assert!(loaded.diagnostics.passed());
        let reloaded_file = reloaded_store.current_file().expect("reloaded file");
        assert_eq!(reloaded_file.overlays.blur_radius, Some(34.0));
        assert_eq!(
            reloaded_file.intents.tint_preset,
            Some(FloatingTintPreset::CoolSlate)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_json_falls_back_to_safe_theme_quarantines_file_and_exposes_diagnostics() {
        let dir = unique_test_dir("corrupt_json");
        let path = dir.join("theme.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create dir");
        fs::write(&path, "{ invalid json !!!").expect("write corrupt json");

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(36.0);
            })
            .expect("seed non-default");

        let mut bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let outcome = bridge.load_into_store(&store);

        assert!(!outcome.write_protected);
        assert!(outcome.diagnostics.has_errors());
        assert!(
            outcome
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON)
        );
        match outcome.status {
            ThemeLoadStatus::FallbackCorrupt {
                corrupt_backup_path,
                ..
            } => {
                let backup = corrupt_backup_path.expect("corrupt backup path");
                assert!(backup.exists());
            }
            other => panic!("expected FallbackCorrupt, got {other:?}"),
        }
        assert_eq!(
            store.current_file().expect("safe fallback"),
            safe_theme_file(ThemeKind::Dark)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn future_schema_version_falls_back_to_safe_theme_and_write_protects_disk_file() {
        let dir = unique_test_dir("future_version");
        let path = dir.join("theme.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create dir");

        let future_version = CURRENT_THEME_SCHEMA_VERSION + 7;
        let future_json = format!(
            r#"{{ "schema_version": {future_version}, "overlays": {{ "blur_radius": 22.0 }} }}"#
        );
        fs::write(&path, &future_json).expect("write future theme");

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let outcome = bridge.load_into_store(&store);

        assert!(outcome.write_protected);
        assert!(bridge.is_write_protected());
        assert_eq!(
            outcome.status,
            ThemeLoadStatus::FallbackFutureVersion {
                found: future_version,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            }
        );
        assert!(outcome.diagnostics.has_errors());
        assert!(
            outcome
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION)
        );
        assert_eq!(
            store.current_file().expect("safe fallback"),
            safe_theme_file(ThemeKind::Dark)
        );

        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(18.0);
            })
            .expect("mutate in memory");
        assert!(bridge.notify_store_changed(&store, 100));
        let save_err = bridge
            .flush_save(&store)
            .expect_err("write protection must block overwriting future file");
        assert!(matches!(
            save_err,
            ThemePersistenceError::FutureVersionWriteProtected {
                found,
                max_supported
            } if found == future_version && max_supported == CURRENT_THEME_SCHEMA_VERSION
        ));
        assert_eq!(
            fs::read_to_string(&path).expect("future file preserved"),
            future_json
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_path_directory_falls_back_to_safe_theme_without_panicking() {
        let dir = unique_test_dir("dir_as_file");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create dir");

        let store = ThemeStore::safe_default(ThemeKind::Light);
        let mut bridge = ThemePersistenceBridge::with_default_debounce(&dir);
        let outcome = bridge.load_into_store(&store);

        assert!(matches!(
            outcome.status,
            ThemeLoadStatus::FallbackReadError { .. }
        ));
        assert!(outcome.diagnostics.has_errors());
        assert!(
            outcome
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_PERSISTENCE_IO_ERROR)
        );
        assert_eq!(
            store.current_file().expect("safe light fallback"),
            safe_theme_file(ThemeKind::Light)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commit_and_save_session_writes_atomically_and_reloads() {
        use unbound_theme::{AccessibilityContext, CornerContext, ThemeResolveContext};

        let dir = unique_test_dir("session_commit");
        let path = dir.join("floating_theme.json");
        let _ = fs::remove_dir_all(&dir);

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let base = ThemeSet::default_set();
        let ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        );

        let initial = bridge.load_into_store(&store);
        assert_eq!(initial.status, ThemeLoadStatus::MissingFallbackSafe);
        assert!(!initial.was_clamped);

        let mut session =
            ThemeEditorSession::new(store.current_file().expect("initial file"), base, ctx);
        let _ = session.edit_draft(|draft| {
            draft.overlays.blur_radius = Some(28.0);
            draft.overlays.surface_opacity = Some(0.76);
        });
        assert!(session.has_uncommitted_changes());

        let report = bridge
            .commit_and_save_session(&store, &mut session)
            .expect("atomic commit save should succeed");
        assert_eq!(report.revision, store.revision().expect("store rev"));
        assert!(report.bytes_written > 0);
        assert!(!session.has_uncommitted_changes());

        let reloaded_store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut reload_bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let reloaded = reload_bridge.load_into_store(&reloaded_store);
        assert_eq!(reloaded.status, ThemeLoadStatus::Loaded);
        assert!(!reloaded.was_clamped);
        let reloaded_file = reloaded_store.current_file().expect("reloaded file");
        assert_eq!(reloaded_file.overlays.blur_radius, Some(28.0));
        assert_eq!(reloaded_file.overlays.surface_opacity, Some(0.76));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_clamps_out_of_range_values_and_quarantines_corrupt_json() {
        use unbound_theme::{FLOATING_BLUR_MAX, FLOATING_SURFACE_OPACITY_MIN};

        let dir = unique_test_dir("clamped_and_corrupt");
        let path = dir.join("clamped_theme.json");
        let _ = fs::remove_dir_all(&dir);

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut bridge = ThemePersistenceBridge::with_default_debounce(&path);

        let out_of_range = r#"{
            "schema_version": 1,
            "meta": {"id": "wild", "name": "Wild"},
            "overlays": {"blur_radius": 999.0, "surface_opacity": 0.01}
        }"#;
        write_theme_json_atomic(&path, out_of_range).expect("write fixture");

        let loaded = bridge.load_into_store(&store);
        assert_eq!(loaded.status, ThemeLoadStatus::Loaded);
        assert!(loaded.was_clamped);
        let current = store.current_file().expect("clamped file");
        assert_eq!(current.overlays.blur_radius, Some(FLOATING_BLUR_MAX));
        assert_eq!(
            current.overlays.surface_opacity,
            Some(FLOATING_SURFACE_OPACITY_MIN)
        );

        write_theme_json_atomic(&path, "{ broken json").expect("write corrupt fixture");
        let recovered = bridge.load_into_store(&store);
        assert!(matches!(
            recovered.status,
            ThemeLoadStatus::FallbackCorrupt { .. }
        ));
        assert!(bridge.corrupt_backup_path().exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn future_schema_version_latches_write_protection_without_mutating_session() {
        use unbound_theme::{
            AccessibilityContext, CornerContext, ThemeFile, ThemeMeta, ThemeResolveContext,
        };

        let dir = unique_test_dir("future_session_protect");
        let path = dir.join("future_theme.json");
        let _ = fs::remove_dir_all(&dir);

        let future = r#"{"schema_version": 99, "meta": {"id": "v99", "name": "Future"}}"#;
        write_theme_json_atomic(&path, future).expect("write future fixture");

        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let mut bridge = ThemePersistenceBridge::with_default_debounce(&path);
        let loaded = bridge.load_into_store(&store);
        assert!(matches!(
            loaded.status,
            ThemeLoadStatus::FallbackFutureVersion { found: 99, .. }
        ));
        assert!(loaded.write_protected);
        assert!(bridge.is_write_protected());

        let ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        );
        let mut session = ThemeEditorSession::new(
            ThemeFile::new(ThemeMeta::new("local", "Local")),
            ThemeSet::default_set(),
            ctx,
        );
        let _ = session.edit_draft(|draft| {
            draft.overlays.blur_radius = Some(30.0);
        });
        let rev_before = store.revision().expect("rev before");
        let save_err = bridge
            .commit_and_save_session(&store, &mut session)
            .expect_err("write protection must block commit");
        assert!(matches!(
            save_err,
            ThemePersistenceError::FutureVersionWriteProtected { found: 99, .. }
        ));
        assert!(session.has_uncommitted_changes());
        assert_eq!(store.revision().expect("rev after"), rev_before);
        assert_eq!(
            fs::read_to_string(&path).expect("future file preserved"),
            future
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
