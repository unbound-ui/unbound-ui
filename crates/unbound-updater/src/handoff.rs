//! 延迟重启交接协议（[`PendingUpdateHandoff`]）、安装目录权限边界判定与外部更新器拉起器。
//!
//! 核心不变量：
//! - 下载与隔离暂存完成后**绝不提前 `spawn` 外部更新器进程**，仅原子落盘 `updates/pending-update.json`
//!   并交由上层进入 `ReadyToRestart` 状态；
//! - 仅在用户显式触发 `commit_and_restart()` 或宿主退出钩子 `run_exit_handoff()` 检测到有效未过期的
//!   `pending-update.json` 时，才将外部更新器复制至临时目录并构造标准命令行参数拉起；
//! - Windows 受保护目录走 `ShellExecuteW("runas")` 请求 UAC 提权交接，Linux/macOS 只读受管目录映射为
//!   [`InstallCapability::ManagedReadOnly`] 并阻断原地更新。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{UpdaterError, UpdaterResult};
use crate::network::profile::write_file_atomic_private;

/// 待应用更新事务清单默认文件名。
pub const PENDING_HANDOFF_FILE_NAME: &str = "pending-update.json";
/// 隔离暂存目录内多文件替换事务清单文件名。
pub const STAGED_MANIFEST_FILE_NAME: &str = "manifest.json";
/// 外部更新器默认等待主进程退出超时（毫秒，60 秒）。
pub const DEFAULT_WAIT_TIMEOUT_MS: u64 = 60_000;
/// 待应用事务默认有效期（秒，7 天）。
pub const DEFAULT_HANDOFF_TTL_SECS: u64 = 7 * 24 * 60 * 60;
/// 外部更新器默认日志文件名（位于 `updates/updater.log`）。
pub const DEFAULT_UPDATER_LOG_FILE_NAME: &str = "updater.log";
/// 便携版标记文件名（全量兜底解压时必须排除，严禁覆盖）。
pub const PORTABLE_MARKER_FILE_NAME: &str = ".portable";
/// 待应用事务 Schema 版本号。
pub const HANDOFF_SCHEMA_VERSION: u32 = 1;

static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 目标安装目录权限与更新能力分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallCapability {
    /// 用户可写目录或便携模式目录，可直接原地交接。
    WritableUserOrPortable,
    /// Windows 受保护系统目录（如 `Program Files`），需经 UAC 提权交接。
    RequiresElevationUac,
    /// 只读或包管理器受管目录（如 `/usr`、`/opt`、`/snap`、`/nix/store`），阻断原地更新。
    ManagedReadOnly,
}

impl InstallCapability {
    /// 是否允许执行本地原地下载与重启交接。
    #[must_use]
    pub const fn allows_in_place_update(self) -> bool {
        !matches!(self, Self::ManagedReadOnly)
    }

    /// 是否在重启交接时要求 UAC 提权。
    #[must_use]
    pub const fn requires_elevation(self) -> bool {
        matches!(self, Self::RequiresElevationUac)
    }
}

/// 探测当前系统上目标安装目录的更新权限形态。
#[must_use]
pub fn detect_install_capability(target_dir: &Path) -> InstallCapability {
    let is_writable = probe_directory_writable(target_dir);
    classify_install_capability(target_dir, is_writable, cfg!(windows))
}

/// 纯逻辑安装能力分类器（便于跨平台单元测试确定性覆盖三类权限边界）。
#[must_use]
pub fn classify_install_capability(
    target_dir: &Path,
    is_writable: bool,
    is_windows: bool,
) -> InstallCapability {
    if !is_windows && is_unix_managed_readonly_path(target_dir) {
        return InstallCapability::ManagedReadOnly;
    }
    if is_writable {
        return InstallCapability::WritableUserOrPortable;
    }
    if is_windows {
        InstallCapability::RequiresElevationUac
    } else {
        InstallCapability::ManagedReadOnly
    }
}

fn is_unix_managed_readonly_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let managed_prefixes = [
        "/usr/",
        "/usr",
        "/opt/",
        "/snap/",
        "/app/",
        "/nix/store/",
        "/var/lib/flatpak/",
    ];
    managed_prefixes
        .iter()
        .any(|prefix| raw.as_ref() == *prefix || raw.starts_with(prefix))
}

