//! 进程级 `stdout` / `stderr` 无控制台管道重定向与 UTF-8 跨块流式解码。
//!
//! 面向 `#![windows_subsystem = "windows"]` 或无终端宿主场景，将标准输出与标准错误
//! 重定向至匿名管道并由后台线程持续读取，通过回调向应用层日志仓库投递 UTF-8 文本块：
//! - Windows 同时重定向 Win32 `STD_OUTPUT_HANDLE`/`STD_ERROR_HANDLE` 与 UCRT 文件描述符
//!   `1`/`2`，确保 Rust `println!`/`eprintln!` 与 C/C++ `printf`/`fprintf` 均可被捕获；
//! - Unix 通过 `fcntl(F_DUPFD_CLOEXEC)`、`pipe`、`FD_CLOEXEC` 与 `dup2`（自动重试 `EINTR`）
//!   完成重定向，并在写回原句柄遭遇 `EPIPE`/`EBADF` 时立即关闭 tee，避免管道断开引发死锁；
//! - 后台读取线程内严禁调用 `println!`/`eprintln!`/`log::*`/`tracing::*`，彻底杜绝自递归反馈回路。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 被捕获的标准流类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StdioStream {
    /// 标准输出流（FD 1 / `STD_OUTPUT_HANDLE`）。
    Stdout,
    /// 标准错误流（FD 2 / `STD_ERROR_HANDLE`）。
    Stderr,
}

/// 标准流管道重定向配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StdioCaptureConfig {
    /// 是否捕获 `stdout`（默认 `true`）。
    pub capture_stdout: bool,
    /// 是否捕获 `stderr`（默认 `true`）。
    pub capture_stderr: bool,
    /// 若启动时原标准句柄/描述符有效，是否将读取到的原始字节同步 tee 回原流（默认 `true`）。
    pub tee_to_original: bool,
}

impl Default for StdioCaptureConfig {
    fn default() -> Self {
        Self {
            capture_stdout: true,
            capture_stderr: true,
            tee_to_original: true,
        }
    }
}

/// 流式 UTF-8 跨块边界解码器。
///
/// 管道按固定缓冲（如 4 KiB）读取时，多字节 UTF-8 字符可能被截断在相邻两次读取边界上。
/// 本解码器在内部缓存最多 3 字节未闭合尾序列，待下一块到达后无损拼接；对真正非法的字节
/// 序列则按标准替换为 `U+FFFD`。
#[derive(Clone, Debug, Default)]
pub struct Utf8StreamDecoder {
    pending: [u8; 4],
    pending_len: usize,
}

