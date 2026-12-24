//! `unbound-platform::crash_guard` 公开契约集成测试。
//!
//! 覆盖 FFI 回调防展开闸门、致命异常码过滤、一次性原子重入闸门、
//! 零堆分配转储文件名格式化，以及跨平台/Windows 原语安装行为。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_platform::crash_guard::{
    CrashGuardConfig, CrashReentrancyGate, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_HEAP_CORRUPTION,
    EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_STACK_OVERFLOW,
    FatalExceptionKind, classify_fatal_exception, crash_guard_status,
    ensure_default_thread_stack_guarantee, exception_code_name, extract_panic_message,
    format_dump_filename_utf16, guard_ffi_callback, has_pending_ffi_panic, install_crash_guard,
    is_fatal_hardware_exception, last_crash_snapshot, propagate_pending_ffi_panic,
    set_crash_diagnostic_writer, take_pending_ffi_panic,
};

#[test]
fn ffi_callback_guard_intercepts_panic_and_propagates_to_main_loop() {
    let _ = take_pending_ffi_panic();

    let code = guard_ffi_callback(
        "wnd_proc",
        || "hwnd=0xCAFE msg=0x0005".to_owned(),
        || -> isize {
            panic!("simulated modal WM_SIZE panic");
        },
        || 0_isize,
    );
    assert_eq!(code, 0);
    assert!(has_pending_ffi_panic());

    // 模拟主消息循环退出 DispatchMessageW 后安全恢复展开。
    let unwind = std::panic::catch_unwind(propagate_pending_ffi_panic);
    let payload = unwind.expect_err("pending FFI panic must resume unwind in main loop");
    assert_eq!(
        extract_panic_message(&*payload),
        "simulated modal WM_SIZE panic"
    );
    assert!(!has_pending_ffi_panic());
}

#[test]
fn veh_filter_matches_only_five_fatal_hardware_exceptions() {
    let expected = [
        (
            EXCEPTION_STACK_OVERFLOW,
            FatalExceptionKind::StackOverflow,
            "EXCEPTION_STACK_OVERFLOW",
        ),
        (
            EXCEPTION_ACCESS_VIOLATION,
            FatalExceptionKind::AccessViolation,
            "EXCEPTION_ACCESS_VIOLATION",
        ),
        (
            EXCEPTION_ILLEGAL_INSTRUCTION,
            FatalExceptionKind::IllegalInstruction,
            "EXCEPTION_ILLEGAL_INSTRUCTION",
        ),
        (
            EXCEPTION_INT_DIVIDE_BY_ZERO,
            FatalExceptionKind::IntegerDivideByZero,
            "EXCEPTION_INT_DIVIDE_BY_ZERO",
        ),
        (
            EXCEPTION_HEAP_CORRUPTION,
            FatalExceptionKind::HeapCorruption,
            "STATUS_HEAP_CORRUPTION",
        ),
    ];

    for (code, kind, name) in expected {
        assert_eq!(classify_fatal_exception(code), Some(kind));
        assert!(is_fatal_hardware_exception(code));
        assert_eq!(exception_code_name(code), name);
    }

    for non_fatal in [0xE06D_7363_u32, 0x406D_1388, 0x8000_0003, 0x0000_06BA, 0] {
        assert_eq!(classify_fatal_exception(non_fatal), None);
        assert!(!is_fatal_hardware_exception(non_fatal));
    }
}

#[test]
fn reentrancy_gate_allows_only_first_caller() {
    let gate = Arc::new(CrashReentrancyGate::new());
    let entered_count = Arc::new(AtomicUsize::new(0));
    let mut threads = Vec::new();
    for _ in 0..6 {
        let g = Arc::clone(&gate);
        let c = Arc::clone(&entered_count);
        threads.push(std::thread::spawn(move || {
            if g.try_enter() {
                c.fetch_add(1, Ordering::AcqRel);
            }
        }));
    }
    for t in threads {
        t.join().expect("thread should finish");
    }
    assert_eq!(entered_count.load(Ordering::Acquire), 1);
    assert!(gate.is_entered());
    assert!(!gate.try_enter());
}

#[test]
fn dump_filename_utf16_formatting_handles_boundaries() {
    let dir: Vec<u16> = r"D:\Diagnostics\Crash".encode_utf16().collect();
    let prefix: Vec<u16> = "host-dump".encode_utf16().collect();
    let mut buf = [0u16; 96];

    let len = format_dump_filename_utf16(&dir, &prefix, 9001, EXCEPTION_ACCESS_VIOLATION, &mut buf)
        .expect("formatting should fit in 96 UTF-16 units");
    assert_eq!(buf[len], 0);
    let path = String::from_utf16(&buf[..len]).expect("UTF-16 must decode cleanly");
    assert_eq!(path, r"D:\Diagnostics\Crash\host-dump-9001-0xC0000005.dmp");

    // 空目录或空前缀应拒绝格式化。
    assert!(
        format_dump_filename_utf16(&[], &prefix, 9001, EXCEPTION_ACCESS_VIOLATION, &mut buf)
            .is_none()
    );
    assert!(
        format_dump_filename_utf16(&dir, &[], 9001, EXCEPTION_ACCESS_VIOLATION, &mut buf).is_none()
    );
}

