//! 安装产物维护代理后端抽象（[`InstallArtifactsBackend`]）与纯标准库默认实现
//! （[`DefaultInstallArtifactsBackend`]）。
//!
//! 关键安全与性能不变量（ADR-0135）：
//! 1. **零启动开销早退**：`query()` 首步对 `install_dir/.unbound-installer-receipt.json` 执行单次
//!    `std::fs::metadata()` 检查；缺失时立即返回 `Ok(None)`，严禁拉起任何子进程；
//! 2. **旧版维护代理静默降级**：存量不支持 `artifacts` 子命令的卸载程序退出非零时，静默返回
//!    `Ok(None)` 以隐藏设置项且不报错；
//! 3. **Windows 无窗调用**：使用标准库 `std::os::windows::process::CommandExt::creation_flags`
//!    附加 `CREATE_NO_WINDOW`，零 Win32 FFI crate 依赖；
//! 4. **提权临时文件安全与即时清理**：每次 `apply()` 在当前用户临时目录下创建独立随机子目录
//!    （Unix 显式设置 `0o700`，拒绝覆盖已有目录），读取结果文件后立即通过 RAII 守卫删除整个子目录。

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

/// 维护代理 `stderr` 摘要的最大保留字节数（8 KiB），防止失控日志撑爆 UI 状态内存。
const MAX_STDERR_SUMMARY_BYTES: usize = 8 * 1024;

/// Windows 无控制台窗口进程创建标志（纯常量，避免引入任何 Win32 FFI crate）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 随机临时子目录创建最大重试次数（避免极小概率碰撞或预创建目录冲突）。
const TEMP_DIR_CREATE_RETRIES: u32 = 16;

/// 进程内递增序号，与系统时钟及随机哈希共同组成隔离临时子目录名。
static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

/// 安装产物维护后端错误类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallArtifactsError {
    /// 文件系统读写、临时目录创建或子进程拉起失败。
    Io(String),
    /// 协议编解码或版本号校验失败。
    Protocol(ProtocolError),
    /// 维护代理非零退出且未产出有效结构化结果文件。
    CommandFailed {
        /// 子进程退出码（被信号终止时为 `None`）。
        exit_code: Option<i32>,
        /// 子进程标准错误摘要（已去除首尾空白）。
        stderr: String,
    },
    /// 调用方提交的变更计划不合法（例如空操作列表或版本不匹配）。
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

/// 最高层测试与沙箱隔离接缝：抽象安装产物探测与批量应用。
///
/// 生产环境由 [`DefaultInstallArtifactsBackend`] 提供纯标准库实现；
/// 单元测试与 `showcase` 模拟沙箱可直接注入确定性内存替身。
pub trait InstallArtifactsBackend: Send + Sync {
    /// 探测当前安装目录的安装产物快照。
    ///
    /// 返回 `Ok(None)` 表示当前不处于受支持的安装态（无收据、无维护代理或旧版代理不支持
    /// `artifacts` 子命令），调用方应静默隐藏「安装」设置页且不向用户报错。
    ///
    /// # Errors
    /// 当维护代理成功返回但协议载荷损坏、或发生非预期读取故障时返回错误。
    fn query(&self) -> Result<Option<ArtifactsQueryResponse>, InstallArtifactsError>;

    /// 提交批量安装产物变更计划并返回结构化执行回执。
    ///
    /// # Errors
    /// 当计划非法、临时文件读写失败、维护代理崩溃或回执协议无效时返回错误。
    fn apply(
        &self,
        plan: &ArtifactsApplyPlan,
    ) -> Result<ArtifactsApplyResult, InstallArtifactsError>;
}

/// 纯标准库默认维护代理后端。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultInstallArtifactsBackend {
    /// 可选显式安装根目录覆盖（缺省解析为当前可执行文件所在目录）。
    install_dir: Option<PathBuf>,
    /// 安装收据文件名（默认 `.unbound-installer-receipt.json`）。
    receipt_file_name: String,
    /// 同目录维护代理可执行文件名（Windows 默认 `uninstall.exe`，其他平台默认 `uninstall`）。
    maintenance_stub_name: String,
    /// 可选临时父目录覆盖（缺省使用 `std::env::temp_dir()`）。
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
    /// 创建面向当前可执行文件目录的默认后端。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建绑定到指定安装目录的后端实例（常用于离线确定性测试或自定义目录探测）。
    #[must_use]
    pub fn for_install_dir(install_dir: impl Into<PathBuf>) -> Self {
        Self {
            install_dir: Some(install_dir.into()),
            ..Self::default()
        }
    }

    /// 覆盖维护代理可执行文件名（如测试中注入轻量脚本或自定义维护程序名）。
    #[must_use]
    pub fn with_maintenance_stub_name(mut self, name: impl Into<String>) -> Self {
        self.maintenance_stub_name = name.into();
        self
    }

    /// 覆盖安装收据文件名。
    #[must_use]
    pub fn with_receipt_file_name(mut self, name: impl Into<String>) -> Self {
        self.receipt_file_name = name.into();
        self
    }

    /// 覆盖随机临时子目录的根路径（便于测试验证临时子目录创建与即时清理）。
    #[must_use]
    pub fn with_temp_root(mut self, temp_root: impl Into<PathBuf>) -> Self {
        self.temp_root = Some(temp_root.into());
        self
    }

    /// 解析当前生效的安装根目录。
    #[must_use]
    pub fn resolved_install_dir(&self) -> Option<PathBuf> {
        if let Some(ref explicit) = self.install_dir {
            return Some(explicit.clone());
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
    }

    /// 解析当前生效的临时父目录。
    #[must_use]
    fn resolved_temp_root(&self) -> PathBuf {
        self.temp_root.clone().unwrap_or_else(std::env::temp_dir)
    }

    /// 解析收据文件路径与维护代理路径；若文件名不安全或收据不存在（单次 `metadata()` 检查），立即返回 `None`。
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
        // 严格执行单次 `metadata()` 快速判定：无收据时零子进程立即早退。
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

        // 旧版维护代理（v0.1.0 / v0.2.x 纯 Stub）不支持 `artifacts` 子命令会非零退出：
        // 静默判定不可用并隐藏设置页，绝不向用户报错。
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

        // 优先回读 `--result-file`（受限读取防超大文件 OOM）：即使维护代理因 `partial` /
        // `elevation_cancelled` / `failed` 以非零状态码退出，仍可能已写出完整的结构化结果 JSON。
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

        // 显式提前销毁临时子目录，确保结果读回后立即清理不留残余。
        drop(temp_run_dir);
        parsed
    }
}

/// 校验文件名仅为单个普通路径组件（禁止空串、NUL、`..`、路径分隔符与绝对路径），
/// 防止 `install_dir.join(name)` 发生路径遍历或根目录覆盖。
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

/// 受字节上限约束的文件文本读取：最多读取 `max_bytes + 1` 字节，超限即拒绝以防 OOM。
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

/// 按 UTF-8 字符边界安全截断字符串，确保字节长度不超过 `max_bytes` 且绝不在多字节字符中间切分。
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

/// 构造维护代理子进程命令并在 Windows 启用无控制台窗口标志。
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

/// 以 `create_new(true)` 语义写入全新文件，拒绝覆写已存在路径或符号链接。
fn write_new_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// 单次批量应用专用的随机隔离临时子目录 RAII 守卫（离开作用域立即清理）。
struct TempRunDir {
    path: PathBuf,
}

impl TempRunDir {
    /// 在指定临时根目录下创建全新的随机子目录（不复写已有目录；Unix 设 `0o700`）。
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
