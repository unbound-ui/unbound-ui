//! 通用后台异步文件系统路径补全器（遵循 ADR-0062 与 ADR-0154）。
//!
//! - 渲染、布局与控件层严禁直接执行磁盘 I/O；
//! - 仅在应用托管层按需启动单一后台工作线程执行目录枚举；
//! - 内置 `80ms` 防抖合并、`query_seq` 单调序号防乱序、单目录 `64` 条上限、
//!   Windows 盘符前缀自动补根与裸 UNC 主机（如 `\\server`）保护；
//! - 可同时服务于 `PathPicker` 托管入口（`path_picker_managed`）与 `AddressBar` 按需复用。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use unbound_widgets::{PathPickerMode, path_matches_accept_extensions};

/// 后台异步路径补全默认防抖窗口（80ms）。
pub const PATH_COMPLETION_DEBOUNCE: Duration = Duration::from_millis(80);

/// 单目录异步补全结果默认最大返回条数。
pub const PATH_COMPLETION_MAX_ENTRIES: usize = 64;

/// 异步路径补全请求。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCompletionRequest {
    /// 目标控件根键（例如 `PathPicker` 的 `effective_root` 或 `AddressBar` 键）。
    pub key: u64,
    /// 单调递增查询序号，用于丢弃过期/乱序响应。
    pub query_seq: u64,
    /// 用户当前输入的原始路径前缀。
    pub query: String,
    /// 路径选择模式（决定是否仅保留目录或目录置顶 + 文件过滤）。
    pub mode: PathPickerMode,
    /// 允许的文件扩展名白名单（空切片表示不限）。
    pub accept_extensions: Vec<String>,
}

/// 异步路径补全结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCompletionResult {
    /// 对应的目标控件根键。
    pub key: u64,
    /// 对应的查询序号（调用方应仅接受不小于最新序号的结果）。
    pub query_seq: u64,
    /// 产生本批候选时的原始查询文本。
    pub query: String,
    /// 已按规则过滤与排序的路径候选列表（最多 `PATH_COMPLETION_MAX_ENTRIES` 条）。
    pub suggestions: Vec<String>,
}

enum WorkerCommand {
    Request(PathCompletionRequest),
    Shutdown,
}

type CompletionCallback = Arc<dyn Fn(PathCompletionResult) + Send + Sync>;

/// 通用后台异步文件系统路径补全器。
///
/// 内部维护单个后台工作线程：收到请求后在 `debounce` 窗口内合并连续输入，
/// 仅对最新请求执行 `std::fs::read_dir` 枚举并回推结果，析构时优雅停止线程。
pub struct AsyncPathCompleter {
    tx: Option<Sender<WorkerCommand>>,
    rx: Mutex<mpsc::Receiver<PathCompletionResult>>,
    worker: Option<JoinHandle<()>>,
    next_seq: AtomicU64,
    max_entries: usize,
}

impl core::fmt::Debug for AsyncPathCompleter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AsyncPathCompleter")
            .field("next_seq", &self.next_seq.load(Ordering::Relaxed))
            .field("max_entries", &self.max_entries)
            .finish_non_exhaustive()
    }
}

impl Default for AsyncPathCompleter {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncPathCompleter {
    /// 使用默认防抖窗口（80ms）与单目录上限（64 条）创建轮询式补全器。
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(PATH_COMPLETION_DEBOUNCE, PATH_COMPLETION_MAX_ENTRIES, None)
    }

    /// 创建在补全完成时主动回调（例如经 `AppEventSender` + `SharedAppWaker` 唤醒 UI）的补全器。
    #[must_use]
    pub fn with_callback(callback: impl Fn(PathCompletionResult) + Send + Sync + 'static) -> Self {
        Self::with_options(
            PATH_COMPLETION_DEBOUNCE,
            PATH_COMPLETION_MAX_ENTRIES,
            Some(Arc::new(callback)),
        )
    }

    /// 自定义防抖窗口、单目录上限与可选完成回调。
    #[must_use]
    pub fn with_options(
        debounce: Duration,
        max_entries: usize,
        callback: Option<CompletionCallback>,
    ) -> Self {
        let clamped_max = max_entries.max(1);
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (res_tx, res_rx) = mpsc::channel::<PathCompletionResult>();

        let worker = std::thread::Builder::new()
            .name("unbound-path-completer".to_owned())
            .spawn(move || {
                run_worker_loop(cmd_rx, res_tx, debounce, clamped_max, callback);
            })
            .ok();

        Self {
            tx: worker.is_some().then_some(cmd_tx),
            rx: Mutex::new(res_rx),
            worker,
            next_seq: AtomicU64::new(0),
            max_entries: clamped_max,
        }
    }