#[test]
fn install_crash_guard_respects_platform_contract() {
    assert!(ensure_default_thread_stack_guarantee());
    assert!(last_crash_snapshot().is_none());

    let status = install_crash_guard(CrashGuardConfig::default());
    assert_eq!(status, crash_guard_status());

    #[cfg(windows)]
    {
        assert!(status.veh_installed);
        assert!(status.crt_hooks_installed);
        assert!(status.dump_thread_ready);
        assert!(status.stack_guarantee_applied);
        assert!(status.dbghelp_loaded);
        assert!(status.is_active());
        // 幂等二次调用应返回一致状态。
        assert_eq!(install_crash_guard(CrashGuardConfig::default()), status);
    }

    #[cfg(target_os = "linux")]
    {
        assert!(!status.veh_installed);
        assert!(!status.crt_hooks_installed);
        assert!(!status.dump_thread_ready);
        assert!(!status.dbghelp_loaded);
        assert!(status.signal_handlers_installed);
        assert!(status.alt_stack_installed);
        assert!(status.stack_guarantee_applied);
        assert!(status.is_active());
        // 幂等二次调用应返回一致状态。
        assert_eq!(install_crash_guard(CrashGuardConfig::default()), status);
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        assert!(!status.veh_installed);
        assert!(!status.crt_hooks_installed);
        assert!(!status.dump_thread_ready);
        assert!(!status.stack_guarantee_applied);
        assert!(!status.dbghelp_loaded);
        assert!(!status.signal_handlers_installed);
        assert!(!status.alt_stack_installed);
        assert!(!status.is_active());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_fatal_signal_handler_writes_crash_report_and_reraises_signal() {
    use std::os::unix::process::ExitStatusExt as _;

    const CHILD_DIR_ENV: &str = "UNBOUND_TEST_LINUX_SIGNAL_CHILD_DIR";

    fn write_test_diagnostic_summary(buf: &mut [u8]) -> usize {
        const PAYLOAD: &[u8] = b"flight_frame=4242 phase=paint\n";
        let n = PAYLOAD.len().min(buf.len());
        buf[..n].copy_from_slice(&PAYLOAD[..n]);
        n
    }

    if let Ok(child_dir) = std::env::var(CHILD_DIR_ENV) {
        set_crash_diagnostic_writer(Some(write_test_diagnostic_summary));
        let status = install_crash_guard(CrashGuardConfig {
            dump_dir: Some(std::path::PathBuf::from(child_dir)),
            file_prefix: "linux-sig-test".to_owned(),
            ..CrashGuardConfig::default()
        });
        assert!(status.signal_handlers_installed);
        assert!(status.alt_stack_installed);
        assert!(status.is_active());
        std::process::abort();
    }

    let dump_dir = std::env::temp_dir().join(format!(
        "unbound_linux_signal_contract_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dump_dir);
    std::fs::create_dir_all(&dump_dir).expect("create temp crash dir");

    let exe = std::env::current_exe().expect("current test binary");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("crash_guard_contract::linux_fatal_signal_handler_writes_crash_report_and_reraises_signal")
        .arg("--nocapture")
        .env(CHILD_DIR_ENV, &dump_dir)
        .output()
        .expect("spawn child signal test");

    assert_eq!(
        output.status.signal(),
        Some(6),
        "child should terminate by SIGABRT (6), status={:?}, stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let mut reports = Vec::new();
    for entry in std::fs::read_dir(&dump_dir).expect("read dump_dir") {
        let path = entry.expect("dir entry").path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("linux-sig-test-") && n.ends_with("-SIGABRT.crash.txt"))
        {
            reports.push(path);
        }
    }
    assert_eq!(
        reports.len(),
        1,
        "expected exactly one SIGABRT crash report in {}",
        dump_dir.display()
    );
    let content = std::fs::read_to_string(&reports[0]).expect("read linux crash report");
    assert!(
        content.contains("SIGABRT"),
        "crash report missing SIGABRT: {content}"
    );
    assert!(
        content.contains("flight_frame=4242 phase=paint"),
        "crash report missing diagnostic writer payload: {content}"
    );

    let _ = std::fs::remove_dir_all(&dump_dir);
}
