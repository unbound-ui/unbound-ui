use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use unbound_settings::UpdateChannel;
use unbound_updater::engine::{version_downloads_dir, version_staging_dir};
use unbound_updater::error::{UpdaterError, UpdaterResult};
use unbound_updater::handoff::{
    DEFAULT_HANDOFF_TTL_SECS, HANDOFF_SCHEMA_VERSION, PendingUpdateHandoff, current_unix_secs,
};
use unbound_updater::network::write_file_atomic_private;
use unbound_updater_core::{SemVer, StagedTransactionManifest as CoreStagedTransactionManifest};

pub const UPDATER_LOCK_FILE_NAME: &str = ".updater.lock";
pub const STAGED_META_FILE_NAME: &str = "staged-meta.json";
pub const STAGED_META_SCHEMA_VERSION: u32 = 1;
pub const STAGING_ROOT_DIR_NAME: &str = "staging";
pub const DOWNLOADS_ROOT_DIR_NAME: &str = "downloads";

#[derive(Debug)]
pub enum UpdaterLockError {
    LockedByOtherInstance { lock_path: PathBuf },
    Io(io::Error),
}

impl UpdaterLockError {
    #[must_use]
    pub const fn is_locked_by_other_instance(&self) -> bool {
        matches!(self, Self::LockedByOtherInstance { .. })
    }
}

impl fmt::Display for UpdaterLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LockedByOtherInstance { lock_path } => write!(
                f,
                "another instance is already holding updater lock `{}`",
                lock_path.display()
            ),
            Self::Io(err) => write!(f, "failed to acquire updater lock: {err}"),
        }
    }
}

impl std::error::Error for UpdaterLockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LockedByOtherInstance { .. } => None,
            Self::Io(err) => Some(err),
        }
    }
}

#[derive(Debug)]
pub struct UpdaterProcessLock {
    file: fs::File,
    path: PathBuf,
}

impl UpdaterProcessLock {
    #[must_use]
    pub fn lock_file_path(updates_dir: &Path) -> PathBuf {
        updates_dir.join(UPDATER_LOCK_FILE_NAME)
    }

