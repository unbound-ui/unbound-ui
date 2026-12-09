//! 零外部依赖的跨平台优雅退出信号监听（ADR-0082）。
//!
//! 在 Unix 平台安装 `SIGINT`（2）与 `SIGTERM`（15）处理函数，在 Windows 平台注册
//! `SetConsoleCtrlHandler` 回调，触发时仅置位全局原子标志 [`SHUTDOWN_REQUESTED`]，
//! 供无头宿主主循环安全跳出并执行 `ControlPlaneGateway::drop` 清理实例发现清单。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 进程级单向置位优雅退出信号标志（一旦由操作系统信号置为 `true`，在进程剩余生命周期内保持为 `true`）。
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

/// 保证操作系统信号处理器在进程生命周期内仅安装一次。
static SIGNAL_HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);

/// 安装跨平台优雅退出信号处理器（幂等，零外部依赖）。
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

/// 判定是否已收到优雅退出请求（操作系统信号或调用方显式传入的 `stop_signal`）。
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
