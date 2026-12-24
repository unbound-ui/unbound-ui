//! 跨平台本地无端口 IPC 传输层（Unix Domain Socket / Windows Named Pipe）。
//!
//! 默认用于控制面网关与同机 CLI/MCP 客户端之间的私密通信，不监听任何 TCP 端口：
//! - Unix：基于 `std::os::unix::net::{UnixListener, UnixStream}`，目录 `0700`、socket 文件 `0600`，
//!   遵守 `sun_path` 长度上限并在 `Drop` 时自动删除 `.sock` 文件；
//! - Windows：基于最小 Win32 Named Pipe FFI（零额外依赖），使用当前所有者独占 SDDL
//!   （`"D:P(A;;GA;;;OW)"`）保护管道端点，并支持关闭时安全唤醒阻塞中的 `ConnectNamedPipe`。

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn sanitize_app_name(app_name: &str) -> String {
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

#[cfg(unix)]
mod imp {
    use std::fs;
    use std::io::{self, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::sanitize_app_name;
    use crate::control_plane::discovery::ensure_private_dir;

    /// Unix `sockaddr_un.sun_path` 安全上限（macOS 为 104 字节，Linux 为 108 字节，保守留余量至 96 字节）。
    const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;

    fn fnv1a_64(bytes: &[u8]) -> u64 {
        const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0100_0000_01b3;
        let mut hash = FNV_OFFSET_BASIS;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash
    }

    pub(super) struct StreamInner {
        stream: UnixStream,
    }

    impl StreamInner {
        pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.stream.set_read_timeout(timeout)
        }
    }

    impl Read for StreamInner {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.stream.read(buf)
        }
    }

    impl Write for StreamInner {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.stream.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.stream.flush()
        }
    }

    pub(super) struct ListenerInner {
        listener: UnixListener,
        endpoint: String,
        path: PathBuf,
    }

    impl ListenerInner {
        pub(super) fn bind(endpoint: &str) -> io::Result<Self> {
            let path = PathBuf::from(endpoint);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                let is_shared_tmp = parent == Path::new("/tmp") || parent == std::env::temp_dir();
                if is_shared_tmp {
                    fs::create_dir_all(parent)?;
                } else {
                    ensure_private_dir(parent)?;
                }
            }
            if let Ok(meta) = fs::symlink_metadata(&path) {
                use std::os::unix::fs::FileTypeExt;
                let ft = meta.file_type();
                if ft.is_symlink() || !ft.is_socket() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("refusing to replace non-socket path: {endpoint}"),
                    ));
                }
                if UnixStream::connect(&path).is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("ipc socket already active: {endpoint}"),
                    ));
                }
                let _ = fs::remove_file(&path);
            }
            let listener = UnixListener::bind(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            Ok(Self {
                listener,
                endpoint: endpoint.to_owned(),
                path,
            })
        }

        pub(super) fn endpoint(&self) -> &str {
            &self.endpoint
        }

        pub(super) fn accept(&self, shutdown: &AtomicBool) -> io::Result<Option<StreamInner>> {
            loop {
                if shutdown.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        return Ok(Some(StreamInner { stream }));
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            }
        }

        pub(super) fn wake_for_shutdown(&self) {}
    }

    impl Drop for ListenerInner {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    pub(super) fn build_ipc_endpoint(runtime_dir: &Path, app_name: &str, pid: u32) -> String {
        let stem = sanitize_app_name(app_name);
        let candidate = runtime_dir.join(format!("{stem}-{pid}.sock"));
        if let Some(s) = candidate
            .to_str()
            .filter(|s| s.len() <= MAX_UNIX_SOCKET_PATH_BYTES)
        {
            return s.to_owned();
        }
        let seed = format!("{}\0{}", runtime_dir.to_string_lossy(), stem);
        let hash8 = (fnv1a_64(seed.as_bytes()) >> 32) as u32;
        format!("/tmp/ub-{hash8:08x}/{pid}.sock")
    }

    pub(super) fn connect_ipc(endpoint: &str, timeout: Duration) -> io::Result<StreamInner> {
        let stream = UnixStream::connect(endpoint)?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        Ok(StreamInner { stream })
    }

    pub(super) fn is_ipc_endpoint_reachable(endpoint: &str) -> bool {
        !endpoint.trim().is_empty() && UnixStream::connect(endpoint).is_ok()
    }

    pub(super) fn cleanup_stale_ipc_endpoint(endpoint: &str) {
        if endpoint.trim().is_empty() {
            return;
        }
        use std::os::unix::fs::FileTypeExt;
        if let Ok(meta) = fs::symlink_metadata(endpoint) {
            let ft = meta.file_type();
            if !ft.is_symlink() && ft.is_socket() {
                let _ = fs::remove_file(endpoint);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use core::ffi::c_void;
    use std::io::{self, Read, Write};
    use std::path::Path;
    use std::ptr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::sanitize_app_name;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const PIPE_BUFFER_SIZE: u32 = 65_536;
    const DEFAULT_PIPE_TIMEOUT_MS: u32 = 5_000;

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;

    const ERROR_BROKEN_PIPE: u32 = 109;
    const ERROR_SEM_TIMEOUT: u32 = 121;
    const ERROR_PIPE_BUSY: u32 = 231;
    const ERROR_NO_DATA: u32 = 232;
    const ERROR_PIPE_NOT_CONNECTED: u32 = 233;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const SDDL_REVISION_1: u32 = 1;

    #[repr(C)]
    struct SecurityAttributes {
        n_length: u32,
        lp_security_descriptor: *mut c_void,
        b_inherit_handle: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *mut SecurityAttributes,
        ) -> Handle;
        fn ConnectNamedPipe(h_named_pipe: Handle, lp_overlapped: *mut c_void) -> i32;
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: Handle,
        ) -> Handle;
        fn ReadFile(
            h_file: Handle,
            lp_buffer: *mut c_void,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: Handle,
            lp_buffer: *const c_void,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(h_file: Handle) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: *const u16,
            string_sd_revision: u32,
            security_descriptor: *mut *mut c_void,
            security_descriptor_size: *mut u32,
        ) -> i32;
    }

    fn encode_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    struct OwnedPipeHandle {
        raw: Handle,
        is_server: bool,
    }

    // SAFETY: Win32 Named Pipe HANDLE 为进程内内核对象句柄，可在线程间安全转移所有权。
    unsafe impl Send for OwnedPipeHandle {}

    impl Drop for OwnedPipeHandle {
        fn drop(&mut self) {
            if !self.raw.is_null() && self.raw != INVALID_HANDLE_VALUE {
                // SAFETY: 句柄有效且由本 RAII 包装器独占管理；服务端句柄随后立即销毁而非复用，
                // 仅刷盘后直接关闭句柄，避免 DisconnectNamedPipe 丢弃残留缓冲导致客户端收到 os error 233。
                unsafe {
                    if self.is_server {
                        let _ = FlushFileBuffers(self.raw);
                    }
                    let _ = CloseHandle(self.raw);
                }
            }
        }
    }

    impl Read for OwnedPipeHandle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let to_read = buf.len().min(u32::MAX as usize) as u32;
            let mut bytes_read = 0u32;
            // SAFETY: 缓冲区指针与长度在调用期间有效，句柄为独占同步管道句柄。
            let ok = unsafe {
                ReadFile(
                    self.raw,
                    buf.as_mut_ptr().cast::<c_void>(),
                    to_read,
                    &mut bytes_read,
                    ptr::null_mut(),
                )
            };
            if ok != 0 {
                return Ok(bytes_read as usize);
            }
            // SAFETY: 读取当前线程上一次 Win32 错误码。
            let err = unsafe { GetLastError() };
            if matches!(
                err,
                ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED
            ) {
                return Ok(0);
            }
            Err(io::Error::from_raw_os_error(err as i32))
        }
    }

    impl Write for OwnedPipeHandle {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let to_write = buf.len().min(u32::MAX as usize) as u32;
            let mut bytes_written = 0u32;
            // SAFETY: 缓冲区指针与长度在调用期间有效，句柄为独占同步管道句柄。
            let ok = unsafe {
                WriteFile(
                    self.raw,
                    buf.as_ptr().cast::<c_void>(),
                    to_write,
                    &mut bytes_written,
                    ptr::null_mut(),
                )
            };
            if ok != 0 {
                Ok(bytes_written as usize)
            } else {
                Err(io::Error::last_os_error())
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            // SAFETY: 同步刷新当前独占管道句柄缓冲区。
            let ok = unsafe { FlushFileBuffers(self.raw) };
            if ok != 0 {
                Ok(())
            } else {
                // SAFETY: 读取当前线程上一次 Win32 错误码。
                let err = unsafe { GetLastError() };
                if matches!(
                    err,
                    ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED
                ) {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(err as i32))
                }
            }
        }
    }

    fn create_pipe_instance(
        wide_name: &[u16],
        first_instance: bool,
    ) -> io::Result<OwnedPipeHandle> {
        let open_mode = if first_instance {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        let pipe_mode =
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;

        // 构造受保护且仅允许当前所有者访问的 DACL；转换失败时 fail-closed 返回错误，绝不回退 NULL。
        let sddl = encode_wide("D:P(A;;GA;;;OW)");
        let mut sd: *mut c_void = ptr::null_mut();
        // SAFETY: 传入以 NUL 结尾的 UTF-16 SDDL 字符串与有效输出指针。
        let sd_ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            )
        };
        if sd_ok == 0 || sd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut sa = SecurityAttributes {
            n_length: core::mem::size_of::<SecurityAttributes>() as u32,
            lp_security_descriptor: sd,
            b_inherit_handle: 0,
        };

        // SAFETY: wide_name 与 sa 均在调用期间有效。
        let handle = unsafe {
            CreateNamedPipeW(
                wide_name.as_ptr(),
                open_mode,
                pipe_mode,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_SIZE,
                PIPE_BUFFER_SIZE,
                DEFAULT_PIPE_TIMEOUT_MS,
                ptr::from_mut(&mut sa),
            )
        };
        let last_err = if handle == INVALID_HANDLE_VALUE {
            Some(io::Error::last_os_error())
        } else {
            None
        };
        // SAFETY: sd 由 ConvertStringSecurityDescriptorToSecurityDescriptorW 分配，须由 LocalFree 释放。
        unsafe {
            let _ = LocalFree(sd);
        }

        if let Some(err) = last_err {
            return Err(err);
        }
        Ok(OwnedPipeHandle {
            raw: handle,
            is_server: true,
        })
    }

    pub(super) struct StreamInner {
        handle: OwnedPipeHandle,
    }

    impl StreamInner {
        pub(super) fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for StreamInner {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.handle.read(buf)
        }
    }

    impl Write for StreamInner {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.handle.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.handle.flush()
        }
    }

    pub(super) struct ListenerInner {
        endpoint: String,
        wide_name: Vec<u16>,
        pending: Mutex<Option<OwnedPipeHandle>>,
    }

    impl ListenerInner {
        pub(super) fn bind(endpoint: &str) -> io::Result<Self> {
            let wide_name = encode_wide(endpoint);
            let initial = create_pipe_instance(&wide_name, true)?;
            Ok(Self {
                endpoint: endpoint.to_owned(),
                wide_name,
                pending: Mutex::new(Some(initial)),
            })
        }

        pub(super) fn endpoint(&self) -> &str {
            &self.endpoint
        }

        pub(super) fn accept(&self, shutdown: &AtomicBool) -> io::Result<Option<StreamInner>> {
            loop {
                if shutdown.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let handle = {
                    let mut guard = self
                        .pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.take()
                };
                let handle = match handle {
                    Some(h) => h,
                    None => create_pipe_instance(&self.wide_name, false)?,
                };

                // SAFETY: handle 为刚创建的有效服务端命名管道实例，采用同步阻塞等待连接。
                let ok = unsafe { ConnectNamedPipe(handle.raw, ptr::null_mut()) };
                if ok == 0 {
                    // SAFETY: 读取当前线程上一次 Win32 错误码。
                    let err = unsafe { GetLastError() };
                    if matches!(
                        err,
                        ERROR_NO_DATA | ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED
                    ) {
                        // 客户端在握手完成前已断开，丢弃当前实例并继续等待下一实例。
                        drop(handle);
                        continue;
                    }
                    if err != ERROR_PIPE_CONNECTED {
                        return Err(io::Error::from_raw_os_error(err as i32));
                    }
                }
                if shutdown.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                // 在移交已连接句柄前预先创建下一监听实例，保证内核中该命名管道实例数永不归零。
                if let Ok(next_handle) = create_pipe_instance(&self.wide_name, false) {
                    let mut guard = self
                        .pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *guard = Some(next_handle);
                }
                return Ok(Some(StreamInner { handle }));
            }
        }

        pub(super) fn wake_for_shutdown(&self) {
            // SAFETY: 仅在 shutdown 置为 true 后连接一次自身管道以唤醒阻塞中的 ConnectNamedPipe。
            unsafe {
                let handle = CreateFileW(
                    self.wide_name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                );
                if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }

    pub(super) fn build_ipc_endpoint(_runtime_dir: &Path, app_name: &str, pid: u32) -> String {
        let stem = sanitize_app_name(app_name);
        format!(r"\\.\pipe\unbound-ui-{stem}-{pid}")
    }

    pub(super) fn connect_ipc(endpoint: &str, timeout: Duration) -> io::Result<StreamInner> {
        let wide_name = encode_wide(endpoint);
        let deadline = Instant::now() + timeout;
        loop {
            // SAFETY: wide_name 以 NUL 结尾且在调用期间有效。
            let handle = unsafe {
                CreateFileW(
                    wide_name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                return Ok(StreamInner {
                    handle: OwnedPipeHandle {
                        raw: handle,
                        is_server: false,
                    },
                });
            }
            // SAFETY: 读取当前线程上一次 Win32 错误码。
            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_BUSY {
                let now = Instant::now();
                if now >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("timed out waiting for named pipe {endpoint}"),
                    ));
                }
                let wait_ms = deadline
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(1, 200) as u32;
                // SAFETY: 等待命名管道实例就绪。
                let _ = unsafe { WaitNamedPipeW(wide_name.as_ptr(), wait_ms) };
                continue;
            }
            return Err(io::Error::from_raw_os_error(err as i32));
        }
    }

    pub(super) fn is_ipc_endpoint_reachable(endpoint: &str) -> bool {
        if endpoint.trim().is_empty() {
            return false;
        }
        let wide_name = encode_wide(endpoint);
        // SAFETY: wide_name 以 NUL 结尾，仅作 50ms 轻量可用性探测。
        let ok = unsafe { WaitNamedPipeW(wide_name.as_ptr(), 50) };
        if ok != 0 {
            return true;
        }
        // SAFETY: 读取当前线程上一次 Win32 错误码。
        let err = unsafe { GetLastError() };
        err == ERROR_PIPE_BUSY || err == ERROR_SEM_TIMEOUT
    }

    pub(super) fn cleanup_stale_ipc_endpoint(_endpoint: &str) {}
}

