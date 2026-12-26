use std::any::Any;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

pub const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC000_0005;
pub const EXCEPTION_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
pub const EXCEPTION_INT_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
pub const EXCEPTION_STACK_OVERFLOW: u32 = 0xC000_00FD;
pub const EXCEPTION_HEAP_CORRUPTION: u32 = 0xC000_0374;
pub const STATUS_STACK_BUFFER_OVERRUN: u32 = 0xC000_0409;

pub const DEFAULT_THREAD_STACK_GUARANTEE_BYTES: u32 = 65_536;

pub const DEFAULT_DUMP_THREAD_STACK_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatalExceptionKind {
    StackOverflow,
    AccessViolation,
    IllegalInstruction,
    IntegerDivideByZero,
    HeapCorruption,
}

#[must_use]
pub const fn classify_fatal_exception(code: u32) -> Option<FatalExceptionKind> {
    match code {
        EXCEPTION_STACK_OVERFLOW => Some(FatalExceptionKind::StackOverflow),
        EXCEPTION_ACCESS_VIOLATION => Some(FatalExceptionKind::AccessViolation),
        EXCEPTION_ILLEGAL_INSTRUCTION => Some(FatalExceptionKind::IllegalInstruction),
        EXCEPTION_INT_DIVIDE_BY_ZERO => Some(FatalExceptionKind::IntegerDivideByZero),
        EXCEPTION_HEAP_CORRUPTION => Some(FatalExceptionKind::HeapCorruption),
        _ => None,
    }
}

#[must_use]
pub const fn is_fatal_hardware_exception(code: u32) -> bool {
    classify_fatal_exception(code).is_some()
}

#[must_use]
pub const fn exception_code_name(code: u32) -> &'static str {
    match code {
        EXCEPTION_STACK_OVERFLOW => "EXCEPTION_STACK_OVERFLOW",
        EXCEPTION_ACCESS_VIOLATION => "EXCEPTION_ACCESS_VIOLATION",
        EXCEPTION_ILLEGAL_INSTRUCTION => "EXCEPTION_ILLEGAL_INSTRUCTION",
        EXCEPTION_INT_DIVIDE_BY_ZERO => "EXCEPTION_INT_DIVIDE_BY_ZERO",
        EXCEPTION_HEAP_CORRUPTION => "STATUS_HEAP_CORRUPTION",
        STATUS_STACK_BUFFER_OVERRUN => "STATUS_STACK_BUFFER_OVERRUN",
        _ => "UNKNOWN_EXCEPTION",
    }
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashSignalSource {
    Veh = 1,
    CrtAbort = 2,
    CrtInvalidParameter = 3,
    CrtPureCall = 4,
    PosixSignal = 5,
}

