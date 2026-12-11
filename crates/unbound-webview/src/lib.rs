//! `unbound-webview` — Unbound UI 跨平台 WebView 宿主抽象、能力声明与离线测试桩。
//!
//! 本 crate 与具体操作系统及渲染后端解耦，为上游平台宿主（如 Windows `WebView2Host`）
//! 与下游桌面应用提供统一契约：
//! - [`WebViewHost`] trait：导航、双模式热切、鼠标输入转发、静音控制、`CapturePreview` 与 `TrySuspend`；
//! - [`WebViewCapabilities`]：声明式能力集合；
//! - [`WebViewRuntimeAvailability`] 与 [`detect_runtime_availability`]：运行时探测与优雅降级；
//! - [`ProcessFailureBreaker`]：连续 3 次 `ProcessFailed` 自动熔断状态机；
//! - [`MockWebViewHost`]（`mock` feature 默认开启）：零外部依赖、全平台确定性离线测试桩。

pub mod error;
pub mod host;
#[cfg(feature = "mock")]
pub mod mock;
#[cfg(feature = "mock")]
mod png_encode;
pub mod types;

pub use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
pub use crate::host::WebViewHost;
#[cfg(feature = "mock")]
pub use crate::mock::{MockWebViewHost, ScriptedNavigationOutcome};
pub use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewLifecycleState, WebViewModifiers, WebViewMouseButton, WebViewMouseEvent,
    WebViewPreviewPng, WebViewRenderMode, WebViewRuntimeAvailability, WebViewViewport,
};

/// 探测当前操作系统平台上的真实 WebView 运行时可用性。
///
/// - 非 Windows 平台当前稳定返回 [`WebViewRuntimeAvailability::UnsupportedPlatform`]；
/// - Windows 平台在未接入或未检测到 Evergreen WebView2 Runtime 时安全返回
///   [`WebViewRuntimeAvailability::MissingRuntime`]，绝不触发 panic。
#[must_use]
pub fn detect_runtime_availability() -> WebViewRuntimeAvailability {
    #[cfg(not(target_os = "windows"))]
    {
        WebViewRuntimeAvailability::UnsupportedPlatform
    }

    #[cfg(target_os = "windows")]
    {
        // Windows 真实 WebView2 Runtime 版本探测由 #1232 在 `webview2` 特性下接入。
        WebViewRuntimeAvailability::MissingRuntime
    }
}