    /// 提交一次路径补全请求并返回本次分配的单调 `query_seq`。
    ///
    /// 若后台工作线程已关闭或未能启动，仍返回新序号但不阻塞调用方。
    pub fn request(
        &self,
        key: u64,
        query: impl Into<String>,
        mode: PathPickerMode,
        accept_extensions: Vec<String>,
    ) -> u64 {
        let query_seq = self
            .next_seq
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        let req = PathCompletionRequest {
            key,
            query_seq,
            query: query.into(),
            mode,
            accept_extensions,
        };
        if let Some(tx) = &self.tx {
            let _ = tx.send(WorkerCommand::Request(req));
        }
        query_seq
    }

    /// 返回当前已分配的最新查询序号。
    #[must_use]
    pub fn latest_seq(&self) -> u64 {
        self.next_seq.load(Ordering::Acquire)
    }

    /// 返回单目录最大返回条数上限。
    #[must_use]
    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// 非阻塞排空当前已到达的所有补全结果（轮询模式使用）。
    pub fn poll_results(&self) -> Vec<PathCompletionResult> {
        let Ok(rx) = self.rx.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Ok(res) = rx.try_recv() {
            out.push(res);
        }
        out
    }

    /// 阻塞等待下一条补全结果直到超时（主要供测试与无头集成使用）。
    pub fn recv_timeout(&self, timeout: Duration) -> Option<PathCompletionResult> {
        let Ok(rx) = self.rx.lock() else {
            return None;
        };
        rx.recv_timeout(timeout).ok()
    }
}

impl Drop for AsyncPathCompleter {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WorkerCommand::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn flush_pending(
    pending: &mut Option<(PathCompletionRequest, Instant)>,
    res_tx: &Sender<PathCompletionResult>,
    max_entries: usize,
    callback: &Option<CompletionCallback>,
) {
    if let Some((req, _)) = pending.take() {
        let result = execute_completion(req, max_entries);
        if let Some(cb) = callback {
            cb(result.clone());
        }
        let _ = res_tx.send(result);
    }
}

fn run_worker_loop(
    cmd_rx: mpsc::Receiver<WorkerCommand>,
    res_tx: Sender<PathCompletionResult>,
    debounce: Duration,
    max_entries: usize,
    callback: Option<CompletionCallback>,
) {
    let mut pending: Option<(PathCompletionRequest, Instant)> = None;

    loop {
        let next_cmd = if let Some((_, deadline)) = &pending {
            let now = Instant::now();
            if now >= *deadline {
                // 防抖窗口到期，执行最新请求。
                flush_pending(&mut pending, &res_tx, max_entries, &callback);
                continue;
            }
            match cmd_rx.recv_timeout(deadline.saturating_duration_since(now)) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match cmd_rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        };

        match next_cmd {
            Some(WorkerCommand::Request(req)) => {
                // 连续输入合并：仅保留最新请求并刷新防抖截止时间。
                let deadline = Instant::now() + debounce;
                pending = Some((req, deadline));
            }
            Some(WorkerCommand::Shutdown) => break,
            None => {
                flush_pending(&mut pending, &res_tx, max_entries, &callback);
            }
        }
    }
}

fn execute_completion(req: PathCompletionRequest, max_entries: usize) -> PathCompletionResult {
    let suggestions =
        enumerate_path_completions(&req.query, req.mode, &req.accept_extensions, max_entries);
    PathCompletionResult {
        key: req.key,
        query_seq: req.query_seq,
        query: req.query,
        suggestions,
    }
}

/// 判断输入是否为裸 UNC 主机前缀（例如 `\\`、`\\server` 或 `\\server\`）。
///
/// 裸 UNC 主机在网络环境中枚举极易长期阻塞后台线程，必须直接跳过。
#[must_use]
pub fn is_bare_unc_host(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(rest) = trimmed.strip_prefix(r"\\") else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    let after_server = rest.trim_end_matches(['\\', '/']);
    !after_server.contains(['\\', '/'])
}

/// 若输入仅为裸 Windows 盘符前缀（如 `C:` 或 `d:`），自动补全为根目录（`C:\` / `d:\`）。
#[must_use]
pub fn normalize_drive_prefix_input(raw: &str) -> String {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("{trimmed}\\")
    } else {
        trimmed.to_owned()
    }
}

