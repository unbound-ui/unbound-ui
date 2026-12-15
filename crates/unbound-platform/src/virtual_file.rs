//! 剪贴板虚拟通道与外部拖放共享的虚拟文件 STA 流式内核与路径安全净化门禁。
//!
//! 本模块拆分为两部分：
//!
//! * **跨平台纯 Rust 核心层**：
//!   - CVE-2019-0887 路径净化（[`sanitize_virtual_relative_path`]）与目标目录包含/符号链接逃逸校验
//!     （[`resolve_contained_target_path`]、[`ensure_contained_directory`]）；
//!   - `FILEGROUPDESCRIPTORW` / `FILEGROUPDESCRIPTORA` 二进制线协议解析与 `FILETIME` 转换；
//!   - 分块 `.part` 临时文件原子写入（[`write_stream_atomic_part`]）、`AtomicBool` 取消中断与残片清理、
//!     有界进度上报（[`VirtualFileProgress`]）、`HGLOBAL` 精确字节截断（[`truncate_hglobal_bytes`]）
//!     及有界内存拷贝落盘（[`write_bounded_virtual_files`]）。
//! * **Windows 原生 OLE / COM STA 流式实现**：
//!   - 零阻塞剪贴板可用性探针（[`has_clipboard_virtual_files`]）：仅调用 `IsClipboardFormatAvailable`，
//!     严禁在 UI 线程调用 `OleGetClipboard` 或 `GetData` 触发延迟渲染；
//!   - 独立后台 STA 工作线程（严格配对 `OleInitialize` / `OleUninitialize`）驱动
//!     [`VirtualFileStreamSession`]，支持剪贴板（[`stream_clipboard_virtual_files`]）与外部拖放
//!     （[`stream_data_object_virtual_files`]、[`extract_descriptors_from_data_object`]、
//!     [`copy_bounded_virtual_files_sync`]），覆盖 `TYMED_ISTREAM` / `TYMED_HGLOBAL` / `TYMED_ISTORAGE`
//!     与 `IDataObjectAsyncCapability` 异步封送。

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Win32 注册剪贴板格式名称：`CFSTR_FILEDESCRIPTORW`（Unicode 虚拟文件描述符组）。
pub const CFSTR_FILEDESCRIPTORW_NAME: &str = "FileGroupDescriptorW";

/// Win32 注册剪贴板格式名称：`CFSTR_FILEDESCRIPTORA`（ANSI 虚拟文件描述符组回退）。
pub const CFSTR_FILEDESCRIPTORA_NAME: &str = "FileGroupDescriptor";

/// Win32 注册剪贴板格式名称：`CFSTR_FILECONTENTS`（按 `lindex` 索引的虚拟文件内容流）。
pub const CFSTR_FILECONTENTS_NAME: &str = "FileContents";

/// 默认分块流式读取块大小（128 KiB，位于 64–256 KiB 推荐区间）。
pub const DEFAULT_STREAM_CHUNK_BYTES: usize = 128 * 1024;

/// 外部拖放源不支持异步能力时，同步有界拷贝的默认最大字节上限（64 MiB）。
pub const DEFAULT_SYNC_COPY_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `FILEDESCRIPTOR` 标志位：`dwFileAttributes` 有效。
pub const FD_ATTRIBUTES: u32 = 0x0000_0004;

/// `FILEDESCRIPTOR` 标志位：`ftCreationTime` 有效。
pub const FD_CREATETIME: u32 = 0x0000_0008;

/// `FILEDESCRIPTOR` 标志位：`ftLastAccessTime` 有效。
pub const FD_ACCESSTIME: u32 = 0x0000_0010;

/// `FILEDESCRIPTOR` 标志位：`ftLastWriteTime` 有效。
pub const FD_WRITESTIME: u32 = 0x0000_0020;

/// `FILEDESCRIPTOR` 标志位：`nFileSizeHigh` / `nFileSizeLow` 有效。
pub const FD_FILESIZE: u32 = 0x0000_0040;

/// `FILEDESCRIPTOR` 标志位：源建议展示进度界面。
pub const FD_PROGRESSUI: u32 = 0x0000_4000;

/// `FILEDESCRIPTOR` 标志位：描述符采用 Unicode 编码。
pub const FD_UNICODE: u32 = 0x8000_0000;

/// Win32 文件属性位：`FILE_ATTRIBUTE_READONLY`。
pub const FILE_ATTRIBUTE_READONLY_FLAG: u32 = 0x0000_0001;

/// Win32 文件属性位：`FILE_ATTRIBUTE_DIRECTORY`。
pub const FILE_ATTRIBUTE_DIRECTORY_FLAG: u32 = 0x0000_0010;

/// `FILEDESCRIPTORW` 结构体固定字节大小（72 字节头部 + `WCHAR[260]` = 592 字节）。
const FILEDESCRIPTORW_BYTES: usize = 592;

/// `FILEDESCRIPTORA` 结构体固定字节大小（72 字节头部 + `CHAR[260]` = 332 字节）。
const FILEDESCRIPTORA_BYTES: usize = 332;

/// `FILEDESCRIPTORW/A` 中 `cFileName` 字段起始偏移。
const FILEDESCRIPTOR_NAME_OFFSET: usize = 72;

/// Windows `FILETIME` 纪元（1601-01-01）到 Unix 纪元（1970-01-01）的 100ns 滴答差值。
const WINDOWS_TO_UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// 每秒包含的 `FILETIME` 100ns 滴答数。
const FILETIME_TICKS_PER_SECOND: u64 = 10_000_000;

/// 允许的最小自定义分块读取大小（4 KiB，便于单元测试验证多块取消）。
const MIN_STREAM_CHUNK_BYTES: usize = 4 * 1024;

/// 允许的最大分块读取大小（256 KiB）。
const MAX_STREAM_CHUNK_BYTES: usize = 256 * 1024;

/// 虚拟文件解析、安全校验与流式传输错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VirtualFileError {
    /// 原始相对路径为空。
    EmptyPath,
    /// 路径以根目录分隔符开头（绝对路径或根路径）。
    AbsoluteOrRootedPath(String),
    /// 路径包含盘符前缀（如 `C:`）。
    DrivePrefixNotAllowed(String),
    /// 路径为 UNC 或 Win32 设备命名空间（如 `\\server\share`、`\\?\`、`\\.\`）。
    UncOrDevicePath(String),
    /// 路径包含 `.` 或 `..` 穿越段。
    PathTraversalSegment(String),
    /// 路径包含空段（如连续分隔符或尾随分隔符）。
    EmptyPathSegment(String),
    /// 路径包含 NTFS Alternate Data Stream 冒号 `:`。
    AlternateDataStream(String),
    /// 路径包含 ASCII 控制字符（`< 0x20`）。
    ControlCharacter(String),
    /// 路径包含 Win32 非法字符（`< > " | ? *`）。
    InvalidCharacter {
        /// 原始路径文本。
        path: String,
        /// 触发拒绝的非法字符。
        ch: char,
    },
    /// 路径段命中 Win32 保留设备名（如 `CON`、`NUL.txt`、`COM1`）。
    ReservedDeviceName(String),
    /// 路径段以点号或空格结尾。
    TrailingDotOrSpace(String),
    /// 解析后的目标路径逃逸出目标根目录。
    TargetEscape {
        /// 越界目标路径。
        target: PathBuf,
        /// 期望受限的目标根目录。
        dest_root: PathBuf,
    },
    /// 目标路径链路中检测到符号链接或 NTFS 联接点（Reparse Point）。
    SymlinkOrJunctionEscape(PathBuf),
    /// `FILEGROUPDESCRIPTOR` 二进制结构损坏或长度非法。
    InvalidDescriptor(String),
    /// 有界同步拷贝超出字节上限。
    SizeLimitExceeded {
        /// 实际或声明的总字节数。
        actual: u64,
        /// 允许的最大字节上限。
        limit: u64,
    },
    /// 传输被取消令牌主动中断。
    Cancelled,
    /// 当前操作系统不支持原生 OLE 虚拟文件流。
    UnsupportedPlatform,
    /// Windows OLE / COM 调用失败。
    OleError(String),
    /// 本地文件系统 I/O 错误。
    Io(String),
}

impl fmt::Display for VirtualFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => write!(f, "virtual file path is empty"),
            Self::AbsoluteOrRootedPath(p) => {
                write!(f, "absolute or rooted virtual path is forbidden: {p}")
            }
            Self::DrivePrefixNotAllowed(p) => {
                write!(f, "drive prefix is forbidden in virtual path: {p}")
            }
            Self::UncOrDevicePath(p) => {
                write!(f, "UNC or device namespace path is forbidden: {p}")
            }
            Self::PathTraversalSegment(p) => {
                write!(f, "path traversal segment is forbidden: {p}")
            }
            Self::EmptyPathSegment(p) => {
                write!(f, "empty path segment is forbidden: {p}")
            }
            Self::AlternateDataStream(p) => {
                write!(f, "NTFS alternate data stream syntax is forbidden: {p}")
            }
            Self::ControlCharacter(p) => {
                write!(f, "control character is forbidden in virtual path: {p}")
            }
            Self::InvalidCharacter { path, ch } => {
                write!(f, "invalid character '{ch}' in virtual path: {path}")
            }
            Self::ReservedDeviceName(p) => {
                write!(f, "Win32 reserved device name is forbidden: {p}")
            }
            Self::TrailingDotOrSpace(p) => {
                write!(f, "trailing dot or space is forbidden in path segment: {p}")
            }
            Self::TargetEscape { target, dest_root } => write!(
                f,
                "target path {} escapes destination root {}",
                target.display(),
                dest_root.display()
            ),
            Self::SymlinkOrJunctionEscape(p) => {
                write!(
                    f,
                    "symlink or junction detected in target path: {}",
                    p.display()
                )
            }
            Self::InvalidDescriptor(msg) => write!(f, "invalid virtual file descriptor: {msg}"),
            Self::SizeLimitExceeded { actual, limit } => {
                write!(f, "virtual file size {actual} exceeds limit {limit}")
            }
            Self::Cancelled => write!(f, "virtual file transfer cancelled"),
            Self::UnsupportedPlatform => {
                write!(
                    f,
                    "native virtual file streaming is unsupported on this platform"
                )
            }
            Self::OleError(msg) => write!(f, "OLE virtual file error: {msg}"),
            Self::Io(msg) => write!(f, "virtual file I/O error: {msg}"),
        }
    }
}

impl std::error::Error for VirtualFileError {}

/// 虚拟文件描述符（由 `CFSTR_FILEDESCRIPTORW` / `CFSTR_FILEDESCRIPTORA` 解析并净化）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualFileDescriptor {
    /// 经 CVE-2019-0887 安全净化后的相对路径。
    pub relative_path: PathBuf,
    /// 是否为目录条目（包含空目录；目录条目必须跳过 `CFSTR_FILECONTENTS` 请求）。
    pub is_directory: bool,
    /// 精确字节大小（仅当 `FD_FILESIZE` 置位时存在）。
    pub file_size: Option<u64>,
    /// 最后修改时间（仅当 `FD_WRITESTIME` 置位时存在）。
    pub last_write_time: Option<SystemTime>,
    /// 是否带有只读属性（写完并重命名后最后施加）。
    pub is_readonly: bool,
    /// 在 `FILEGROUPDESCRIPTOR` 中的 0-based `lindex`。
    pub lindex: i32,
}

/// 虚拟文件流式传输的进度状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VirtualFileTransferStatus {
    /// 正在传输中。
    InProgress,
    /// 全部条目传输完成。
    Completed,
    /// 传输已取消并清理 `.part` 残片。
    Cancelled,
    /// 传输因错误中止并清理 `.part` 残片。
    Failed(String),
}

/// 经有界通道上报的结构化虚拟文件传输进度。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualFileProgress {
    /// 当前正在处理或刚完成的条目索引（0-based）。
    pub item_index: usize,
    /// 总条目数。
    pub total_items: usize,
    /// 累计已复制字节数。
    pub bytes_copied: u64,
    /// 已知总字节数（当全部文件条目均声明 `FD_FILESIZE` 时提供）。
    pub total_bytes: Option<u64>,
    /// 当前条目的净化相对路径。
    pub current_relative_path: Option<PathBuf>,
    /// 已成功落盘的目标路径列表。
    pub completed_paths: Vec<PathBuf>,
    /// 传输状态。
    pub status: VirtualFileTransferStatus,
}

/// 同步有界拷贝产出的内存虚拟文件条目（用于不支持异步能力的外部拖放源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedVirtualFileItem {
    /// 已净化的虚拟文件描述符。
    pub descriptor: VirtualFileDescriptor,
    /// 文件字节内容（目录条目为 `None`）。
    pub bytes: Option<Vec<u8>>,
}

/// 后台 STA 虚拟文件流式传输会话句柄。
pub struct VirtualFileStreamSession {
    cancel_token: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<Result<Vec<PathBuf>, VirtualFileError>>>,
}

impl fmt::Debug for VirtualFileStreamSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualFileStreamSession")
            .field("cancelled", &self.cancel_token.load(Ordering::Acquire))
            .field("finished", &self.is_finished())
            .finish()
    }
}