fn probe_directory_writable(dir: &Path) -> bool {
    if !dir.exists() || !dir.is_dir() {
        return false;
    }
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(
        ".unbound-updater-write-probe-{}-{seq}.tmp",
        std::process::id()
    ));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 隔离暂存目录中单个待替换文件条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedReplacementEntry {
    /// 相对目标安装目录的规范化 POSIX 路径。
    pub relative_path: String,
    /// 隔离暂存目录内已校验完成的文件绝对路径。
    pub staged_path: PathBuf,
    /// 预期小写十六进制 SHA-256 摘要。
    pub sha256: String,
    /// 类 Unix 平台是否需要可执行权限位。
    pub executable: bool,
}

/// 隔离暂存目录内写入的事务性多文件替换清单（`updates/staging/<version>/manifest.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedTransactionManifest {
    /// 清单版本号（固定为 `1`）。
    pub schema_version: u32,
    /// 目标版本号。
    pub target_version: String,
    /// 待原子替换文件列表。
    pub entries: Vec<StagedReplacementEntry>,
    /// 需要在更新时同步删除的废弃文件相对路径。
    #[serde(default)]
    pub removed_files: Vec<String>,
}

impl StagedTransactionManifest {
    /// 原子写入 `manifest.json` 到指定路径。
    pub fn write_to_path(&self, path: &Path) -> UpdaterResult<()> {
        let json = serde_json::to_string_pretty(self).map_err(|err| {
            UpdaterError::Handoff(format!("failed to serialize staged manifest: {err}"))
        })?;
        write_file_atomic_private(path, json.as_bytes())
    }
}

/// 落盘于 `updates/pending-update.json` 的延迟重启待应用更新事务。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdateHandoff {
    /// 协议版本号（固定为 `1`）。
    pub schema_version: u32,
    /// 目标版本号。
    pub target_version: String,
    /// 隔离暂存目录（`updates/staging/<version>`）。
    pub staging_dir: PathBuf,
    /// 隔离暂存目录内的 `manifest.json` 路径。
    pub staged_manifest_path: PathBuf,
    /// 最终应用目标安装目录。
    pub target_dir: PathBuf,
    /// 更新完成后重新拉起的宿主主程序路径。
    pub relaunch_exe: PathBuf,
    /// 原始外部更新器可执行文件路径（拉起前复制到临时目录执行）。
    pub updater_binary: PathBuf,
    /// 外部更新器运行日志落盘路径（`updates/updater.log`）。
    pub log_file: PathBuf,
    /// 事务创建 Unix 秒级时间戳。
    pub created_at_unix_secs: u64,
    /// 事务过期 Unix 秒级时间戳。
    pub expires_at_unix_secs: u64,
    /// 是否需要 Windows UAC 提权执行。
    pub requires_elevation: bool,
}

impl PendingUpdateHandoff {
    /// 返回指定 `updates_dir` 下的 `pending-update.json` 默认路径。
    #[must_use]
    pub fn file_path(updates_dir: &Path) -> PathBuf {
        updates_dir.join(PENDING_HANDOFF_FILE_NAME)
    }

    /// 原子落盘 `pending-update.json`。
    pub fn persist_atomic(&self, updates_dir: &Path) -> UpdaterResult<PathBuf> {
        let path = Self::file_path(updates_dir);
        let json = serde_json::to_string_pretty(self).map_err(|err| {
            UpdaterError::Handoff(format!("failed to serialize pending handoff: {err}"))
        })?;
        write_file_atomic_private(&path, json.as_bytes())?;
        Ok(path)
    }