impl Utf8StreamDecoder {
    /// 创建空的流式 UTF-8 解码器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: [0u8; 4],
            pending_len: 0,
        }
    }

    /// 喂入一段原始字节切片，并将完整解码后的 UTF-8 文本追加到 `out`。
    pub fn push(&mut self, bytes: &[u8], out: &mut String) {
        if bytes.is_empty() {
            return;
        }

        // 先尝试补齐上一次遗留的不完整 UTF-8 序列。
        let mut slice = bytes;
        if self.pending_len > 0 {
            let mut combined = [0u8; 8];
            combined[..self.pending_len].copy_from_slice(&self.pending[..self.pending_len]);
            let take = slice.len().min(4);
            combined[self.pending_len..self.pending_len + take].copy_from_slice(&slice[..take]);
            let total = self.pending_len + take;
            let orig_pending = self.pending_len;
            self.pending_len = 0;

            match std::str::from_utf8(&combined[..total]) {
                Ok(valid) => {
                    out.push_str(valid);
                    slice = &slice[take..];
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        if let Ok(valid) = std::str::from_utf8(&combined[..valid_up_to]) {
                            out.push_str(valid);
                        }
                    }
                    if let Some(error_len) = err.error_len() {
                        out.push('\u{FFFD}');
                        let consumed = valid_up_to + error_len;
                        if consumed >= orig_pending {
                            let from_slice = consumed - orig_pending;
                            slice = &slice[from_slice..];
                        } else {
                            // 错误字节完全落在旧 pending 内部，剩余旧字节放回并继续消费当前块。
                            let rem = orig_pending - consumed;
                            let mut next_pending = [0u8; 4];
                            next_pending[..rem].copy_from_slice(&combined[consumed..orig_pending]);
                            self.pending = next_pending;
                            self.pending_len = rem;
                            self.push(slice, out);
                            return;
                        }
                    } else {
                        // 整个 `combined[valid_up_to..total]` 仍是不完整尾序列（至多 3 字节）。
                        let rem = total - valid_up_to;
                        if rem <= 3 {
                            self.pending[..rem].copy_from_slice(&combined[valid_up_to..total]);
                            self.pending_len = rem;
                        } else {
                            out.push('\u{FFFD}');
                        }
                        if take < slice.len() {
                            self.push(&slice[take..], out);
                        }
                        return;
                    }
                }
            }
        }

        // 处理剩余主切片。
        while !slice.is_empty() {
            match std::str::from_utf8(slice) {
                Ok(valid) => {
                    out.push_str(valid);
                    return;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        if let Ok(valid) = std::str::from_utf8(&slice[..valid_up_to]) {
                            out.push_str(valid);
                        }
                    }
                    if let Some(error_len) = err.error_len() {
                        out.push('\u{FFFD}');
                        slice = &slice[valid_up_to + error_len..];
                    } else {
                        let tail = &slice[valid_up_to..];
                        let len = tail.len().min(3);
                        self.pending[..len].copy_from_slice(&tail[..len]);
                        self.pending_len = len;
                        return;
                    }
                }
            }
        }
    }

    /// 刷新流末尾残留的不完整字节（输出 `U+FFFD` 并清空内部缓存）。
    pub fn finish(&mut self, out: &mut String) {
        if self.pending_len > 0 {
            self.pending_len = 0;
            out.push('\u{FFFD}');
        }
    }
}

/// 标准流重定向句柄；安装后会保持后台管道读取线程活跃直至进程退出或句柄释放。
pub struct StdioPipeRedirector {
    stdout_active: bool,
    stderr_active: bool,
    _stop_flag: Arc<AtomicBool>,
}

impl StdioPipeRedirector {
    /// 按配置安装进程级 `stdout` / `stderr` 管道重定向。
    ///
    /// 回调函数 `on_chunk` 在后台读取线程中被调用，参数为流类别与解码后的 UTF-8 文本块。
    /// 调用方在 `on_chunk` 内部**严禁**触发 `println!`/`eprintln!`/`log`/`tracing`。
    pub fn install<F>(config: StdioCaptureConfig, on_chunk: F) -> Result<Self, String>
    where
        F: Fn(StdioStream, &str) + Send + Sync + 'static,
    {
        let callback: Arc<dyn Fn(StdioStream, &str) + Send + Sync> = Arc::new(on_chunk);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let mut stdout_active = false;
        let mut stderr_active = false;

        if config.capture_stdout {
            install_stream(
                StdioStream::Stdout,
                config.tee_to_original,
                Arc::clone(&callback),
                Arc::clone(&stop_flag),
            )?;
            stdout_active = true;
        }
        if config.capture_stderr {
            install_stream(
                StdioStream::Stderr,
                config.tee_to_original,
                Arc::clone(&callback),
                Arc::clone(&stop_flag),
            )?;
            stderr_active = true;
        }

        Ok(Self {
            stdout_active,
            stderr_active,
            _stop_flag: stop_flag,
        })
    }

    /// `stdout` 重定向是否已激活。
    #[must_use]
    pub const fn stdout_active(&self) -> bool {
        self.stdout_active
    }

    /// `stderr` 重定向是否已激活。
    #[must_use]
    pub const fn stderr_active(&self) -> bool {
        self.stderr_active
    }
}