/// 跨平台本地无端口 IPC 字节流。
pub struct IpcStream {
    inner: imp::StreamInner,
}

impl IpcStream {
    /// 设置流读取超时时间（Windows 同步命名管道为无操作）。
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(timeout)
    }
}

impl Read for IpcStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for IpcStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// 跨平台本地无端口 IPC 监听器。
pub struct IpcListener {
    inner: imp::ListenerInner,
}

impl IpcListener {
    /// 绑定并创建本地 IPC 监听端点。
    pub fn bind(endpoint: &str) -> io::Result<Self> {
        Ok(Self {
            inner: imp::ListenerInner::bind(endpoint)?,
        })
    }

    /// 返回当前绑定的 IPC 端点字符串。
    #[must_use]
    pub fn endpoint(&self) -> &str {
        self.inner.endpoint()
    }

    /// 等待下一条客户端连接；当 `shutdown` 置为 `true` 时返回 `Ok(None)`。
    pub fn accept(&self, shutdown: &AtomicBool) -> io::Result<Option<IpcStream>> {
        self.inner
            .accept(shutdown)
            .map(|opt| opt.map(|inner| IpcStream { inner }))
    }

    /// 在 `shutdown` 置为 `true` 后唤醒阻塞中的 `accept` 循环。
    pub fn wake_for_shutdown(&self) {
        self.inner.wake_for_shutdown();
    }
}