    pub fn try_acquire(updates_dir: &Path) -> Result<Self, UpdaterLockError> {
        fs::create_dir_all(updates_dir).map_err(UpdaterLockError::Io)?;
        let lock_path = Self::lock_file_path(updates_dir);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(UpdaterLockError::Io)?;
        platform_try_lock(&file, &lock_path)?;
        Ok(Self {
            file,
            path: lock_path,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for UpdaterProcessLock {
    fn drop(&mut self) {
        platform_unlock(&self.file);
    }
}

#[cfg(unix)]
fn platform_try_lock(file: &fs::File, lock_path: &Path) -> Result<(), UpdaterLockError> {
    use std::os::fd::AsRawFd;

    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;

    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    loop {
        let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if err.kind() == io::ErrorKind::WouldBlock {
            return Err(UpdaterLockError::LockedByOtherInstance {
                lock_path: lock_path.to_path_buf(),
            });
        }
        return Err(UpdaterLockError::Io(err));
    }
}

#[cfg(unix)]
fn platform_unlock(file: &fs::File) {
    use std::os::fd::AsRawFd;

    const LOCK_UN: i32 = 8;

    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    let _ = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
}

#[cfg(windows)]
mod windows_lock {
    use std::ffi::c_void;
    use std::fs;
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use super::UpdaterLockError;

    const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
    const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    impl Overlapped {
        fn zeroed() -> Self {
            Self {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            }
        }
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LockFileEx(
            h_file: *mut c_void,
            dw_flags: u32,
            dw_reserved: u32,
            n_number_of_bytes_to_lock_low: u32,
            n_number_of_bytes_to_lock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
        fn UnlockFileEx(
            h_file: *mut c_void,
            dw_reserved: u32,
            n_number_of_bytes_to_unlock_low: u32,
            n_number_of_bytes_to_unlock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }

    pub(super) fn try_lock(file: &fs::File, lock_path: &Path) -> Result<(), UpdaterLockError> {
        let mut overlapped = Overlapped::zeroed();
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_FAIL_IMMEDIATELY | LOCKFILE_EXCLUSIVE_LOCK,
                0,
                u32::MAX,
                u32::MAX,
                &mut overlapped,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if matches!(
            err.raw_os_error(),
            Some(ERROR_LOCK_VIOLATION | ERROR_SHARING_VIOLATION)
        ) {
            Err(UpdaterLockError::LockedByOtherInstance {
                lock_path: lock_path.to_path_buf(),
            })
        } else {
            Err(UpdaterLockError::Io(err))
        }
    }

    pub(super) fn unlock(file: &fs::File) {
        let mut overlapped = Overlapped::zeroed();
        let _ =
            unsafe { UnlockFileEx(file.as_raw_handle(), 0, u32::MAX, u32::MAX, &mut overlapped) };
    }
}

#[cfg(windows)]
fn platform_try_lock(file: &fs::File, lock_path: &Path) -> Result<(), UpdaterLockError> {
    windows_lock::try_lock(file, lock_path)
}

#[cfg(windows)]
fn platform_unlock(file: &fs::File) {
    windows_lock::unlock(file);
}

#[cfg(not(any(unix, windows)))]
fn platform_try_lock(_file: &fs::File, _lock_path: &Path) -> Result<(), UpdaterLockError> {
    Err(UpdaterLockError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        "OS-level file locking is only supported on Unix and Windows",
    )))
}

#[cfg(not(any(unix, windows)))]
fn platform_unlock(_file: &fs::File) {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedMeta {
    pub schema_version: u32,
    pub channel: String,
    pub target_version: String,
    pub file_sizes: BTreeMap<String, u64>,
}

impl StagedMeta {
    #[must_use]
    pub fn file_path(updates_dir: &Path) -> PathBuf {
        updates_dir.join(STAGED_META_FILE_NAME)
    }

    #[must_use]
    pub fn new(
        channel: &UpdateChannel,
        target_version: impl Into<String>,
        file_sizes: BTreeMap<String, u64>,
    ) -> Self {
        Self {
            schema_version: STAGED_META_SCHEMA_VERSION,
            channel: channel.as_str().to_owned(),
            target_version: target_version.into(),
            file_sizes,
        }
    }

    pub fn capture_from_handoff(
        channel: &UpdateChannel,
        handoff: &PendingUpdateHandoff,
    ) -> UpdaterResult<Self> {
        let manifest = CoreStagedTransactionManifest::from_file(&handoff.staged_manifest_path)
            .map_err(UpdaterError::CoreUpdate)?;
        if manifest.target_version.trim() != handoff.target_version.trim() {
            return Err(UpdaterError::Handoff(format!(
                "staged manifest version `{}` does not match handoff version `{}`",
                manifest.target_version, handoff.target_version
            )));
        }
        let manifest_dir = handoff
            .staged_manifest_path
            .parent()
            .unwrap_or(&handoff.staging_dir);
        let mut file_sizes = BTreeMap::new();
        for entry in &manifest.entries {
            let resolved = resolve_staged_entry_path(manifest_dir, &entry.staged_path);
            let metadata = fs::metadata(&resolved).map_err(|err| {
                UpdaterError::Handoff(format!(
                    "failed to stat staged file `{}` (`{}`): {err}",
                    entry.relative_path,
                    resolved.display()
                ))
            })?;
            if !metadata.is_file() {
                return Err(UpdaterError::Handoff(format!(
                    "staged entry `{}` (`{}`) is not a regular file",
                    entry.relative_path,
                    resolved.display()
                )));
            }
            file_sizes.insert(entry.relative_path.clone(), metadata.len());
        }
        Ok(Self::new(
            channel,
            handoff.target_version.clone(),
            file_sizes,
        ))
    }

    pub fn persist_atomic(&self, updates_dir: &Path) -> UpdaterResult<PathBuf> {
        let path = Self::file_path(updates_dir);
        let json = self.to_json_pretty();
        write_file_atomic_private(&path, json.as_bytes())?;
        Ok(path)
    }

    pub fn write_from_handoff(
        updates_dir: &Path,
        channel: &UpdateChannel,
        handoff: &PendingUpdateHandoff,
    ) -> UpdaterResult<Self> {
        let meta = Self::capture_from_handoff(channel, handoff)?;
        let _ = meta.persist_atomic(updates_dir)?;
        Ok(meta)
    }

    const MAX_STAGED_META_BYTES: usize = 2 * 1024 * 1024;

    pub fn load_strict(updates_dir: &Path) -> Result<Self, String> {
        let path = Self::file_path(updates_dir);
        let meta = fs::metadata(&path)
            .map_err(|err| format!("failed to stat staged metadata `{}`: {err}", path.display()))?;
        if meta.len() > Self::MAX_STAGED_META_BYTES as u64 {
            return Err(format!(
                "staged metadata `{}` size {} exceeds maximum allowed {} bytes",
                path.display(),
                meta.len(),
                Self::MAX_STAGED_META_BYTES
            ));
        }
        let raw = fs::read_to_string(&path)
            .map_err(|err| format!("failed to read staged metadata `{}`: {err}", path.display()))?;
        Self::from_json_str(&raw)
    }

    pub fn remove_if_present(updates_dir: &Path) -> io::Result<()> {
        let path = Self::file_path(updates_dir);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::with_capacity(
            128 + self.channel.len() + self.target_version.len() + self.file_sizes.len() * 48,
        );
        let _ = write!(out, "{{\n  \"schema_version\": {}", self.schema_version);
        out.push_str(",\n  \"channel\": ");
        push_json_string(&mut out, &self.channel);
        out.push_str(",\n  \"target_version\": ");
        push_json_string(&mut out, &self.target_version);
        out.push_str(",\n  \"file_sizes\": {");
        if !self.file_sizes.is_empty() {
            out.push('\n');
            for (idx, (rel_path, size)) in self.file_sizes.iter().enumerate() {
                out.push_str("    ");
                push_json_string(&mut out, rel_path);
                let _ = write!(out, ": {size}");
                if idx + 1 < self.file_sizes.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  ");
        }
        out.push_str("}\n}\n");
        out
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        if raw.len() > Self::MAX_STAGED_META_BYTES {
            return Err(format!(
                "staged-meta JSON length {} exceeds maximum allowed {} bytes",
                raw.len(),
                Self::MAX_STAGED_META_BYTES
            ));
        }
        let mut parser = JsonParser::new(raw.as_bytes());
        let meta = parser.parse_staged_meta()?;
        parser.skip_ws();
        if !parser.is_eof() {
            return Err(String::from("unexpected trailing bytes after JSON object"));
        }
        if meta.schema_version != STAGED_META_SCHEMA_VERSION {
            return Err(format!(
                "unsupported staged-meta schema_version: {}",
                meta.schema_version
            ));
        }
        if meta.channel.trim().is_empty() {
            return Err(String::from("staged-meta `channel` must not be empty"));
        }
        if meta.target_version.trim().is_empty() {
            return Err(String::from(
                "staged-meta `target_version` must not be empty",
            ));
        }
        Ok(meta)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagedInvalidReason {
    CorruptedHandoff(String),
    ExpiredHandoff {
        created_at_unix_secs: u64,
        expires_at_unix_secs: u64,
        now_unix_secs: u64,
    },
    InvalidVersion(String),
    AlreadyApplied {
        current_version: String,
        staged_version: String,
    },
    MissingOrInvalidMeta(String),
    ChannelMismatch {
        expected_channel: String,
        actual_channel: String,
    },
    MetaVersionMismatch {
        handoff_version: String,
        meta_version: String,
    },
    MissingCorePath {
        role: &'static str,
        path: PathBuf,
    },
    CorruptedStagedManifest(String),
    MissingStagedFile {
        relative_path: String,
        staged_path: PathBuf,
    },
    StagedFileSizeMismatch {
        relative_path: String,
        expected_bytes: u64,
        actual_bytes: u64,
    },
}

impl fmt::Display for StagedInvalidReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CorruptedHandoff(msg) => write!(f, "corrupted pending-update.json: {msg}"),
            Self::ExpiredHandoff {
                expires_at_unix_secs,
                now_unix_secs,
                ..
            } => write!(
                f,
                "pending update handoff expired (now={now_unix_secs}, expires_at={expires_at_unix_secs})"
            ),
            Self::InvalidVersion(msg) => write!(f, "invalid semantic version: {msg}"),
            Self::AlreadyApplied {
                current_version,
                staged_version,
            } => write!(
                f,
                "staged version `{staged_version}` is already applied (current `{current_version}`)"
            ),
            Self::MissingOrInvalidMeta(msg) => {
                write!(f, "missing or invalid staged-meta.json: {msg}")
            }
            Self::ChannelMismatch {
                expected_channel,
                actual_channel,
            } => write!(
                f,
                "staged channel `{actual_channel}` does not match active channel `{expected_channel}`"
            ),
            Self::MetaVersionMismatch {
                handoff_version,
                meta_version,
            } => write!(
                f,
                "staged-meta version `{meta_version}` does not match handoff version `{handoff_version}`"
            ),
            Self::MissingCorePath { role, path } => {
                write!(
                    f,
                    "missing core staged path `{role}` at `{}`",
                    path.display()
                )
            }
            Self::CorruptedStagedManifest(msg) => {
                write!(f, "corrupted staged manifest.json: {msg}")
            }
            Self::MissingStagedFile {
                relative_path,
                staged_path,
            } => write!(
                f,
                "missing staged file `{relative_path}` at `{}`",
                staged_path.display()
            ),
            Self::StagedFileSizeMismatch {
                relative_path,
                expected_bytes,
                actual_bytes,
            } => write!(
                f,
                "staged file `{relative_path}` size mismatch: expected {expected_bytes} bytes, got {actual_bytes} bytes"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedStagedUpdate {
    pub handoff: PendingUpdateHandoff,
    pub meta: StagedMeta,
    pub verified_file_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagedValidationOutcome {
    NonePending,
    Valid(ValidatedStagedUpdate),
    Invalid {
        reason: StagedInvalidReason,
        handoff: Option<PendingUpdateHandoff>,
    },
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StagedCleanupReport {
    pub removed_pending_handoff: bool,
    pub removed_staged_meta: bool,
    pub removed_staging_dir: bool,
    pub removed_downloads_dir: bool,
    pub ignored_errors: usize,
}

#[must_use]
pub fn validate_staged_update_now(
    updates_dir: &Path,
    current_version: &str,
    expected_channel: &UpdateChannel,
) -> StagedValidationOutcome {
    validate_staged_update(
        updates_dir,
        current_version,
        expected_channel,
        current_unix_secs(),
    )
}

#[must_use]
pub fn validate_staged_update(
    updates_dir: &Path,
    current_version: &str,
    expected_channel: &UpdateChannel,
    now_unix_secs: u64,
) -> StagedValidationOutcome {
    let handoff = match PendingUpdateHandoff::load_if_present(updates_dir) {
        Ok(Some(handoff)) => handoff,
        Ok(None) => return StagedValidationOutcome::NonePending,
        Err(err) => {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::CorruptedHandoff(err.to_string()),
                handoff: None,
            };
        }
    };

    if handoff.schema_version != HANDOFF_SCHEMA_VERSION {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::CorruptedHandoff(format!(
                "unsupported schema_version: {}",
                handoff.schema_version
            )),
            handoff: Some(handoff),
        };
    }

    let exceeds_expires_at = now_unix_secs > handoff.expires_at_unix_secs;
    let exceeds_seven_day_ttl =
        now_unix_secs.saturating_sub(handoff.created_at_unix_secs) > DEFAULT_HANDOFF_TTL_SECS;
    if exceeds_expires_at || exceeds_seven_day_ttl {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::ExpiredHandoff {
                created_at_unix_secs: handoff.created_at_unix_secs,
                expires_at_unix_secs: handoff.expires_at_unix_secs,
                now_unix_secs,
            },
            handoff: Some(handoff),
        };
    }

    let current_sem = match SemVer::parse(current_version) {
        Ok(ver) => ver,
        Err(err) => {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::InvalidVersion(format!(
                    "current version `{current_version}`: {err}"
                )),
                handoff: Some(handoff),
            };
        }
    };
    let staged_sem = match SemVer::parse(&handoff.target_version) {
        Ok(ver) => ver,
        Err(err) => {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::InvalidVersion(format!(
                    "staged version `{}`: {err}",
                    handoff.target_version
                )),
                handoff: Some(handoff),
            };
        }
    };
    if staged_sem <= current_sem {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::AlreadyApplied {
                current_version: current_version.to_owned(),
                staged_version: handoff.target_version.clone(),
            },
            handoff: Some(handoff),
        };
    }

    let meta = match StagedMeta::load_strict(updates_dir) {
        Ok(meta) => meta,
        Err(err) => {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::MissingOrInvalidMeta(err),
                handoff: Some(handoff),
            };
        }
    };
    if meta.channel != expected_channel.as_str() {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::ChannelMismatch {
                expected_channel: expected_channel.as_str().to_owned(),
                actual_channel: meta.channel,
            },
            handoff: Some(handoff),
        };
    }
    let meta_sem_matches = SemVer::parse(&meta.target_version)
        .ok()
        .is_some_and(|meta_sem| meta_sem == staged_sem);
    if !meta_sem_matches || meta.target_version.trim() != handoff.target_version.trim() {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MetaVersionMismatch {
                handoff_version: handoff.target_version.clone(),
                meta_version: meta.target_version,
            },
            handoff: Some(handoff),
        };
    }

    if !handoff.staging_dir.is_dir() {
        let path = handoff.staging_dir.clone();
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "staging_dir",
                path,
            },
            handoff: Some(handoff),
        };
    }
    if !handoff.staged_manifest_path.is_file() {
        let path = handoff.staged_manifest_path.clone();
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "staged_manifest_path",
                path,
            },
            handoff: Some(handoff),
        };
    }
    if !handoff.updater_binary.is_file() {
        let path = handoff.updater_binary.clone();
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::MissingCorePath {
                role: "updater_binary",
                path,
            },
            handoff: Some(handoff),
        };
    }

    let manifest = match CoreStagedTransactionManifest::from_file(&handoff.staged_manifest_path) {
        Ok(manifest) => manifest,
        Err(err) => {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::CorruptedStagedManifest(err.to_string()),
                handoff: Some(handoff),
            };
        }
    };
    if manifest.target_version.trim() != handoff.target_version.trim() {
        return StagedValidationOutcome::Invalid {
            reason: StagedInvalidReason::CorruptedStagedManifest(format!(
                "manifest target_version `{}` does not match handoff `{}`",
                manifest.target_version, handoff.target_version
            )),
            handoff: Some(handoff),
        };
    }

    let manifest_dir = handoff
        .staged_manifest_path
        .parent()
        .unwrap_or(&handoff.staging_dir);
    for entry in &manifest.entries {
        let resolved_path = resolve_staged_entry_path(manifest_dir, &entry.staged_path);
        let Ok(metadata) = fs::metadata(&resolved_path) else {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::MissingStagedFile {
                    relative_path: entry.relative_path.clone(),
                    staged_path: resolved_path,
                },
                handoff: Some(handoff),
            };
        };
        if !metadata.is_file() {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::MissingStagedFile {
                    relative_path: entry.relative_path.clone(),
                    staged_path: resolved_path,
                },
                handoff: Some(handoff),
            };
        }
        let Some(&expected_bytes) = meta.file_sizes.get(&entry.relative_path) else {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::MissingOrInvalidMeta(format!(
                    "staged-meta.json missing file_sizes entry for `{}`",
                    entry.relative_path
                )),
                handoff: Some(handoff),
            };
        };
        let actual_bytes = metadata.len();
        if actual_bytes != expected_bytes {
            return StagedValidationOutcome::Invalid {
                reason: StagedInvalidReason::StagedFileSizeMismatch {
                    relative_path: entry.relative_path.clone(),
                    expected_bytes,
                    actual_bytes,
                },
                handoff: Some(handoff),
            };
        }
    }

    let verified_file_count = manifest.entries.len();
    StagedValidationOutcome::Valid(ValidatedStagedUpdate {
        handoff,
        meta,
        verified_file_count,
    })
}

