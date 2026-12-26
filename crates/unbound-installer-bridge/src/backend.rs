use std::collections::hash_map::RandomState;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::protocol::{
    ARTIFACTS_PROTOCOL_VERSION, ArtifactsApplyPlan, ArtifactsApplyResult, ArtifactsQueryResponse,
    INSTALLER_RECEIPT_FILE_NAME, MAINTENANCE_STUB_FILE_NAME, MAX_PROTOCOL_OPERATIONS,
    MAX_PROTOCOL_PAYLOAD_BYTES, ProtocolError, decode_apply_result, decode_query_response,
    encode_apply_plan, is_valid_artifact_id,
};

const MAX_STDERR_SUMMARY_BYTES: usize = 8 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const TEMP_DIR_CREATE_RETRIES: u32 = 16;

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallArtifactsError {
    Io(String),
    Protocol(ProtocolError),
    CommandFailed {
        exit_code: Option<i32>,
        stderr: String,
    },
    InvalidPlan(String),
}

impl fmt::Display for InstallArtifactsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(detail) => write!(f, "install artifacts I/O error: {detail}"),
            Self::Protocol(err) => write!(f, "{err}"),
            Self::CommandFailed { exit_code, stderr } => {
                if stderr.is_empty() {
                    write!(
                        f,
                        "installer maintenance agent exited with code {exit_code:?}"
                    )
                } else {
                    write!(
                        f,
                        "installer maintenance agent failed (code {exit_code:?}): {stderr}"
                    )
                }
            }
            Self::InvalidPlan(detail) => write!(f, "invalid install artifacts plan: {detail}"),
        }
    }
}

impl std::error::Error for InstallArtifactsError {}

impl From<ProtocolError> for InstallArtifactsError {
    fn from(err: ProtocolError) -> Self {
        Self::Protocol(err)
    }
}

pub trait InstallArtifactsBackend: Send + Sync {
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError>;

