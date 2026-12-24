//! 用户私有运行时目录与实例发现清单管理。
//!
//! 每个启用控制面网关的进程会在用户私有运行时目录下写入一份以 `<app>-<pid>.json`
//! 命名的实例发现清单，并在进程优雅退出时清理；客户端发现时会过滤并清理已失效 PID 的陈旧清单。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::protocol::WindowSummary;

/// 实例发现清单内容。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceManifest {
    /// 宿主进程 PID。
    pub pid: u32,
    /// 应用名称（如 `showcase`）。
    pub app_name: String,
    /// 可执行文件路径。
    pub executable: String,
    /// 回环 TCP 监听地址（`127.0.0.1:<port>`；纯本地 IPC 模式下为空串）。
    #[serde(default)]
    pub addr: String,
    /// 本地无端口 IPC 端点（Unix `.sock` 路径或 Windows `\\.\pipe\...`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipc_endpoint: Option<String>,
    /// Bearer 鉴权令牌（仅当前用户可读；若启用 `--no-auth` 则为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// 是否显式关闭鉴权。
    pub no_auth: bool,
    /// 是否以无头后台模式运行。
    pub headless: bool,
    /// 启动时间戳（Unix 毫秒）。
    pub started_at_ms: u64,
    /// 当前窗口摘要列表。
    pub windows: Vec<WindowSummary>,
}

/// 解析用户私有运行时实例清单目录。
///
/// 优先级：`override_dir` > `UNBOUND_RUNTIME_DIR` > 平台用户私有目录。
pub fn resolve_instances_dir(override_dir: Option<&Path>) -> PathBuf {
    let base = if let Some(dir) = override_dir {
        dir.to_path_buf()
    } else if let Ok(env_dir) = std::env::var("UNBOUND_RUNTIME_DIR") {
        if !env_dir.trim().is_empty() {
            PathBuf::from(env_dir)
        } else {
            default_user_runtime_base()
        }
    } else {
        default_user_runtime_base()
    };
    base.join("instances")
}

fn default_user_runtime_base() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            if !local_app_data.trim().is_empty() {
                return PathBuf::from(local_app_data).join("unbound-ui");
            }
        }
        std::env::temp_dir().join("unbound-ui")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("unbound-ui");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("state")
                    .join("unbound-ui");
            }
        }
        std::env::temp_dir().join(format!("unbound-ui-{}", current_uid_or_pid()))
    }
}

#[cfg(not(windows))]
fn current_uid_or_pid() -> u32 {
    std::env::var("UID")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_else(std::process::id)
}

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
static MANIFEST_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn sanitize_manifest_stem(app_name: &str) -> String {
    let sanitized: String = app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "unbound-app".to_owned()
    } else {
        sanitized
    }
}

fn reject_if_symlink(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to follow symlink path: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// 构造指定应用的发现清单文件路径。
#[must_use]
pub fn manifest_path(instances_dir: &Path, app_name: &str, pid: u32) -> PathBuf {
    let stem = sanitize_manifest_stem(app_name);
    instances_dir.join(format!("{stem}-{pid}.json"))
}

/// 确保实例目录存在并设置仅当前用户可访问权限（Unix 下为 `0700`）。
pub fn ensure_private_dir(dir: &Path) -> std::io::Result<()> {
    reject_if_symlink(dir)?;
    fs::create_dir_all(dir)?;
    reject_if_symlink(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// 将实例发现清单原子写入磁盘，并限制文件权限为仅当前用户可读（Unix 下为 `0600`）。
pub fn write_manifest(
    instances_dir: &Path,
    manifest: &InstanceManifest,
) -> std::io::Result<PathBuf> {
    ensure_private_dir(instances_dir)?;
    let stem = sanitize_manifest_stem(&manifest.app_name);
    let path = instances_dir.join(format!("{stem}-{}.json", manifest.pid));
    reject_if_symlink(&path)?;
    let seq = MANIFEST_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = instances_dir.join(format!(
        ".tmp-{stem}-{}-{}-{seq}.json",
        manifest.pid,
        std::process::id()
    ));
    let json = serde_json::to_vec_pretty(manifest).map_err(std::io::Error::other)?;

    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        if let Err(err) = file.write_all(&json).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    }

    if let Err(err) = fs::rename(&tmp_path, &path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(path)
}

/// 移除实例发现清单。
pub fn remove_manifest(path: &Path) {
    let _ = fs::remove_file(path);
}

/// 判断进程 PID 是否仍然存活（用于清理已崩溃进程的陈旧发现清单）。
#[must_use]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;
        const ERROR_ACCESS_DENIED: u32 = 5;

        unsafe extern "system" {
            fn OpenProcess(
                dwDesiredAccess: u32,
                bInheritHandle: i32,
                dwProcessId: u32,
            ) -> *mut core::ffi::c_void;
            fn GetExitCodeProcess(hProcess: *mut core::ffi::c_void, lpExitCode: *mut u32) -> i32;
            fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
            fn GetLastError() -> u32;
        }

        // SAFETY: Win32 句柄查询后立即关闭，不跨越线程或保留悬空句柄。
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return GetLastError() == ERROR_ACCESS_DENIED;
            }
            let mut exit_code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut exit_code);
            let _ = CloseHandle(handle);
            ok != 0 && exit_code == STILL_ACTIVE
        }
    }
}

