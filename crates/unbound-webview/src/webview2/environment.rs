//! Windows WebView2 运行时探测、进程级单 `CoreWebView2Environment` 管理与 STA 消息泵。

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
    ICoreWebView2Environment,
};
use webview2_com::{CreateCoreWebView2EnvironmentCompletedHandler, string_from_pcwstr};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};
use windows_core::{HSTRING, PCWSTR, PWSTR};

use crate::error::{WebViewError, WebViewResult};
use crate::types::WebViewRuntimeAvailability;

/// 隐私模式隔离临时目录计数器，确保不会写入常规 Profile 目录。
static PRIVATE_PROFILE_SEQ: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// STA 线程级共享 `CoreWebView2Environment` 缓存（常规受控 Profile 目录与默认目录各共享单实例）。
    static SHARED_ENVIRONMENTS: RefCell<HashMap<PathBuf, ICoreWebView2Environment>> =
        RefCell::new(HashMap::new());
}

/// 初始化当前线程的 WinRT / COM STA 单元（幂等安全，忽略已初始化状态）。
pub(crate) fn ensure_sta_initialized() {
    // SAFETY: 在当前 UI 线程上幂等初始化 WinRT/COM STA 单元，重复调用安全。
    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// 通过 `GetAvailableCoreWebView2BrowserVersionString` 执行轻量 WebView2 运行时探测。
///
/// 缺失运行时或 COM 调用失败时安全返回 [`WebViewRuntimeAvailability::MissingRuntime`]，绝不 panic。
#[must_use]
pub fn detect_webview2_runtime_availability() -> WebViewRuntimeAvailability {
    let mut version_pwstr = PWSTR::null();
    // SAFETY: 传入空路径探测系统已安装的 WebView2 Runtime 版本，输出指针由 CoTaskMemFree 释放。
    let result =
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version_pwstr) };
    if result.is_err() || version_pwstr.is_null() {
        return WebViewRuntimeAvailability::MissingRuntime;
    }

    let browser_version = string_from_pcwstr(&PCWSTR(version_pwstr.0));
    // SAFETY: version_pwstr 由 WebView2 COM API 通过 CoTaskMemAlloc 分配且已判非空。
    unsafe {
        CoTaskMemFree(Some(version_pwstr.0.cast()));
    }

    if browser_version.trim().is_empty() {
        WebViewRuntimeAvailability::MissingRuntime
    } else {
        WebViewRuntimeAvailability::Ready { browser_version }
    }
}

/// 驱动当前线程的 Win32 消息循环直至条件满足或超时。
pub(crate) fn pump_messages_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
    let start = Instant::now();
    let mut msg = MSG::default();
    while start.elapsed() < timeout {
        if cond() {
            return true;
        }
        // SAFETY: 在当前 STA 线程泵送标准 Win32 消息队列以驱动异步 COM 回调完成。
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    cond()
}

/// 在指定时长内持续泵送当前线程 Win32 消息队列。
pub(crate) fn pump_messages_for(duration: Duration) {
    let start = Instant::now();
    let mut msg = MSG::default();
    while start.elapsed() < duration {
        // SAFETY: 在当前 STA 线程泵送标准 Win32 消息队列以驱动异步 COM 回调完成。
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// 获取或创建进程级共享 `ICoreWebView2Environment`。
///
/// - 非隐私模式：复用同一受控 `profile_dir` 对应的单一 `CoreWebView2Environment` 实例；
/// - 隐私模式（`is_private == true`）：绝不触碰常规 `profile_dir`，改为使用临时隔离目录，
///   并在创建 Controller 时配合 `SetIsInPrivateModeEnabled(true)` 保证零常规 Profile 写入。
pub(crate) fn acquire_shared_environment(
    profile_dir: Option<&Path>,
    is_private: bool,
    timeout: Duration,
) -> WebViewResult<(ICoreWebView2Environment, Option<PathBuf>)> {
    if !detect_webview2_runtime_availability().is_ready() {
        return Err(WebViewError::MissingRuntime);
    }

    let (effective_dir, ephemeral_private_dir) = if is_private {
        let seq = PRIVATE_PROFILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound-webview-inprivate-{}-{seq}",
            std::process::id()
        ));
        (dir.clone(), Some(dir))
    } else {
        let dir = match profile_dir {
            Some(path) => path.to_path_buf(),
            None => std::env::temp_dir().join("unbound-webview-shared-profile"),
        };
        (dir, None)
    };

    if !is_private {
        if let Some(existing) =
            SHARED_ENVIRONMENTS.with(|cache| cache.borrow().get(&effective_dir).cloned())
        {
            return Ok((existing, None));
        }
    }

    fs::create_dir_all(&effective_dir).map_err(|err| WebViewError::BackendFailure {
        reason: format!("failed to prepare webview2 user data folder: {err}"),
    })?;

    let env_cell: Rc<RefCell<Option<Result<ICoreWebView2Environment, String>>>> =
        Rc::new(RefCell::new(None));
    let env_cell_clone = Rc::clone(&env_cell);
    let handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
            let outcome = match (hr, env) {
                (Ok(()), Some(environment)) => Ok(environment),
                (Err(err), _) => Err(format!("CreateCoreWebView2Environment hr error: {err}")),
                _ => Err(String::from("CreateCoreWebView2Environment returned None")),
            };
            *env_cell_clone.borrow_mut() = Some(outcome);
            Ok(())
        }));

    let udf_wide = HSTRING::from(effective_dir.to_string_lossy().as_ref());
    // SAFETY: udf_wide 在调用期间保持存活，handler 为有效 COM 回调对象。
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(udf_wide.as_ptr()),
            None,
            &handler,
        )
        .map_err(|err| WebViewError::BackendFailure {
            reason: format!("CreateCoreWebView2EnvironmentWithOptions failed: {err}"),
        })?;
    }

    if !pump_messages_until(timeout, || env_cell.borrow().is_some()) {
        return Err(WebViewError::BackendFailure {
            reason: String::from("WebView2 environment creation timed out"),
        });
    }

    let env_result = env_cell
        .borrow_mut()
        .take()
        .ok_or_else(|| WebViewError::BackendFailure {
            reason: String::from("WebView2 environment callback state missing"),
        })?;
    let environment = env_result.map_err(|reason| WebViewError::BackendFailure { reason })?;

    if !is_private {
        SHARED_ENVIRONMENTS.with(|cache| {
            cache
                .borrow_mut()
                .insert(effective_dir, environment.clone());
        });
    }

    Ok((environment, ephemeral_private_dir))
}