impl CrashSignalSource {
    #[must_use]
    pub const fn from_u32(raw: u32) -> Option<Self> {
        match raw {
            1 => Some(Self::Veh),
            2 => Some(Self::CrtAbort),
            3 => Some(Self::CrtInvalidParameter),
            4 => Some(Self::CrtPureCall),
            5 => Some(Self::PosixSignal),
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashContextSnapshot {
    pub exception_code: u32,
    pub faulting_thread_id: u32,
    pub exception_address: usize,
    pub source: CrashSignalSource,
}

pub type CrashNotifyFn = fn(&CrashContextSnapshot);

pub type CrashDiagnosticSummaryFn = fn(&mut [u8]) -> usize;

static CRASH_DIAGNOSTIC_WRITER: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

pub fn set_crash_diagnostic_writer(writer: Option<CrashDiagnosticSummaryFn>) {
    let addr = writer.map_or(0, |f| f as usize);
    CRASH_DIAGNOSTIC_WRITER.store(addr, Ordering::Release);
}

#[cfg(any(target_os = "linux", test))]
fn invoke_crash_diagnostic_writer(buf: &mut [u8]) -> usize {
    let addr = CRASH_DIAGNOSTIC_WRITER.load(Ordering::Acquire);
    if addr == 0 || buf.is_empty() {
        return 0;
    }
    // SAFETY: `addr` 仅由 `set_crash_diagnostic_writer` 从有效 `CrashDiagnosticSummaryFn` 函数指针写入。
    let writer: CrashDiagnosticSummaryFn = unsafe { core::mem::transmute(addr) };
    writer(buf).min(buf.len())
}

#[must_use]
pub const fn posix_signal_name(sig: i32) -> &'static str {
    match sig {
        4 => "SIGILL",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        11 => "SIGSEGV",
        31 => "SIGSYS",
        _ => "SIGUNKNOWN",
    }
}

fn push_ascii_bytes(out: &mut [u8], pos: &mut usize, bytes: &[u8]) -> bool {
    let Some(end) = pos.checked_add(bytes.len()) else {
        return false;
    };
    if end > out.len() {
        return false;
    }
    out[*pos..end].copy_from_slice(bytes);
    *pos = end;
    true
}

fn push_u32_dec_ascii(out: &mut [u8], pos: &mut usize, mut value: u32) -> bool {
    let mut digits = [0u8; 10];
    let mut len = 0usize;
    if value == 0 {
        digits[0] = b'0';
        len = 1;
    } else {
        while value > 0 {
            digits[len] = b'0' + (value % 10) as u8;
            value /= 10;
            len += 1;
        }
        digits[..len].reverse();
    }
    push_ascii_bytes(out, pos, &digits[..len])
}

fn push_i32_dec_ascii(out: &mut [u8], pos: &mut usize, value: i32) -> bool {
    if value < 0 {
        if !push_ascii_bytes(out, pos, b"-") {
            return false;
        }
        let abs = value.unsigned_abs();
        push_u32_dec_ascii(out, pos, abs)
    } else {
        push_u32_dec_ascii(out, pos, value as u32)
    }
}

fn push_usize_hex_ascii(out: &mut [u8], pos: &mut usize, value: usize) -> bool {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hex_digits = core::mem::size_of::<usize>() * 2;
    if !push_ascii_bytes(out, pos, b"0x") {
        return false;
    }
    let mut buf = [0u8; 16];
    for (i, slot) in buf[..hex_digits].iter_mut().enumerate() {
        let shift = (hex_digits - 1 - i) * 4;
        *slot = HEX[(value >> shift) & 0xF];
    }
    push_ascii_bytes(out, pos, &buf[..hex_digits])
}

#[must_use]
pub fn format_linux_crash_filename_utf8(
    dir: &[u8],
    prefix: &[u8],
    pid: u32,
    sig: i32,
    out: &mut [u8],
) -> Option<usize> {
    if dir.is_empty() || prefix.is_empty() || out.is_empty() {
        return None;
    }
    let mut dir_len = dir.len();
    while dir_len > 1 && dir[dir_len - 1] == b'/' {
        dir_len -= 1;
    }
    let mut pos = 0usize;
    if !push_ascii_bytes(out, &mut pos, &dir[..dir_len]) {
        return None;
    }
    if dir[dir_len - 1] != b'/' && !push_ascii_bytes(out, &mut pos, b"/") {
        return None;
    }
    if !push_ascii_bytes(out, &mut pos, prefix)
        || !push_ascii_bytes(out, &mut pos, b"-")
        || !push_u32_dec_ascii(out, &mut pos, pid)
        || !push_ascii_bytes(out, &mut pos, b"-")
        || !push_ascii_bytes(out, &mut pos, posix_signal_name(sig).as_bytes())
        || !push_ascii_bytes(out, &mut pos, b".crash.txt")
    {
        return None;
    }
    if pos >= out.len() {
        return None;
    }
    out[pos] = 0;
    Some(pos)
}

#[must_use]
pub fn format_linux_crash_report_utf8(
    pid: u32,
    sig: i32,
    si_code: i32,
    snapshot: &CrashContextSnapshot,
    diag_summary: &[u8],
    out: &mut [u8],
) -> usize {
    let mut pos = 0usize;
    let _ = push_ascii_bytes(
        out,
        &mut pos,
        b"unbound-platform linux fatal signal report\n",
    );
    let _ = push_ascii_bytes(out, &mut pos, b"signal: ");
    let _ = push_ascii_bytes(out, &mut pos, posix_signal_name(sig).as_bytes());
    let _ = push_ascii_bytes(out, &mut pos, b" (");
    let _ = push_i32_dec_ascii(out, &mut pos, sig);
    let _ = push_ascii_bytes(out, &mut pos, b")\n");

    let _ = push_ascii_bytes(out, &mut pos, b"si_code: ");
    let _ = push_i32_dec_ascii(out, &mut pos, si_code);
    let _ = push_ascii_bytes(out, &mut pos, b"\n");

    let _ = push_ascii_bytes(out, &mut pos, b"pid: ");
    let _ = push_u32_dec_ascii(out, &mut pos, pid);
    let _ = push_ascii_bytes(out, &mut pos, b"\n");

    let _ = push_ascii_bytes(out, &mut pos, b"faulting_tid: ");
    let _ = push_u32_dec_ascii(out, &mut pos, snapshot.faulting_thread_id);
    let _ = push_ascii_bytes(out, &mut pos, b"\n");

    let _ = push_ascii_bytes(out, &mut pos, b"fault_address: ");
    let _ = push_usize_hex_ascii(out, &mut pos, snapshot.exception_address);
    let _ = push_ascii_bytes(out, &mut pos, b"\n");

    if !diag_summary.is_empty() {
        let _ = push_ascii_bytes(out, &mut pos, b"\n[flight_recorder]\n");
        let remaining = out.len().saturating_sub(pos);
        let copy_len = diag_summary.len().min(remaining);
        if copy_len > 0 {
            out[pos..pos + copy_len].copy_from_slice(&diag_summary[..copy_len]);
            pos += copy_len;
        }
        if pos < out.len() && out[pos.saturating_sub(1)] != b'\n' {
            let _ = push_ascii_bytes(out, &mut pos, b"\n");
        }
    }

    pos
}

#[derive(Debug)]
pub struct CrashReentrancyGate {
    entered: AtomicBool,
}

impl CrashReentrancyGate {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entered: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn try_enter(&self) -> bool {
        self.entered
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    #[must_use]
    pub fn is_entered(&self) -> bool {
        self.entered.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn reset_for_test(&self) {
        self.entered.store(false, Ordering::Release);
    }
}

impl Default for CrashReentrancyGate {
    fn default() -> Self {
        Self::new()
    }
}

#[must_use]
pub fn format_dump_filename_utf16(
    dir_utf16: &[u16],
    prefix_utf16: &[u16],
    pid: u32,
    exception_code: u32,
    out: &mut [u16],
) -> Option<usize> {
    if dir_utf16.is_empty() || prefix_utf16.is_empty() {
        return None;
    }

    let mut pos = 0usize;
    let push_slice = |dst: &mut [u16], cursor: &mut usize, src: &[u16]| -> Option<()> {
        let end = cursor.checked_add(src.len())?;
        if end > dst.len() {
            return None;
        }
        dst[*cursor..end].copy_from_slice(src);
        *cursor = end;
        Some(())
    };
    let push_u16 = |dst: &mut [u16], cursor: &mut usize, ch: u16| -> Option<()> {
        if *cursor >= dst.len() {
            return None;
        }
        dst[*cursor] = ch;
        *cursor += 1;
        Some(())
    };
    let push_ascii = |dst: &mut [u16], cursor: &mut usize, bytes: &[u8]| -> Option<()> {
        for &b in bytes {
            push_u16(dst, cursor, u16::from(b))?;
        }
        Some(())
    };

    let mut dir_len = dir_utf16.len();
    while dir_len > 0
        && (dir_utf16[dir_len - 1] == u16::from(b'\\') || dir_utf16[dir_len - 1] == u16::from(b'/'))
    {
        dir_len -= 1;
    }
    if dir_len == 0 {
        return None;
    }

    push_slice(out, &mut pos, &dir_utf16[..dir_len])?;
    push_u16(out, &mut pos, u16::from(b'\\'))?;
    push_slice(out, &mut pos, prefix_utf16)?;
    push_u16(out, &mut pos, u16::from(b'-'))?;

    let mut dec_buf = [0u8; 10];
    let mut dec_len = 0usize;
    let mut n = pid;
    if n == 0 {
        dec_buf[0] = b'0';
        dec_len = 1;
    } else {
        while n > 0 {
            dec_buf[dec_len] = b'0' + (n % 10) as u8;
            dec_len += 1;
            n /= 10;
        }
    }
    for i in (0..dec_len).rev() {
        push_u16(out, &mut pos, u16::from(dec_buf[i]))?;
    }

    push_ascii(out, &mut pos, b"-0x")?;

    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for shift in (0..8).rev() {
        let nibble = ((exception_code >> (shift * 4)) & 0xF) as usize;
        push_u16(out, &mut pos, u16::from(HEX[nibble]))?;
    }

    push_ascii(out, &mut pos, b".dmp")?;
    let written = pos;
    push_u16(out, &mut pos, 0)?;
    Some(written)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiPanicReport {
    pub callback_name: &'static str,
    pub context: String,
    pub message: String,
}

pub struct PendingFfiPanic {
    pub report: FfiPanicReport,
    pub payload: Box<dyn Any + Send + 'static>,
}

pub type FfiPanicObserver = Arc<dyn Fn(&FfiPanicReport) + Send + Sync>;

static FFI_PANIC_COUNT: AtomicU64 = AtomicU64::new(0);
static FFI_PANIC_OBSERVER: OnceLock<RwLock<Option<FfiPanicObserver>>> = OnceLock::new();

std::thread_local! {
    static PENDING_FFI_PANIC: RefCell<Option<PendingFfiPanic>> = const { RefCell::new(None) };
}

fn observer_lock() -> &'static RwLock<Option<FfiPanicObserver>> {
    FFI_PANIC_OBSERVER.get_or_init(|| RwLock::new(None))
}

#[must_use]
pub fn extract_panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

pub fn set_ffi_panic_observer(observer: Option<FfiPanicObserver>) {
    if let Ok(mut slot) = observer_lock().write() {
        *slot = observer;
    }
}

#[must_use]
pub fn ffi_panic_count() -> u64 {
    FFI_PANIC_COUNT.load(Ordering::Acquire)
}

#[must_use]
pub fn has_pending_ffi_panic() -> bool {
    PENDING_FFI_PANIC.with(|cell| cell.borrow().is_some())
}

#[must_use]
pub fn take_pending_ffi_panic() -> Option<PendingFfiPanic> {
    PENDING_FFI_PANIC.with(|cell| cell.borrow_mut().take())
}

pub fn propagate_pending_ffi_panic() {
    if let Some(pending) = take_pending_ffi_panic() {
        std::panic::resume_unwind(pending.payload);
    }
}

pub fn guard_ffi_callback<R, Ctx, Body, Fallback>(
    callback_name: &'static str,
    context: Ctx,
    body: Body,
    fallback: Fallback,
) -> R
where
    Ctx: FnOnce() -> String,
    Body: FnOnce() -> R,
    Fallback: FnOnce() -> R,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(payload) => {
            let message = extract_panic_message(&*payload);
            let ctx = context();
            FFI_PANIC_COUNT.fetch_add(1, Ordering::AcqRel);
            tracing::error!(
                callback = callback_name,
                context = %ctx,
                panic_message = %message,
                "captured Rust panic at Win32 FFI callback boundary"
            );
            let report = FfiPanicReport {
                callback_name,
                context: ctx,
                message,
            };
            if let Ok(guard) = observer_lock().read() {
                if let Some(observer) = guard.as_ref() {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        observer(&report);
                    }));
                }
            }
            PENDING_FFI_PANIC.with(|cell| {
                let mut slot = cell.borrow_mut();
                if slot.is_none() {
                    *slot = Some(PendingFfiPanic { report, payload });
                }
            });
            fallback()
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrashGuardConfig {
    pub dump_dir: Option<PathBuf>,
    pub file_prefix: String,
    pub install_veh: bool,
    pub install_crt_hooks: bool,
    pub spawn_dump_thread: bool,
    pub dump_thread_stack_bytes: usize,
    pub thread_stack_guarantee_bytes: u32,
    pub include_full_memory: bool,
    pub on_fatal_crash: Option<CrashNotifyFn>,
}

impl Default for CrashGuardConfig {
    fn default() -> Self {
        Self {
            dump_dir: None,
            file_prefix: "unbound-crash".to_owned(),
            install_veh: true,
            install_crt_hooks: true,
            spawn_dump_thread: true,
            dump_thread_stack_bytes: DEFAULT_DUMP_THREAD_STACK_BYTES,
            thread_stack_guarantee_bytes: DEFAULT_THREAD_STACK_GUARANTEE_BYTES,
            include_full_memory: false,
            on_fatal_crash: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrashGuardStatus {
    pub veh_installed: bool,
    pub crt_hooks_installed: bool,
    pub dump_thread_ready: bool,
    pub stack_guarantee_applied: bool,
    pub dbghelp_loaded: bool,
    pub signal_handlers_installed: bool,
    pub alt_stack_installed: bool,
}

impl CrashGuardStatus {
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.veh_installed || self.crt_hooks_installed || self.signal_handlers_installed
    }
}

#[must_use]
pub fn ensure_thread_stack_guarantee(min_bytes: u32) -> bool {
    #[cfg(windows)]
    {
        win32_impl::ensure_thread_stack_guarantee(min_bytes)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::ensure_thread_stack_guarantee(min_bytes)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = min_bytes;
        true
    }
}

#[must_use]
pub fn ensure_default_thread_stack_guarantee() -> bool {
    ensure_thread_stack_guarantee(DEFAULT_THREAD_STACK_GUARANTEE_BYTES)
}

pub fn install_crash_guard(config: CrashGuardConfig) -> CrashGuardStatus {
    #[cfg(windows)]
    {
        win32_impl::install_crash_guard(config)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::install_crash_guard(config)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = config;
        CrashGuardStatus::default()
    }
}

#[must_use]
pub fn crash_guard_status() -> CrashGuardStatus {
    #[cfg(windows)]
    {
        win32_impl::crash_guard_status()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::crash_guard_status()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        CrashGuardStatus::default()
    }
}

#[must_use]
pub fn last_crash_snapshot() -> Option<CrashContextSnapshot> {
    #[cfg(windows)]
    {
        win32_impl::last_crash_snapshot()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::last_crash_snapshot()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(windows)]
mod win32_impl {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;

    use ::windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use ::windows::Win32::Storage::FileSystem::{
        CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FlushFileBuffers,
    };
    use ::windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use ::windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, INFINITE,
        SetEvent, WaitForSingleObject,
    };
    use ::windows::core::{BOOL, PCSTR, PCWSTR, w};

    use super::{
        CrashContextSnapshot, CrashGuardConfig, CrashGuardStatus, CrashNotifyFn,
        CrashReentrancyGate, CrashSignalSource, classify_fatal_exception,
        format_dump_filename_utf16,
    };

    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    const DUMP_WAIT_TIMEOUT_MS: u32 = 5_000;

    const MINIDUMP_WITH_FULL_MEMORY: u32 = 0x0000_0002;
    const MINIDUMP_WITH_UNLOADED_MODULES: u32 = 0x0000_0020;
    const MINIDUMP_WITH_INDIRECTLY_REFERENCED_MEMORY: u32 = 0x0000_0040;
    const MINIDUMP_WITH_THREAD_INFO: u32 = 0x0000_1000;

    const SYNTHETIC_CRT_ABORT_CODE: u32 = 0xE000_0001;
    const SYNTHETIC_CRT_INVALID_PARAM_CODE: u32 = 0xE000_0002;
    const SYNTHETIC_CRT_PURECALL_CODE: u32 = 0xE000_0003;

    const SIGABRT: i32 = 22;
    #[cfg(target_env = "msvc")]
    const WRITE_ABORT_MSG: u32 = 0x1;
    #[cfg(target_env = "msvc")]
    const CALL_REPORTFAULT: u32 = 0x2;

    const MAX_STATIC_UTF16_LEN: usize = 384;
    const MAX_PREFIX_UTF16_LEN: usize = 64;

    #[repr(C)]
    struct ExceptionRecord {
        exception_code: u32,
        exception_flags: u32,
        exception_record: *mut ExceptionRecord,
        exception_address: *mut c_void,
        number_parameters: u32,
        exception_information: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        exception_record: *mut ExceptionRecord,
        context_record: *mut c_void,
    }

    #[repr(C, packed(4))]
    struct MiniDumpExceptionInformation {
        thread_id: u32,
        exception_pointers: *mut ExceptionPointers,
        client_pointers: i32,
    }

    const _: () = assert!(
        core::mem::size_of::<MiniDumpExceptionInformation>()
            == 4 + core::mem::size_of::<usize>() + 4
    );

    type VectoredHandlerFn = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    type MiniDumpWriteDumpFn = unsafe extern "system" fn(
        h_process: HANDLE,
        process_id: u32,
        h_file: HANDLE,
        dump_type: u32,
        exception_param: *const MiniDumpExceptionInformation,
        user_stream_param: *const c_void,
        callback_param: *const c_void,
    ) -> BOOL;

    type SigHandlerFn = unsafe extern "C" fn(i32);

    #[cfg(target_env = "msvc")]
    type InvalidParameterHandlerFn =
        unsafe extern "C" fn(*const u16, *const u16, *const u16, u32, usize);
    #[cfg(target_env = "msvc")]
    type PurecallHandlerFn = unsafe extern "C" fn();

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(
            first: u32,
            handler: Option<VectoredHandlerFn>,
        ) -> *mut c_void;
        fn SetThreadStackGuarantee(stack_size_in_bytes: *mut u32) -> i32;
    }

    unsafe extern "C" {
        fn signal(sig: i32, func: SigHandlerFn) -> usize;
        #[cfg(target_env = "msvc")]
        fn _set_invalid_parameter_handler(
            handler: Option<InvalidParameterHandlerFn>,
        ) -> Option<InvalidParameterHandlerFn>;
        #[cfg(target_env = "msvc")]
        fn _set_purecall_handler(handler: Option<PurecallHandlerFn>) -> Option<PurecallHandlerFn>;
        #[cfg(target_env = "msvc")]
        fn _set_abort_behavior(flags: u32, mask: u32) -> u32;
    }

    struct PrecomputedDumpConfig {
        dir_utf16: [u16; MAX_STATIC_UTF16_LEN],
        dir_len: usize,
        prefix_utf16: [u16; MAX_PREFIX_UTF16_LEN],
        prefix_len: usize,
        dump_type: u32,
        on_fatal_crash: Option<CrashNotifyFn>,
    }

    static GLOBAL_CRASH_GATE: CrashReentrancyGate = CrashReentrancyGate::new();
    static INSTALLED_STATUS: OnceLock<CrashGuardStatus> = OnceLock::new();
    static PRECOMPUTED_CONFIG: OnceLock<PrecomputedDumpConfig> = OnceLock::new();

    static MINIDUMP_WRITE_DUMP_FN: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
    static CRASH_WAKE_EVENT: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
    static CRASH_DONE_EVENT: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

    static SNAPSHOT_RECORDED: AtomicBool = AtomicBool::new(false);
    static SNAPSHOT_EXCEPTION_CODE: AtomicU32 = AtomicU32::new(0);
    static SNAPSHOT_THREAD_ID: AtomicU32 = AtomicU32::new(0);
    static SNAPSHOT_ADDRESS: AtomicUsize = AtomicUsize::new(0);
    static SNAPSHOT_SOURCE: AtomicU32 = AtomicU32::new(0);
    static ACTIVE_EXCEPTION_POINTERS: AtomicPtr<ExceptionPointers> =
        AtomicPtr::new(core::ptr::null_mut());

    pub(super) fn ensure_thread_stack_guarantee(min_bytes: u32) -> bool {
        let mut bytes = min_bytes;
        // SAFETY: `SetThreadStackGuarantee` 接收指向调用方栈上可变 `u32` 的有效指针。
        unsafe { SetThreadStackGuarantee(&raw mut bytes) != 0 }
    }

    pub(super) fn crash_guard_status() -> CrashGuardStatus {
        INSTALLED_STATUS.get().copied().unwrap_or_default()
    }

    pub(super) fn last_crash_snapshot() -> Option<CrashContextSnapshot> {
        if !SNAPSHOT_RECORDED.load(Ordering::Acquire) {
            return None;
        }
        let source = CrashSignalSource::from_u32(SNAPSHOT_SOURCE.load(Ordering::Acquire))?;
        Some(CrashContextSnapshot {
            exception_code: SNAPSHOT_EXCEPTION_CODE.load(Ordering::Acquire),
            faulting_thread_id: SNAPSHOT_THREAD_ID.load(Ordering::Acquire),
            exception_address: SNAPSHOT_ADDRESS.load(Ordering::Acquire),
            source,
        })
    }

    fn build_precomputed_config(config: &CrashGuardConfig) -> PrecomputedDumpConfig {
        let mut dir_utf16 = [0u16; MAX_STATIC_UTF16_LEN];
        let mut dir_len = 0usize;
        if let Some(dir) = &config.dump_dir {
            for unit in dir.as_os_str().encode_wide() {
                if dir_len >= MAX_STATIC_UTF16_LEN {
                    dir_len = 0;
                    break;
                }
                dir_utf16[dir_len] = unit;
                dir_len += 1;
            }
        }

        let mut prefix_utf16 = [0u16; MAX_PREFIX_UTF16_LEN];
        let mut prefix_len = 0usize;
        let prefix_src = if config.file_prefix.is_empty() {
            "unbound-crash"
        } else {
            config.file_prefix.as_str()
        };
        for unit in prefix_src.encode_utf16() {
            if prefix_len >= MAX_PREFIX_UTF16_LEN {
                break;
            }
            prefix_utf16[prefix_len] = unit;
            prefix_len += 1;
        }

        let dump_type = if config.include_full_memory {
            MINIDUMP_WITH_FULL_MEMORY | MINIDUMP_WITH_THREAD_INFO | MINIDUMP_WITH_UNLOADED_MODULES
        } else {
            MINIDUMP_WITH_THREAD_INFO
                | MINIDUMP_WITH_INDIRECTLY_REFERENCED_MEMORY
                | MINIDUMP_WITH_UNLOADED_MODULES
        };

        PrecomputedDumpConfig {
            dir_utf16,
            dir_len,
            prefix_utf16,
            prefix_len,
            dump_type,
            on_fatal_crash: config.on_fatal_crash,
        }
    }

    fn preload_dbghelp() -> bool {
        if !MINIDUMP_WRITE_DUMP_FN.load(Ordering::Acquire).is_null() {
            return true;
        }
        // SAFETY: 静态宽字符串 `"dbghelp.dll"` 有效；仅在初始化阶段预加载并常驻，崩溃路径绝不调用 `LoadLibraryW`。
        let Ok(module) = (unsafe { LoadLibraryW(w!("dbghelp.dll")) }) else {
            return false;
        };
        // SAFETY: `module` 由 `LoadLibraryW` 成功返回，符号名以 NUL 结尾。
        let proc = unsafe { GetProcAddress(module, PCSTR(c"MiniDumpWriteDump".as_ptr().cast())) };
        let Some(func) = proc else {
            return false;
        };
        MINIDUMP_WRITE_DUMP_FN.store(func as *const () as *mut c_void, Ordering::Release);
        true
    }

    fn spawn_dedicated_dump_thread(stack_bytes: usize) -> bool {
        if !CRASH_WAKE_EVENT.load(Ordering::Acquire).is_null() {
            return true;
        }
        // SAFETY: 创建两个匿名手动重置 Win32 Event，用于崩溃线程与独立栈 Dump 线程零分配握手。
        let Ok(wake_evt) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
            return false;
        };
        let Ok(done_evt) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
            // SAFETY: 创建失败回滚释放前一个事件句柄。
            unsafe {
                let _ = CloseHandle(wake_evt);
            }
            return false;
        };

        CRASH_WAKE_EVENT.store(wake_evt.0, Ordering::Release);
        CRASH_DONE_EVENT.store(done_evt.0, Ordering::Release);

        let stack_size = stack_bytes.max(256 * 1024);
        let spawned = std::thread::Builder::new()
            .name("unbound-crash-dump".to_owned())
            .stack_size(stack_size)
            .spawn(dump_worker_loop);

        if spawned.is_err() {
            CRASH_WAKE_EVENT.store(core::ptr::null_mut(), Ordering::Release);
            CRASH_DONE_EVENT.store(core::ptr::null_mut(), Ordering::Release);
            // SAFETY: 线程启动失败时清理事件句柄。
            unsafe {
                let _ = CloseHandle(wake_evt);
                let _ = CloseHandle(done_evt);
            }
            return false;
        }
        true
    }

    fn dump_worker_loop() {
        let wake_raw = CRASH_WAKE_EVENT.load(Ordering::Acquire);
        if wake_raw.is_null() {
            return;
        }
        let wake_handle = HANDLE(wake_raw);
        // SAFETY: 阻塞等待主/工作线程通过 `SetEvent` 唤醒；未崩溃前零 CPU 占用。
        let _ = unsafe { WaitForSingleObject(wake_handle, INFINITE) };

        write_minidump_from_static_state();

        let done_raw = CRASH_DONE_EVENT.load(Ordering::Acquire);
        if !done_raw.is_null() {
            // SAFETY: 通知崩溃线程转储已完成，可继续系统异常处理与退出流程。
            let _ = unsafe { SetEvent(HANDLE(done_raw)) };
        }
    }

    fn write_minidump_from_static_state() {
        let Some(cfg) = PRECOMPUTED_CONFIG.get() else {
            return;
        };

        let exception_code = SNAPSHOT_EXCEPTION_CODE.load(Ordering::Acquire);
        let faulting_thread_id = SNAPSHOT_THREAD_ID.load(Ordering::Acquire);
        let exception_address = SNAPSHOT_ADDRESS.load(Ordering::Acquire);
        let source = CrashSignalSource::from_u32(SNAPSHOT_SOURCE.load(Ordering::Acquire))
            .unwrap_or(CrashSignalSource::Veh);
        let exception_ptrs = ACTIVE_EXCEPTION_POINTERS.load(Ordering::Acquire);

        let snapshot = CrashContextSnapshot {
            exception_code,
            faulting_thread_id,
            exception_address,
            source,
        };

        let dump_fn_ptr = MINIDUMP_WRITE_DUMP_FN.load(Ordering::Acquire);
        if !dump_fn_ptr.is_null() && cfg.dir_len > 0 && cfg.prefix_len > 0 {
            let mut path_buf = [0u16; MAX_STATIC_UTF16_LEN + MAX_PREFIX_UTF16_LEN + 48];
            // SAFETY: `GetCurrentProcessId` 为无副作用的纯 Win32 查询。
            let pid = unsafe { GetCurrentProcessId() };
            if format_dump_filename_utf16(
                &cfg.dir_utf16[..cfg.dir_len],
                &cfg.prefix_utf16[..cfg.prefix_len],
                pid,
                exception_code,
                &mut path_buf,
            )
            .is_some()
            {
                // SAFETY: `path_buf` 经 `format_dump_filename_utf16` 保证以 NUL 结尾。
                let file_handle = unsafe {
                    CreateFileW(
                        PCWSTR(path_buf.as_ptr()),
                        GENERIC_WRITE.0,
                        FILE_SHARE_READ,
                        None,
                        CREATE_ALWAYS,
                        FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                };
                if let Ok(file) = file_handle {
                    if file != INVALID_HANDLE_VALUE {
                        let exc_info = MiniDumpExceptionInformation {
                            thread_id: faulting_thread_id,
                            exception_pointers: exception_ptrs,
                            client_pointers: 0,
                        };
                        let exc_param = if exception_ptrs.is_null() {
                            core::ptr::null()
                        } else {
                            &raw const exc_info
                        };
                        // SAFETY: `dump_fn_ptr` 在 `preload_dbghelp` 中由 `GetProcAddress("MiniDumpWriteDump")` 验证取得。
                        let mini_dump_write_dump: MiniDumpWriteDumpFn =
                            unsafe { core::mem::transmute(dump_fn_ptr) };
                        // SAFETY: 当前位于独立健康线程栈，句柄与参数均有效且进程尚未退出。
                        let _ = unsafe {
                            mini_dump_write_dump(
                                GetCurrentProcess(),
                                pid,
                                file,
                                cfg.dump_type,
                                exc_param,
                                core::ptr::null(),
                                core::ptr::null(),
                            )
                        };
                        // SAFETY: 刷盘并关闭文件句柄，确保 `.dmp` 在进程终止前完整落盘。
                        unsafe {
                            let _ = FlushFileBuffers(file);
                            let _ = CloseHandle(file);
                        }
                    }
                }
            }
        }

        if let Some(cb) = cfg.on_fatal_crash {
            cb(&snapshot);
        }
    }

    fn trigger_crash_dump_zero_alloc(
        exception_code: u32,
        exception_address: usize,
        source: CrashSignalSource,
        exception_ptrs: *mut ExceptionPointers,
    ) {
        if !GLOBAL_CRASH_GATE.try_enter() {
            return;
        }

        // SAFETY: `GetCurrentThreadId` 无锁无分配，可在任意异常上下文调用。
        let tid = unsafe { GetCurrentThreadId() };
        SNAPSHOT_EXCEPTION_CODE.store(exception_code, Ordering::Release);
        SNAPSHOT_THREAD_ID.store(tid, Ordering::Release);
        SNAPSHOT_ADDRESS.store(exception_address, Ordering::Release);
        SNAPSHOT_SOURCE.store(source as u32, Ordering::Release);
        ACTIVE_EXCEPTION_POINTERS.store(exception_ptrs, Ordering::Release);
        SNAPSHOT_RECORDED.store(true, Ordering::Release);

        let wake_raw = CRASH_WAKE_EVENT.load(Ordering::Acquire);
        let done_raw = CRASH_DONE_EVENT.load(Ordering::Acquire);
        if !wake_raw.is_null() {
            // SAFETY: 仅发信号唤醒预创建的独立栈 Dump 线程，避免在已溢出/损坏线程栈上调用 `MiniDumpWriteDump`。
            unsafe {
                let _ = SetEvent(HANDLE(wake_raw));
                if !done_raw.is_null() {
                    let _ = WaitForSingleObject(HANDLE(done_raw), DUMP_WAIT_TIMEOUT_MS);
                }
            }
        } else if let Some(cfg) = PRECOMPUTED_CONFIG.get() {
            if let Some(cb) = cfg.on_fatal_crash {
                let snapshot = CrashContextSnapshot {
                    exception_code,
                    faulting_thread_id: tid,
                    exception_address,
                    source,
                };
                cb(&snapshot);
            }
        }
    }

    unsafe extern "system" fn first_chance_veh_handler(
        exception_info: *mut ExceptionPointers,
    ) -> i32 {
        if exception_info.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: 系统保证非空 `EXCEPTION_POINTERS` 的 `ExceptionRecord` 在回调期间可读。
        let record_ptr = unsafe { (*exception_info).exception_record };
        if record_ptr.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: `record_ptr` 已判空且由内核异常分发器提供。
        let (code, addr) = unsafe {
            (
                (*record_ptr).exception_code,
                (*record_ptr).exception_address as usize,
            )
        };
        if classify_fatal_exception(code).is_none() {
            return EXCEPTION_CONTINUE_SEARCH;
        }

        trigger_crash_dump_zero_alloc(code, addr, CrashSignalSource::Veh, exception_info);
        EXCEPTION_CONTINUE_SEARCH
    }

    unsafe extern "C" fn crt_sigabrt_handler(_sig: i32) {
        trigger_crash_dump_zero_alloc(
            SYNTHETIC_CRT_ABORT_CODE,
            0,
            CrashSignalSource::CrtAbort,
            core::ptr::null_mut(),
        );
    }

    #[cfg(target_env = "msvc")]
    unsafe extern "C" fn crt_invalid_parameter_handler(
        _expression: *const u16,
        _function: *const u16,
        _file: *const u16,
        _line: u32,
        _reserved: usize,
    ) {
        trigger_crash_dump_zero_alloc(
            SYNTHETIC_CRT_INVALID_PARAM_CODE,
            0,
            CrashSignalSource::CrtInvalidParameter,
            core::ptr::null_mut(),
        );
    }

    #[cfg(target_env = "msvc")]
    unsafe extern "C" fn crt_purecall_handler() {
        trigger_crash_dump_zero_alloc(
            SYNTHETIC_CRT_PURECALL_CODE,
            0,
            CrashSignalSource::CrtPureCall,
            core::ptr::null_mut(),
        );
    }

    fn install_crt_hooks() -> bool {
        // SAFETY: 注册静态 `extern "C"` 处理器，无解引用或堆分配。
        unsafe {
            let _ = signal(SIGABRT, crt_sigabrt_handler);
            #[cfg(target_env = "msvc")]
            {
                let _ = _set_invalid_parameter_handler(Some(crt_invalid_parameter_handler));
                let _ = _set_purecall_handler(Some(crt_purecall_handler));
                let _ = _set_abort_behavior(0, WRITE_ABORT_MSG | CALL_REPORTFAULT);
            }
        }
        true
    }

    pub(super) fn install_crash_guard(config: CrashGuardConfig) -> CrashGuardStatus {
        *INSTALLED_STATUS.get_or_init(|| {
            let stack_guarantee_applied = if config.thread_stack_guarantee_bytes > 0 {
                ensure_thread_stack_guarantee(config.thread_stack_guarantee_bytes)
            } else {
                false
            };

            let _ = PRECOMPUTED_CONFIG.set(build_precomputed_config(&config));
            let dbghelp_loaded = preload_dbghelp();

            let dump_thread_ready = if config.spawn_dump_thread {
                spawn_dedicated_dump_thread(config.dump_thread_stack_bytes)
            } else {
                false
            };

            let crt_hooks_installed = if config.install_crt_hooks {
                install_crt_hooks()
            } else {
                false
            };

            let veh_installed = if config.install_veh {
                // SAFETY: `first = 1` 将处理器插入 VEH 链首，早于 Rust `std` VEH 与 `KiUserCallbackDispatcher`。
                let handle =
                    unsafe { AddVectoredExceptionHandler(1, Some(first_chance_veh_handler)) };
                !handle.is_null()
            } else {
                false
            };

            CrashGuardStatus {
                veh_installed,
                crt_hooks_installed,
                dump_thread_ready,
                stack_guarantee_applied,
                dbghelp_loaded,
                signal_handlers_installed: false,
                alt_stack_installed: false,
            }
        })
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use core::cell::RefCell;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
    use std::os::unix::ffi::OsStrExt as _;
    use std::sync::OnceLock;

    use super::{
        CrashContextSnapshot, CrashGuardConfig, CrashGuardStatus, CrashNotifyFn,
        CrashReentrancyGate, CrashSignalSource, format_linux_crash_filename_utf8,
        format_linux_crash_report_utf8, invoke_crash_diagnostic_writer,
    };

    const FATAL_SIGNALS: [i32; 6] = [
        libc::SIGSEGV,
        libc::SIGABRT,
        libc::SIGBUS,
        libc::SIGFPE,
        libc::SIGILL,
        libc::SIGSYS,
    ];

    struct PrecomputedLinuxConfig {
        dump_dir_utf8: Vec<u8>,
        prefix_utf8: Vec<u8>,
        on_fatal_crash: Option<CrashNotifyFn>,
    }

    static INSTALLED_STATUS: OnceLock<CrashGuardStatus> = OnceLock::new();
    static PRECOMPUTED_CONFIG: OnceLock<PrecomputedLinuxConfig> = OnceLock::new();
    static REENTRANCY_GATE: CrashReentrancyGate = CrashReentrancyGate::new();

    static SNAPSHOT_RECORDED: AtomicBool = AtomicBool::new(false);
    static SNAPSHOT_CODE: AtomicU32 = AtomicU32::new(0);
    static SNAPSHOT_TID: AtomicU32 = AtomicU32::new(0);
    static SNAPSHOT_ADDR: AtomicUsize = AtomicUsize::new(0);
    static SNAPSHOT_SOURCE: AtomicU32 = AtomicU32::new(0);

    struct AltStackGuard {
        ptr: *mut c_void,
        len: usize,
    }

    impl Drop for AltStackGuard {
        fn drop(&mut self) {
            if self.ptr.is_null() || self.len == 0 {
                return;
            }
            let disable = libc::stack_t {
                ss_sp: core::ptr::null_mut(),
                ss_flags: libc::SS_DISABLE,
                ss_size: 0,
            };
            // SAFETY: 线程退出前先卸载当前线程替代信号栈，再释放 `mmap` 匿名映射。
            unsafe {
                let _ = libc::sigaltstack(&raw const disable, core::ptr::null_mut());
                let _ = libc::munmap(self.ptr, self.len);
            }
        }
    }

    std::thread_local! {
        static THREAD_ALT_STACK: RefCell<Option<AltStackGuard>> = const { RefCell::new(None) };
    }

    pub(super) fn ensure_thread_stack_guarantee(min_bytes: u32) -> bool {
        let min_sigstksz = libc::SIGSTKSZ.max(65_536);
        let desired = (min_bytes as usize).max(min_sigstksz);
        THREAD_ALT_STACK.with(|slot| {
            if let Some(existing) = slot.borrow().as_ref() {
                if existing.len >= desired {
                    return true;
                }
            }
            // SAFETY: 申请匿名私有读写页作为当前线程的 POSIX 替代信号栈。
            let ptr = unsafe {
                libc::mmap(
                    core::ptr::null_mut(),
                    desired,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED || ptr.is_null() {
                return false;
            }
            let ss = libc::stack_t {
                ss_sp: ptr,
                ss_flags: 0,
                ss_size: desired,
            };
            // SAFETY: `ss` 指向刚分配成功的匿名映射区域，大小与 `desired` 一致。
            let rc = unsafe { libc::sigaltstack(&raw const ss, core::ptr::null_mut()) };
            if rc != 0 {
                // SAFETY: `sigaltstack` 失败时立即回收刚映射的内存页。
                unsafe {
                    let _ = libc::munmap(ptr, desired);
                }
                return false;
            }
            *slot.borrow_mut() = Some(AltStackGuard { ptr, len: desired });
            true
        })
    }

    pub(super) fn crash_guard_status() -> CrashGuardStatus {
        INSTALLED_STATUS.get().copied().unwrap_or_default()
    }

    pub(super) fn last_crash_snapshot() -> Option<CrashContextSnapshot> {
        if !SNAPSHOT_RECORDED.load(Ordering::Acquire) {
            return None;
        }
        let source = CrashSignalSource::from_u32(SNAPSHOT_SOURCE.load(Ordering::Acquire))?;
        Some(CrashContextSnapshot {
            exception_code: SNAPSHOT_CODE.load(Ordering::Acquire),
            faulting_thread_id: SNAPSHOT_TID.load(Ordering::Acquire),
            exception_address: SNAPSHOT_ADDR.load(Ordering::Acquire),
            source,
        })
    }

    fn write_all_raw(fd: i32, data: &[u8]) {
        let mut written = 0usize;
        while written < data.len() {
            let chunk = &data[written..];
            // SAFETY: `fd` 为刚打开的有效文件描述符，`chunk` 指向有效栈缓冲区。
            let n = unsafe { libc::write(fd, chunk.as_ptr().cast::<c_void>(), chunk.len()) };
            if n <= 0 {
                break;
            }
            written += n as usize;
        }
    }

    extern "C" fn posix_fatal_signal_handler(
        sig: i32,
        info: *mut libc::siginfo_t,
        _ucontext: *mut c_void,
    ) {
        if REENTRANCY_GATE.try_enter() {
            // SAFETY: `getpid` 和 `syscall(SYS_gettid)` 均为 async-signal-safe 系统调用。
            let pid = unsafe { libc::getpid() }.max(0) as u32;
            // SAFETY: `SYS_gettid` 在 Linux 上返回当前线程内核 TID，async-signal-safe。
            let tid = unsafe { libc::syscall(libc::SYS_gettid) }.max(0) as u32;
            let (si_code, fault_addr) = if !info.is_null() {
                // SAFETY: 内核以 `SA_SIGINFO` 传入有效的 `siginfo_t` 指针。
                let si = unsafe { &*info };
                // SAFETY: 读取 `si_addr`（对于 SIGSEGV/SIGBUS/SIGFPE/SIGILL 为故障地址）。
                let addr = unsafe { si.si_addr() } as usize;
                (si.si_code, addr)
            } else {
                (0, 0)
            };

            let snapshot = CrashContextSnapshot {
                exception_code: sig as u32,
                faulting_thread_id: tid,
                exception_address: fault_addr,
                source: CrashSignalSource::PosixSignal,
            };
            SNAPSHOT_CODE.store(snapshot.exception_code, Ordering::Release);
            SNAPSHOT_TID.store(snapshot.faulting_thread_id, Ordering::Release);
            SNAPSHOT_ADDR.store(snapshot.exception_address, Ordering::Release);
            SNAPSHOT_SOURCE.store(CrashSignalSource::PosixSignal as u32, Ordering::Release);
            SNAPSHOT_RECORDED.store(true, Ordering::Release);

            if let Some(cfg) = PRECOMPUTED_CONFIG.get() {
                if let Some(cb) = cfg.on_fatal_crash {
                    cb(&snapshot);
                }
                if !cfg.dump_dir_utf8.is_empty() && !cfg.prefix_utf8.is_empty() {
                    let mut path_buf = [0u8; 512];
                    if format_linux_crash_filename_utf8(
                        &cfg.dump_dir_utf8,
                        &cfg.prefix_utf8,
                        pid,
                        sig,
                        &mut path_buf,
                    )
                    .is_some()
                    {
                        let mut diag_buf = [0u8; 1024];
                        let diag_len = invoke_crash_diagnostic_writer(&mut diag_buf);
                        let mut report_buf = [0u8; 2048];
                        let report_len = format_linux_crash_report_utf8(
                            pid,
                            sig,
                            si_code,
                            &snapshot,
                            &diag_buf[..diag_len],
                            &mut report_buf,
                        );
                        // SAFETY: `path_buf` 以 NUL 结尾，`open`/`write`/`close` 均为 async-signal-safe。
                        let fd = unsafe {
                            libc::open(
                                path_buf.as_ptr().cast::<libc::c_char>(),
                                libc::O_CREAT | libc::O_WRONLY | libc::O_TRUNC | libc::O_CLOEXEC,
                                0o600,
                            )
                        };
                        if fd >= 0 {
                            write_all_raw(fd, &report_buf[..report_len]);
                            // SAFETY: `fd` 为刚打开的有效文件描述符。
                            unsafe {
                                let _ = libc::close(fd);
                            }
                        }
                    }
                }
            }
        }

        // SAFETY: `sigaction`/`sigemptyset`/`sigaddset`/`sigprocmask`/`raise` 均为 async-signal-safe。
        unsafe {
            let mut dfl: libc::sigaction = core::mem::zeroed();
            dfl.sa_sigaction = libc::SIG_DFL;
            libc::sigemptyset(&raw mut dfl.sa_mask);
            dfl.sa_flags = 0;
            let _ = libc::sigaction(sig, &raw const dfl, core::ptr::null_mut());

            let mut mask: libc::sigset_t = core::mem::zeroed();
            libc::sigemptyset(&raw mut mask);
            libc::sigaddset(&raw mut mask, sig);
            let _ = libc::sigprocmask(libc::SIG_UNBLOCK, &raw const mask, core::ptr::null_mut());
            let _ = libc::raise(sig);
        }
    }

    pub(super) fn install_crash_guard(config: CrashGuardConfig) -> CrashGuardStatus {
        *INSTALLED_STATUS.get_or_init(|| {
            let alt_stack_installed = if config.thread_stack_guarantee_bytes > 0 {
                ensure_thread_stack_guarantee(config.thread_stack_guarantee_bytes)
            } else {
                false
            };

            let dump_dir_utf8 = config
                .dump_dir
                .as_ref()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .unwrap_or_default();
            let prefix_utf8 = if config.file_prefix.is_empty() {
                b"unbound-crash".to_vec()
            } else {
                config.file_prefix.as_bytes().to_vec()
            };
            let _ = PRECOMPUTED_CONFIG.set(PrecomputedLinuxConfig {
                dump_dir_utf8,
                prefix_utf8,
                on_fatal_crash: config.on_fatal_crash,
            });

            let mut installed_any = false;
            for sig in FATAL_SIGNALS {
                // SAFETY: 安装带有 `SA_SIGINFO | SA_ONSTACK | SA_RESETHAND` 的有效 POSIX 信号处理器。
                unsafe {
                    let mut sa: libc::sigaction = core::mem::zeroed();
                    sa.sa_sigaction = posix_fatal_signal_handler as *const () as usize;
                    libc::sigemptyset(&raw mut sa.sa_mask);
                    sa.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
                    if libc::sigaction(sig, &raw const sa, core::ptr::null_mut()) == 0 {
                        installed_any = true;
                    }
                }
            }

            CrashGuardStatus {
                veh_installed: false,
                crt_hooks_installed: false,
                dump_thread_ready: false,
                stack_guarantee_applied: alt_stack_installed,
                dbghelp_loaded: false,
                signal_handlers_installed: installed_any,
                alt_stack_installed,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static OBSERVER_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn classify_fatal_exception_matches_exact_five_codes() {
        assert_eq!(
            classify_fatal_exception(EXCEPTION_STACK_OVERFLOW),
            Some(FatalExceptionKind::StackOverflow)
        );
        assert_eq!(
            classify_fatal_exception(EXCEPTION_ACCESS_VIOLATION),
            Some(FatalExceptionKind::AccessViolation)
        );
        assert_eq!(
            classify_fatal_exception(EXCEPTION_ILLEGAL_INSTRUCTION),
            Some(FatalExceptionKind::IllegalInstruction)
        );
        assert_eq!(
            classify_fatal_exception(EXCEPTION_INT_DIVIDE_BY_ZERO),
            Some(FatalExceptionKind::IntegerDivideByZero)
        );
        assert_eq!(
            classify_fatal_exception(EXCEPTION_HEAP_CORRUPTION),
            Some(FatalExceptionKind::HeapCorruption)
        );
        assert!(is_fatal_hardware_exception(EXCEPTION_STACK_OVERFLOW));

        assert_eq!(classify_fatal_exception(0xE06D_7363), None);
        assert_eq!(classify_fatal_exception(0x406D_1388), None);
        assert_eq!(classify_fatal_exception(0x8000_0003), None);
        assert_eq!(classify_fatal_exception(0x0000_06BA), None);
        assert!(!is_fatal_hardware_exception(0xE06D_7363));
    }

    #[test]
    fn reentrancy_gate_is_strictly_one_shot_across_threads() {
        let gate = Arc::new(CrashReentrancyGate::new());
        assert!(!gate.is_entered());

        let winners = Arc::new(AtomicU64::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let g = Arc::clone(&gate);
            let w = Arc::clone(&winners);
            handles.push(std::thread::spawn(move || {
                if g.try_enter() {
                    w.fetch_add(1, Ordering::AcqRel);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread should join cleanly");
        }

        assert_eq!(winners.load(Ordering::Acquire), 1);
        assert!(gate.is_entered());
        assert!(!gate.try_enter());

        gate.reset_for_test();
        assert!(!gate.is_entered());
        assert!(gate.try_enter());
    }

    #[test]
    fn guard_ffi_callback_catches_panic_records_payload_and_preserves_first_root_cause() {
        let _lock = OBSERVER_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = take_pending_ffi_panic();

        let observed: Arc<Mutex<Vec<FfiPanicReport>>> = Arc::new(Mutex::new(Vec::new()));
        let observed_clone = Arc::clone(&observed);
        set_ffi_panic_observer(Some(Arc::new(move |report| {
            observed_clone
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(report.clone());
        })));

        let before = ffi_panic_count();
        let fallback_val = guard_ffi_callback(
            "wnd_proc",
            || "hwnd=0x1234 msg=0x0005".to_owned(),
            || -> i32 {
                panic!("modal resize clamp overflow");
            },
            || -1,
        );
        assert_eq!(fallback_val, -1);
        assert_eq!(ffi_panic_count(), before + 1);
        assert!(has_pending_ffi_panic());

        let second_val = guard_ffi_callback(
            "custom_frame_subclass_proc",
            || "hwnd=0x1234 msg=0x0083".to_owned(),
            || -> i32 {
                panic!("secondary teardown panic");
            },
            || -2,
        );
        assert_eq!(second_val, -2);
        assert_eq!(ffi_panic_count(), before + 2);

        let pending = take_pending_ffi_panic().expect("first panic must be preserved");
        assert_eq!(pending.report.callback_name, "wnd_proc");
        assert_eq!(pending.report.context, "hwnd=0x1234 msg=0x0005");
        assert_eq!(pending.report.message, "modal resize clamp overflow");
        assert!(!has_pending_ffi_panic());

        let reports = observed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].callback_name, "wnd_proc");
        assert_eq!(reports[1].callback_name, "custom_frame_subclass_proc");

        set_ffi_panic_observer(None);
    }

    #[test]
    fn guard_ffi_callback_ok_path_skips_context_closure() {
        let _ = take_pending_ffi_panic();
        let context_called = AtomicBool::new(false);
        let result = guard_ffi_callback(
            "enum_monitor_proc",
            || {
                context_called.store(true, Ordering::Release);
                "should not evaluate".to_owned()
            },
            || 42_i32,
            || 0_i32,
        );
        assert_eq!(result, 42);
        assert!(!context_called.load(Ordering::Acquire));
        assert!(!has_pending_ffi_panic());
    }

    #[test]
    fn propagate_pending_ffi_panic_resumes_unwind_with_original_payload() {
        let _lock = OBSERVER_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = take_pending_ffi_panic();
        guard_ffi_callback(
            "tray_wnd_proc",
            || "msg=0x0401".to_owned(),
            || {
                panic!("tray callback fault");
            },
            || (),
        );

        let caught = std::panic::catch_unwind(propagate_pending_ffi_panic);
        let err = caught.expect_err("propagate_pending_ffi_panic must resume unwind");
        assert_eq!(extract_panic_message(&*err), "tray callback fault");
        assert!(!has_pending_ffi_panic());
    }

    #[test]
    fn format_dump_filename_utf16_formats_without_heap_allocation() {
        let dir: Vec<u16> = r"C:\Temp\crash\".encode_utf16().collect();
        let prefix: Vec<u16> = "unbound-crash".encode_utf16().collect();
        let mut out = [0u16; 128];

        let len =
            format_dump_filename_utf16(&dir, &prefix, 4242, EXCEPTION_STACK_OVERFLOW, &mut out)
                .expect("buffer should be large enough");

        assert_eq!(out[len], 0);
        let formatted = String::from_utf16(&out[..len]).expect("valid UTF-16");
        assert_eq!(
            formatted,
            r"C:\Temp\crash\unbound-crash-4242-0xC00000FD.dmp"
        );

        let mut tiny = [0u16; 8];
        assert!(
            format_dump_filename_utf16(&dir, &prefix, 4242, EXCEPTION_STACK_OVERFLOW, &mut tiny)
                .is_none()
        );
    }

    #[test]
    fn ensure_default_thread_stack_guarantee_succeeds() {
        assert!(ensure_default_thread_stack_guarantee());
    }

    #[test]
    fn crash_diagnostic_writer_roundtrip() {
        fn sample_writer(buf: &mut [u8]) -> usize {
            const MSG: &[u8] = b"frame=77 phase=present\n";
            let n = MSG.len().min(buf.len());
            buf[..n].copy_from_slice(&MSG[..n]);
            n
        }

        set_crash_diagnostic_writer(Some(sample_writer));
        let mut out = [0u8; 64];
        let written = invoke_crash_diagnostic_writer(&mut out);
        assert_eq!(&out[..written], b"frame=77 phase=present\n");

        set_crash_diagnostic_writer(None);
        assert_eq!(invoke_crash_diagnostic_writer(&mut out), 0);
    }

    #[test]
    fn format_linux_crash_filename_and_report_zero_alloc() {
        let mut path_buf = [0u8; 128];
        let path_len = format_linux_crash_filename_utf8(
            b"/tmp/crashes/",
            b"dunting",
            12345,
            11,
            &mut path_buf,
        )
        .expect("linux crash filename should fit");
        assert_eq!(path_buf[path_len], 0);
        assert_eq!(
            &path_buf[..path_len],
            b"/tmp/crashes/dunting-12345-SIGSEGV.crash.txt"
        );

        let snap = CrashContextSnapshot {
            exception_code: 11,
            faulting_thread_id: 12346,
            exception_address: 0xDEAD_BEEF,
            source: CrashSignalSource::PosixSignal,
        };
        let mut report_buf = [0u8; 512];
        let report_len = format_linux_crash_report_utf8(
            12345,
            11,
            1,
            &snap,
            b"flight: frame=99 phase=paint\n",
            &mut report_buf,
        );
        let text = core::str::from_utf8(&report_buf[..report_len]).expect("valid utf-8 report");
        assert!(text.contains("signal: SIGSEGV (11)"));
        assert!(text.contains("pid: 12345"));
        assert!(text.contains("faulting_tid: 12346"));
        assert!(text.contains("deadbeef"));
        assert!(text.contains("flight: frame=99 phase=paint"));
    }
}