/// 将输入路径前缀拆分为 `(待枚举目录, 文件名前缀, 输出分隔符)`。
///
/// - 裸 UNC 主机或空输入返回 `None`；
/// - 裸 Windows 盘符（如 `C:`）自动补全为 `C:\` 后按根目录枚举。
#[must_use]
pub fn split_completion_dir_and_prefix(raw: &str) -> Option<(PathBuf, String, char)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_bare_unc_host(trimmed) {
        return None;
    }
    let normalized = normalize_drive_prefix_input(trimmed);
    let bytes = normalized.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let sep = if normalized.contains('\\') || has_drive {
        '\\'
    } else {
        '/'
    };

    let split_idx = normalized.rfind(['/', '\\'])?;
    let (dir_str, name_prefix) = if split_idx == 0 {
        (normalized.get(..1)?, normalized.get(1..)?)
    } else {
        let prefix = normalized.get(..split_idx)?;
        let p_bytes = prefix.as_bytes();
        // Windows 盘符根目录 `C:\foo` -> dir=`C:\`, name_prefix=`foo`。
        if p_bytes.len() == 2 && p_bytes[0].is_ascii_alphabetic() && p_bytes[1] == b':' {
            (
                normalized.get(..=split_idx)?,
                normalized.get(split_idx + 1..)?,
            )
        } else {
            (prefix, normalized.get(split_idx + 1..)?)
        }
    };

    if dir_str.is_empty() {
        return None;
    }
    Some((PathBuf::from(dir_str), name_prefix.to_owned(), sep))
}

/// 在调用线程同步枚举指定查询前缀对应的路径补全候选项（仅供后台工作线程与单测调用）。
///
/// - `PathPickerMode::Directory`：仅列目录；
/// - `PathPickerMode::File` / `SaveFile`：目录置顶，并按 `accept_extensions` 过滤文件；
/// - 结果按 `(is_file, lowercase_name, exact_name)` 稳定排序并截断至 `max_entries`。
#[must_use]
pub fn enumerate_path_completions(
    query: &str,
    mode: PathPickerMode,
    accept_extensions: &[String],
    max_entries: usize,
) -> Vec<String> {
    if max_entries == 0 {
        return Vec::new();
    }
    let Some((dir_path, name_prefix, sep)) = split_completion_dir_and_prefix(query) else {
        return Vec::new();
    };
    let Ok(read_dir) = std::fs::read_dir(&dir_path) else {
        return Vec::new();
    };

    let show_hidden = name_prefix.starts_with('.');
    let prefix_lower = name_prefix.to_lowercase();
    let dir_display = format_dir_prefix(&dir_path, sep);

    let mut entries: Vec<(bool, String, String)> = Vec::new();
    for entry_result in read_dir {
        let Ok(entry) = entry_result else {
            continue;
        };
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if !show_hidden && name_str.starts_with('.') {
            continue;
        }
        let name_lower = name_str.to_lowercase();
        if !prefix_lower.is_empty() && !name_lower.starts_with(&prefix_lower) {
            continue;
        }
        let is_dir = entry
            .file_type()
            .map(|ft| ft.is_dir())
            .unwrap_or_else(|_| entry.path().is_dir());
        if mode == PathPickerMode::Directory && !is_dir {
            continue;
        }
        if !is_dir && !path_matches_accept_extensions(Path::new(name_str), accept_extensions) {
            continue;
        }
        let formatted = if is_dir {
            format!("{dir_display}{name_str}{sep}")
        } else {
            format!("{dir_display}{name_str}")
        };
        entries.push((!is_dir, name_lower, formatted));
    }

    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    entries
        .into_iter()
        .take(max_entries)
        .map(|(_, _, path)| path)
        .collect()
}

fn format_dir_prefix(dir_path: &Path, sep: char) -> String {
    let raw = dir_path.to_string_lossy();
    if raw.ends_with('/') || raw.ends_with('\\') {
        raw.into_owned()
    } else {
        format!("{raw}{sep}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_unc_host_and_drive_prefix_helpers_behave_as_specified() {
        assert!(is_bare_unc_host(r"\\"));
        assert!(is_bare_unc_host(r"\\server"));
        assert!(is_bare_unc_host(r"\\server\"));
        assert!(!is_bare_unc_host(r"\\server\share"));
        assert!(!is_bare_unc_host(r"\\server\share\dir"));
        assert!(!is_bare_unc_host(r"C:\Users"));
        assert!(!is_bare_unc_host("/tmp/demo"));

        assert_eq!(normalize_drive_prefix_input("C:"), r"C:\");
        assert_eq!(normalize_drive_prefix_input(" d: "), r"d:\");
        assert_eq!(normalize_drive_prefix_input(r"C:\Apps"), r"C:\Apps");

        assert_eq!(split_completion_dir_and_prefix(r"\\server"), None);
        assert_eq!(split_completion_dir_and_prefix(""), None);
        assert_eq!(
            split_completion_dir_and_prefix("C:"),
            Some((PathBuf::from(r"C:\"), String::new(), '\\'))
        );
        assert_eq!(
            split_completion_dir_and_prefix(r"C:\pro"),
            Some((PathBuf::from(r"C:\"), "pro".to_owned(), '\\'))
        );
        assert_eq!(
            split_completion_dir_and_prefix("/tmp/ab"),
            Some((PathBuf::from("/tmp"), "ab".to_owned(), '/'))
        );
    }
}
