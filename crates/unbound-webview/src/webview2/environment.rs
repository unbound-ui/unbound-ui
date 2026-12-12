//! Windows WebView2 运行时探测、非阻塞共享 `CoreWebView2Environment` 管理与 STA 校验。

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
    ICoreWebView2Environment,
};
use webview2_com::{CreateCoreWebView2EnvironmentCompletedHandler, string_from_pcwstr};
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, TranslateMessage, WM_QUIT,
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

/// 异步获取共享环境时的即时返回状态。
pub(crate) enum EnvironmentAcquireOutcome {
    /// 已命中当前 STA 线程缓存，立即可用。
    Ready(ICoreWebView2Environment),
    /// 已发起非阻塞 COM 创建请求，完成后将通过回调通知调用方。
    Pending,
}

/// 校验并初始化当前线程的 WinRT / COM STA 套间模型。
///
/// 若当前线程已被初始化为 MTA 或不兼容套间（`RPC_E_CHANGED_MODE`），
/// 明确返回 [`WebViewError::ThreadApartmentMismatch`]，绝不静默吞错。
pub(crate) fn ensure_sta_initialized() -> WebViewResult<()> {
    // SAFETY: 在当前线程上检测并初始化 WinRT/COM STA 单元，不会引发 UB。
    unsafe {
        if let Err(err) = RoInitialize(RO_INIT_SINGLETHREADED) {
            if err.code() == RPC_E_CHANGED_MODE {
                return Err(WebViewError::ThreadApartmentMismatch {
                    reason: format!(
                        "RoInitialize(STA) rejected due to incompatible apartment: {err}"
                    ),
                });
            }
            if err.code() != S_FALSE && err.code() != S_OK {
                return Err(WebViewError::BackendFailure {
                    reason: format!("RoInitialize(STA) failed: {err}"),
                });
            }
        }

        let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if com_hr == RPC_E_CHANGED_MODE {
            return Err(WebViewError::ThreadApartmentMismatch {
                reason: String::from(
                    "CoInitializeEx(COINIT_APARTMENTTHREADED) returned RPC_E_CHANGED_MODE (MTA thread)",
                ),
            });
        }
        if com_hr.is_err() {
            return Err(WebViewError::BackendFailure {
                reason: format!("CoInitializeEx(STA) failed: {com_hr:?}"),
            });
        }
    }
    Ok(())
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

/// 在指定时长内泵送当前线程 Win32 消息队列（仅用于无头测试或显式主动轮询，绝不吞噬 `WM_QUIT`）。
pub(crate) fn pump_messages_for(duration: Duration) {
    let start = Instant::now();
    let mut msg = MSG::default();
    loop {
        // SAFETY: 在当前 STA 线程泵送标准 Win32 消息队列；遇 WM_QUIT 时原样回投并立即退出。
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam.0 as i32);
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if start.elapsed() >= duration {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// 以非阻塞方式获取或异步创建进程级共享 `ICoreWebView2Environment`。
///
/// - 非隐私模式：命中缓存时立即返回 `EnvironmentAcquireOutcome::Ready`；未命中时发起异步 COM 创建并在回调中写入缓存；
/// - 隐私模式（`is_private == true`）：绝不触碰常规 `profile_dir`，改为使用临时隔离目录，
///   并在创建 Controller 时配合 `SetIsInPrivateModeEnabled(true)` 保证零常规 Profile 写入。
pub(crate) fn acquire_shared_environment_async<F>(
    profile_dir: Option<&Path>,
    is_private: bool,
    on_complete: F,
) -> WebViewResult<(EnvironmentAcquireOutcome, Option<PathBuf>)>
where
    F: FnOnce(Result<ICoreWebView2Environment, String>) + 'static,
{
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

    if !is_private
        && let Some(existing) =
            SHARED_ENVIRONMENTS.with(|cache| cache.borrow().get(&effective_dir).cloned())
    {
        return Ok((EnvironmentAcquireOutcome::Ready(existing), None));
    }

    fs::create_dir_all(&effective_dir).map_err(|err| WebViewError::BackendFailure {
        reason: format!("failed to prepare webview2 user data folder: {err}"),
    })?;

    let cache_dir = effective_dir.clone();
    let callback_slot = RefCell::new(Some(on_complete));
    let handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
            let outcome = match (hr, env) {
                (Ok(()), Some(environment)) => {
                    if !is_private {
                        SHARED_ENVIRONMENTS.with(|cache| {
                            cache
                                .borrow_mut()
                                .insert(cache_dir.clone(), environment.clone());
                        });
                    }
                    Ok(environment)
                }
                (Err(err), _) => Err(format!("CreateCoreWebView2Environment hr error: {err}")),
                _ => Err(String::from("CreateCoreWebView2Environment returned None")),
            };
            if let Some(cb) = callback_slot.borrow_mut().take() {
                cb(outcome);
            }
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

    Ok((EnvironmentAcquireOutcome::Pending, ephemeral_private_dir))
}
