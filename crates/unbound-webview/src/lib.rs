//! `unbound-webview` — Unbound UI 跨平台 WebView 宿主抽象、能力声明、离线测试桩与 Windows WebView2 双模式宿主。
//!
//! 本 crate 与具体操作系统及渲染后端解耦，为上游平台宿主（如 Windows `WebView2Host`）
//! 与下游桌面应用提供统一契约：
//! - [`WebViewHost`] trait：非阻塞异步状态机、导航与内存 HTML、虚拟主机映射、双模式热切、
//!   鼠标与键盘输入转发、静音控制、事件化 `CapturePreview` 与 `TrySuspend`；
//! - [`WebViewCapabilities`]：声明式能力集合；
//! - [`WebViewRuntimeAvailability`] 与 [`detect_runtime_availability`]：运行时探测与优雅降级；
//! - [`ProcessFailureBreaker`]：连续 3 次 `ProcessFailed` 自动熔断状态机；
//! - [`MockWebViewHost`]（`mock` feature 默认开启）：零外部依赖、全平台确定性离线测试桩；
//! - `WebView2Host`（Windows + `webview2` feature）：单 `CompositionController` + WGC + 零重载热切非阻塞宿主。

pub mod capture_policy;
pub mod error;
pub mod host;
#[cfg(feature = "mock")]
pub mod mock;
#[cfg(feature = "mock")]
mod png_encode;
pub mod types;
pub(crate) mod validation;
#[cfg(all(target_os = "windows", feature = "webview2"))]
pub mod webview2;

pub use crate::capture_policy::{
    CAPTURE_RECOVERY_SNAPSHOT_JS, CaptureReadbackPolicy, CaptureTierDecision,
    DXGI_ERROR_DEVICE_REMOVED_HR, DXGI_ERROR_DEVICE_RESET_HR, L1InteropEligibility,
    OffscreenCaptureTier, PageRecoverySnapshot, SharedTextureExportInfo, is_device_removed_hresult,
    select_offscreen_capture_tier,
};
pub use crate::error::{
    DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker, ProcessFailureDecision, WebViewError,
    WebViewResult,
};
pub use crate::host::WebViewHost;
#[cfg(feature = "mock")]
pub use crate::mock::{MockWebViewHost, ScriptedNavigationOutcome};
pub use crate::types::{
    ProcessFailureKind, WebViewCapabilities, WebViewCreateOptions, WebViewEvent, WebViewFrame,
    WebViewHostResourceAccessKind, WebViewKeyEvent, WebViewLifecycleState, WebViewModifiers,
    WebViewMouseButton, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode,
    WebViewRuntimeAvailability, WebViewViewport, WebViewWakeCallback, classify_focus_escape_key,
};
#[cfg(all(target_os = "windows", feature = "webview2"))]
pub use crate::webview2::{
    SharedTextureLease, WebView2Host, WebView2HostConfig, detect_webview2_runtime_availability,
};

/// 探测当前操作系统平台上的真实 WebView 运行时可用性。
///
/// - 非 Windows 平台当前稳定返回 [`WebViewRuntimeAvailability::UnsupportedPlatform`]；
/// - Windows 平台启用 `webview2` 特性时调用 `GetAvailableCoreWebView2BrowserVersionString` 执行轻量探测，
///   缺失运行时或未启用 `webview2` 特性时安全返回 [`WebViewRuntimeAvailability::MissingRuntime`]，绝不 panic。
#[must_use]
pub fn detect_runtime_availability() -> WebViewRuntimeAvailability {
    #[cfg(not(target_os = "windows"))]
    {
        WebViewRuntimeAvailability::UnsupportedPlatform
    }

    #[cfg(all(target_os = "windows", feature = "webview2"))]
    {
        crate::webview2::detect_webview2_runtime_availability()
    }

    #[cfg(all(target_os = "windows", not(feature = "webview2")))]
    {
        WebViewRuntimeAvailability::MissingRuntime
    }
}
