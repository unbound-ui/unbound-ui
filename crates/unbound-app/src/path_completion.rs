use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use unbound_widgets::{PathPickerMode, path_matches_accept_extensions};

pub const PATH_COMPLETION_DEBOUNCE: Duration = Duration::from_millis(80);

pub const PATH_COMPLETION_MAX_ENTRIES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCompletionRequest {
    pub key: u64,
    pub query_seq: u64,
    pub query: String,
    pub mode: PathPickerMode,
    pub accept_extensions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCompletionResult {
    pub key: u64,
    pub query_seq: u64,
    pub query: String,
    pub suggestions: Vec<String>,
}

enum WorkerCommand {
    Request(PathCompletionRequest),
    Shutdown,
}

type CompletionCallback = Arc<dyn Fn(PathCompletionResult) + Send + Sync>;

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
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(PATH_COMPLETION_DEBOUNCE, PATH_COMPLETION_MAX_ENTRIES, None)
    }

    #[must_use]
    pub fn with_callback(callback: impl Fn(PathCompletionResult) + Send + Sync + 'static) -> Self {
        Self::with_options(
            PATH_COMPLETION_DEBOUNCE,
            PATH_COMPLETION_MAX_ENTRIES,
            Some(Arc::new(callback)),
        )
    }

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

    #[must_use]
    pub fn latest_seq(&self) -> u64 {
        self.next_seq.load(Ordering::Acquire)
    }

    #[must_use]
    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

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