impl VirtualFileStreamSession {
    /// 构造会话句柄。
    fn new(
        cancel_token: Arc<AtomicBool>,
        join_handle: JoinHandle<Result<Vec<PathBuf>, VirtualFileError>>,
    ) -> Self {
        Self {
            cancel_token,
            join_handle: Some(join_handle),
        }
    }

    /// 触发取消令牌，通知后台 STA 线程在下一个分块间隙中止传输并清理 `.part` 残片。
    pub fn cancel(&self) {
        self.cancel_token.store(true, Ordering::Release);
    }

    /// 获取共享取消令牌的克隆，便于外部任务中心统一取消。
    #[must_use]
    pub fn cancel_token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel_token)
    }

    /// 检查后台 STA 工作线程是否已结束。
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.join_handle
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
    }

    /// 阻塞等待后台 STA 线程完成并返回全部已落盘路径。
    ///
    /// # Errors
    /// 当后台传输被取消、发生 I/O 或 OLE 错误或工作线程异常退出时返回 [`VirtualFileError`]。
    pub fn join(mut self) -> Result<Vec<PathBuf>, VirtualFileError> {
        let Some(handle) = self.join_handle.take() else {
            return Ok(Vec::new());
        };
        match handle.join() {
            Ok(result) => result,
            Err(_) => Err(VirtualFileError::OleError(
                "virtual file STA worker thread panicked".to_string(),
            )),
        }
    }
}

/// 外部拖放虚拟文件落盘句柄（统一封装异步 `IDataObjectAsyncCapability` 封送与非异步有界内存回退）。
///
/// 句柄可安全克隆与跨事件传递；调用 [`Self::start_streaming`] 后会将内部资源一次性移交至
/// 后台工作线程（Windows 异步源运行于独立 STA 线程并在完成时配对调用 `EndOperation`）。
/// 若句柄从未启动落盘即被全部丢弃，异步源会自动在后台补调 `EndOperation(E_ABORT)` 防止源进程挂起。
#[derive(Clone)]
pub struct VirtualFileDropHandle {
    id: u64,
    is_async: bool,
    item_count: usize,
    inner: Arc<VirtualFileDropSlot>,
}

enum VirtualFileDropSource {
    /// 非异步源在 `Drop` 阶段已完成 `<= 64 MiB` 有界内存拷贝的条目列表。
    BoundedSync(Vec<BoundedVirtualFileItem>),
    /// 支持 `IDataObjectAsyncCapability` 的异步源（已调用 `StartOperation` 并封送 `IDataObject`）。
    #[cfg(windows)]
    AsyncMarshaled(win32_impl::MarshaledDataObjectStream),
}

struct VirtualFileDropSlot {
    source: Mutex<Option<VirtualFileDropSource>>,
}

impl Drop for VirtualFileDropSlot {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if let Ok(mut guard) = self.source.lock()
                && let Some(VirtualFileDropSource::AsyncMarshaled(marshaled)) = guard.take()
            {
                win32_impl::abort_unconsumed_async_drop(marshaled);
            }
        }
    }
}

impl fmt::Debug for VirtualFileDropHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualFileDropHandle")
            .field("id", &self.id)
            .field("is_async", &self.is_async)
            .field("item_count", &self.item_count)
            .finish()
    }
}

impl PartialEq for VirtualFileDropHandle {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for VirtualFileDropHandle {}

impl VirtualFileDropHandle {
    fn next_id() -> u64 {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    }

    /// 由非异步源的有界内存拷贝条目构造跨平台落盘句柄。
    #[must_use]
    pub fn from_bounded_items(items: Vec<BoundedVirtualFileItem>) -> Self {
        let item_count = items.len();
        Self {
            id: Self::next_id(),
            is_async: false,
            item_count,
            inner: Arc::new(VirtualFileDropSlot {
                source: Mutex::new(Some(VirtualFileDropSource::BoundedSync(items))),
            }),
        }
    }

    #[cfg(windows)]
    fn from_async_marshaled(
        marshaled: win32_impl::MarshaledDataObjectStream,
        item_count: usize,
    ) -> Self {
        Self {
            id: Self::next_id(),
            is_async: true,
            item_count,
            inner: Arc::new(VirtualFileDropSlot {
                source: Mutex::new(Some(VirtualFileDropSource::AsyncMarshaled(marshaled))),
            }),
        }
    }

    /// 返回唯一句柄编号。
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// 是否来源于支持 `IDataObjectAsyncCapability` 的异步拖放源。
    #[must_use]
    pub const fn is_async_source(&self) -> bool {
        self.is_async
    }

    /// 预期的虚拟文件/目录条目数量。
    #[must_use]
    pub const fn item_count(&self) -> usize {
        self.item_count
    }

    /// 启动后台流式落盘到 `dest_dir`，返回可取消、可追踪进度的 [`VirtualFileStreamSession`]。
    ///
    /// # Errors
    /// 当该句柄已被消费、锁异常或后台工作线程启动失败时返回 [`VirtualFileError`]。
    pub fn start_streaming(
        &self,
        dest_dir: PathBuf,
        cancel_token: Arc<AtomicBool>,
        progress_tx: Option<SyncSender<VirtualFileProgress>>,
    ) -> Result<VirtualFileStreamSession, VirtualFileError> {
        let source = {
            let mut guard = self.inner.source.lock().map_err(|_| {
                VirtualFileError::OleError("virtual file drop handle lock poisoned".to_string())
            })?;
            guard.take().ok_or_else(|| {
                VirtualFileError::OleError("virtual file drop handle already consumed".to_string())
            })?
        };

        match source {
            VirtualFileDropSource::BoundedSync(items) => {
                let worker_cancel = Arc::clone(&cancel_token);
                let builder = std::thread::Builder::new()
                    .name("unbound-virtual-file-bounded-drop".to_string());
                let handle = builder
                    .spawn(move || {
                        write_bounded_virtual_files(
                            &dest_dir,
                            &items,
                            &worker_cancel,
                            progress_tx.as_ref(),
                        )
                    })
                    .map_err(|e| {
                        VirtualFileError::Io(format!(
                            "failed to spawn bounded virtual file worker: {e}"
                        ))
                    })?;
                Ok(VirtualFileStreamSession::new(cancel_token, handle))
            }
            #[cfg(windows)]
            VirtualFileDropSource::AsyncMarshaled(marshaled) => {
                win32_impl::spawn_marshaled_async_drop_worker(
                    marshaled,
                    dest_dir,
                    cancel_token,
                    progress_tx,
                )
            }
        }
    }
}

/// CVE-2019-0887 虚拟文件相对路径强制安全净化器。
///
/// 严格拒绝：
/// - 空路径；
/// - 绝对/根路径（前导 `/` 或 `\`）；
/// - 盘符前缀（如 `C:`、`c:\foo`、`C:rel`）；
/// - UNC 与 Win32 设备命名空间（`\\server\share`、`//server/share`、`\\?\`、`\\.\`）；
/// - 混合 `\` 与 `/` 分隔符下的 `.`、`..` 与空段；
/// - NTFS Alternate Data Stream 冒号 `:`；
/// - ASCII 控制字符（`< 0x20`）与 Win32 非法字符（`< > : " | ? *`）；
/// - Win32 保留设备名（`CON`、`PRN`、`AUX`、`NUL`、`COM1..=9`、`LPT1..=9` 及带扩展名或上标数字变体）；
/// - 任意路径段尾随 `.` 或空格。
///
/// # Errors
/// 只要命中任意安全规则即返回对应的 [`VirtualFileError`]。
pub fn sanitize_virtual_relative_path(raw: &str) -> Result<PathBuf, VirtualFileError> {
    if raw.is_empty() {
        return Err(VirtualFileError::EmptyPath);
    }

    // 优先拦截 UNC 与 Win32 设备命名空间（`\\`、`//`、`\\?\`、`\\.\`）。
    if raw.starts_with("\\\\") || raw.starts_with("//") {
        return Err(VirtualFileError::UncOrDevicePath(raw.to_string()));
    }

    // 拦截单分隔符根路径（含 `\??\` 等 NT 对象管理器前缀）。
    if raw.starts_with('\\') || raw.starts_with('/') {
        return Err(VirtualFileError::AbsoluteOrRootedPath(raw.to_string()));
    }

    // 拦截盘符前缀（如 `C:`、`C:\foo`、`C:relative`）。
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(VirtualFileError::DrivePrefixNotAllowed(raw.to_string()));
    }

    let mut sanitized = PathBuf::new();
    for segment in raw.split(['\\', '/']) {
        if segment.is_empty() {
            return Err(VirtualFileError::EmptyPathSegment(raw.to_string()));
        }
        if segment == "." || segment == ".." {
            return Err(VirtualFileError::PathTraversalSegment(raw.to_string()));
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(VirtualFileError::TrailingDotOrSpace(raw.to_string()));
        }

        for ch in segment.chars() {
            if (ch as u32) < 0x20 || ch == '\u{7F}' {
                return Err(VirtualFileError::ControlCharacter(raw.to_string()));
            }
            if ch == ':' {
                return Err(VirtualFileError::AlternateDataStream(raw.to_string()));
            }
            if matches!(ch, '<' | '>' | '"' | '|' | '?' | '*') {
                return Err(VirtualFileError::InvalidCharacter {
                    path: raw.to_string(),
                    ch,
                });
            }
        }

        if is_win32_reserved_device_name(segment) {
            return Err(VirtualFileError::ReservedDeviceName(raw.to_string()));
        }

        sanitized.push(segment);
    }

    if sanitized.as_os_str().is_empty() {
        return Err(VirtualFileError::EmptyPath);
    }

    Ok(sanitized)
}

/// 判断单个路径段的主干名是否命中 Win32 保留设备名（不区分大小写，覆盖带扩展名及上标数字变体）。
fn is_win32_reserved_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    if let Some(suffix) = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
    {
        return matches!(
            suffix,
            "1" | "2"
                | "3"
                | "4"
                | "5"
                | "6"
                | "7"
                | "8"
                | "9"
                | "\u{00B9}"
                | "\u{00B2}"
                | "\u{00B3}"
        );
    }
    false
}

/// 检测元数据是否表示符号链接或 Windows NTFS 联接点/重解析点。
fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// 校验并解析受限于 `dest_dir` 内的目标绝对路径，防范路径逃逸与中间符号链接/联接点劫持。
///
/// # Errors
/// 当 `dest_dir` 不存在、相对路径含非法组件、存在中间符号链接/联接点或最终路径逃逸出
/// `dest_dir` 时返回 [`VirtualFileError`]。
pub fn resolve_contained_target_path(
    dest_dir: &Path,
    relative_path: &Path,
) -> Result<PathBuf, VirtualFileError> {
    let canonical_root = fs::canonicalize(dest_dir)
        .map_err(|e| VirtualFileError::Io(format!("failed to canonicalize dest_dir: {e}")))?;

    let mut current = canonical_root.clone();
    let mut has_component = false;
    let mut missing_prefix = false;

    for comp in relative_path.components() {
        let Component::Normal(part) = comp else {
            return Err(VirtualFileError::PathTraversalSegment(
                relative_path.display().to_string(),
            ));
        };
        has_component = true;
        current.push(part);

        if !missing_prefix {
            match fs::symlink_metadata(&current) {
                Ok(meta) => {
                    if is_symlink_or_reparse_point(&meta) {
                        return Err(VirtualFileError::SymlinkOrJunctionEscape(current));
                    }
                    let canon = fs::canonicalize(&current).map_err(|e| {
                        VirtualFileError::Io(format!("failed to canonicalize target prefix: {e}"))
                    })?;
                    if !canon.starts_with(&canonical_root) {
                        return Err(VirtualFileError::TargetEscape {
                            target: canon,
                            dest_root: canonical_root,
                        });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    missing_prefix = true;
                }
                Err(e) => {
                    return Err(VirtualFileError::Io(format!(
                        "failed to inspect target path component: {e}"
                    )));
                }
            }
        }
    }

    if !has_component {
        return Err(VirtualFileError::EmptyPath);
    }

    if !current.starts_with(&canonical_root) {
        return Err(VirtualFileError::TargetEscape {
            target: current,
            dest_root: canonical_root,
        });
    }

    Ok(current)
}

/// 逐级安全创建受限于 `dest_dir` 内的相对子目录，拒绝任何中间符号链接或 NTFS 联接点。
///
/// # Errors
/// 当路径逃逸、命中符号链接/联接点或目录创建失败时返回 [`VirtualFileError`]。
pub fn ensure_contained_directory(
    dest_dir: &Path,
    relative_dir: &Path,
) -> Result<PathBuf, VirtualFileError> {
    let canonical_root = fs::canonicalize(dest_dir)
        .map_err(|e| VirtualFileError::Io(format!("failed to canonicalize dest_dir: {e}")))?;

    let mut current = canonical_root.clone();
    for comp in relative_dir.components() {
        let Component::Normal(part) = comp else {
            return Err(VirtualFileError::PathTraversalSegment(
                relative_dir.display().to_string(),
            ));
        };
        current.push(part);

        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if is_symlink_or_reparse_point(&meta) {
                    return Err(VirtualFileError::SymlinkOrJunctionEscape(current));
                }
                if !meta.is_dir() {
                    return Err(VirtualFileError::Io(format!(
                        "expected directory but found file: {}",
                        current.display()
                    )));
                }
                let canon = fs::canonicalize(&current).map_err(|e| {
                    VirtualFileError::Io(format!("failed to canonicalize directory: {e}"))
                })?;
                if !canon.starts_with(&canonical_root) {
                    return Err(VirtualFileError::TargetEscape {
                        target: canon,
                        dest_root: canonical_root,
                    });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|err| {
                    VirtualFileError::Io(format!(
                        "failed to create directory {}: {err}",
                        current.display()
                    ))
                })?;
                let canon = fs::canonicalize(&current).map_err(|err| {
                    VirtualFileError::Io(format!("failed to verify created directory: {err}"))
                })?;
                if !canon.starts_with(&canonical_root) {
                    return Err(VirtualFileError::TargetEscape {
                        target: canon,
                        dest_root: canonical_root,
                    });
                }
            }
            Err(e) => {
                return Err(VirtualFileError::Io(format!(
                    "failed to inspect directory {}: {e}",
                    current.display()
                )));
            }
        }
    }

    Ok(current)
}

