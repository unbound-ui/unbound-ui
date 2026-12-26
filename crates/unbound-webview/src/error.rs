use std::fmt;

use crate::types::{ProcessFailureKind, WebViewRenderMode};

pub const DEFAULT_PROCESS_FAILURE_THRESHOLD: u32 = 3;

pub type WebViewResult<T> = Result<T, WebViewError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewError {
    UnsupportedPlatform,
    MissingRuntime,
    ThreadApartmentMismatch {
        reason: String,
    },
    GraphicsCaptureUnavailable {
        reason: String,
    },
    InvalidViewport {
        width: u32,
        height: u32,
    },
    InvalidUrl {
        url: String,
        reason: String,
    },
    InvalidVirtualHost {
        host_name: String,
        reason: String,
    },
    UnsupportedCapability {
        capability: &'static str,
    },
    RenderModeSwitchFailed {
        current: WebViewRenderMode,
        target: WebViewRenderMode,
        rolled_back: bool,
        reason: String,
    },
    SuspendFailed {
        reason: String,
    },
    CapturePreviewFailed {
        reason: String,
    },
    InputRejected {
        reason: String,
    },
    CircuitBroken {
        consecutive_failures: u32,
    },
    HostClosed,
    BackendFailure {
        reason: String,
    },
}

impl fmt::Display for WebViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedPlatform => {
                f.write_str("webview host is unsupported on this platform")
            }
            Self::MissingRuntime => f.write_str("required webview runtime is missing"),
            Self::ThreadApartmentMismatch { reason } => {
                write!(f, "webview thread apartment mismatch: {reason}")
            }
            Self::GraphicsCaptureUnavailable { reason } => {
                write!(f, "webview graphics capture unavailable: {reason}")
            }
            Self::InvalidViewport { width, height } => {
                write!(f, "invalid webview viewport dimensions: {width}x{height}")
            }
            Self::InvalidUrl { url, reason } => {
                write!(f, "invalid webview url '{url}': {reason}")
            }
            Self::InvalidVirtualHost { host_name, reason } => {
                write!(f, "invalid webview virtual host '{host_name}': {reason}")
            }
            Self::UnsupportedCapability { capability } => {
                write!(f, "webview host does not support capability: {capability}")
            }
            Self::RenderModeSwitchFailed {
                current,
                target,
                rolled_back,
                reason,
            } => write!(
                f,
                "failed to switch webview render mode from {current} to {target} (rolled_back={rolled_back}): {reason}"
            ),
            Self::SuspendFailed { reason } => {
                write!(f, "webview suspend operation failed: {reason}")
            }
            Self::CapturePreviewFailed { reason } => {
                write!(f, "webview preview capture failed: {reason}")
            }
            Self::InputRejected { reason } => write!(f, "webview input rejected: {reason}"),
            Self::CircuitBroken {
                consecutive_failures,
            } => write!(
                f,
                "webview host circuit breaker tripped after {consecutive_failures} consecutive process failures"
            ),
            Self::HostClosed => f.write_str("webview host has already been closed"),
            Self::BackendFailure { reason } => write!(f, "webview backend failure: {reason}"),
        }
    }
}

impl std::error::Error for WebViewError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFailureDecision {
    Recover { consecutive_failures: u32 },
    TripCircuitBreaker { consecutive_failures: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessFailureBreaker {
    threshold: u32,
    consecutive_failures: u32,
    tripped: bool,
    last_failure_kind: Option<ProcessFailureKind>,
}

impl Default for ProcessFailureBreaker {
    fn default() -> Self {
        Self::new(DEFAULT_PROCESS_FAILURE_THRESHOLD)
    }
}

impl ProcessFailureBreaker {
    #[must_use]
    pub const fn new(threshold: u32) -> Self {
        let normalized = if threshold == 0 { 1 } else { threshold };
        Self {
            threshold: normalized,
            consecutive_failures: 0,
            tripped: false,
            last_failure_kind: None,
        }
    }

    #[must_use]
    pub const fn threshold(&self) -> u32 {
        self.threshold
    }

    #[must_use]
    pub const fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    #[must_use]
    pub const fn is_tripped(&self) -> bool {
        self.tripped
    }

    #[must_use]
    pub const fn last_failure_kind(&self) -> Option<ProcessFailureKind> {
        self.last_failure_kind
    }

    pub fn record_failure(&mut self, kind: ProcessFailureKind) -> ProcessFailureDecision {
        self.last_failure_kind = Some(kind);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.tripped || self.consecutive_failures >= self.threshold {
            self.tripped = true;
            ProcessFailureDecision::TripCircuitBreaker {
                consecutive_failures: self.consecutive_failures,
            }
        } else {
            ProcessFailureDecision::Recover {
                consecutive_failures: self.consecutive_failures,
            }
        }
    }

    pub fn record_healthy_activity(&mut self) {
        if !self.tripped {
            self.consecutive_failures = 0;
        }
    }
}
