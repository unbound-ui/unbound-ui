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