/// 计算目标文件对应的 `.part` 临时落盘路径（直接在原文件名后追加 `.part`）。
#[must_use]
pub fn part_path_for(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// 当 `TYMED_HGLOBAL` 缓冲区受堆粒度向上对齐而长于 `FD_FILESIZE` 时，按精确字节长度截断。
#[must_use]
pub fn truncate_hglobal_bytes(raw: &[u8], expected_size: Option<u64>) -> &[u8] {
    match expected_size {
        Some(size) => {
            let clamped = usize::try_from(size).unwrap_or(usize::MAX).min(raw.len());
            &raw[..clamped]
        }
        None => raw,
    }
}

/// 将 Windows `FILETIME`（低 32 位与高 32 位）转换为 Rust [`SystemTime`]。
#[must_use]
pub fn filetime_to_system_time(low: u32, high: u32) -> Option<SystemTime> {
    let ticks = (u64::from(high) << 32) | u64::from(low);
    if ticks == 0 {
        return None;
    }
    if ticks >= WINDOWS_TO_UNIX_EPOCH_TICKS {
        let unix_ticks = ticks - WINDOWS_TO_UNIX_EPOCH_TICKS;
        let secs = unix_ticks / FILETIME_TICKS_PER_SECOND;
        let nanos = u32::try_from((unix_ticks % FILETIME_TICKS_PER_SECOND) * 100).ok()?;
        UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
    } else {
        let before_ticks = WINDOWS_TO_UNIX_EPOCH_TICKS - ticks;
        let secs = before_ticks / FILETIME_TICKS_PER_SECOND;
        let nanos = u32::try_from((before_ticks % FILETIME_TICKS_PER_SECOND) * 100).ok()?;
        UNIX_EPOCH.checked_sub(Duration::new(secs, nanos))
    }
}

/// 将 Rust [`SystemTime`] 转换为 Windows `FILETIME` 的 `(dwLowDateTime, dwHighDateTime)`。
#[must_use]
pub fn system_time_to_filetime(time: SystemTime) -> Option<(u32, u32)> {
    let ticks = match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => {
            let delta = dur
                .as_secs()
                .checked_mul(FILETIME_TICKS_PER_SECOND)?
                .checked_add(u64::from(dur.subsec_nanos() / 100))?;
            WINDOWS_TO_UNIX_EPOCH_TICKS.checked_add(delta)?
        }
        Err(err) => {
            let dur = err.duration();
            let delta = dur
                .as_secs()
                .checked_mul(FILETIME_TICKS_PER_SECOND)?
                .checked_add(u64::from(dur.subsec_nanos() / 100))?;
            WINDOWS_TO_UNIX_EPOCH_TICKS.checked_sub(delta)?
        }
    };
    let low = (ticks & 0xFFFF_FFFF) as u32;
    let high = (ticks >> 32) as u32;
    Some((low, high))
}

/// 从 `FILEGROUPDESCRIPTORW` 原始字节流解析全部虚拟文件描述符并执行 CVE-2019-0887 路径净化。
///
/// # Errors
/// 当缓冲区长度不足、条目数溢出或任意条目的 `cFileName` 未通过路径安全校验时返回 [`VirtualFileError`]。
pub fn parse_file_group_descriptor_w(
    bytes: &[u8],
) -> Result<Vec<VirtualFileDescriptor>, VirtualFileError> {
    if bytes.len() < 4 {
        return Err(VirtualFileError::InvalidDescriptor(
            "buffer smaller than FILEGROUPDESCRIPTORW header".to_string(),
        ));
    }
    let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let count_usize = usize::try_from(count).map_err(|_| {
        VirtualFileError::InvalidDescriptor("descriptor item count overflow".to_string())
    })?;
    let required = count_usize
        .checked_mul(FILEDESCRIPTORW_BYTES)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| {
            VirtualFileError::InvalidDescriptor("descriptor buffer size overflow".to_string())
        })?;
    if bytes.len() < required {
        return Err(VirtualFileError::InvalidDescriptor(format!(
            "FILEGROUPDESCRIPTORW truncated: expected at least {required} bytes, got {}",
            bytes.len()
        )));
    }

    let mut result = Vec::with_capacity(count_usize);
    for idx in 0..count_usize {
        let base = 4 + idx * FILEDESCRIPTORW_BYTES;
        let entry = &bytes[base..base + FILEDESCRIPTORW_BYTES];
        let name_bytes = &entry[FILEDESCRIPTOR_NAME_OFFSET..];
        let raw_name = decode_utf16le_nul_terminated(name_bytes)?;
        result.push(parse_descriptor_common(entry, &raw_name, idx)?);
    }
    Ok(result)
}

/// 从 `FILEGROUPDESCRIPTORA` 原始字节流解析全部虚拟文件描述符（ANSI 回退）并执行路径净化。
///
/// # Errors
/// 当缓冲区长度不足、条目数溢出或任意条目的 `cFileName` 未通过路径安全校验时返回 [`VirtualFileError`]。
pub fn parse_file_group_descriptor_a(
    bytes: &[u8],
) -> Result<Vec<VirtualFileDescriptor>, VirtualFileError> {
    if bytes.len() < 4 {
        return Err(VirtualFileError::InvalidDescriptor(
            "buffer smaller than FILEGROUPDESCRIPTORA header".to_string(),
        ));
    }
    let count = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let count_usize = usize::try_from(count).map_err(|_| {
        VirtualFileError::InvalidDescriptor("descriptor item count overflow".to_string())
    })?;
    let required = count_usize
        .checked_mul(FILEDESCRIPTORA_BYTES)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| {
            VirtualFileError::InvalidDescriptor("descriptor buffer size overflow".to_string())
        })?;
    if bytes.len() < required {
        return Err(VirtualFileError::InvalidDescriptor(format!(
            "FILEGROUPDESCRIPTORA truncated: expected at least {required} bytes, got {}",
            bytes.len()
        )));
    }

    let mut result = Vec::with_capacity(count_usize);
    for idx in 0..count_usize {
        let base = 4 + idx * FILEDESCRIPTORA_BYTES;
        let entry = &bytes[base..base + FILEDESCRIPTORA_BYTES];
        let name_bytes = &entry[FILEDESCRIPTOR_NAME_OFFSET..];
        let nul_pos = name_bytes
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_bytes.len());
        let slice = &name_bytes[..nul_pos];
        let raw_name = match std::str::from_utf8(slice) {
            Ok(s) => s.to_string(),
            // 非 UTF-8 单字节 ANSI 回退为 ISO-8859-1 逐字节映射，避免破坏 ASCII 路径段。
            Err(_) => slice.iter().map(|&b| char::from(b)).collect(),
        };
        result.push(parse_descriptor_common(entry, &raw_name, idx)?);
    }
    Ok(result)
}

/// 解析 `FILEDESCRIPTORW/A` 共享的 72 字节元数据头部并构建 [`VirtualFileDescriptor`]。
fn parse_descriptor_common(
    entry: &[u8],
    raw_name: &str,
    idx: usize,
) -> Result<VirtualFileDescriptor, VirtualFileError> {
    let dw_flags = read_le_u32(entry, 0);
    let dw_file_attributes = read_le_u32(entry, 36);
    let write_time_low = read_le_u32(entry, 56);
    let write_time_high = read_le_u32(entry, 60);
    let file_size_high = read_le_u32(entry, 64);
    let file_size_low = read_le_u32(entry, 68);

    let lindex = i32::try_from(idx).map_err(|_| {
        VirtualFileError::InvalidDescriptor("descriptor lindex exceeds i32::MAX".to_string())
    })?;
    let relative_path = sanitize_virtual_relative_path(raw_name)?;

    let has_attrs = (dw_flags & FD_ATTRIBUTES) != 0;
    let is_directory = has_attrs && (dw_file_attributes & FILE_ATTRIBUTE_DIRECTORY_FLAG) != 0;
    let is_readonly = has_attrs && (dw_file_attributes & FILE_ATTRIBUTE_READONLY_FLAG) != 0;

    let file_size = if !is_directory && (dw_flags & FD_FILESIZE) != 0 {
        Some((u64::from(file_size_high) << 32) | u64::from(file_size_low))
    } else {
        None
    };

    let last_write_time = if (dw_flags & FD_WRITESTIME) != 0 {
        filetime_to_system_time(write_time_low, write_time_high)
    } else {
        None
    };

    Ok(VirtualFileDescriptor {
        relative_path,
        is_directory,
        file_size,
        last_write_time,
        is_readonly,
        lindex,
    })
}

/// 从小端序切片指定偏移读取 `u32`。
fn read_le_u32(slice: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        slice[offset],
        slice[offset + 1],
        slice[offset + 2],
        slice[offset + 3],
    ])
}

/// 解码 NUL 终止的 UTF-16LE 文件名切片。
fn decode_utf16le_nul_terminated(bytes: &[u8]) -> Result<String, VirtualFileError> {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let code = u16::from_le_bytes([pair[0], pair[1]]);
        if code == 0 {
            break;
        }
        units.push(code);
    }
    String::from_utf16(&units).map_err(|_| {
        VirtualFileError::InvalidDescriptor("invalid UTF-16 sequence in cFileName".to_string())
    })
}

/// `.part` 临时文件自动清理守卫：在取消、报错或异常展开时立即删除残留 `.part` 文件。
struct PartFileCleanupGuard {
    part_path: PathBuf,
    armed: bool,
}

impl PartFileCleanupGuard {
    fn new(part_path: PathBuf) -> Self {
        Self {
            part_path,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileCleanupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.part_path);
        }
    }
}

/// 将任意字节流按分块写入 `<target>.part`，支持分块间隙取消检查、时间戳恢复、原子重命名与尾置 `READONLY`。
///
/// # Errors
/// 当目标路径逃逸、存在符号链接/联接点、取消令牌置位或底层读写失败时返回 [`VirtualFileError`]，
/// 并确保 `.part` 临时残片已被立即删除。
pub fn write_stream_atomic_part<R: Read>(
    dest_dir: &Path,
    descriptor: &VirtualFileDescriptor,
    reader: &mut R,
    cancel_token: &AtomicBool,
    chunk_size: usize,
    mut on_chunk: impl FnMut(u64),
) -> Result<PathBuf, VirtualFileError> {
    if cancel_token.load(Ordering::Acquire) {
        return Err(VirtualFileError::Cancelled);
    }

    let target_path = resolve_contained_target_path(dest_dir, &descriptor.relative_path)?;
    if let Some(parent_rel) = descriptor.relative_path.parent()
        && !parent_rel.as_os_str().is_empty()
    {
        let _ = ensure_contained_directory(dest_dir, parent_rel)?;
    }

    let part_path = part_path_for(&target_path);
    if let Ok(meta) = fs::symlink_metadata(&part_path)
        && is_symlink_or_reparse_point(&meta)
    {
        return Err(VirtualFileError::SymlinkOrJunctionEscape(part_path));
    }

    let effective_chunk = if chunk_size == 0 {
        DEFAULT_STREAM_CHUNK_BYTES
    } else {
        chunk_size.clamp(MIN_STREAM_CHUNK_BYTES, MAX_STREAM_CHUNK_BYTES)
    };

    let mut cleanup = PartFileCleanupGuard::new(part_path.clone());
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&part_path)
            .map_err(|e| {
                VirtualFileError::Io(format!(
                    "failed to create part file {}: {e}",
                    part_path.display()
                ))
            })?;

        let mut buf = vec![0u8; effective_chunk];
        loop {
            if cancel_token.load(Ordering::Acquire) {
                return Err(VirtualFileError::Cancelled);
            }
            let read_len = reader
                .read(&mut buf)
                .map_err(|e| VirtualFileError::Io(format!("stream read failed: {e}")))?;
            if cancel_token.load(Ordering::Acquire) {
                return Err(VirtualFileError::Cancelled);
            }
            if read_len == 0 {
                break;
            }
            file.write_all(&buf[..read_len])
                .map_err(|e| VirtualFileError::Io(format!("part file write failed: {e}")))?;
            on_chunk(read_len as u64);
        }

        file.flush()
            .map_err(|e| VirtualFileError::Io(format!("part file flush failed: {e}")))?;

        if let Some(mtime) = descriptor.last_write_time {
            let _ = file.set_modified(mtime);
        }
    }

    if cancel_token.load(Ordering::Acquire) {
        return Err(VirtualFileError::Cancelled);
    }

    fs::rename(&part_path, &target_path).map_err(|e| {
        VirtualFileError::Io(format!(
            "failed to rename {} to {}: {e}",
            part_path.display(),
            target_path.display()
        ))
    })?;
    cleanup.disarm();

    apply_readonly_if_needed(&target_path, descriptor.is_readonly)?;
    Ok(target_path)
}