    /// 从 `updates_dir` 读取 `pending-update.json`（若不存在返回 `Ok(None)`）。
    pub fn load_if_present(updates_dir: &Path) -> UpdaterResult<Option<Self>> {
        let path = Self::file_path(updates_dir);
        let raw = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(UpdaterError::Io(err)),
        };
        let parsed: Self = serde_json::from_str(&raw).map_err(|err| {
            UpdaterError::Handoff(format!("corrupted pending-update.json: {err}"))
        })?;
        Ok(Some(parsed))
    }

    /// 删除已交接或失效的 `pending-update.json`。
    pub fn remove_if_present(updates_dir: &Path) -> UpdaterResult<()> {
        let path = Self::file_path(updates_dir);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(UpdaterError::Io(err)),
        }
    }

    /// 校验待应用事务是否合法、未过期且全部必需产物均存在于磁盘。
    pub fn validate(&self, now_unix_secs: u64) -> UpdaterResult<()> {
        if self.schema_version != HANDOFF_SCHEMA_VERSION {
            return Err(UpdaterError::Handoff(format!(
                "unsupported pending handoff schema version: {}",
                self.schema_version
            )));
        }
        if now_unix_secs > self.expires_at_unix_secs {
            return Err(UpdaterError::Handoff(String::from(
                "pending update handoff has expired",
            )));
        }
        if !self.staging_dir.is_dir() {
            return Err(UpdaterError::Handoff(format!(
                "staging directory missing: `{}`",
                self.staging_dir.display()
            )));
        }
        if !self.staged_manifest_path.is_file() {
            return Err(UpdaterError::Handoff(format!(
                "staged manifest missing: `{}`",
                self.staged_manifest_path.display()
            )));
        }
        if !self.updater_binary.is_file() {
            return Err(UpdaterError::Handoff(format!(
                "external updater binary missing: `{}`",
                self.updater_binary.display()
            )));
        }
        Ok(())
    }

    /// 构造外部更新器标准命令行参数列表。
    ///
    /// 固定格式：
    /// `--wait-pid <pid> --wait-timeout-ms <ms> --manifest <path> --target-dir <dir> --relaunch <exe> --log-file <log>`
    #[must_use]
    pub fn build_launch_args(&self, wait_pid: u32, wait_timeout_ms: u64) -> Vec<String> {
        vec![
            String::from("--wait-pid"),
            wait_pid.to_string(),
            String::from("--wait-timeout-ms"),
            wait_timeout_ms.to_string(),
            String::from("--manifest"),
            self.staged_manifest_path.to_string_lossy().into_owned(),
            String::from("--target-dir"),
            self.target_dir.to_string_lossy().into_owned(),
            String::from("--relaunch"),
            self.relaunch_exe.to_string_lossy().into_owned(),
            String::from("--log-file"),
            self.log_file.to_string_lossy().into_owned(),
        ]
    }
}

/// 外部更新器最终启动计划（包含复制到临时目录后的可执行路径与标准参数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalUpdaterLaunchPlan {
    /// 复制到临时目录后的外部更新器可执行文件路径。
    pub temp_updater_binary: PathBuf,
    /// 完整命令行参数列表。
    pub args: Vec<String>,
    /// 是否需要 Windows UAC 提权拉起。
    pub requires_elevation: bool,
}