    fn apply(
        &self,
        plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultInstallArtifactsBackend {
    install_dir: Option<PathBuf>,
    receipt_file_name: String,
    maintenance_stub_name: String,
    temp_root: Option<PathBuf>,
}

impl Default for DefaultInstallArtifactsBackend {
    fn default() -> Self {
        Self {
            install_dir: None,
            receipt_file_name: INSTALLER_RECEIPT_FILE_NAME.to_owned(),
            maintenance_stub_name: MAINTENANCE_STUB_FILE_NAME.to_owned(),
            temp_root: None,
        }
    }
}

impl DefaultInstallArtifactsBackend {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn for_install_dir(install_dir: impl Into<PathBuf>) -> Self {
        Self {
            install_dir: Some(install_dir.into()),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_maintenance_stub_name(mut self, name: impl Into<String>) -> Self {
        self.maintenance_stub_name = name.into();
        self
    }

    #[must_use]
    pub fn with_receipt_file_name(mut self, name: impl Into<String>) -> Self {
        self.receipt_file_name = name.into();
        self
    }

    #[must_use]
    pub fn with_temp_root(mut self, temp_root: impl Into<PathBuf>) -> Self {
        self.temp_root = Some(temp_root.into());
        self
    }

    #[must_use]
    pub fn resolved_install_dir(&self) -> Option<PathBuf> {
        if let Some(ref explicit) = self.install_dir {
            return Some(explicit.clone());
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
    }

    #[must_use]
    fn resolved_temp_root(&self) -> PathBuf {
        self.temp_root.clone().unwrap_or_else(std::env::temp_dir)
    }

    fn resolve_receipt_and_stub(&self) -> Option<(PathBuf, PathBuf)> {
        if !is_safe_single_file_name(&self.receipt_file_name)
            || !is_safe_single_file_name(&self.maintenance_stub_name)
        {
            return None;
        }
        let install_dir = self.resolved_install_dir()?;
        if install_dir.as_os_str().is_empty() {
            return None;
        }
        let receipt_path = install_dir.join(&self.receipt_file_name);
        let receipt_meta = fs::metadata(&receipt_path).ok()?;
        if !receipt_meta.is_file() {
            return None;
        }
        let stub_path = install_dir.join(&self.maintenance_stub_name);
        let stub_meta = fs::metadata(&stub_path).ok()?;
        if !stub_meta.is_file() {
            return None;
        }
        Some((install_dir, stub_path))
    }
}

impl InstallArtifactsBackend for DefaultInstallArtifactsBackend {
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError> {
        let Some((install_dir, stub_path)) = self.resolve_receipt_and_stub() else {
            return Ok(None);
        };

        let mut cmd = build_maintenance_command(&stub_path);
        cmd.arg("artifacts")
            .arg("query")
            .arg("--json")
            .arg("--dir")
            .arg(&install_dir);

        let output = match cmd.output() {
            Ok(out) => out,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(InstallArtifactsError::Io(err.to_string())),
        };

        if !output.status.success() {
            return Ok(None);
        }

        if output.stdout.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
            return Err(InstallArtifactsError::Protocol(ProtocolError::InvalidJson(
                format!(
                    "query stdout ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
                    output.stdout.len()
                ),
            )));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let response = decode_query_response(trimmed)?;
        Ok(Some(response))
    }

    fn apply(
        &self,
        plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError> {
        if plan.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
            return Err(InstallArtifactsError::InvalidPlan(format!(
                "unsupported plan protocol_version {}",
                plan.protocol_version
            )));
        }
        if plan.operations.is_empty() {
            return Err(InstallArtifactsError::InvalidPlan(
                "apply plan must contain at least one operation".to_owned(),
            ));
        }
        if plan.operations.len() > MAX_PROTOCOL_OPERATIONS {
            return Err(InstallArtifactsError::InvalidPlan(format!(
                "apply plan operations count {} exceeds limit {MAX_PROTOCOL_OPERATIONS}",
                plan.operations.len()
            )));
        }
        if plan
            .operations
            .iter()
            .any(|op| !is_valid_artifact_id(&op.id))
        {
            return Err(InstallArtifactsError::InvalidPlan(
                "apply plan contains invalid artifact id".to_owned(),
            ));
        }

        let Some((install_dir, stub_path)) = self.resolve_receipt_and_stub() else {
            return Err(InstallArtifactsError::Io(
                "installer receipt or maintenance stub not found".to_owned(),
            ));
        };

        let encoded_plan = encode_apply_plan(plan)?;
        let temp_run_dir = TempRunDir::create(&self.resolved_temp_root())
            .map_err(|err| InstallArtifactsError::Io(err.to_string()))?;
        let plan_path = temp_run_dir.path().join("plan.json");
        let result_path = temp_run_dir.path().join("result.json");

        write_new_file(&plan_path, encoded_plan.as_bytes())
            .map_err(|err| InstallArtifactsError::Io(err.to_string()))?;

        let mut cmd = build_maintenance_command(&stub_path);
        cmd.arg("artifacts")
            .arg("apply")
            .arg("--dir")
            .arg(&install_dir)
            .arg("--plan-file")
            .arg(&plan_path)
            .arg("--result-file")
            .arg(&result_path);

        let output = cmd
            .output()
            .map_err(|err| InstallArtifactsError::Io(err.to_string()))?;

        let parsed = match read_bounded_to_string(&result_path, MAX_PROTOCOL_PAYLOAD_BYTES) {
            Ok(Some(raw)) if !raw.trim().is_empty() => {
                decode_apply_result(raw.trim()).map_err(Into::into)
            }
            Err(BoundedReadError::TooLarge) => {
                Err(InstallArtifactsError::Protocol(ProtocolError::InvalidJson(
                    format!("result file exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES} bytes"),
                )))
            }
            Ok(_) | Err(BoundedReadError::Io) => {
                if output.stdout.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
                    Err(InstallArtifactsError::Protocol(ProtocolError::InvalidJson(
                        format!(
                            "apply stdout ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
                            output.stdout.len()
                        ),
                    )))
                } else {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    let trimmed_stdout = stdout.trim();
                    if !trimmed_stdout.is_empty()
                        && let Ok(result) = decode_apply_result(trimmed_stdout)
                    {
                        Ok(result)
                    } else if !output.status.success() {
                        let stderr_full = String::from_utf8_lossy(&output.stderr);
                        let stderr =
                            truncate_utf8_bytes(stderr_full.trim(), MAX_STDERR_SUMMARY_BYTES)
                                .to_owned();
                        Err(InstallArtifactsError::CommandFailed {
                            exit_code: output.status.code(),
                            stderr,
                        })
                    } else {
                        Err(InstallArtifactsError::Io(
                            "maintenance agent completed without writing a result payload"
                                .to_owned(),
                        ))
                    }
                }
            }
        };

        drop(temp_run_dir);
        parsed
    }
}

fn is_safe_single_file_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

enum BoundedReadError {
    TooLarge,
    Io,
}

fn read_bounded_to_string(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<String>, BoundedReadError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(BoundedReadError::Io),
    };
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|_| BoundedReadError::Io)?;
    if buf.len() > max_bytes {
        return Err(BoundedReadError::TooLarge);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| BoundedReadError::Io)
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    s.get(..end).unwrap_or_default()
}

fn build_maintenance_command(stub_path: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(stub_path);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(stub_path)
    }
}

fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

struct TempRunDir {
    path: PathBuf,
}

impl TempRunDir {
    fn create(temp_root: &Path) -> io::Result<Self> {
        fs::create_dir_all(temp_root)?;
        let pid = std::process::id();
        for _ in 0..TEMP_DIR_CREATE_RETRIES {
            let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0u128, |d| d.as_nanos());
            let mut hasher_a = RandomState::new().build_hasher();
            hasher_a.write_u32(pid);
            hasher_a.write_u64(seq);
            hasher_a.write_u128(nanos);
            let rand_a = hasher_a.finish();

            let mut hasher_b = RandomState::new().build_hasher();
            hasher_b.write_u64(rand_a);
            hasher_b.write_u64(seq.wrapping_add(1));
            let rand_b = hasher_b.finish();

            let dir_name = format!("unbound-artifacts-{pid}-{rand_a:016x}{rand_b:016x}");
            let candidate = temp_root.join(dir_name);
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700));
                    }
                    return Ok(Self { path: candidate });
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "failed to allocate unique temporary directory for artifacts apply",
        ))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