/// 构造当前平台对应的本地无端口 IPC 端点名称/路径。
#[must_use]
pub fn build_ipc_endpoint(runtime_dir: &Path, app_name: &str, pid: u32) -> String {
    imp::build_ipc_endpoint(runtime_dir, app_name, pid)
}

/// 连接到指定的本地无端口 IPC 端点。
pub fn connect_ipc(endpoint: &str, timeout: Duration) -> io::Result<IpcStream> {
    imp::connect_ipc(endpoint, timeout).map(|inner| IpcStream { inner })
}

/// 轻量探测本地 IPC 端点是否仍然可达。
#[must_use]
pub fn is_ipc_endpoint_reachable(endpoint: &str) -> bool {
    imp::is_ipc_endpoint_reachable(endpoint)
}

/// 清理已失效进程的陈旧本地 IPC 端点（Unix 下删除遗留 `.sock` 文件，Windows 下为空操作）。
pub fn cleanup_stale_ipc_endpoint(endpoint: &str) {
    imp::cleanup_stale_ipc_endpoint(endpoint);
}

#[cfg(all(test, windows))]
mod windows_tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{IpcListener, connect_ipc};

    static TEST_PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

    fn unique_test_pipe(label: &str) -> String {
        let seq = TEST_PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        format!(r"\\.\pipe\unbound-ui-ipc-test-{label}-{pid}-{seq}")
    }

    fn spawn_echo_server(
        listener: Arc<IpcListener>,
        shutdown: Arc<AtomicBool>,
        large_payload: Arc<Vec<u8>>,
    ) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            while !shutdown.load(Ordering::Relaxed) {
                let Ok(Some(mut stream)) = listener.accept(&shutdown) else {
                    break;
                };
                let mut req_line = String::new();
                {
                    let mut reader = BufReader::new(&mut stream);
                    if reader.read_line(&mut req_line).is_err() {
                        continue;
                    }
                }
                let req = req_line.trim();
                let response: &[u8] = if req == "large" {
                    large_payload.as_slice()
                } else {
                    req.as_bytes()
                };
                if stream.write_all(response).is_ok() {
                    let _ = stream.flush();
                }
                // 服务端写完立即 drop，验证不会触发客户端 ERROR_PIPE_NOT_CONNECTED (233)。
                drop(stream);
            }
        })
    }

    #[test]
    fn named_pipe_roundtrip_small_large_and_sequential_eof() {
        let endpoint = unique_test_pipe("roundtrip");
        let listener = Arc::new(IpcListener::bind(&endpoint).expect("bind named pipe"));
        let shutdown = Arc::new(AtomicBool::new(false));
        // 构造大于 64 KiB 管道缓冲区的大包载荷（192 KiB）。
        let large_payload: Arc<Vec<u8>> =
            Arc::new((0..(192 * 1024)).map(|idx| (idx % 251) as u8).collect());

        let server = spawn_echo_server(
            Arc::clone(&listener),
            Arc::clone(&shutdown),
            Arc::clone(&large_payload),
        );

        // 1. 小包往返 + read_to_end 验证标准 EOF。
        {
            let mut client = connect_ipc(&endpoint, Duration::from_secs(5)).expect("connect small");
            client.write_all(b"hello-small\n").expect("write small");
            client.flush().expect("flush small");
            let mut resp = Vec::new();
            client.read_to_end(&mut resp).expect("read_to_end small");
            assert_eq!(resp, b"hello-small");
        }

        // 2. 大于 64 KiB 管道缓冲区的大包往返 + read_to_end 验证无截断与无 os error 233。
        {
            let mut client = connect_ipc(&endpoint, Duration::from_secs(5)).expect("connect large");
            client.write_all(b"large\n").expect("write large");
            client.flush().expect("flush large");
            let mut resp = Vec::new();
            client.read_to_end(&mut resp).expect("read_to_end large");
            assert_eq!(resp.len(), large_payload.len());
            assert_eq!(resp, *large_payload);
        }

        // 3. 连续多次 connect_ipc -> read_to_end 回归验证（交替小包与大包）。
        for round in 0..8 {
            let mut client =
                connect_ipc(&endpoint, Duration::from_secs(5)).expect("connect sequential");
            if round % 2 == 0 {
                let token = format!("seq-round-{round}");
                client
                    .write_all(format!("{token}\n").as_bytes())
                    .expect("write sequential small");
                client.flush().expect("flush sequential small");
                let mut resp = Vec::new();
                client
                    .read_to_end(&mut resp)
                    .expect("read_to_end sequential small");
                assert_eq!(resp, token.as_bytes());
            } else {
                client
                    .write_all(b"large\n")
                    .expect("write sequential large");
                client.flush().expect("flush sequential large");
                let mut resp = Vec::new();
                client
                    .read_to_end(&mut resp)
                    .expect("read_to_end sequential large");
                assert_eq!(resp, *large_payload);
            }
        }

        shutdown.store(true, Ordering::Relaxed);
        listener.wake_for_shutdown();
        server.join().expect("join server thread");
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_and_bind_refuse_non_socket_files_and_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!("unbound-ipc-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let regular = dir.join("regular.txt");
        std::fs::write(&regular, b"preserve").expect("write regular");
        let link = dir.join("link.sock");
        symlink(&regular, &link).expect("create symlink");

        let reg_str = regular.to_string_lossy().to_string();
        let link_str = link.to_string_lossy().to_string();
        cleanup_stale_ipc_endpoint(&reg_str);
        cleanup_stale_ipc_endpoint(&link_str);
        assert!(regular.exists());
        assert!(std::fs::symlink_metadata(&link).is_ok());

        assert!(IpcListener::bind(&reg_str).is_err());
        assert!(IpcListener::bind(&link_str).is_err());
        assert_eq!(
            std::fs::read(&regular).expect("regular intact"),
            b"preserve"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