#[must_use]
pub fn cleanup_invalid_staged_update(
    updates_dir: &Path,
    handoff: Option<&PendingUpdateHandoff>,
    also_remove_downloads: bool,
) -> StagedCleanupReport {
    let mut report = StagedCleanupReport::default();

    let pending_path = PendingUpdateHandoff::file_path(updates_dir);
    if pending_path.exists() {
        match fs::remove_file(&pending_path) {
            Ok(()) => report.removed_pending_handoff = true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(_) => report.ignored_errors += 1,
        }
    }

    let meta_path = StagedMeta::file_path(updates_dir);
    if meta_path.exists() {
        match fs::remove_file(&meta_path) {
            Ok(()) => report.removed_staged_meta = true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(_) => report.ignored_errors += 1,
        }
    }

    if let Some(handoff) = handoff {
        let staging_root = updates_dir.join(STAGING_ROOT_DIR_NAME);
        let mut staging_candidates = Vec::new();
        if is_safe_direct_child_under(&staging_root, &handoff.staging_dir) {
            staging_candidates.push(handoff.staging_dir.clone());
        }
        let canonical_version_staging = version_staging_dir(updates_dir, &handoff.target_version);
        if is_safe_direct_child_under(&staging_root, &canonical_version_staging)
            && !staging_candidates.contains(&canonical_version_staging)
        {
            staging_candidates.push(canonical_version_staging);
        }
        for candidate in staging_candidates {
            if candidate.exists() {
                match remove_path_best_effort(&candidate) {
                    Ok(true) => report.removed_staging_dir = true,
                    Ok(false) => {}
                    Err(_) => report.ignored_errors += 1,
                }
            }
        }

        if also_remove_downloads {
            let downloads_root = updates_dir.join(DOWNLOADS_ROOT_DIR_NAME);
            let downloads_dir = version_downloads_dir(updates_dir, &handoff.target_version);
            if is_safe_direct_child_under(&downloads_root, &downloads_dir) && downloads_dir.exists()
            {
                match remove_path_best_effort(&downloads_dir) {
                    Ok(true) => report.removed_downloads_dir = true,
                    Ok(false) => {}
                    Err(_) => report.ignored_errors += 1,
                }
            }
        }
    }

    report
}

