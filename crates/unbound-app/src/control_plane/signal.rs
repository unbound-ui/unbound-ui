use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

static SIGNAL_HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn install_graceful_shutdown_handler() {
    if SIGNAL_HANDLER_INSTALLED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    #[cfg(unix)]
    install_unix_signals();

    #[cfg(windows)]
    install_windows_ctrl_handler();
}

#[must_use]
pub fn is_shutdown_requested(stop_signal: Option<&Arc<AtomicBool>>) -> bool {
    if SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
        return true;
    }
    stop_signal.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

#[cfg(unix)]
fn install_unix_signals() {
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;

    type Sighandler = extern "C" fn(i32);

    unsafe extern "C" {
        fn signal(sig: i32, handler: Sighandler) -> usize;
    }

    extern "C" fn handle_posix_signal(_sig: i32) {
        SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
    }

    // SAFETY: `handle_posix_signal` 仅执行 async-signal-safe 的原子写入操作。
    unsafe {
        let _ = signal(SIGINT, handle_posix_signal);
        let _ = signal(SIGTERM, handle_posix_signal);
    }
}

#[cfg(windows)]
fn install_windows_ctrl_handler() {
    type Bool = i32;
    type Dword = u32;
    type HandlerRoutine = unsafe extern "system" fn(Dword) -> Bool;

    const CTRL_C_EVENT: Dword = 0;
    const CTRL_BREAK_EVENT: Dword = 1;
    const CTRL_CLOSE_EVENT: Dword = 2;
    const CTRL_SHUTDOWN_EVENT: Dword = 6;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: Bool) -> Bool;
    }

    unsafe extern "system" fn handle_windows_ctrl(ctrl_type: Dword) -> Bool {
        match ctrl_type {
            CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT | CTRL_SHUTDOWN_EVENT => {
                SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
                1
            }
            _ => 0,
        }
    }

    // SAFETY: 注册静态 `extern "system"` 控制台控制回调函数，仅执行原子写。
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handle_windows_ctrl), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_signal_triggers_shutdown_check() {
        let stop = Arc::new(AtomicBool::new(false));
        assert!(!is_shutdown_requested(Some(&stop)));
        stop.store(true, Ordering::SeqCst);
        assert!(is_shutdown_requested(Some(&stop)));
    }
}
