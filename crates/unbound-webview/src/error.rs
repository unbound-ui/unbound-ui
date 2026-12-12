//! 统一的 WebView 错误类型与连续崩溃熔断状态机。

use std::fmt;

use crate::types::{ProcessFailureKind, WebViewRenderMode};

/// 默认连续 `ProcessFailed` 熔断阈值（连续 3 次进入熔断终态）。
pub const DEFAULT_PROCESS_FAILURE_THRESHOLD: u32 = 3;

/// WebView 操作统一返回结果别名。
pub type WebViewResult<T> = Result<T, WebViewError>;

/// 平台无关的 WebView 宿主错误契约。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewError {
    /// 当前操作系统平台不支持真实 WebView 后端。
    UnsupportedPlatform,
    /// 当前平台缺少必需的 WebView 运行时。
    MissingRuntime,
    /// 当前线程 COM / WinRT 套间模型不兼容（如在 MTA 线程创建需要 STA 的 WebView 宿主）。
    ThreadApartmentMismatch {
        /// 具体套间冲突诊断信息。
        reason: String,
    },
    /// 系统不支持或无法启动离屏图形捕获（如 WGC 不可用）。
    GraphicsCaptureUnavailable {
        /// 不可用诊断原因。
        reason: String,
    },
    /// 视口尺寸或缩放因子非法。
    InvalidViewport {
        /// 非法宽度。
        width: u32,
        /// 非法高度。
        height: u32,
    },
    /// 导航 URL 非法或为空。
    InvalidUrl {
        /// 传入的原始 URL 字符串。
        url: String,
        /// 校验失败原因。
        reason: String,
    },
    /// 虚拟主机名或映射目录非法。
    InvalidVirtualHost {
        /// 传入的虚拟主机名。
        host_name: String,
        /// 校验失败原因。
        reason: String,
    },
    /// 宿主能力集合不支持请求的操作。
    UnsupportedCapability {
        /// 缺失的能力名称标识。
        capability: &'static str,
    },
    /// 渲染模式热切失败（契约要求失败时优先回滚原模式）。
    RenderModeSwitchFailed {
        /// 当前仍生效的渲染模式。
        current: WebViewRenderMode,
        /// 尝试切换的目标模式。
        target: WebViewRenderMode,
        /// 是否已安全回滚至切换前模式。
        rolled_back: bool,
        /// 失败原因描述。
        reason: String,
    },
    /// 休眠（`TrySuspend`）或恢复失败。
    SuspendFailed {
        /// 失败原因描述。
        reason: String,
    },
    /// 静态截屏（`CapturePreview`）失败。
    CapturePreviewFailed {
        /// 失败原因描述。
        reason: String,
    },
    /// 鼠标或键盘输入事件转发被拒绝。
    InputRejected {
        /// 拒绝原因描述。
        reason: String,
    },
    /// 宿主已因连续崩溃触发熔断终态，禁止继续交互。
    CircuitBroken {
        /// 触发熔断时的连续崩溃计数。
        consecutive_failures: u32,
    },
    /// 宿主已关闭。
    HostClosed,
    /// 底层平台后端发生未归类错误。
    BackendFailure {
        /// 错误详情。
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

/// 单次 `ProcessFailed` 记录后的熔断判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFailureDecision {
    /// 尚未达到熔断阈值，宿主应执行自动恢复。
    Recover {
        /// 当前连续崩溃次数。
        consecutive_failures: u32,
    },
    /// 已达到熔断阈值，宿主进入不可隐式恢复的 `CircuitBroken` 终态。
    TripCircuitBreaker {
        /// 触发熔断的连续崩溃次数。
        consecutive_failures: u32,
    },
}

/// 连续 `ProcessFailed` 熔断器。
///
/// 供 `MockWebViewHost` 与各平台真实宿主共享同一套熔断计数语义：
/// - 连续失败达到 `threshold`（默认 3 次）后永久进入熔断终态；
/// - 未熔断前的一次健康导航或稳定活动可将连续计数归零；
/// - 一旦熔断，后续健康活动调用不会隐式解除熔断，必须由上层重建宿主或展示降级卡。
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
    /// 创建指定阈值的熔断器（阈值至少为 1）。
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

    /// 返回配置的熔断阈值。
    #[must_use]
    pub const fn threshold(&self) -> u32 {
        self.threshold
    }

    /// 返回当前连续崩溃次数。
    #[must_use]
    pub const fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// 返回是否已进入熔断终态。
    #[must_use]
    pub const fn is_tripped(&self) -> bool {
        self.tripped
    }

    /// 返回最近一次记录的进程失败分类。
    #[must_use]
    pub const fn last_failure_kind(&self) -> Option<ProcessFailureKind> {
        self.last_failure_kind
    }

    /// 记录一次 `ProcessFailed`，返回自动恢复或触发熔断的裁决。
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

    /// 记录一次健康完成活动（如页面导航成功），未熔断时清零连续崩溃计数。
    pub fn record_healthy_activity(&mut self) {
        if !self.tripped {
            self.consecutive_failures = 0;
        }
    }
}