/// 在文件写入、时间戳恢复与原子重命名完成后最后施加 `READONLY` 属性。
fn apply_readonly_if_needed(target_path: &Path, is_readonly: bool) -> Result<(), VirtualFileError> {
    if !is_readonly {
        return Ok(());
    }
    let mut perms = fs::metadata(target_path)
        .map_err(|e| VirtualFileError::Io(format!("failed to read metadata for readonly: {e}")))?
        .permissions();
    perms.set_readonly(true);
    fs::set_permissions(target_path, perms)
        .map_err(|e| VirtualFileError::Io(format!("failed to apply readonly attribute: {e}")))
}

/// 计算描述符列表的已知总字节数（仅当所有文件条目均声明 `FD_FILESIZE` 时返回 `Some`）。
fn compute_known_total_bytes(descriptors: &[VirtualFileDescriptor]) -> Option<u64> {
    let mut total = 0u64;
    for desc in descriptors {
        if desc.is_directory {
            continue;
        }
        let size = desc.file_size?;
        total = total.checked_add(size)?;
    }
    Some(total)
}

/// 向有界进度通道发送进度事件（通道满时非阻塞丢弃中间进度，终态则阻塞送达或忽略对端关闭）。
fn emit_progress(tx: Option<&SyncSender<VirtualFileProgress>>, progress: VirtualFileProgress) {
    let Some(sender) = tx else {
        return;
    };
    if matches!(progress.status, VirtualFileTransferStatus::InProgress) {
        let _ = sender.try_send(progress);
    } else {
        let _ = sender.send(progress);
    }
}

/// 将同步有界拷贝得到的虚拟文件批次安全落盘到 `dest_dir`，支持取消与进度上报。
///
/// # Errors
/// 当取消令牌置位、路径校验失败或磁盘写入失败时返回 [`VirtualFileError`]。
pub fn write_bounded_virtual_files(
    dest_dir: &Path,
    items: &[BoundedVirtualFileItem],
    cancel_token: &AtomicBool,
    progress_tx: Option<&SyncSender<VirtualFileProgress>>,
) -> Result<Vec<PathBuf>, VirtualFileError> {
    let descriptors: Vec<VirtualFileDescriptor> =
        items.iter().map(|i| i.descriptor.clone()).collect();
    let total_items = items.len();
    let total_bytes = compute_known_total_bytes(&descriptors);
    let mut bytes_copied = 0u64;
    let mut completed_paths = Vec::with_capacity(total_items);

    for (idx, item) in items.iter().enumerate() {
        if cancel_token.load(Ordering::Acquire) {
            emit_progress(
                progress_tx,
                VirtualFileProgress {
                    item_index: idx,
                    total_items,
                    bytes_copied,
                    total_bytes,
                    current_relative_path: Some(item.descriptor.relative_path.clone()),
                    completed_paths: completed_paths.clone(),
                    status: VirtualFileTransferStatus::Cancelled,
                },
            );
            return Err(VirtualFileError::Cancelled);
        }

        let target = if item.descriptor.is_directory {
            ensure_contained_directory(dest_dir, &item.descriptor.relative_path)
        } else {
            let payload = item.bytes.as_deref().unwrap_or(&[]);
            let mut cursor = io::Cursor::new(payload);
            write_stream_atomic_part(
                dest_dir,
                &item.descriptor,
                &mut cursor,
                cancel_token,
                DEFAULT_STREAM_CHUNK_BYTES,
                |delta| {
                    bytes_copied = bytes_copied.saturating_add(delta);
                    emit_progress(
                        progress_tx,
                        VirtualFileProgress {
                            item_index: idx,
                            total_items,
                            bytes_copied,
                            total_bytes,
                            current_relative_path: Some(item.descriptor.relative_path.clone()),
                            completed_paths: completed_paths.clone(),
                            status: VirtualFileTransferStatus::InProgress,
                        },
                    );
                },
            )
        };

        match target {
            Ok(path) => {
                completed_paths.push(path);
                emit_progress(
                    progress_tx,
                    VirtualFileProgress {
                        item_index: idx,
                        total_items,
                        bytes_copied,
                        total_bytes,
                        current_relative_path: Some(item.descriptor.relative_path.clone()),
                        completed_paths: completed_paths.clone(),
                        status: VirtualFileTransferStatus::InProgress,
                    },
                );
            }
            Err(VirtualFileError::Cancelled) => {
                emit_progress(
                    progress_tx,
                    VirtualFileProgress {
                        item_index: idx,
                        total_items,
                        bytes_copied,
                        total_bytes,
                        current_relative_path: Some(item.descriptor.relative_path.clone()),
                        completed_paths: completed_paths.clone(),
                        status: VirtualFileTransferStatus::Cancelled,
                    },
                );
                return Err(VirtualFileError::Cancelled);
            }
            Err(err) => {
                emit_progress(
                    progress_tx,
                    VirtualFileProgress {
                        item_index: idx,
                        total_items,
                        bytes_copied,
                        total_bytes,
                        current_relative_path: Some(item.descriptor.relative_path.clone()),
                        completed_paths: completed_paths.clone(),
                        status: VirtualFileTransferStatus::Failed(err.to_string()),
                    },
                );
                return Err(err);
            }
        }
    }

    emit_progress(
        progress_tx,
        VirtualFileProgress {
            item_index: total_items,
            total_items,
            bytes_copied,
            total_bytes,
            current_relative_path: None,
            completed_paths: completed_paths.clone(),
            status: VirtualFileTransferStatus::Completed,
        },
    );
    Ok(completed_paths)
}