/// 外部更新器进程启动抽象（默认走操作系统原生拉起，单元测试可注入记录桩避免实际起进程）。
pub trait ProcessLauncher: Send + Sync {
    /// 拉起外部更新器进程并返回可选子进程 PID（UAC `ShellExecuteW` 路径返回 `None`）。
    fn launch(&self, plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>>;
}

/// 操作系统原生外部更新器启动器。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemProcessLauncher;

impl ProcessLauncher for SystemProcessLauncher {
    fn launch(&self, plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
        if plan.requires_elevation {
            return launch_elevated(plan);
        }

        let child = Command::new(&plan.temp_updater_binary)
            .args(&plan.args)
            .spawn()
            .map_err(|err| {
                UpdaterError::Handoff(format!(
                    "failed to spawn external updater `{}`: {err}",
                    plan.temp_updater_binary.display()
                ))
            })?;
        Ok(Some(child.id()))
    }
}

#[cfg(windows)]
fn launch_elevated(plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{PCWSTR, w};

    let file_wide: Vec<u16> = plan
        .temp_updater_binary
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_str = format_windows_command_line(&plan.args);
    let params_wide: Vec<u16> = params_str
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // 安全说明：file_wide 与 params_wide 均为以 NUL 结尾的 UTF-16 缓冲区，在调用期间保持有效。
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(file_wide.as_ptr()),
            PCWSTR(params_wide.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    let code = hinst.0 as isize;
    if code <= 32 {
        return Err(UpdaterError::Handoff(format!(
            "UAC ShellExecuteW(\"runas\") failed or was cancelled by user (code={code})"
        )));
    }
    Ok(None)
}

#[cfg(not(windows))]
fn launch_elevated(_plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
    Err(UpdaterError::Handoff(String::from(
        "elevated UAC relaunch is only supported on Windows",
    )))
}

/// 将参数列表转义为 Windows `ShellExecuteW` 参数串。
#[must_use]
pub fn format_windows_command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                let escaped = arg.replace('"', "\\\"");
                format!("\"{escaped}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 将外部更新器复制到 `updates_dir/tmp/` 并构造完整的 [`ExternalUpdaterLaunchPlan`]。
pub fn prepare_external_updater_launch(
    handoff: &PendingUpdateHandoff,
    updates_dir: &Path,
    wait_pid: u32,
    wait_timeout_ms: u64,
) -> UpdaterResult<ExternalUpdaterLaunchPlan> {
    let now = current_unix_secs();
    handoff.validate(now)?;

    let capability = detect_install_capability(&handoff.target_dir);
    if !capability.allows_in_place_update() {
        return Err(UpdaterError::ManagedReadOnlyInstall {
            target_dir: handoff.target_dir.to_string_lossy().into_owned(),
        });
    }

    let tmp_dir = updates_dir.join("tmp");
    fs::create_dir_all(&tmp_dir)?;
    let updater_name = handoff
        .updater_binary
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pengj-updater");
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_updater_binary = tmp_dir.join(format!("runner-{wait_pid}-{seq}-{updater_name}"));
    fs::copy(&handoff.updater_binary, &temp_updater_binary)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::metadata(&handoff.updater_binary)?.permissions();
        let mode = perms.mode() | 0o700;
        fs::set_permissions(&temp_updater_binary, fs::Permissions::from_mode(mode))?;
    }

    Ok(ExternalUpdaterLaunchPlan {
        temp_updater_binary,
        args: handoff.build_launch_args(wait_pid, wait_timeout_ms),
        requires_elevation: handoff.requires_elevation || capability.requires_elevation(),
    })
}

/// 显式执行提交并拉起外部更新器进程（仅在用户点击立即重启或宿主退出临界区调用）。
pub fn commit_and_launch_updater(
    handoff: &PendingUpdateHandoff,
    updates_dir: &Path,
    launcher: &dyn ProcessLauncher,
) -> UpdaterResult<ExternalUpdaterLaunchPlan> {
    let plan = prepare_external_updater_launch(
        handoff,
        updates_dir,
        std::process::id(),
        DEFAULT_WAIT_TIMEOUT_MS,
    )?;
    let _ = launcher.launch(&plan)?;
    let _ = PendingUpdateHandoff::remove_if_present(updates_dir);
    Ok(plan)
}

/// 宿主进程退出钩子（`on_exit`）：检测有效 `pending-update.json` 并在退出临界区拉起外部更新器。
///
/// 返回 `Ok(Some(plan))` 表示成功交接外部更新器；`Ok(None)` 表示当前无待应用更新。
pub fn run_exit_handoff(
    updates_dir: &Path,
    launcher: &dyn ProcessLauncher,
) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
    let Some(handoff) = PendingUpdateHandoff::load_if_present(updates_dir)? else {
        return Ok(None);
    };
    let plan = commit_and_launch_updater(&handoff, updates_dir, launcher)?;
    Ok(Some(plan))
}

/// 获取当前系统 Unix 秒级时间戳。
#[must_use]
pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct RecordingLauncher {
        launched: Arc<Mutex<Vec<ExternalUpdaterLaunchPlan>>>,
    }

    impl ProcessLauncher for RecordingLauncher {
        fn launch(&self, plan: &ExternalUpdaterLaunchPlan) -> UpdaterResult<Option<u32>> {
            self.launched.lock().unwrap().push(plan.clone());
            Ok(Some(4242))
        }
    }