impl Drop for StdioPipeRedirector {
    fn drop(&mut self) {
        // 进程级 stdio 管道重定向在未恢复原句柄前不可关闭读端，否则后续 `println!` 会触发 BrokenPipe/EPIPE；
        // 保持后台读取线程继续排空管道直至进程退出或管道写端 EOF。
    }
}

#[cfg(windows)]
fn install_stream(
    stream: StdioStream,
    tee_to_original: bool,
    callback: Arc<dyn Fn(StdioStream, &str) + Send + Sync>,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    use core::ffi::c_void;

    use ::windows::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE,
    };
    use ::windows::Win32::Storage::FileSystem::{
        FILE_TYPE_UNKNOWN, GetFileType, ReadFile, WriteFile,
    };
    use ::windows::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use ::windows::Win32::System::Pipes::CreatePipe;

    unsafe extern "C" {
        fn _open_osfhandle(osfhandle: isize, flags: i32) -> i32;
        fn _dup2(fd1: i32, fd2: i32) -> i32;
        fn _close(fd: i32) -> i32;
    }

    #[derive(Copy, Clone)]
    struct SendHandle(usize);

    impl SendHandle {
        fn from_handle(h: HANDLE) -> Self {
            Self(h.0 as usize)
        }

        fn as_handle(self) -> HANDLE {
            HANDLE(self.0 as *mut c_void)
        }
    }

    // Win32 当前进程伪句柄固定为 `(HANDLE)-1`，无需关闭。
    let current_proc = HANDLE((-1isize) as *mut c_void);
    let (std_id, crt_target_fd, thread_name) = match stream {
        StdioStream::Stdout => (STD_OUTPUT_HANDLE, 1i32, "unbound-stdio-stdout"),
        StdioStream::Stderr => (STD_ERROR_HANDLE, 2i32, "unbound-stdio-stderr"),
    };

    // 1. 检测并复制原标准句柄用于可选 tee（无控制台 GUI 启动时原句柄无效则跳过）。
    let orig_handle: Option<SendHandle> = if tee_to_original {
        let raw_orig = unsafe { GetStdHandle(std_id) }.ok();
        match raw_orig {
            Some(h) if !h.0.is_null() && h != INVALID_HANDLE_VALUE => {
                let ftype = unsafe { GetFileType(h) };
                if ftype != FILE_TYPE_UNKNOWN {
                    let mut dup = HANDLE::default();
                    let ok = unsafe {
                        DuplicateHandle(
                            current_proc,
                            h,
                            current_proc,
                            &mut dup,
                            0,
                            false,
                            DUPLICATE_SAME_ACCESS,
                        )
                    };
                    if ok.is_ok() && !dup.0.is_null() && dup != INVALID_HANDLE_VALUE {
                        Some(SendHandle::from_handle(dup))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    } else {
        None
    };

    // 2. 创建 64 KiB 匿名管道（`lpPipeAttributes = None` 默认 `bInheritHandle = FALSE`）。
    let mut read_handle = HANDLE::default();
    let mut write_handle = HANDLE::default();
    if let Err(err) = unsafe { CreatePipe(&mut read_handle, &mut write_handle, None, 64 * 1024) } {
        if let Some(oh) = orig_handle {
            let _ = unsafe { CloseHandle(oh.as_handle()) };
        }
        return Err(format!("CreatePipe failed: {err}"));
    }

    // 3. 复制一份写句柄交给 UCRT，然后同步重定向 Win32 StdHandle 与 UCRT FD 1/2。
    let mut crt_write_handle = HANDLE::default();
    let crt_dup_ok = unsafe {
        DuplicateHandle(
            current_proc,
            write_handle,
            current_proc,
            &mut crt_write_handle,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }
    .is_ok();

    if let Err(err) = unsafe { SetStdHandle(std_id, write_handle) } {
        let _ = unsafe { CloseHandle(read_handle) };
        let _ = unsafe { CloseHandle(write_handle) };
        if crt_dup_ok && !crt_write_handle.0.is_null() {
            let _ = unsafe { CloseHandle(crt_write_handle) };
        }
        if let Some(oh) = orig_handle {
            let _ = unsafe { CloseHandle(oh.as_handle()) };
        }
        return Err(format!("SetStdHandle failed: {err}"));
    }

    if crt_dup_ok && !crt_write_handle.0.is_null() {
        let crt_fd = unsafe { _open_osfhandle(crt_write_handle.0 as isize, 0) };
        if crt_fd >= 0 {
            let _ = unsafe { _dup2(crt_fd, crt_target_fd) };
            let _ = unsafe { _close(crt_fd) };
        } else {
            let _ = unsafe { CloseHandle(crt_write_handle) };
        }
    }

    // 4. 启动后台读取线程（严禁内部触发 println!/eprintln!/log/tracing）。
    let read_send = SendHandle::from_handle(read_handle);
    let spawn_res = std::thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || {
            let mut buf = [0u8; 4096];
            let mut decoder = Utf8StreamDecoder::new();
            let mut decoded = String::with_capacity(4096);
            let mut tee = orig_handle;

            loop {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let mut bytes_read: u32 = 0;
                let ok = unsafe {
                    ReadFile(
                        read_send.as_handle(),
                        Some(&mut buf[..]),
                        Some(&mut bytes_read),
                        None,
                    )
                };
                if ok.is_err() || bytes_read == 0 {
                    break;
                }
                let chunk = &buf[..bytes_read as usize];

                // 若启用 tee，写回原句柄；失败时立即禁用并关闭，防止断开的父管道阻塞或死锁。
                if let Some(tee_h) = tee {
                    let mut written: u32 = 0;
                    let w_res = unsafe {
                        WriteFile(tee_h.as_handle(), Some(chunk), Some(&mut written), None)
                    };
                    if w_res.is_err() {
                        let _ = unsafe { CloseHandle(tee_h.as_handle()) };
                        tee = None;
                    }
                }

                decoded.clear();
                decoder.push(chunk, &mut decoded);
                if !decoded.is_empty() {
                    callback(stream, &decoded);
                }
            }

            decoded.clear();
            decoder.finish(&mut decoded);
            if !decoded.is_empty() {
                callback(stream, &decoded);
            }

            if let Some(tee_h) = tee {
                let _ = unsafe { CloseHandle(tee_h.as_handle()) };
            }
            let _ = unsafe { CloseHandle(read_send.as_handle()) };
        });

    if let Err(err) = spawn_res {
        let _ = unsafe { CloseHandle(read_handle) };
        if let Some(oh) = orig_handle {
            let _ = unsafe { CloseHandle(oh.as_handle()) };
        }
        return Err(format!("spawn stdio reader thread failed: {err}"));
    }

    Ok(())
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn install_stream(
    stream: StdioStream,
    tee_to_original: bool,
    callback: Arc<dyn Fn(StdioStream, &str) + Send + Sync>,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    use core::ffi::c_void;

    let (target_fd, thread_name) = match stream {
        StdioStream::Stdout => (libc::STDOUT_FILENO, "unbound-stdio-stdout"),
        StdioStream::Stderr => (libc::STDERR_FILENO, "unbound-stdio-stderr"),
    };

    // 1. 检测原 FD 有效性并复制为带 FD_CLOEXEC 的备份描述符，供可选 tee 使用。
    let orig_fd: Option<i32> = if tee_to_original {
        let valid = unsafe { libc::fcntl(target_fd, libc::F_GETFD) } != -1;
        if valid {
            let dup = unsafe { libc::fcntl(target_fd, libc::F_DUPFD_CLOEXEC, 3) };
            if dup >= 0 { Some(dup) } else { None }
        } else {
            None
        }
    } else {
        None
    };

    // 2. 创建匿名管道并为两端设置 FD_CLOEXEC，防止子进程继承读端导致永不 EOF。
    let mut fds = [-1i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        if let Some(fd) = orig_fd {
            let _ = unsafe { libc::close(fd) };
        }
        return Err("libc::pipe failed".to_owned());
    }
    let read_fd = fds[0];
    let write_fd = fds[1];
    for fd in [read_fd, write_fd] {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags >= 0 {
            let _ = unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
        }
    }

    // 3. 将写端复制到目标标准 FD（自动重试 EINTR），随即关闭临时写端 FD。
    loop {
        let rc = unsafe { libc::dup2(write_fd, target_fd) };
        if rc >= 0 {
            break;
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        let _ = unsafe { libc::close(read_fd) };
        let _ = unsafe { libc::close(write_fd) };
        if let Some(fd) = orig_fd {
            let _ = unsafe { libc::close(fd) };
        }
        return Err(format!("libc::dup2 failed: {err}"));
    }
    let _ = unsafe { libc::close(write_fd) };

    // 4. 启动后台读取线程（重试 EINTR，遇 EPIPE/EBADF 立即禁用 tee，严禁内部打印日志）。
    let spawn_res = std::thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || {
            let mut buf = [0u8; 4096];
            let mut decoder = Utf8StreamDecoder::new();
            let mut decoded = String::with_capacity(4096);
            let mut tee = orig_fd;

            loop {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let n = unsafe {
                    libc::read(read_fd, buf.as_mut_ptr().cast::<c_void>(), buf.len())
                };
                if n < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    break;
                }
                if n == 0 {
                    break;
                }
                let chunk = &buf[..n as usize];

                if let Some(tee_fd) = tee {
                    let mut offset = 0usize;
                    let mut failed = false;
                    while offset < chunk.len() {
                        let w = unsafe {
                            libc::write(
                                tee_fd,
                                chunk[offset..].as_ptr().cast::<c_void>(),
                                chunk.len() - offset,
                            )
                        };
                        if w < 0 {
                            let err = std::io::Error::last_os_error();
                            if err.raw_os_error() == Some(libc::EINTR) {
                                continue;
                            }
                            failed = true;
                            break;
                        }
                        if w == 0 {
                            failed = true;
                            break;
                        }
                        offset += w as usize;
                    }
                    if failed {
                        let _ = unsafe { libc::close(tee_fd) };
                        tee = None;
                    }
                }

                decoded.clear();
                decoder.push(chunk, &mut decoded);
                if !decoded.is_empty() {
                    callback(stream, &decoded);
                }
            }

            decoded.clear();
            decoder.finish(&mut decoded);
            if !decoded.is_empty() {
                callback(stream, &decoded);
            }

            if let Some(tee_fd) = tee {
                let _ = unsafe { libc::close(tee_fd) };
            }
            let _ = unsafe { libc::close(read_fd) };
        });

    if let Err(err) = spawn_res {
        let _ = unsafe { libc::close(read_fd) };
        if let Some(fd) = orig_fd {
            let _ = unsafe { libc::close(fd) };
        }
        return Err(format!("spawn stdio reader thread failed: {err}"));
    }

    Ok(())
}

#[cfg(not(any(
    windows,
    all(unix, not(target_os = "macos"), not(target_os = "android"))
)))]
fn install_stream(
    _stream: StdioStream,
    _tee_to_original: bool,
    _callback: Arc<dyn Fn(StdioStream, &str) + Send + Sync>,
    _stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_decoder_reassembles_split_multibyte_chars() {
        let sample = "hello-\u{2713}-\u{1F680}-world";
        let bytes = sample.as_bytes();
        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        for b in bytes {
            decoder.push(&[*b], &mut out);
        }
        decoder.finish(&mut out);
        assert_eq!(out, sample);
    }

    #[test]
    fn utf8_decoder_replaces_invalid_bytes_and_recovers() {
        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        decoder.push(&[b'a', 0xFF, b'b'], &mut out);
        decoder.finish(&mut out);
        assert_eq!(out, "a\u{FFFD}b");
    }
}