/// 零阻塞探测系统剪贴板是否提供虚拟文件（`FileGroupDescriptorW` 或 `FileGroupDescriptor`）。
///
/// 在 Windows 上仅调用 `IsClipboardFormatAvailable`，绝不调用 `OleGetClipboard`、
/// `OpenClipboard` 或 `GetData`，从而避免触发远程桌面或归档工具的延迟渲染卡死 UI 线程。
#[must_use]
pub fn has_clipboard_virtual_files() -> bool {
    #[cfg(windows)]
    {
        win32_impl::has_clipboard_virtual_files_win32()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 在独立后台 STA 工作线程中从系统剪贴板流式提取虚拟文件到 `dest_dir`。
///
/// 后台线程内严格配对 `OleInitialize(None)` / `OleUninitialize()`，在自身 STA 中调用
/// `OleGetClipboard` 读取 `CFSTR_FILEDESCRIPTORW`（含 ANSI 回退）与 `CFSTR_FILECONTENTS`，
/// 绝不阻塞 UI 线程，也绝不跨套间传递原始 COM 指针。
#[must_use]
pub fn stream_clipboard_virtual_files(
    dest_dir: PathBuf,
    cancel_token: Arc<AtomicBool>,
    progress_tx: Option<SyncSender<VirtualFileProgress>>,
) -> VirtualFileStreamSession {
    let worker_cancel = Arc::clone(&cancel_token);
    let builder = std::thread::Builder::new().name("unbound-virtual-file-clipboard".to_string());
    let handle = builder
        .spawn(move || {
            #[cfg(windows)]
            {
                win32_impl::run_clipboard_sta_worker(dest_dir, &worker_cancel, progress_tx.as_ref())
            }
            #[cfg(not(windows))]
            {
                let _ = (&dest_dir, &worker_cancel);
                let err = VirtualFileError::UnsupportedPlatform;
                emit_progress(
                    progress_tx.as_ref(),
                    VirtualFileProgress {
                        item_index: 0,
                        total_items: 0,
                        bytes_copied: 0,
                        total_bytes: None,
                        current_relative_path: None,
                        completed_paths: Vec::new(),
                        status: VirtualFileTransferStatus::Failed(err.to_string()),
                    },
                );
                Err(err)
            }
        })
        .unwrap_or_else(|_| {
            std::thread::spawn(move || {
                Err(VirtualFileError::Io(
                    "failed to spawn virtual file STA worker thread".to_string(),
                ))
            })
        });
    VirtualFileStreamSession::new(cancel_token, handle)
}

#[cfg(windows)]
pub use win32_impl::{
    begin_virtual_file_drop_from_data_object, copy_bounded_virtual_files_sync,
    extract_descriptors_from_data_object, stream_data_object_on_current_sta,
    stream_data_object_virtual_files,
};

#[cfg(windows)]
mod win32_impl {
    use std::ffi::OsStr;
    use std::fs::{self, OpenOptions};
    use std::io::{self, Read};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::sync::{Arc, OnceLock};

    use ::windows::Win32::Foundation::{E_ABORT, E_FAIL, HGLOBAL, S_OK};
    use ::windows::Win32::System::Com::Marshal::{
        CoMarshalInterThreadInterfaceInStream, CoReleaseMarshalData,
    };
    use ::windows::Win32::System::Com::StructuredStorage::{
        CoGetInterfaceAndReleaseStream, CreateILockBytesOnHGlobal, GetHGlobalFromILockBytes,
        IStorage, StgCreateDocfile, StgCreateDocfileOnILockBytes,
    };
    use ::windows::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGC_DEFAULT, STGM_CREATE,
        STGM_READWRITE, STGM_SHARE_EXCLUSIVE, STGMEDIUM, TYMED_HGLOBAL, TYMED_ISTORAGE,
        TYMED_ISTREAM,
    };
    use ::windows::Win32::System::DataExchange::{
        IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    use ::windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use ::windows::Win32::System::Ole::{
        DROPEFFECT_COPY, OleGetClipboard, OleInitialize, OleUninitialize, ReleaseStgMedium,
    };
    use ::windows::Win32::UI::Shell::IDataObjectAsyncCapability;
    use ::windows_core::{Interface, PCWSTR};

    use super::{
        BoundedVirtualFileItem, CFSTR_FILECONTENTS_NAME, CFSTR_FILEDESCRIPTORA_NAME,
        CFSTR_FILEDESCRIPTORW_NAME, DEFAULT_STREAM_CHUNK_BYTES, PartFileCleanupGuard,
        VirtualFileDescriptor, VirtualFileDropHandle, VirtualFileError, VirtualFileProgress,
        VirtualFileStreamSession, VirtualFileTransferStatus, apply_readonly_if_needed,
        compute_known_total_bytes, emit_progress, ensure_contained_directory,
        is_symlink_or_reparse_point, parse_file_group_descriptor_a, parse_file_group_descriptor_w,
        part_path_for, resolve_contained_target_path, truncate_hglobal_bytes,
        write_stream_atomic_part,
    };

    /// 将 UTF-8 字符串编码为 NUL 终止的 UTF-16 向量。
    fn to_wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    /// 缓存注册 `FileGroupDescriptorW` 剪贴板格式 ID。
    fn cf_file_descriptor_w() -> u32 {
        static FORMAT: OnceLock<u32> = OnceLock::new();
        *FORMAT.get_or_init(|| {
            let wide = to_wide_nul(CFSTR_FILEDESCRIPTORW_NAME);
            // SAFETY: `wide` 为合法的 NUL 终止 UTF-16 字符串。
            unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
        })
    }

    /// 缓存注册 `FileGroupDescriptor`（ANSI）剪贴板格式 ID。
    fn cf_file_descriptor_a() -> u32 {
        static FORMAT: OnceLock<u32> = OnceLock::new();
        *FORMAT.get_or_init(|| {
            let wide = to_wide_nul(CFSTR_FILEDESCRIPTORA_NAME);
            // SAFETY: `wide` 为合法的 NUL 终止 UTF-16 字符串。
            unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
        })
    }

    /// 缓存注册 `FileContents` 剪贴板格式 ID。
    fn cf_file_contents() -> u32 {
        static FORMAT: OnceLock<u32> = OnceLock::new();
        *FORMAT.get_or_init(|| {
            let wide = to_wide_nul(CFSTR_FILECONTENTS_NAME);
            // SAFETY: `wide` 为合法的 NUL 终止 UTF-16 字符串。
            unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
        })
    }

    /// 零阻塞探针实现：仅检查剪贴板格式存在性，不触发任何延迟渲染。
    pub(super) fn has_clipboard_virtual_files_win32() -> bool {
        let cf_w = cf_file_descriptor_w();
        let cf_a = cf_file_descriptor_a();
        // SAFETY: `IsClipboardFormatAvailable` 仅查询格式存在性，无锁、无指针解引用、不触发渲染。
        unsafe {
            (cf_w != 0 && IsClipboardFormatAvailable(cf_w).is_ok())
                || (cf_a != 0 && IsClipboardFormatAvailable(cf_a).is_ok())
        }
    }

    /// 线程级 STA OLE 初始化守卫：确保 `OleInitialize(None)` 与 `OleUninitialize()` 严格配对。
    struct StaOleGuard {
        should_uninit: bool,
    }

    impl StaOleGuard {
        fn init() -> Result<Self, VirtualFileError> {
            // SAFETY: 在独立后台工作线程上初始化 STA OLE 子系统，由 `Drop` 配对释放。
            let res = unsafe { OleInitialize(None) };
            match res {
                Ok(()) => Ok(Self {
                    should_uninit: true,
                }),
                Err(err) => Err(VirtualFileError::OleError(format!(
                    "OleInitialize failed: {err}"
                ))),
            }
        }
    }

    impl Drop for StaOleGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: 与 `StaOleGuard::init` 中的 `OleInitialize(None)` 严格在同一线程配对。
                unsafe {
                    OleUninitialize();
                }
            }
        }
    }

    /// `STGMEDIUM` RAII 释放守卫：保证每个条目处理完成、取消或报错后立即调用 `ReleaseStgMedium`。
    struct StgMediumGuard {
        medium: STGMEDIUM,
    }

    impl StgMediumGuard {
        fn new(medium: STGMEDIUM) -> Self {
            Self { medium }
        }
    }

    impl Drop for StgMediumGuard {
        fn drop(&mut self) {
            // SAFETY: `self.medium` 来自 `IDataObject::GetData`，归本守卫所有，由 `ReleaseStgMedium` 释放。
            unsafe {
                ReleaseStgMedium(&mut self.medium);
            }
        }
    }

    /// 锁定 `HGLOBAL` 并将有效字节拷贝到 `Vec<u8>`。
    fn copy_hglobal_bytes(hglobal: HGLOBAL) -> Result<Vec<u8>, VirtualFileError> {
        // SAFETY: `hglobal` 为有效的全局内存句柄，`GlobalLock` 成功后必配对 `GlobalUnlock`。
        unsafe {
            let size = GlobalSize(hglobal);
            if size == 0 {
                return Ok(Vec::new());
            }
            let ptr = GlobalLock(hglobal).cast::<u8>();
            if ptr.is_null() {
                return Err(VirtualFileError::OleError(
                    "GlobalLock returned null".to_string(),
                ));
            }
            let bytes = core::slice::from_raw_parts(ptr, size).to_vec();
            let _ = GlobalUnlock(hglobal);
            Ok(bytes)
        }
    }

    /// 仅从 `IDataObject` 读取轻量 `FILEGROUPDESCRIPTORW`（回退 `FILEGROUPDESCRIPTORA`），
    /// 绝不请求 `CFSTR_FILECONTENTS`，可安全用于 `DragEnter` 阶段。
    ///
    /// # Errors
    /// 当对象不含虚拟文件描述符、内存锁定失败或路径净化拦截恶意路径时返回 [`VirtualFileError`]。
    pub fn extract_descriptors_from_data_object(
        data_object: &IDataObject,
    ) -> Result<Vec<VirtualFileDescriptor>, VirtualFileError> {
        let cf_w = cf_file_descriptor_w();
        if cf_w != 0 {
            let fmt_w = FORMATETC {
                cfFormat: cf_w as u16,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            // SAFETY: `fmt_w` 为有效 `FORMATETC`，返回的 `STGMEDIUM` 由 `StgMediumGuard` 立即释放。
            if let Ok(medium) = unsafe { data_object.GetData(&fmt_w) } {
                let guard = StgMediumGuard::new(medium);
                if guard.medium.tymed == TYMED_HGLOBAL.0 as u32 {
                    // SAFETY: 已确认 `tymed == TYMED_HGLOBAL`。
                    let hglobal = unsafe { guard.medium.u.hGlobal };
                    let bytes = copy_hglobal_bytes(hglobal)?;
                    return parse_file_group_descriptor_w(&bytes);
                }
            }
        }

        let cf_a = cf_file_descriptor_a();
        if cf_a != 0 {
            let fmt_a = FORMATETC {
                cfFormat: cf_a as u16,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            // SAFETY: `fmt_a` 为有效 `FORMATETC`，返回的 `STGMEDIUM` 由 `StgMediumGuard` 立即释放。
            if let Ok(medium) = unsafe { data_object.GetData(&fmt_a) } {
                let guard = StgMediumGuard::new(medium);
                if guard.medium.tymed == TYMED_HGLOBAL.0 as u32 {
                    // SAFETY: 已确认 `tymed == TYMED_HGLOBAL`。
                    let hglobal = unsafe { guard.medium.u.hGlobal };
                    let bytes = copy_hglobal_bytes(hglobal)?;
                    return parse_file_group_descriptor_a(&bytes);
                }
            }
        }

        Err(VirtualFileError::InvalidDescriptor(
            "IDataObject does not provide FileGroupDescriptorW or FileGroupDescriptor".to_string(),
        ))
    }

    /// 将 COM `IStream` 适配为标准 `std::io::Read` 供分块 `.part` 写入器消费。
    struct ComIStreamReader<'a> {
        stream: &'a IStream,
    }

    impl Read for ComIStreamReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let want = u32::try_from(buf.len()).unwrap_or(u32::MAX);
            let mut read_bytes = 0u32;
            // SAFETY: `buf` 指向有效可写内存，长度为 `want`，`read_bytes` 接收实际读取字节数。
            let hr = unsafe {
                self.stream
                    .Read(buf.as_mut_ptr().cast(), want, Some(&mut read_bytes))
            };
            if hr.is_err() {
                return Err(io::Error::other(format!("IStream::Read failed: {hr:?}")));
            }
            Ok(read_bytes as usize)
        }
    }

    /// 将 `TYMED_ISTORAGE` 内容通过 `StgCreateDocfile` + `IStorage::CopyTo` 原子落盘到 `.part` 后重命名。
    fn write_istorage_atomic_part(
        dest_dir: &Path,
        descriptor: &VirtualFileDescriptor,
        src_storage: &IStorage,
        cancel_token: &AtomicBool,
    ) -> Result<(PathBuf, u64), VirtualFileError> {
        if cancel_token.load(Ordering::Acquire) {
            return Err(VirtualFileError::Cancelled);
        }

        let target_path = resolve_contained_target_path(dest_dir, &descriptor.relative_path)?;
        if let Some(parent_rel) = descriptor.relative_path.parent()
            && !parent_rel.as_os_str().is_empty()
        {
            let _ = ensure_contained_directory(dest_dir, parent_rel)?;
        }

        let part_path = part_path_for(&target_path);
        if let Ok(meta) = fs::symlink_metadata(&part_path)
            && is_symlink_or_reparse_point(&meta)
        {
            return Err(VirtualFileError::SymlinkOrJunctionEscape(part_path));
        }
        let mut cleanup = PartFileCleanupGuard::new(part_path.clone());
        let part_wide: Vec<u16> = part_path.as_os_str().encode_wide().chain(Some(0)).collect();

        {
            // SAFETY: 在受限目标目录内创建复合文档 `.part` 文件并将源 `IStorage` 完整复制进去。
            let dest_storage: IStorage = unsafe {
                StgCreateDocfile(
                    PCWSTR(part_wide.as_ptr()),
                    STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                    None,
                )
            }
            .map_err(|e| VirtualFileError::OleError(format!("StgCreateDocfile failed: {e}")))?;

            // SAFETY: `src_storage` 与 `dest_storage` 均为有效 `IStorage` 接口。
            unsafe { src_storage.CopyTo(None, None, &dest_storage) }
                .map_err(|e| VirtualFileError::OleError(format!("IStorage::CopyTo failed: {e}")))?;

            // SAFETY: 提交复合文档变更。
            unsafe { dest_storage.Commit(STGC_DEFAULT.0 as u32) }
                .map_err(|e| VirtualFileError::OleError(format!("IStorage::Commit failed: {e}")))?;
        }

        if cancel_token.load(Ordering::Acquire) {
            return Err(VirtualFileError::Cancelled);
        }

        if let Some(mtime) = descriptor.last_write_time
            && let Ok(file) = OpenOptions::new().write(true).open(&part_path)
        {
            let _ = file.set_modified(mtime);
        }

        let written_bytes = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        fs::rename(&part_path, &target_path).map_err(|e| {
            VirtualFileError::Io(format!(
                "failed to rename {} to {}: {e}",
                part_path.display(),
                target_path.display()
            ))
        })?;
        cleanup.disarm();

        apply_readonly_if_needed(&target_path, descriptor.is_readonly)?;
        Ok((target_path, written_bytes))
    }

    /// 将 `TYMED_ISTORAGE` 拷贝至内存 `HGLOBAL` 并校验 `max_bytes` 上限（用于有界同步拷贝）。
    fn read_istorage_bounded(
        src_storage: &IStorage,
        remaining_budget: u64,
    ) -> Result<Vec<u8>, VirtualFileError> {
        // SAFETY: 创建基于内存 `HGLOBAL` 的 `ILockBytes` 与复合文档，完成 `CopyTo` 后读取字节。
        let lock_bytes = unsafe { CreateILockBytesOnHGlobal(None, true) }.map_err(|e| {
            VirtualFileError::OleError(format!("CreateILockBytesOnHGlobal failed: {e}"))
        })?;
        {
            // SAFETY: 在 `lock_bytes` 上创建复合文档并复制 `src_storage`。
            let dest_storage: IStorage = unsafe {
                StgCreateDocfileOnILockBytes(
                    &lock_bytes,
                    STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                    0,
                )
            }
            .map_err(|e| {
                VirtualFileError::OleError(format!("StgCreateDocfileOnILockBytes failed: {e}"))
            })?;
            // SAFETY: 源与目标 `IStorage` 均有效。
            unsafe { src_storage.CopyTo(None, None, &dest_storage) }
                .map_err(|e| VirtualFileError::OleError(format!("IStorage::CopyTo failed: {e}")))?;
            // SAFETY: 提交复合文档。
            unsafe { dest_storage.Commit(STGC_DEFAULT.0 as u32) }
                .map_err(|e| VirtualFileError::OleError(format!("IStorage::Commit failed: {e}")))?;
        }
        // SAFETY: 从 `lock_bytes` 取出底层 `HGLOBAL`（所有权仍归 `lock_bytes`，离开作用域释放）。
        let hglobal = unsafe { GetHGlobalFromILockBytes(&lock_bytes) }.map_err(|e| {
            VirtualFileError::OleError(format!("GetHGlobalFromILockBytes failed: {e}"))
        })?;
        let bytes = copy_hglobal_bytes(hglobal)?;
        let len = bytes.len() as u64;
        if len > remaining_budget {
            return Err(VirtualFileError::SizeLimitExceeded {
                actual: len,
                limit: remaining_budget,
            });
        }
        Ok(bytes)
    }

    /// 在当前已初始化的 STA 线程上从 `IDataObject` 流式提取全部虚拟文件到 `dest_dir`。
    ///
    /// 目录条目（含空目录）跳过 `CFSTR_FILECONTENTS` 直接建目录；文件条目支持
    /// `TYMED_ISTREAM | TYMED_HGLOBAL | TYMED_ISTORAGE`，逐项立即 `ReleaseStgMedium`，
    /// 分块间隙响应 `cancel_token` 并通过 `progress_tx` 上报进度。
    ///
    /// # Errors
    /// 当取消、描述符损坏、路径不安全或 OLE/I/O 失败时返回 [`VirtualFileError`]。
    pub fn stream_data_object_on_current_sta(
        data_object: &IDataObject,
        dest_dir: &Path,
        cancel_token: &AtomicBool,
        progress_tx: Option<&SyncSender<VirtualFileProgress>>,
        chunk_size: usize,
    ) -> Result<Vec<PathBuf>, VirtualFileError> {
        let descriptors = match extract_descriptors_from_data_object(data_object) {
            Ok(d) => d,
            Err(err) => {
                emit_progress(
                    progress_tx,
                    VirtualFileProgress {
                        item_index: 0,
                        total_items: 0,
                        bytes_copied: 0,
                        total_bytes: None,
                        current_relative_path: None,
                        completed_paths: Vec::new(),
                        status: VirtualFileTransferStatus::Failed(err.to_string()),
                    },
                );
                return Err(err);
            }
        };

        let cf_contents = cf_file_contents();
        if cf_contents == 0 {
            let err =
                VirtualFileError::OleError("failed to register FileContents format".to_string());
            emit_progress(
                progress_tx,
                VirtualFileProgress {
                    item_index: 0,
                    total_items: descriptors.len(),
                    bytes_copied: 0,
                    total_bytes: compute_known_total_bytes(&descriptors),
                    current_relative_path: None,
                    completed_paths: Vec::new(),
                    status: VirtualFileTransferStatus::Failed(err.to_string()),
                },
            );
            return Err(err);
        }

        let total_items = descriptors.len();
        let total_bytes = compute_known_total_bytes(&descriptors);
        let mut bytes_copied = 0u64;
        let mut completed_paths = Vec::with_capacity(total_items);

        for (idx, desc) in descriptors.iter().enumerate() {
            if cancel_token.load(Ordering::Acquire) {
                emit_progress(
                    progress_tx,
                    VirtualFileProgress {
                        item_index: idx,
                        total_items,
                        bytes_copied,
                        total_bytes,
                        current_relative_path: Some(desc.relative_path.clone()),
                        completed_paths: completed_paths.clone(),
                        status: VirtualFileTransferStatus::Cancelled,
                    },
                );
                return Err(VirtualFileError::Cancelled);
            }

            let item_result: Result<PathBuf, VirtualFileError> = if desc.is_directory {
                // 目录条目（含空目录）跳过 CFSTR_FILECONTENTS 请求，直接安全建目录。
                ensure_contained_directory(dest_dir, &desc.relative_path)
            } else {
                (|| -> Result<PathBuf, VirtualFileError> {
                    let fmt = FORMATETC {
                        cfFormat: cf_contents as u16,
                        ptd: core::ptr::null_mut(),
                        dwAspect: DVASPECT_CONTENT.0,
                        lindex: desc.lindex,
                        tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0 | TYMED_ISTORAGE.0) as u32,
                    };
                    // SAFETY: `fmt` 合法，`StgMediumGuard` 确保在当前条目结束或取消时立即 `ReleaseStgMedium`。
                    let medium = unsafe { data_object.GetData(&fmt) }.map_err(|e| {
                        VirtualFileError::OleError(format!(
                            "GetData(FileContents, lindex={}) failed: {e}",
                            desc.lindex
                        ))
                    })?;
                    let guard = StgMediumGuard::new(medium);

                    if guard.medium.tymed == TYMED_ISTREAM.0 as u32 {
                        // SAFETY: 已确认 `tymed == TYMED_ISTREAM`。
                        let stream_opt = unsafe { &*guard.medium.u.pstm };
                        let Some(stream) = stream_opt.as_ref() else {
                            return Err(VirtualFileError::OleError(
                                "TYMED_ISTREAM returned null IStream".to_string(),
                            ));
                        };
                        let mut reader = ComIStreamReader { stream };
                        write_stream_atomic_part(
                            dest_dir,
                            desc,
                            &mut reader,
                            cancel_token,
                            chunk_size,
                            |delta| {
                                bytes_copied = bytes_copied.saturating_add(delta);
                                emit_progress(
                                    progress_tx,
                                    VirtualFileProgress {
                                        item_index: idx,
                                        total_items,
                                        bytes_copied,
                                        total_bytes,
                                        current_relative_path: Some(desc.relative_path.clone()),
                                        completed_paths: completed_paths.clone(),
                                        status: VirtualFileTransferStatus::InProgress,
                                    },
                                );
                            },
                        )
                    } else if guard.medium.tymed == TYMED_HGLOBAL.0 as u32 {
                        // SAFETY: 已确认 `tymed == TYMED_HGLOBAL`。
                        let hglobal = unsafe { guard.medium.u.hGlobal };
                        let raw_bytes = copy_hglobal_bytes(hglobal)?;
                        let exact_slice = truncate_hglobal_bytes(&raw_bytes, desc.file_size);
                        let mut cursor = io::Cursor::new(exact_slice);
                        write_stream_atomic_part(
                            dest_dir,
                            desc,
                            &mut cursor,
                            cancel_token,
                            chunk_size,
                            |delta| {
                                bytes_copied = bytes_copied.saturating_add(delta);
                                emit_progress(
                                    progress_tx,
                                    VirtualFileProgress {
                                        item_index: idx,
                                        total_items,
                                        bytes_copied,
                                        total_bytes,
                                        current_relative_path: Some(desc.relative_path.clone()),
                                        completed_paths: completed_paths.clone(),
                                        status: VirtualFileTransferStatus::InProgress,
                                    },
                                );
                            },
                        )
                    } else if guard.medium.tymed == TYMED_ISTORAGE.0 as u32 {
                        // SAFETY: 已确认 `tymed == TYMED_ISTORAGE`。
                        let storage_opt = unsafe { &*guard.medium.u.pstg };
                        let Some(storage) = storage_opt.as_ref() else {
                            return Err(VirtualFileError::OleError(
                                "TYMED_ISTORAGE returned null IStorage".to_string(),
                            ));
                        };
                        write_istorage_atomic_part(dest_dir, desc, storage, cancel_token).map(
                            |(path, written)| {
                                bytes_copied = bytes_copied.saturating_add(written);
                                path
                            },
                        )
                    } else {
                        Err(VirtualFileError::OleError(format!(
                            "unsupported STGMEDIUM tymed: {}",
                            guard.medium.tymed
                        )))
                    }
                })()
            };

            match item_result {
                Ok(path) => {
                    completed_paths.push(path);
                    emit_progress(
                        progress_tx,
                        VirtualFileProgress {
                            item_index: idx,
                            total_items,
                            bytes_copied,
                            total_bytes,
                            current_relative_path: Some(desc.relative_path.clone()),
                            completed_paths: completed_paths.clone(),
                            status: VirtualFileTransferStatus::InProgress,
                        },
                    );
                }
                Err(VirtualFileError::Cancelled) => {
                    emit_progress(
                        progress_tx,
                        VirtualFileProgress {
                            item_index: idx,
                            total_items,
                            bytes_copied,
                            total_bytes,
                            current_relative_path: Some(desc.relative_path.clone()),
                            completed_paths: completed_paths.clone(),
                            status: VirtualFileTransferStatus::Cancelled,
                        },
                    );
                    return Err(VirtualFileError::Cancelled);
                }
                Err(err) => {
                    emit_progress(
                        progress_tx,
                        VirtualFileProgress {
                            item_index: idx,
                            total_items,
                            bytes_copied,
                            total_bytes,
                            current_relative_path: Some(desc.relative_path.clone()),
                            completed_paths: completed_paths.clone(),
                            status: VirtualFileTransferStatus::Failed(err.to_string()),
                        },
                    );
                    return Err(err);
                }
            }
        }

        emit_progress(
            progress_tx,
            VirtualFileProgress {
                item_index: total_items,
                total_items,
                bytes_copied,
                total_bytes,
                current_relative_path: None,
                completed_paths: completed_paths.clone(),
                status: VirtualFileTransferStatus::Completed,
            },
        );
        Ok(completed_paths)
    }

    /// 剪贴板后台 STA 线程执行体：在独立 STA 线程内完成 `OleInitialize`、`OleGetClipboard` 与流式落盘。
    pub(super) fn run_clipboard_sta_worker(
        dest_dir: PathBuf,
        cancel_token: &AtomicBool,
        progress_tx: Option<&SyncSender<VirtualFileProgress>>,
    ) -> Result<Vec<PathBuf>, VirtualFileError> {
        let _sta = StaOleGuard::init()?;
        // SAFETY: 已在当前工作线程初始化 STA OLE，安全获取剪贴板 `IDataObject` 代理。
        let data_object = unsafe { OleGetClipboard() }
            .map_err(|e| VirtualFileError::OleError(format!("OleGetClipboard failed: {e}")))?;
        stream_data_object_on_current_sta(
            &data_object,
            &dest_dir,
            cancel_token,
            progress_tx,
            DEFAULT_STREAM_CHUNK_BYTES,
        )
    }

    /// 跨线程传递已封送的 `IStream` 指针（由 `CoMarshalInterThreadInterfaceInStream` 创建，
    /// 消费端必须在目标 STA 线程内调用 `CoGetInterfaceAndReleaseStream`）。
    pub(super) struct MarshaledDataObjectStream {
        raw_stream: usize,
    }

    // SAFETY: `CoMarshalInterThreadInterfaceInStream` 产出的封送流专用于跨套间单次传递，
    // 本封装确保所有权唯一且只消费一次（或在未消费时由 `Drop` 释放）。
    unsafe impl Send for MarshaledDataObjectStream {}

    impl MarshaledDataObjectStream {
        fn marshal(data_object: &IDataObject) -> Result<Self, VirtualFileError> {
            // SAFETY: 在调用方 STA 线程封送 `IDataObject` 到跨线程流。
            let stream =
                unsafe { CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, data_object) }
                    .map_err(|e| {
                        VirtualFileError::OleError(format!(
                            "CoMarshalInterThreadInterfaceInStream failed: {e}"
                        ))
                    })?;
            Ok(Self {
                raw_stream: stream.into_raw() as usize,
            })
        }

        fn unmarshal(mut self) -> Result<IDataObject, VirtualFileError> {
            let raw = core::mem::replace(&mut self.raw_stream, 0);
            if raw == 0 {
                return Err(VirtualFileError::OleError(
                    "marshaled IStream already consumed".to_string(),
                ));
            }
            // SAFETY: `raw` 由 `CoMarshalInterThreadInterfaceInStream` 返回且尚未消费；
            // 按 COM 契约，`CoGetInterfaceAndReleaseStream` 无论成功或失败均已释放 `stream`，
            // 必须在传播错误前无条件 `forget` 以防二次 Release (UAF)。
            unsafe {
                let stream = IStream::from_raw(raw as *mut core::ffi::c_void);
                let result: Result<IDataObject, _> = CoGetInterfaceAndReleaseStream(&stream);
                core::mem::forget(stream);
                result.map_err(|e| {
                    VirtualFileError::OleError(format!(
                        "CoGetInterfaceAndReleaseStream failed: {e}"
                    ))
                })
            }
        }
    }

    impl Drop for MarshaledDataObjectStream {
        fn drop(&mut self) {
            if self.raw_stream != 0 {
                let raw = core::mem::replace(&mut self.raw_stream, 0);
                // SAFETY: 若工作线程启动前提前返回，需清理封送数据并释放 `IStream`。
                unsafe {
                    let stream = IStream::from_raw(raw as *mut core::ffi::c_void);
                    let _ = CoReleaseMarshalData(&stream);
                    drop(stream);
                }
            }
        }
    }

    /// 将外部拖放 `Drop` 阶段收到的 `IDataObject` 封送至独立后台 STA 线程异步流式落盘。
    ///
    /// 若源对象实现 `IDataObjectAsyncCapability` 且 `GetAsyncMode() == VARIANT_TRUE`，
    /// 则在当前 STA 线程调用 `StartOperation`，并在后台流式完成后调用 `EndOperation`。
    ///
    /// # Errors
    /// 当 COM 跨线程封送或工作线程创建失败时返回 [`VirtualFileError`]。
    pub fn stream_data_object_virtual_files(
        data_object: &IDataObject,
        dest_dir: PathBuf,
        cancel_token: Arc<AtomicBool>,
        progress_tx: Option<SyncSender<VirtualFileProgress>>,
    ) -> Result<VirtualFileStreamSession, VirtualFileError> {
        let mut async_cap_started: Option<IDataObjectAsyncCapability> = None;
        if let Ok(async_cap) = data_object.cast::<IDataObjectAsyncCapability>() {
            // SAFETY: 查询源是否支持异步提取，支持则在启动后台线程前调用 `StartOperation`。
            let is_async = unsafe { async_cap.GetAsyncMode() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if is_async && unsafe { async_cap.StartOperation(None) }.is_ok() {
                async_cap_started = Some(async_cap);
            }
        }

        let marshaled = match MarshaledDataObjectStream::marshal(data_object) {
            Ok(m) => m,
            Err(err) => {
                if let Some(async_cap) = async_cap_started {
                    // SAFETY: 封送失败时立即与 `StartOperation` 配对结束异步操作，避免源应用无限等待。
                    let _ = unsafe { async_cap.EndOperation(E_FAIL, None, 0) };
                }
                return Err(err);
            }
        };
        let async_started = async_cap_started.is_some();
        let worker_cancel = Arc::clone(&cancel_token);
        let builder = std::thread::Builder::new().name("unbound-virtual-file-dnd".to_string());

        let handle = match builder.spawn(move || {
            let _sta = StaOleGuard::init()?;
            let unmarshaled = marshaled.unmarshal()?;
            let result = stream_data_object_on_current_sta(
                &unmarshaled,
                &dest_dir,
                &worker_cancel,
                progress_tx.as_ref(),
                DEFAULT_STREAM_CHUNK_BYTES,
            );
            if async_started && let Ok(async_cap) = unmarshaled.cast::<IDataObjectAsyncCapability>()
            {
                let (hr, effect) = match &result {
                    Ok(_) => (S_OK, DROPEFFECT_COPY.0),
                    Err(VirtualFileError::Cancelled) => (E_ABORT, 0),
                    Err(_) => (E_FAIL, 0),
                };
                // SAFETY: 与 `StartOperation` 配对结束异步操作。
                let _ = unsafe { async_cap.EndOperation(hr, None, effect) };
            }
            result
        }) {
            Ok(handle) => handle,
            Err(e) => {
                if let Some(async_cap) = async_cap_started {
                    // SAFETY: 工作线程创建失败时立即与 `StartOperation` 配对结束异步操作。
                    let _ = unsafe { async_cap.EndOperation(E_FAIL, None, 0) };
                }
                return Err(VirtualFileError::Io(format!(
                    "failed to spawn DnD virtual file STA worker: {e}"
                )));
            }
        };

        Ok(VirtualFileStreamSession::new(cancel_token, handle))
    }

    /// 针对不支持 `IDataObjectAsyncCapability` 的外部拖放源，在 `Drop` 回调内对不超过
    /// `max_bytes`（默认 64 MiB）的虚拟文件执行有界内存拷贝后立即返回，避免无限阻塞源应用。
    ///
    /// # Errors
    /// 当总大小超出 `max_bytes`、描述符不合法、路径不安全或 COM 读取失败时返回 [`VirtualFileError`]。
    pub fn copy_bounded_virtual_files_sync(
        data_object: &IDataObject,
        max_bytes: u64,
    ) -> Result<Vec<BoundedVirtualFileItem>, VirtualFileError> {
        let descriptors = extract_descriptors_from_data_object(data_object)?;

        // 先基于已声明的 `FD_FILESIZE` 做快速上限拦截，避免触发无谓延迟渲染。
        let mut declared_total = 0u64;
        for desc in &descriptors {
            if let Some(sz) = desc.file_size {
                declared_total = declared_total.saturating_add(sz);
                if declared_total > max_bytes {
                    return Err(VirtualFileError::SizeLimitExceeded {
                        actual: declared_total,
                        limit: max_bytes,
                    });
                }
            }
        }

        let cf_contents = cf_file_contents();
        if cf_contents == 0 {
            return Err(VirtualFileError::OleError(
                "failed to register FileContents format".to_string(),
            ));
        }

        let mut total_read = 0u64;
        let mut items = Vec::with_capacity(descriptors.len());

        for desc in descriptors {
            if desc.is_directory {
                items.push(BoundedVirtualFileItem {
                    descriptor: desc,
                    bytes: None,
                });
                continue;
            }

            let fmt = FORMATETC {
                cfFormat: cf_contents as u16,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: desc.lindex,
                tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0 | TYMED_ISTORAGE.0) as u32,
            };
            // SAFETY: `fmt` 合法，由 `StgMediumGuard` 保证每项结束立即 `ReleaseStgMedium`。
            let medium = unsafe { data_object.GetData(&fmt) }.map_err(|e| {
                VirtualFileError::OleError(format!(
                    "GetData(FileContents, lindex={}) failed: {e}",
                    desc.lindex
                ))
            })?;
            let guard = StgMediumGuard::new(medium);

            let remaining = max_bytes.saturating_sub(total_read);
            let bytes = if guard.medium.tymed == TYMED_ISTREAM.0 as u32 {
                // SAFETY: 已确认 `tymed == TYMED_ISTREAM`。
                let stream_opt = unsafe { &*guard.medium.u.pstm };
                let Some(stream) = stream_opt.as_ref() else {
                    return Err(VirtualFileError::OleError(
                        "TYMED_ISTREAM returned null IStream".to_string(),
                    ));
                };
                let mut reader = ComIStreamReader { stream };
                let mut out = Vec::new();
                let mut chunk = vec![0u8; DEFAULT_STREAM_CHUNK_BYTES];
                loop {
                    let n = reader
                        .read(&mut chunk)
                        .map_err(|e| VirtualFileError::Io(format!("stream read failed: {e}")))?;
                    if n == 0 {
                        break;
                    }
                    let next_total = total_read.saturating_add(n as u64);
                    if next_total > max_bytes {
                        return Err(VirtualFileError::SizeLimitExceeded {
                            actual: next_total,
                            limit: max_bytes,
                        });
                    }
                    total_read = next_total;
                    out.extend_from_slice(&chunk[..n]);
                }
                out
            } else if guard.medium.tymed == TYMED_HGLOBAL.0 as u32 {
                // SAFETY: 已确认 `tymed == TYMED_HGLOBAL`。
                let hglobal = unsafe { guard.medium.u.hGlobal };
                let raw_bytes = copy_hglobal_bytes(hglobal)?;
                let exact = truncate_hglobal_bytes(&raw_bytes, desc.file_size);
                let next_total = total_read.saturating_add(exact.len() as u64);
                if next_total > max_bytes {
                    return Err(VirtualFileError::SizeLimitExceeded {
                        actual: next_total,
                        limit: max_bytes,
                    });
                }
                total_read = next_total;
                exact.to_vec()
            } else if guard.medium.tymed == TYMED_ISTORAGE.0 as u32 {
                // SAFETY: 已确认 `tymed == TYMED_ISTORAGE`。
                let storage_opt = unsafe { &*guard.medium.u.pstg };
                let Some(storage) = storage_opt.as_ref() else {
                    return Err(VirtualFileError::OleError(
                        "TYMED_ISTORAGE returned null IStorage".to_string(),
                    ));
                };
                let data = read_istorage_bounded(storage, remaining)?;
                total_read = total_read.saturating_add(data.len() as u64);
                data
            } else {
                return Err(VirtualFileError::OleError(format!(
                    "unsupported STGMEDIUM tymed: {}",
                    guard.medium.tymed
                )));
            };

            items.push(BoundedVirtualFileItem {
                descriptor: desc,
                bytes: Some(bytes),
            });
        }

        Ok(items)
    }

    /// 外部拖放 `Drop` 阶段的虚拟文件统一入口：
    ///
    /// - 若源支持 `IDataObjectAsyncCapability`（`GetAsyncMode() == VARIANT_TRUE`），立即调用
    ///   `StartOperation(None)` 并将 `IDataObject` 封送至后台 STA 线程，返回异步 [`VirtualFileDropHandle`]；
    /// - 否则走 `<= max_sync_bytes`（默认 64 MiB）有界同步内存拷贝回退，超限时返回
    ///   [`VirtualFileError::SizeLimitExceeded`] 显式拒收而不冻结 UI。
    ///
    /// # Errors
    /// 当异步启动/封送失败、描述符非法、路径不安全或非异步源超出字节上限时返回 [`VirtualFileError`]。
    pub fn begin_virtual_file_drop_from_data_object(
        data_object: &IDataObject,
        max_sync_bytes: u64,
    ) -> Result<VirtualFileDropHandle, VirtualFileError> {
        let descriptors = extract_descriptors_from_data_object(data_object)?;
        if let Ok(async_cap) = data_object.cast::<IDataObjectAsyncCapability>() {
            // SAFETY: 查询源是否支持异步提取；支持时立即 `StartOperation` 并在失败时配对 `EndOperation`。
            let is_async = unsafe { async_cap.GetAsyncMode() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if is_async && unsafe { async_cap.StartOperation(None) }.is_ok() {
                match MarshaledDataObjectStream::marshal(data_object) {
                    Ok(marshaled) => {
                        return Ok(VirtualFileDropHandle::from_async_marshaled(
                            marshaled,
                            descriptors.len(),
                        ));
                    }
                    Err(err) => {
                        // SAFETY: 封送失败时立即配对结束异步操作，避免源应用无限等待。
                        let _ = unsafe { async_cap.EndOperation(E_FAIL, None, 0) };
                        return Err(err);
                    }
                }
            }
        }

        let items = copy_bounded_virtual_files_sync(data_object, max_sync_bytes)?;
        Ok(VirtualFileDropHandle::from_bounded_items(items))
    }

    /// 当后台线程无法创建时，在当前线程解封并配对调用 `EndOperation(hr)`，避免源应用无限等待。
    fn end_marshaled_async_drop_on_current_thread(
        marshaled: MarshaledDataObjectStream,
        hr: ::windows_core::HRESULT,
    ) {
        // 若当前线程尚未初始化 OLE 则临时初始化 STA；若已在 MTA 套间则沿用当前套间直接解封。
        let _sta = StaOleGuard::init().ok();
        if let Ok(unmarshaled) = marshaled.unmarshal()
            && let Ok(async_cap) = unmarshaled.cast::<IDataObjectAsyncCapability>()
        {
            // SAFETY: 与 `StartOperation` 严格配对结束异步操作。
            let _ = unsafe { async_cap.EndOperation(hr, None, 0) };
        }
    }

    /// 在独立后台 STA 线程解封异步拖放 `IDataObject`、流式落盘并配对调用 `EndOperation`。
    pub(super) fn spawn_marshaled_async_drop_worker(
        marshaled: MarshaledDataObjectStream,
        dest_dir: PathBuf,
        cancel_token: Arc<AtomicBool>,
        progress_tx: Option<SyncSender<VirtualFileProgress>>,
    ) -> Result<VirtualFileStreamSession, VirtualFileError> {
        let shared_marshaled = Arc::new(std::sync::Mutex::new(Some(marshaled)));
        let worker_marshaled = Arc::clone(&shared_marshaled);
        let worker_cancel = Arc::clone(&cancel_token);
        let builder =
            std::thread::Builder::new().name("unbound-virtual-file-async-drop".to_string());
        let handle = match builder.spawn(move || {
            let _sta = StaOleGuard::init()?;
            let Some(marshaled) = worker_marshaled.lock().ok().and_then(|mut g| g.take()) else {
                return Err(VirtualFileError::OleError(
                    "marshaled IStream unavailable in async drop worker".to_string(),
                ));
            };
            let unmarshaled = marshaled.unmarshal()?;
            let result = stream_data_object_on_current_sta(
                &unmarshaled,
                &dest_dir,
                &worker_cancel,
                progress_tx.as_ref(),
                DEFAULT_STREAM_CHUNK_BYTES,
            );
            if let Ok(async_cap) = unmarshaled.cast::<IDataObjectAsyncCapability>() {
                let (hr, effect) = match &result {
                    Ok(_) => (S_OK, DROPEFFECT_COPY.0),
                    Err(VirtualFileError::Cancelled) => (E_ABORT, 0),
                    Err(_) => (E_FAIL, 0),
                };
                // SAFETY: 与 `StartOperation` 严格配对调用 `EndOperation`。
                let _ = unsafe { async_cap.EndOperation(hr, None, effect) };
            }
            result
        }) {
            Ok(handle) => handle,
            Err(e) => {
                if let Some(recovered) = shared_marshaled.lock().ok().and_then(|mut g| g.take()) {
                    end_marshaled_async_drop_on_current_thread(recovered, E_FAIL);
                }
                return Err(VirtualFileError::Io(format!(
                    "failed to spawn async virtual file STA worker: {e}"
                )));
            }
        };
        Ok(VirtualFileStreamSession::new(cancel_token, handle))
    }

    /// 当异步拖放句柄从未启动即被丢弃时，在后台 STA 线程解封并调用 `EndOperation(E_ABORT)`。
    pub(super) fn abort_unconsumed_async_drop(marshaled: MarshaledDataObjectStream) {
        let shared_marshaled = Arc::new(std::sync::Mutex::new(Some(marshaled)));
        let worker_marshaled = Arc::clone(&shared_marshaled);
        let spawn_res = std::thread::Builder::new()
            .name("unbound-virtual-file-abort".to_string())
            .spawn(move || {
                if let Some(m) = worker_marshaled.lock().ok().and_then(|mut g| g.take())
                    && let Ok(_sta) = StaOleGuard::init()
                    && let Ok(unmarshaled) = m.unmarshal()
                    && let Ok(async_cap) = unmarshaled.cast::<IDataObjectAsyncCapability>()
                {
                    // SAFETY: 与 `Drop` 中的 `StartOperation` 配对中止未消费的异步传输。
                    let _ = unsafe { async_cap.EndOperation(E_ABORT, None, 0) };
                }
            });
        if spawn_res.is_err()
            && let Some(recovered) = shared_marshaled.lock().ok().and_then(|mut g| g.take())
        {
            end_marshaled_async_drop_on_current_thread(recovered, E_ABORT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::mpsc::sync_channel;

    /// 构造单个 `FILEDESCRIPTORW` 592 字节记录供跨平台单元测试使用。
    fn build_descriptor_w_entry(
        flags: u32,
        attrs: u32,
        write_time: Option<(u32, u32)>,
        size: Option<u64>,
        name: &str,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; FILEDESCRIPTORW_BYTES];
        buf[0..4].copy_from_slice(&flags.to_le_bytes());
        buf[36..40].copy_from_slice(&attrs.to_le_bytes());
        if let Some((low, high)) = write_time {
            buf[56..60].copy_from_slice(&low.to_le_bytes());
            buf[60..64].copy_from_slice(&high.to_le_bytes());
        }
        if let Some(sz) = size {
            let high = (sz >> 32) as u32;
            let low = (sz & 0xFFFF_FFFF) as u32;
            buf[64..68].copy_from_slice(&high.to_le_bytes());
            buf[68..72].copy_from_slice(&low.to_le_bytes());
        }
        for (i, unit) in name.encode_utf16().take(259).enumerate() {
            let off = FILEDESCRIPTOR_NAME_OFFSET + i * 2;
            buf[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
        buf
    }

    /// 构造 `FILEGROUPDESCRIPTORW` 完整字节流。
    fn build_group_descriptor_w(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + entries.len() * FILEDESCRIPTORW_BYTES);
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for entry in entries {
            out.extend_from_slice(entry);
        }
        out
    }

    /// 构造单个 `FILEDESCRIPTORA` 332 字节记录。
    fn build_descriptor_a_entry(flags: u32, attrs: u32, size: Option<u64>, name: &str) -> Vec<u8> {
        let mut buf = vec![0u8; FILEDESCRIPTORA_BYTES];
        buf[0..4].copy_from_slice(&flags.to_le_bytes());
        buf[36..40].copy_from_slice(&attrs.to_le_bytes());
        if let Some(sz) = size {
            let high = (sz >> 32) as u32;
            let low = (sz & 0xFFFF_FFFF) as u32;
            buf[64..68].copy_from_slice(&high.to_le_bytes());
            buf[68..72].copy_from_slice(&low.to_le_bytes());
        }
        let bytes = name.as_bytes();
        let copy_len = bytes.len().min(259);
        buf[FILEDESCRIPTOR_NAME_OFFSET..FILEDESCRIPTOR_NAME_OFFSET + copy_len]
            .copy_from_slice(&bytes[..copy_len]);
        buf
    }

    /// 创建独立临时测试目录。
    fn make_temp_dir(label: &str) -> PathBuf {
        let unique = format!(
            "unbound-vf-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn sanitize_accepts_valid_relative_and_nested_paths() {
        assert_eq!(
            sanitize_virtual_relative_path("report.pdf").unwrap(),
            PathBuf::from("report.pdf")
        );
        assert_eq!(
            sanitize_virtual_relative_path(r"FolderA\SubB\file.txt").unwrap(),
            PathBuf::from("FolderA").join("SubB").join("file.txt")
        );
        assert_eq!(
            sanitize_virtual_relative_path("FolderA/SubB/photo.png").unwrap(),
            PathBuf::from("FolderA").join("SubB").join("photo.png")
        );
        assert_eq!(
            sanitize_virtual_relative_path("archive.tar.gz").unwrap(),
            PathBuf::from("archive.tar.gz")
        );
        assert_eq!(
            sanitize_virtual_relative_path("console.txt").unwrap(),
            PathBuf::from("console.txt")
        );
    }

    #[test]
    fn sanitize_rejects_cve_2019_0887_attack_vectors() {
        assert_eq!(
            sanitize_virtual_relative_path(""),
            Err(VirtualFileError::EmptyPath)
        );

        for rooted in [r"\evil.exe", "/etc/passwd", r"\??\C:\Windows\win.ini"] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(rooted),
                    Err(VirtualFileError::AbsoluteOrRootedPath(_))
                ),
                "expected rooted rejection for {rooted}"
            );
        }

        for unc in [
            r"\\server\share\a.txt",
            "//server/share/a.txt",
            r"\\?\C:\a.txt",
            r"\\.\COM1",
        ] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(unc),
                    Err(VirtualFileError::UncOrDevicePath(_))
                ),
                "expected UNC/device rejection for {unc}"
            );
        }

        for drive in [
            "C:",
            r"C:\Windows\System32\evil.dll",
            "c:relative.txt",
            "D:/file.txt",
        ] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(drive),
                    Err(VirtualFileError::DrivePrefixNotAllowed(_))
                ),
                "expected drive rejection for {drive}"
            );
        }

        for traversal in [
            "..",
            ".",
            r"..\Startup\evil.bat",
            "../evil.sh",
            r"a\..\b.txt",
            "a/./b.txt",
            r"a/..\b.txt",
        ] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(traversal),
                    Err(VirtualFileError::PathTraversalSegment(_))
                ),
                "expected traversal rejection for {traversal}"
            );
        }

        for empty_seg in ["a//b.txt", r"a\\b.txt", "folder/", r"folder\"] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(empty_seg),
                    Err(VirtualFileError::EmptyPathSegment(_))
                ),
                "expected empty segment rejection for {empty_seg}"
            );
        }

        for ads in ["file.txt:Zone.Identifier", r"dir\doc.txt:hidden.exe"] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(ads),
                    Err(VirtualFileError::AlternateDataStream(_))
                ),
                "expected ADS rejection for {ads}"
            );
        }

        for ctrl in ["bad\0name.txt", "bad\nname.txt", "bad\x1fname.txt"] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(ctrl),
                    Err(VirtualFileError::ControlCharacter(_))
                ),
                "expected control char rejection for {ctrl:?}"
            );
        }

        for invalid_ch in [
            "a<b.txt", "a>b.txt", "a\"b.txt", "a|b.txt", "a?b.txt", "a*b.txt",
        ] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(invalid_ch),
                    Err(VirtualFileError::InvalidCharacter { .. })
                ),
                "expected invalid char rejection for {invalid_ch}"
            );
        }

        for reserved in [
            "CON",
            "con.txt",
            "PRN.tar.gz",
            "AUX",
            "NUL.exe",
            "COM1",
            "com9.log",
            "LPT1",
            "lpt9.bin",
            r"nested\CON.txt",
            "COM\u{00B2}.txt",
        ] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(reserved),
                    Err(VirtualFileError::ReservedDeviceName(_))
                ),
                "expected reserved device rejection for {reserved}"
            );
        }

        for trailing in ["file.txt.", "file.txt ", r"dir \file.txt", "dir./file.txt"] {
            assert!(
                matches!(
                    sanitize_virtual_relative_path(trailing),
                    Err(VirtualFileError::TrailingDotOrSpace(_))
                ),
                "expected trailing dot/space rejection for {trailing}"
            );
        }
    }

    #[test]
    fn parse_file_group_descriptor_w_and_a_metadata() {
        let expected_time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let ft = system_time_to_filetime(expected_time).expect("convert to filetime");

        let dir_entry = build_descriptor_w_entry(
            FD_ATTRIBUTES | FD_UNICODE,
            FILE_ATTRIBUTE_DIRECTORY_FLAG,
            None,
            None,
            "EmptyDir",
        );
        let file_entry = build_descriptor_w_entry(
            FD_ATTRIBUTES | FD_FILESIZE | FD_WRITESTIME | FD_UNICODE,
            FILE_ATTRIBUTE_READONLY_FLAG,
            Some(ft),
            Some(5_000_000_123),
            r"EmptyDir\large.bin",
        );
        let raw_w = build_group_descriptor_w(&[dir_entry, file_entry]);
        let parsed = parse_file_group_descriptor_w(&raw_w).expect("parse W descriptor");

        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].is_directory);
        assert_eq!(parsed[0].relative_path, PathBuf::from("EmptyDir"));
        assert_eq!(parsed[0].file_size, None);
        assert_eq!(parsed[0].lindex, 0);

        assert!(!parsed[1].is_directory);
        assert!(parsed[1].is_readonly);
        assert_eq!(parsed[1].file_size, Some(5_000_000_123));
        assert_eq!(parsed[1].last_write_time, Some(expected_time));
        assert_eq!(parsed[1].lindex, 1);

        // ANSI 回退解析
        let ansi_entry = build_descriptor_a_entry(FD_FILESIZE, 0, Some(42), r"sub\ansi.txt");
        let mut raw_a = Vec::new();
        raw_a.extend_from_slice(&1u32.to_le_bytes());
        raw_a.extend_from_slice(&ansi_entry);
        let parsed_a = parse_file_group_descriptor_a(&raw_a).expect("parse A descriptor");
        assert_eq!(parsed_a.len(), 1);
        assert_eq!(
            parsed_a[0].relative_path,
            PathBuf::from("sub").join("ansi.txt")
        );
        assert_eq!(parsed_a[0].file_size, Some(42));
    }

    #[test]
    fn parse_descriptor_rejects_malicious_filename_and_truncation() {
        let evil = build_descriptor_w_entry(FD_FILESIZE, 0, None, Some(10), r"..\..\evil.exe");
        let raw = build_group_descriptor_w(&[evil]);
        assert!(matches!(
            parse_file_group_descriptor_w(&raw),
            Err(VirtualFileError::PathTraversalSegment(_))
        ));
        assert!(matches!(
            parse_file_group_descriptor_w(&[1, 0, 0, 0, 0, 0]),
            Err(VirtualFileError::InvalidDescriptor(_))
        ));
    }

    #[test]
    fn truncate_hglobal_strips_heap_alignment_padding() {
        let padded = [1u8, 2, 3, 4, 5, 0, 0, 0];
        assert_eq!(truncate_hglobal_bytes(&padded, Some(5)), &[1, 2, 3, 4, 5]);
        assert_eq!(truncate_hglobal_bytes(&padded, Some(100)), &padded);
        assert_eq!(truncate_hglobal_bytes(&padded, None), &padded);
    }

    #[test]
    fn write_stream_atomic_part_writes_timestamp_and_readonly_and_cleans_up_on_cancel() {
        let dest = make_temp_dir("atomic-part");
        let mtime = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let desc = VirtualFileDescriptor {
            relative_path: PathBuf::from("nested").join("hello.txt"),
            is_directory: false,
            file_size: Some(11),
            last_write_time: Some(mtime),
            is_readonly: true,
            lindex: 0,
        };

        let cancel = AtomicBool::new(false);
        let mut cursor = Cursor::new(b"hello world".to_vec());
        let mut reported = 0u64;
        let out_path =
            write_stream_atomic_part(&dest, &desc, &mut cursor, &cancel, 4096, |delta| {
                reported += delta
            })
            .expect("atomic write should succeed");

        assert_eq!(reported, 11);
        assert_eq!(fs::read(&out_path).unwrap(), b"hello world");
        assert!(!part_path_for(&out_path).exists());
        let meta = fs::metadata(&out_path).unwrap();
        assert!(meta.permissions().readonly());
        assert_eq!(meta.modified().unwrap(), mtime);

        // 清理只读位以便移除临时目录
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o600));
        }
        #[cfg(windows)]
        {
            let mut perms = meta.permissions();
            #[expect(
                clippy::permissions_set_readonly_false,
                reason = "Windows 测试临时目录清理前需解除测试写入的只读属性"
            )]
            perms.set_readonly(false);
            let _ = fs::set_permissions(&out_path, perms);
        }

        // 验证中途取消时立即删除 `.part` 残片且不生成目标文件
        let cancel_mid = Arc::new(AtomicBool::new(false));
        let desc2 = VirtualFileDescriptor {
            relative_path: PathBuf::from("cancelled.bin"),
            is_directory: false,
            file_size: Some(16_384),
            last_write_time: None,
            is_readonly: false,
            lindex: 1,
        };
        let payload = vec![0xABu8; 16_384];
        let mut cursor2 = Cursor::new(payload);
        let cancel_clone = Arc::clone(&cancel_mid);
        let res =
            write_stream_atomic_part(&dest, &desc2, &mut cursor2, &cancel_mid, 4096, move |_| {
                // 第一块写入后立即触发取消
                cancel_clone.store(true, Ordering::Release);
            });
        assert_eq!(res, Err(VirtualFileError::Cancelled));
        let target2 = dest.join("cancelled.bin");
        assert!(!target2.exists());
        assert!(!part_path_for(&target2).exists());

        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn write_bounded_virtual_files_creates_empty_dirs_and_emits_progress() {
        let dest = make_temp_dir("bounded");
        let items = vec![
            BoundedVirtualFileItem {
                descriptor: VirtualFileDescriptor {
                    relative_path: PathBuf::from("empty_folder"),
                    is_directory: true,
                    file_size: None,
                    last_write_time: None,
                    is_readonly: false,
                    lindex: 0,
                },
                bytes: None,
            },
            BoundedVirtualFileItem {
                descriptor: VirtualFileDescriptor {
                    relative_path: PathBuf::from("empty_folder").join("note.txt"),
                    is_directory: false,
                    file_size: Some(4),
                    last_write_time: None,
                    is_readonly: false,
                    lindex: 1,
                },
                bytes: Some(b"data".to_vec()),
            },
        ];

        let cancel = AtomicBool::new(false);
        let (tx, rx) = sync_channel(16);
        let paths = write_bounded_virtual_files(&dest, &items, &cancel, Some(&tx))
            .expect("bounded write should succeed");

        assert_eq!(paths.len(), 2);
        assert!(dest.join("empty_folder").is_dir());
        assert_eq!(
            fs::read(dest.join("empty_folder").join("note.txt")).unwrap(),
            b"data"
        );

        let events: Vec<_> = rx.try_iter().collect();
        assert!(
            events
                .last()
                .is_some_and(|e| e.status == VirtualFileTransferStatus::Completed)
        );
        assert_eq!(events.last().unwrap().bytes_copied, 4);
        assert_eq!(events.last().unwrap().total_bytes, Some(4));

        let _ = fs::remove_dir_all(&dest);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_contained_target_path_blocks_symlink_escape() {
        use std::os::unix::fs::symlink;

        let dest = make_temp_dir("symlink-dest");
        let outside = make_temp_dir("symlink-outside");
        let link = dest.join("escape");
        symlink(&outside, &link).expect("create symlink");

        let err = resolve_contained_target_path(&dest, Path::new("escape/pwn.txt"))
            .expect_err("symlink escape must be rejected");
        assert!(matches!(err, VirtualFileError::SymlinkOrJunctionEscape(_)));

        let _ = fs::remove_dir_all(&dest);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn has_clipboard_virtual_files_is_safe_and_non_blocking() {
        // 仅验证零阻塞探针可安全调用且不 panic。
        let _available = has_clipboard_virtual_files();
    }
}