    fn unique_dir(label: &str) -> PathBuf {
        let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound-updater-handoff-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn classify_install_capability_covers_all_three_boundaries() {
        assert_eq!(
            classify_install_capability(Path::new("/home/user/app"), true, false),
            InstallCapability::WritableUserOrPortable
        );
        assert_eq!(
            classify_install_capability(Path::new("C:\\Program Files\\MyApp"), false, true),
            InstallCapability::RequiresElevationUac
        );
        assert_eq!(
            classify_install_capability(Path::new("/usr/lib/myapp"), true, false),
            InstallCapability::ManagedReadOnly
        );
        assert_eq!(
            classify_install_capability(Path::new("/opt/myapp"), false, false),
            InstallCapability::ManagedReadOnly
        );
    }

    #[test]
    fn pending_handoff_persists_validates_and_launches_only_on_exit_hook() {
        let root = unique_dir("exit-hook");
        let updates_dir = root.join("updates");
        let staging_dir = updates_dir.join("staging").join("2.0.0");
        let target_dir = root.join("app");
        fs::create_dir_all(&staging_dir).unwrap();
        fs::create_dir_all(&target_dir).unwrap();

        let staged_manifest = staging_dir.join(STAGED_MANIFEST_FILE_NAME);
        fs::write(&staged_manifest, "{}").unwrap();
        let updater_bin = root.join("pengj-updater-bin");
        fs::write(&updater_bin, b"fake-updater").unwrap();

        let now = current_unix_secs();
        let handoff = PendingUpdateHandoff {
            schema_version: HANDOFF_SCHEMA_VERSION,
            target_version: String::from("2.0.0"),
            staging_dir: staging_dir.clone(),
            staged_manifest_path: staged_manifest.clone(),
            target_dir: target_dir.clone(),
            relaunch_exe: target_dir.join("my-app"),
            updater_binary: updater_bin,
            log_file: updates_dir.join(DEFAULT_UPDATER_LOG_FILE_NAME),
            created_at_unix_secs: now,
            expires_at_unix_secs: now + DEFAULT_HANDOFF_TTL_SECS,
            requires_elevation: false,
        };

        // 仅落盘，绝不拉起进程
        let saved = handoff.persist_atomic(&updates_dir).unwrap();
        assert!(saved.is_file());

        let launched = Arc::new(Mutex::new(Vec::new()));
        let launcher = RecordingLauncher {
            launched: Arc::clone(&launched),
        };
        assert!(launched.lock().unwrap().is_empty());

        // 退出钩子触发后才拉起，且包含完整标准 CLI 参数并清理 pending-update.json
        let plan = run_exit_handoff(&updates_dir, &launcher).unwrap().unwrap();
        assert!(plan.temp_updater_binary.is_file());
        assert!(plan.args.contains(&String::from("--wait-pid")));
        assert!(plan.args.contains(&String::from("--wait-timeout-ms")));
        assert!(plan.args.contains(&String::from("60000")));
        assert!(plan.args.contains(&String::from("--manifest")));
        assert!(plan.args.contains(&String::from("--target-dir")));
        assert!(plan.args.contains(&String::from("--relaunch")));
        assert!(plan.args.contains(&String::from("--log-file")));
        assert_eq!(launched.lock().unwrap().len(), 1);
        assert!(!PendingUpdateHandoff::file_path(&updates_dir).exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn expired_handoff_is_rejected() {
        let root = unique_dir("expired");
        let handoff = PendingUpdateHandoff {
            schema_version: HANDOFF_SCHEMA_VERSION,
            target_version: String::from("1.0.1"),
            staging_dir: root.clone(),
            staged_manifest_path: root.join("manifest.json"),
            target_dir: root.clone(),
            relaunch_exe: root.join("app"),
            updater_binary: root.join("updater"),
            log_file: root.join("updater.log"),
            created_at_unix_secs: 100,
            expires_at_unix_secs: 200,
            requires_elevation: false,
        };
        assert!(matches!(
            handoff.validate(500),
            Err(UpdaterError::Handoff(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }
}