#[must_use]
pub fn validate_and_cleanup_staged_update(
    updates_dir: &Path,
    current_version: &str,
    expected_channel: &UpdateChannel,
    now_unix_secs: u64,
) -> (StagedValidationOutcome, Option<StagedCleanupReport>) {
    let outcome = validate_staged_update(
        updates_dir,
        current_version,
        expected_channel,
        now_unix_secs,
    );
    let cleanup = match &outcome {
        StagedValidationOutcome::Invalid { reason, handoff } => {
            let also_remove_downloads =
                matches!(reason, StagedInvalidReason::AlreadyApplied { .. });
            Some(cleanup_invalid_staged_update(
                updates_dir,
                handoff.as_ref(),
                also_remove_downloads,
            ))
        }
        StagedValidationOutcome::NonePending | StagedValidationOutcome::Valid(_) => None,
    };
    (outcome, cleanup)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OrphanCleanupReport {
    pub removed_staging_entries: usize,
    pub removed_download_entries: usize,
    pub kept_entries: usize,
    pub failed_entries: usize,
}

impl OrphanCleanupReport {
    #[must_use]
    pub const fn total_removed(&self) -> usize {
        self.removed_staging_entries + self.removed_download_entries
    }
}

#[must_use]
pub fn cleanup_orphan_version_dirs(
    _lock: &UpdaterProcessLock,
    updates_dir: &Path,
    keep_version: Option<&str>,
) -> OrphanCleanupReport {
    let normalized_keep = keep_version.map(str::trim).filter(|s| !s.is_empty());
    let mut report = OrphanCleanupReport::default();

    cleanup_children_except(
        &updates_dir.join(STAGING_ROOT_DIR_NAME),
        normalized_keep,
        &mut report.removed_staging_entries,
        &mut report.kept_entries,
        &mut report.failed_entries,
    );
    cleanup_children_except(
        &updates_dir.join(DOWNLOADS_ROOT_DIR_NAME),
        normalized_keep,
        &mut report.removed_download_entries,
        &mut report.kept_entries,
        &mut report.failed_entries,
    );

    report
}

fn cleanup_children_except(
    parent_dir: &Path,
    keep_name: Option<&str>,
    removed_counter: &mut usize,
    kept_counter: &mut usize,
    failed_counter: &mut usize,
) {
    let Ok(entries) = fs::read_dir(parent_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        if keep_name.is_some_and(|keep| file_name.to_str() == Some(keep)) {
            *kept_counter += 1;
            continue;
        }
        let path = entry.path();
        match remove_path_best_effort(&path) {
            Ok(true) => *removed_counter += 1,
            Ok(false) => {}
            Err(_) => *failed_counter += 1,
        }
    }
}

fn remove_path_best_effort(path: &Path) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    let result = if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn resolve_staged_entry_path(manifest_dir: &Path, staged_path: &Path) -> PathBuf {
    if staged_path.is_absolute() {
        staged_path.to_path_buf()
    } else {
        manifest_dir.join(staged_path)
    }
}

fn is_safe_direct_child_under(parent: &Path, candidate: &Path) -> bool {
    let Ok(rel) = candidate.strip_prefix(parent) else {
        return false;
    };
    let mut comps = rel.components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    const fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\n' | b'\r' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        self.skip_ws();
        match self.bump() {
            Some(actual) if actual == expected => Ok(()),
            Some(actual) => Err(format!(
                "expected `{}` at byte {}, got `{}`",
                expected as char,
                self.pos.saturating_sub(1),
                actual as char
            )),
            None => Err(format!("unexpected EOF, expected `{}`", expected as char)),
        }
    }

    fn parse_staged_meta(&mut self) -> Result<StagedMeta, String> {
        self.expect_byte(b'{')?;
        let mut schema_version: Option<u32> = None;
        let mut channel: Option<String> = None;
        let mut target_version: Option<String> = None;
        let mut file_sizes: Option<BTreeMap<String, u64>> = None;

        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Err(String::from("staged-meta object is empty"));
        }

        loop {
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            match key.as_str() {
                "schema_version" => {
                    if schema_version.is_some() {
                        return Err(String::from("duplicate field `schema_version`"));
                    }
                    let val = self.parse_u64()?;
                    let ver = u32::try_from(val)
                        .map_err(|_| format!("`schema_version` out of u32 range: {val}"))?;
                    schema_version = Some(ver);
                }
                "channel" => {
                    if channel.is_some() {
                        return Err(String::from("duplicate field `channel`"));
                    }
                    channel = Some(self.parse_string()?);
                }
                "target_version" => {
                    if target_version.is_some() {
                        return Err(String::from("duplicate field `target_version`"));
                    }
                    target_version = Some(self.parse_string()?);
                }
                "file_sizes" => {
                    if file_sizes.is_some() {
                        return Err(String::from("duplicate field `file_sizes`"));
                    }
                    file_sizes = Some(self.parse_u64_map()?);
                }
                other => {
                    return Err(format!("unknown field `{other}` in staged-meta.json"));
                }
            }

            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                Some(other) => {
                    return Err(format!(
                        "expected `,` or `}}` at byte {}, got `{}`",
                        self.pos.saturating_sub(1),
                        other as char
                    ));
                }
                None => return Err(String::from("unexpected EOF inside staged-meta object")),
            }
        }

        Ok(StagedMeta {
            schema_version: schema_version
                .ok_or_else(|| String::from("missing field `schema_version`"))?,
            channel: channel.ok_or_else(|| String::from("missing field `channel`"))?,
            target_version: target_version
                .ok_or_else(|| String::from("missing field `target_version`"))?,
            file_sizes: file_sizes.ok_or_else(|| String::from("missing field `file_sizes`"))?,
        })
    }

    fn parse_u64_map(&mut self) -> Result<BTreeMap<String, u64>, String> {
        self.expect_byte(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(map);
        }
        loop {
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            let val = self.parse_u64()?;
            if map.contains_key(&key) {
                return Err(format!("duplicate key `{key}` in `file_sizes`"));
            }
            map.insert(key, val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                Some(other) => {
                    return Err(format!(
                        "expected `,` or `}}` in `file_sizes`, got `{}`",
                        other as char
                    ));
                }
                None => return Err(String::from("unexpected EOF inside `file_sizes`")),
            }
        }
        Ok(map)
    }

    fn parse_u64(&mut self) -> Result<u64, String> {
        self.skip_ws();
        let start = self.pos;
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return Err(String::from("leading zero not allowed in JSON integer"));
                }
                return Ok(0);
            }
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(format!("expected unsigned integer at byte {start}"));
            }
        }
        let slice = self
            .bytes
            .get(start..self.pos)
            .ok_or_else(|| String::from("integer slice out of bounds"))?;
        let text = std::str::from_utf8(slice).map_err(|err| err.to_string())?;
        text.parse::<u64>()
            .map_err(|err| format!("invalid u64 `{text}`: {err}"))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut raw_buf = Vec::new();
        while let Some(byte) = self.bump() {
            match byte {
                b'"' => {
                    return String::from_utf8(raw_buf)
                        .map_err(|err| format!("invalid UTF-8 in JSON string: {err}"));
                }
                b'\\' => {
                    let escaped = self
                        .bump()
                        .ok_or_else(|| String::from("unexpected EOF in JSON string escape"))?;
                    match escaped {
                        b'"' => raw_buf.push(b'"'),
                        b'\\' => raw_buf.push(b'\\'),
                        b'/' => raw_buf.push(b'/'),
                        b'b' => raw_buf.push(0x08),
                        b'f' => raw_buf.push(0x0C),
                        b'n' => raw_buf.push(b'\n'),
                        b'r' => raw_buf.push(b'\r'),
                        b't' => raw_buf.push(b'\t'),
                        b'u' => {
                            let code_unit = self.parse_hex4()?;
                            let ch = if (0xD800..=0xDBFF).contains(&code_unit) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err(String::from(
                                        "expected low surrogate escape after high surrogate",
                                    ));
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(String::from("invalid UTF-16 low surrogate"));
                                }
                                let combined = 0x10000
                                    + ((u32::from(code_unit - 0xD800) << 10)
                                        | u32::from(low - 0xDC00));
                                char::from_u32(combined)
                                    .ok_or_else(|| String::from("invalid unicode scalar value"))?
                            } else {
                                char::from_u32(u32::from(code_unit))
                                    .ok_or_else(|| String::from("invalid unicode escape"))?
                            };
                            let mut utf8 = [0u8; 4];
                            raw_buf.extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes());
                        }
                        other => {
                            return Err(format!("unsupported JSON escape `\\{}`", other as char));
                        }
                    }
                }
                b if b < 0x20 => {
                    return Err(String::from("unescaped control character in JSON string"));
                }
                b => raw_buf.push(b),
            }
        }
        Err(String::from("unterminated JSON string"))
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut value = 0u16;
        for _ in 0..4 {
            let b = self
                .bump()
                .ok_or_else(|| String::from("unexpected EOF in \\uXXXX escape"))?;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(format!("invalid hex digit `{}` in \\uXXXX", b as char)),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }
}