/// 轻量回环端口探活：用于识别已被强杀、端口已关闭或因 OS PID 复用产生的陈旧清单。
#[must_use]
pub fn is_endpoint_reachable(addr: &str) -> bool {
    let Ok(sock_addr) = addr.parse::<std::net::SocketAddr>() else {
        return false;
    };
    // 本机回环内核 TCP 握手在端口存活时通常 <1ms 完成；
    // Windows 对已关闭端口会重试 SYN 约 1-2s（短超时下表现为 TimedOut 而非立即 ConnectionRefused），
    // 因此超时未连通同样视为陈旧端点。
    std::net::TcpStream::connect_timeout(&sock_addr, std::time::Duration::from_millis(150)).is_ok()
}

/// 列举当前活跃的实例发现清单（自动过滤并删除已死进程的陈旧清单）。
pub fn list_active_manifests(
    instances_dir: &Path,
    app_filter: Option<&str>,
) -> Vec<InstanceManifest> {
    let Ok(entries) = fs::read_dir(instances_dir) else {
        return Vec::new();
    };
    let mut manifests = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'))
        {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > MAX_MANIFEST_BYTES
        {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<InstanceManifest>(&bytes) else {
            continue;
        };
        let reachable = match manifest
            .ipc_endpoint
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            Some(ipc) => super::ipc::is_ipc_endpoint_reachable(ipc),
            None => is_endpoint_reachable(&manifest.addr),
        };
        if !is_pid_alive(manifest.pid) || !reachable {
            let _ = fs::remove_file(&path);
            if let Some(ref ipc) = manifest.ipc_endpoint {
                super::ipc::cleanup_stale_ipc_endpoint(ipc);
            }
            continue;
        }
        if let Some(filter) = app_filter {
            if !manifest.app_name.eq_ignore_ascii_case(filter) {
                continue;
            }
        }
        manifests.push(manifest);
    }
    manifests.sort_by_key(|m| std::cmp::Reverse(m.started_at_ms));
    manifests
}

/// 按应用名与可选 PID 查找唯一匹配实例，并返回其清单文件路径。
pub fn select_manifest_with_path(
    instances_dir: &Path,
    app_name: Option<&str>,
    pid: Option<u32>,
) -> Result<(InstanceManifest, PathBuf), String> {
    let manifests = list_active_manifests(instances_dir, app_name);
    if let Some(target_pid) = pid {
        return manifests
            .into_iter()
            .find(|m| m.pid == target_pid)
            .map(|m| {
                let p = manifest_path(instances_dir, &m.app_name, m.pid);
                (m, p)
            })
            .ok_or_else(|| format!("no active control plane instance found for pid {target_pid}"));
    }
    if manifests.is_empty() {
        return Err(match app_name {
            Some(name) => format!("no running instance found for app `{name}`"),
            None => "no running control plane instance found".to_owned(),
        });
    }
    if manifests.len() > 1 {
        let pids: Vec<String> = manifests.iter().map(|m| m.pid.to_string()).collect();
        return Err(format!(
            "multiple running instances found (pids: {}); pass --pid <pid>",
            pids.join(", ")
        ));
    }
    let Some(m) = manifests.into_iter().next() else {
        return Err("no running control plane instance found".to_owned());
    };
    let p = manifest_path(instances_dir, &m.app_name, m.pid);
    Ok((m, p))
}

/// 按应用名与可选 PID 查找唯一匹配实例。
pub fn select_manifest(
    instances_dir: &Path,
    app_name: Option<&str>,
    pid: Option<u32>,
) -> Result<InstanceManifest, String> {
    select_manifest_with_path(instances_dir, app_name, pid).map(|(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest(app_name: &str, pid: u32) -> InstanceManifest {
        InstanceManifest {
            pid,
            app_name: app_name.to_owned(),
            executable: "demo".to_owned(),
            addr: "127.0.0.1:0".to_owned(),
            ipc_endpoint: None,
            token: Some("tok".to_owned()),
            no_auth: false,
            headless: true,
            started_at_ms: 1,
            windows: Vec::new(),
        }
    }

    #[test]
    fn write_manifest_sanitizes_traversal_app_name_within_instances_dir() {
        let dir = std::env::temp_dir().join(format!("unbound-disc-trav-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let manifest = sample_manifest("../../escape/app", std::process::id());
        let written = write_manifest(&dir, &manifest).expect("write sanitized manifest");
        assert_eq!(written.parent(), Some(dir.as_path()));
        assert!(written.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_and_list_manifest_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!("unbound-disc-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create dir");
        let victim = dir.join("victim.txt");
        fs::write(&victim, b"keep").expect("write victim");

        let pid = std::process::id();
        let target_link = manifest_path(&dir, "demo", pid);
        symlink(&victim, &target_link).expect("create symlink");

        let manifest = sample_manifest("demo", pid);
        assert!(write_manifest(&dir, &manifest).is_err());
        assert_eq!(fs::read(&victim).expect("victim intact"), b"keep");
        assert!(list_active_manifests(&dir, None).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
