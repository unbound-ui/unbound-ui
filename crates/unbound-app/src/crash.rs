//! Opt-in 崩溃诊断报告与纯内存面包屑工具箱（ADR-0068）。
//!
//! 本模块默认不劫持进程全局 panic hook，也不执行任何隐式磁盘 I/O（遵守 ADR-0062）。
//! 宿主应用可在 `main()` 入口显式调用 [`install_panic_hook`]，以便在发生 Rust panic 时：
//!
//! 1. 强制捕获完整调用栈、panic 现场、运行环境/GPU 摘要及最近帧内存面包屑；
//! 2. 始终向 `stderr` 输出可直接粘贴至 Issue 的结构化 Markdown 诊断报告；
//! 3. 在交互桌面模式下弹出操作系统原生崩溃对话框（不依赖已可能损坏的自绘/Vulkan 管线），
//!    用户确认后一键将完整报告复制到系统剪贴板；
//! 4. 通过 [`CrashReportConfig::on_report`] 回调允许宿主应用自行决定是否落盘或上报。

use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use unbound_platform::{ClipboardProvider, SystemClipboard, show_native_crash_dialog};

pub use unbound_platform::crash_guard::{
    CrashContextSnapshot, CrashDiagnosticSummaryFn, CrashGuardConfig, CrashGuardStatus,
    CrashNotifyFn, CrashReentrancyGate, CrashSignalSource, DEFAULT_DUMP_THREAD_STACK_BYTES,
    DEFAULT_THREAD_STACK_GUARANTEE_BYTES, crash_guard_status,
    ensure_default_thread_stack_guarantee, ensure_thread_stack_guarantee, install_crash_guard,
    last_crash_snapshot, posix_signal_name, set_crash_diagnostic_writer,
};

/// 纯内存崩溃面包屑环形缓冲区的最大条目数。
pub const MAX_CRASH_BREADCRUMBS: usize = 32;

/// 弹窗摘要中 panic 消息的最大字符数，防止超长消息撑破原生对话框。
const MAX_DIALOG_MESSAGE_CHARS: usize = 360;

/// 单条纯内存崩溃面包屑记录。
///
/// 严禁写入用户输入文本、剪贴板原文、本地文件路径或环境变量等敏感信息，
/// 仅记录帧号、运行时阶段与静态/数值诊断标签。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashBreadcrumb {
    /// 关联的帧号。
    pub frame: u64,
    /// 运行时执行阶段标识（如 `"view"`、`"layout"`、`"paint"`、`"input"`）。
    pub phase: &'static str,
    /// 脱敏后的轻量数值或静态语义摘要（如 `"viewport=1280x720"`、`"nodes=142"`）。
    pub detail: String,
}

/// 固定容量的纯内存崩溃面包屑环形缓冲区。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashBreadcrumbRing {
    capacity: usize,
    entries: VecDeque<CrashBreadcrumb>,
}

impl CrashBreadcrumbRing {
    /// 创建指定容量的环形缓冲区（容量至少为 1）。
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    /// 追加一条面包屑；超过容量上限时淘汰最旧记录。
    pub fn push(&mut self, entry: CrashBreadcrumb) {
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// 返回按时间先后顺序排列的只读快照副本。
    #[must_use]
    pub fn snapshot(&self) -> Vec<CrashBreadcrumb> {
        self.entries.iter().cloned().collect()
    }

    /// 清空全部面包屑。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// 当前已记录的条目数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 缓冲区是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 运行期注入的环境与图形适配器摘要（纯内存只读元数据）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeMetadata {
    /// 渲染后端名称（如 `"Vulkan"`）。
    pub gpu_backend: Option<String>,
    /// 图形适配器名称（如 `"NVIDIA GeForce RTX 5070"`）。
    pub gpu_adapter: Option<String>,
    /// 宿主补充的静态运行模式或标签（严禁含用户隐私/路径）。
    pub extra: Option<String>,
}

/// 结构化崩溃诊断报告（ADR-0068）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanicReport {
    /// 宿主应用名称。
    pub app_name: String,
    /// 宿主应用版本号。
    pub app_version: String,
    /// `unbound-ui` 框架版本号。
    pub framework_version: String,
    /// 操作系统标识。
    pub os: String,
    /// CPU 架构标识。
    pub arch: String,
    /// 发生 panic 的线程名。
    pub thread_name: String,
    /// Panic 源码位置（`file:line:col`）。
    pub location: String,
    /// Panic 负载文本。
    pub message: String,
    /// Unix 秒级 UTC 时间戳。
    pub timestamp_unix_secs: u64,
    /// 运行期元数据摘要。
    pub runtime: RuntimeMetadata,
    /// 最近记录的崩溃面包屑。
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    /// 强制捕获的调用栈文本。
    pub backtrace: String,
    /// 可选的问题反馈链接（如 GitHub Issue 创建页）。
    pub issue_url: Option<String>,
}

impl PanicReport {
    /// 格式化为可直接粘贴至 GitHub Issue 的结构化 Markdown 报告。
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(2048);
        let _ = writeln!(out, "# Crash Diagnostic Report");
        let _ = writeln!(out);
        let _ = writeln!(out, "- **App**: {} ({})", self.app_name, self.app_version);
        let _ = writeln!(
            out,
            "- **Framework**: unbound-ui {}",
            self.framework_version
        );
        let _ = writeln!(out, "- **Platform**: {} / {}", self.os, self.arch);
        let _ = writeln!(out, "- **Thread**: {}", self.thread_name);
        let _ = writeln!(out, "- **Location**: `{}`", self.location);
        let _ = writeln!(
            out,
            "- **Timestamp (Unix UTC)**: {}",
            self.timestamp_unix_secs
        );
        if let Some(backend) = self.runtime.gpu_backend.as_deref() {
            let _ = writeln!(out, "- **GPU Backend**: {backend}");
        }
        if let Some(adapter) = self.runtime.gpu_adapter.as_deref() {
            let _ = writeln!(out, "- **GPU Adapter**: {adapter}");
        }
        if let Some(extra) = self.runtime.extra.as_deref() {
            let _ = writeln!(out, "- **Runtime Tag**: {extra}");
        }
        if let Some(url) = self.issue_url.as_deref() {
            let _ = writeln!(out, "- **Report Issue**: {url}");
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Panic Message");
        let _ = writeln!(out);
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.message);
        let _ = writeln!(out, "```");

        if !self.breadcrumbs.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Recent Breadcrumbs ({})", self.breadcrumbs.len());
            let _ = writeln!(out);
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame={} phase={} {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Backtrace");
        let _ = writeln!(out);
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.backtrace.trim_end());
        let _ = writeln!(out, "```");
        out
    }

    /// 生成适合原生崩溃对话框展示的精简摘要文本。
    #[must_use]
    pub fn dialog_summary(&self) -> String {
        let truncated_msg = truncate_chars(&self.message, MAX_DIALOG_MESSAGE_CHARS);
        let mut out = String::with_capacity(512);
        let _ = writeln!(
            out,
            "{} ({}) encountered an unexpected error and needs to close.",
            self.app_name, self.app_version
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "Location: {}", self.location);
        let _ = writeln!(out, "Reason: {truncated_msg}");
        let _ = writeln!(out);
        let _ = write!(
            out,
            "Copy the full diagnostic report (including backtrace and recent UI breadcrumbs) to the clipboard so you can paste it into a bug report?"
        );
        if let Some(url) = self.issue_url.as_deref() {
            let _ = write!(out, "\n\nIssue tracker: {url}");
        }
        out
    }
}

/// 宿主自定义崩溃报告回调类型（用于按需落盘或接入外部遥测）。
pub type CrashReportCallback = Arc<dyn Fn(&PanicReport) + Send + Sync>;

/// Opt-in 崩溃诊断钩子配置。
#[derive(Clone)]
pub struct CrashReportConfig {
    /// 宿主应用名称。
    pub app_name: String,
    /// 宿主应用版本。
    pub app_version: String,
    /// 是否在交互桌面模式下弹出操作系统原生崩溃对话框。
    pub interactive_dialog: bool,
    /// 是否允许在用户确认（或非 Windows 交互环境）时将完整 Markdown 报告写入剪贴板。
    pub copy_to_clipboard: bool,
    /// 可选的问题反馈地址（显示在报告与弹窗摘要中）。
    pub issue_url: Option<String>,
    /// 可选的宿主回调（框架层严禁隐式写盘，由宿主自行决定是否落盘）。
    pub on_report: Option<CrashReportCallback>,
}

impl CrashReportConfig {
    /// 创建默认配置：交互弹窗与剪贴板复制均开启（在 CI / 测试 / 无头环境下仍会自动静默）。
    #[must_use]
    pub fn new(app_name: impl Into<String>, app_version: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: app_version.into(),
            interactive_dialog: true,
            copy_to_clipboard: true,
            issue_url: None,
            on_report: None,
        }
    }

    /// 设置是否允许在交互桌面环境下弹出原生崩溃对话框。
    #[must_use]
    pub fn with_interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = enabled;
        self
    }

    /// 设置是否允许将完整诊断报告写入剪贴板。
    #[must_use]
    pub fn with_copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = enabled;
        self
    }

    /// 设置问题反馈地址。
    #[must_use]
    pub fn with_issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    /// 挂载宿主自定义崩溃报告回调。
    #[must_use]
    pub fn with_on_report(mut self, callback: CrashReportCallback) -> Self {
        self.on_report = Some(callback);
        self
    }
}

static BREADCRUMBS: OnceLock<Mutex<CrashBreadcrumbRing>> = OnceLock::new();
static RUNTIME_META: OnceLock<Mutex<RuntimeMetadata>> = OnceLock::new();
static IN_PANIC_HOOK: AtomicBool = AtomicBool::new(false);

fn breadcrumb_store() -> &'static Mutex<CrashBreadcrumbRing> {
    BREADCRUMBS
        .get_or_init(|| Mutex::new(CrashBreadcrumbRing::with_capacity(MAX_CRASH_BREADCRUMBS)))
}

fn runtime_meta_store() -> &'static Mutex<RuntimeMetadata> {
    RUNTIME_META.get_or_init(|| Mutex::new(RuntimeMetadata::default()))
}

/// 写入一条轻量纯内存崩溃面包屑。
///
/// 若锁已被先前的 panic 污染，会安全恢复内部缓冲区继续记录，绝不触发二次 panic。
pub fn record_breadcrumb(frame: u64, phase: &'static str, detail: impl Into<String>) {
    let mut ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.push(CrashBreadcrumb {
        frame,
        phase,
        detail: detail.into(),
    });
}

/// 读取当前纯内存崩溃面包屑快照。
#[must_use]
pub fn recent_breadcrumbs() -> Vec<CrashBreadcrumb> {
    let ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.snapshot()
}

/// 清空全局纯内存崩溃面包屑（主要用于测试隔离）。
pub fn clear_breadcrumbs() {
    let mut ring = breadcrumb_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ring.clear();
}

/// 基于渲染后端、图形适配器名称与 RTSS 隐式层加载状态构造 [`RuntimeMetadata`]。
#[must_use]
pub fn build_gpu_runtime_metadata(
    gpu_backend: impl Into<String>,
    gpu_adapter: impl Into<String>,
    rtss_layer_loaded: bool,
) -> RuntimeMetadata {
    RuntimeMetadata {
        gpu_backend: Some(gpu_backend.into()),
        gpu_adapter: Some(gpu_adapter.into()),
        extra: Some(format!("rtss_layer_loaded={rtss_layer_loaded}")),
    }
}

/// 更新运行期环境与 GPU 元数据摘要。
pub fn set_runtime_metadata(metadata: RuntimeMetadata) {
    GLOBAL_FLIGHT_RECORDER.set_gpu_metadata(
        metadata.gpu_backend.as_deref().unwrap_or(""),
        metadata.gpu_adapter.as_deref().unwrap_or(""),
    );
    let mut guard = runtime_meta_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = metadata;
}

/// 读取当前运行期元数据摘要。
#[must_use]
pub fn runtime_metadata() -> RuntimeMetadata {
    runtime_meta_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// 检测当前进程是否处于 CI、测试或显式无头环境中。
#[must_use]
pub fn is_headless_or_ci_env() -> bool {
    if cfg!(test) {
        return true;
    }
    env_flag_set("CI") || env_flag_set("NEXTEST") || crate::launch::is_headless_requested()
}

/// 判断是否应展示原生崩溃对话框（纯逻辑函数，便于单测覆盖）。
#[must_use]
pub const fn should_show_dialog(interactive_dialog: bool, headless_or_ci: bool) -> bool {
    interactive_dialog && !headless_or_ci
}

fn env_flag_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|val| !val.is_empty() && val != "0" && val != "false")
}

/// 默认 GPU 恢复熔断连续失败阈值（ADR-0069）。
pub const DEFAULT_GPU_RECOVERY_MAX_FAILURES: u32 = 3;

/// 默认 GPU 恢复熔断统计时间窗（秒，ADR-0069）。
pub const DEFAULT_GPU_RECOVERY_WINDOW_SECS: u64 = 15;

/// 非 Panic 运行期故障类别（ADR-0069）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeFaultKind {
    /// 共享或单窗 GPU 设备连续丢失并在恢复熔断后终止重试。
    GpuDeviceLostCircuitBreaker {
        /// 当前统计窗内连续发生的设备丢失或恢复失败次数。
        consecutive_failures: u32,
    },
    /// 声明式视图错误边界捕获的局部子树 Panic（已事务回滚并降级渲染，未影响宿主进程存活）。
    ViewPanic {
        /// 触发故障的视图错误边界稳定键。
        boundary_key: u64,
    },
    /// 其他不可恢复的框架或宿主运行期故障。
    Custom {
        /// 静态故障类别标识符。
        kind: &'static str,
    },
}

impl RuntimeFaultKind {
    /// 返回简短可读的故障类别标签。
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::GpuDeviceLostCircuitBreaker { .. } => "GpuDeviceLostCircuitBreaker",
            Self::ViewPanic { .. } => "ViewPanic",
            Self::Custom { kind } => kind,
        }
    }
}

/// 非 Panic 运行期故障诊断报告（ADR-0069）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeFaultReport {
    /// 宿主应用名称。
    pub app_name: String,
    /// 宿主应用版本号。
    pub app_version: String,
    /// `unbound-ui` 框架版本号。
    pub framework_version: String,
    /// 操作系统标识。
    pub os: String,
    /// CPU 架构标识。
    pub arch: String,
    /// 触发故障的线程名。
    pub thread_name: String,
    /// 故障类别。
    pub fault_kind: RuntimeFaultKind,
    /// 面向诊断的简明故障摘要。
    pub summary: String,
    /// 技术细节（如 `VK_ERROR_DEVICE_LOST` 或底层恢复错误信息）。
    pub detail: String,
    /// UTC Unix 秒级时间戳。
    pub timestamp_unix_secs: u64,
    /// 运行环境与 GPU 摘要。
    pub runtime: RuntimeMetadata,
    /// 故障发生前的最近帧内存面包屑。
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    /// 可选的问题反馈地址。
    pub issue_url: Option<String>,
}

impl RuntimeFaultReport {
    /// 将运行期故障报告渲染为可直接粘贴至 Issue 的结构化 Markdown 文本。
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Runtime Fault Diagnostic Report");
        let _ = writeln!(out);
        let _ = writeln!(out, "- **App**: {} ({})", self.app_name, self.app_version);
        let _ = writeln!(
            out,
            "- **Framework**: unbound-ui {}",
            self.framework_version
        );
        let _ = writeln!(out, "- **OS / Arch**: {} / {}", self.os, self.arch);
        let _ = writeln!(out, "- **Thread**: {}", self.thread_name);
        let _ = writeln!(out, "- **Timestamp (UTC)**: {}", self.timestamp_unix_secs);
        let _ = writeln!(out, "- **Fault Kind**: `{}`", self.fault_kind.label());
        if let Some(ref url) = self.issue_url {
            let _ = writeln!(out, "- **Issue Tracker**: {url}");
        }

        let _ = writeln!(out);
        let _ = writeln!(out, "## Fault Summary");
        let _ = writeln!(out, "```text");
        let _ = writeln!(out, "{}", self.summary);
        if !self.detail.is_empty() {
            let _ = writeln!(out, "Detail: {}", self.detail);
        }
        let _ = writeln!(out, "```");

        let _ = writeln!(out);
        let _ = writeln!(out, "## Runtime Environment");
        let _ = writeln!(
            out,
            "- **GPU Backend**: {}",
            self.runtime.gpu_backend.as_deref().unwrap_or("unknown")
        );
        let _ = writeln!(
            out,
            "- **GPU Adapter**: {}",
            self.runtime.gpu_adapter.as_deref().unwrap_or("unknown")
        );
        if let Some(ref extra) = self.runtime.extra {
            let _ = writeln!(out, "- **Mode**: {extra}");
        }

        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "## Recent Breadcrumbs (last {})",
            self.breadcrumbs.len()
        );
        if self.breadcrumbs.is_empty() {
            let _ = writeln!(out, "_No breadcrumbs recorded._");
        } else {
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame `{}` [{}]: {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }
        out
    }

    /// 生成原生对话框使用的简明正文。
    #[must_use]
    pub fn dialog_summary(&self) -> String {
        let summary_preview = truncate_chars(&self.summary, MAX_DIALOG_MESSAGE_CHARS);
        let mut text = format!(
            "{} encountered a non-recoverable runtime fault and needs to close.\n\nFault: {} ({})\nSummary: {}",
            self.app_name,
            self.fault_kind.label(),
            self.detail,
            summary_preview
        );
        if let Some(ref url) = self.issue_url {
            let _ = write!(text, "\n\nReport to: {url}");
        }
        text.push_str(
            "\n\nClick OK to copy the diagnostic report (no personal files included) to your clipboard.",
        );
        text
    }
}

/// 运行期故障报告回调类型（ADR-0069）。
pub type RuntimeFaultCallback = Arc<dyn Fn(&RuntimeFaultReport) + Send + Sync + 'static>;

/// 非 Panic 运行期故障报告器配置（ADR-0069）。
#[derive(Clone)]
pub struct RuntimeFaultConfig {
    /// 宿主应用名称。
    pub app_name: String,
    /// 宿主应用版本号。
    pub app_version: String,
    /// 是否在交互桌面模式下弹出原生故障提示对话框。
    pub interactive_dialog: bool,
    /// 用户确认对话框后是否自动写入系统剪贴板。
    pub copy_to_clipboard: bool,
    /// 可选的问题反馈链接。
    pub issue_url: Option<String>,
    /// 可选宿主回调（由宿主自行决定落盘或上报，框架自身不写盘）。
    pub on_fault: Option<RuntimeFaultCallback>,
}

impl std::fmt::Debug for RuntimeFaultConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeFaultConfig")
            .field("app_name", &self.app_name)
            .field("app_version", &self.app_version)
            .field("interactive_dialog", &self.interactive_dialog)
            .field("copy_to_clipboard", &self.copy_to_clipboard)
            .field("issue_url", &self.issue_url)
            .field("on_fault", &self.on_fault.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl RuntimeFaultConfig {
    /// 创建默认开启交互原生提示与剪贴板复制的运行期故障配置。
    #[must_use]
    pub fn new(app_name: impl Into<String>, app_version: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: app_version.into(),
            interactive_dialog: true,
            copy_to_clipboard: true,
            issue_url: None,
            on_fault: None,
        }
    }

    /// 设置是否允许在交互桌面模式下弹出原生故障对话框。
    #[must_use]
    pub fn with_interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = enabled;
        self
    }

    /// 设置确认对话框后是否自动复制到系统剪贴板。
    #[must_use]
    pub fn with_copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = enabled;
        self
    }

    /// 设置可选的 Issue 反馈页面地址。
    #[must_use]
    pub fn with_issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    /// 注册运行期故障报告回调，由宿主决定是否持久化或上报。
    #[must_use]
    pub fn with_on_fault(mut self, callback: RuntimeFaultCallback) -> Self {
        self.on_fault = Some(callback);
        self
    }
}

static RUNTIME_FAULT_CONFIG: OnceLock<Mutex<Option<RuntimeFaultConfig>>> = OnceLock::new();
static IN_RUNTIME_FAULT_HANDLER: AtomicBool = AtomicBool::new(false);

fn runtime_fault_slot() -> &'static Mutex<Option<RuntimeFaultConfig>> {
    RUNTIME_FAULT_CONFIG.get_or_init(|| Mutex::new(None))
}

/// 注册 Opt-in 非 Panic 运行期故障处理器（ADR-0069）。
pub fn install_runtime_fault_handler(config: RuntimeFaultConfig) {
    if let Ok(mut guard) = runtime_fault_slot().lock() {
        *guard = Some(config);
    }
}

/// 触发结构化非 Panic 运行期故障报告（ADR-0069）。
///
/// 始终向 `stderr` 输出脱敏 Markdown 报告；若宿主已调用
/// [`install_runtime_fault_handler`]，则同时触发 `on_fault` 回调并在交互模式下弹出原生提示框。
pub fn report_runtime_fault(
    fault_kind: RuntimeFaultKind,
    summary: impl Into<String>,
    detail: impl Into<String>,
) -> RuntimeFaultReport {
    let config = runtime_fault_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let (app_name, app_version, interactive_dialog, copy_to_clipboard, issue_url, on_fault) =
        match config {
            Some(cfg) => (
                cfg.app_name,
                cfg.app_version,
                cfg.interactive_dialog,
                cfg.copy_to_clipboard,
                cfg.issue_url,
                cfg.on_fault,
            ),
            None => (
                "unbound-app".to_string(),
                env!("CARGO_PKG_VERSION").to_string(),
                false,
                false,
                None,
                None,
            ),
        };

    let thread_name = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_string();
    let timestamp_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_secs());

    let report = RuntimeFaultReport {
        app_name: app_name.clone(),
        app_version,
        framework_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        thread_name,
        fault_kind,
        summary: summary.into(),
        detail: detail.into(),
        timestamp_unix_secs,
        runtime: runtime_metadata(),
        breadcrumbs: recent_breadcrumbs(),
        issue_url,
    };

    if IN_RUNTIME_FAULT_HANDLER
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        eprintln!("nested runtime fault detected; skipping secondary handler");
        return report;
    }
    let _reset = ReentrancyReset(&IN_RUNTIME_FAULT_HANDLER);

    let markdown = report.to_markdown();
    eprintln!("{markdown}");

    if let Some(callback) = on_fault.as_ref() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(&report);
        }));
    }

    let headless_or_ci = is_headless_or_ci_env();
    let is_isolated_view_panic = matches!(report.fault_kind, RuntimeFaultKind::ViewPanic { .. });
    if !is_isolated_view_panic && should_show_dialog(interactive_dialog, headless_or_ci) {
        let title = format!("{app_name} - Graphics Recovery Failed");
        let msg = report.dialog_summary();
        let accepted = show_native_crash_dialog(&title, &msg);
        if accepted && copy_to_clipboard {
            let mut clipboard = SystemClipboard::default();
            let _ = clipboard.write_text(&markdown);
        }
    }

    report
}

/// GPU 设备丢失恢复熔断器（ADR-0069）。
///
/// 触发 `DeviceLost` 恢复后，重置熔断器连续失败计数所需的持续稳定健康帧数。
///
/// 避免“恢复 → 单帧空窗成功清零 → 下一帧周期性毒操作再次 DeviceLost”导致熔断器永远失效。
pub const DEFAULT_GPU_RECOVERY_HEALTHY_FRAMES_TO_RESET: u32 = 60;

/// 在指定时间窗内连续记录多次 `DeviceLost` 或恢复失败达到阈值后触发熔断，
/// 防止渲染循环陷入无限重试与刷屏。
#[derive(Clone, Debug)]
pub struct GpuRecoveryBreaker {
    max_failures: u32,
    window: Duration,
    healthy_frames_to_reset: u32,
    window_start: Option<Instant>,
    consecutive_failures: u32,
    consecutive_healthy_frames: u32,
}

impl Default for GpuRecoveryBreaker {
    fn default() -> Self {
        Self::new(
            DEFAULT_GPU_RECOVERY_MAX_FAILURES,
            Duration::from_secs(DEFAULT_GPU_RECOVERY_WINDOW_SECS),
        )
    }
}

impl GpuRecoveryBreaker {
    /// 创建自定义阈值与统计时间窗的熔断器。
    #[must_use]
    pub fn new(max_failures: u32, window: Duration) -> Self {
        Self {
            max_failures: max_failures.max(1),
            window,
            healthy_frames_to_reset: DEFAULT_GPU_RECOVERY_HEALTHY_FRAMES_TO_RESET,
            window_start: None,
            consecutive_failures: 0,
            consecutive_healthy_frames: 0,
        }
    }

    /// 配置重置连续失败计数所需的连续健康帧数（至少 1 帧）。
    #[must_use]
    pub fn with_healthy_frames_to_reset(mut self, frames: u32) -> Self {
        self.healthy_frames_to_reset = frames.max(1);
        self
    }

    /// 记录一次 `DeviceLost` 或恢复失败；当连续次数达到阈值时返回 `true` 表示熔断。
    pub fn record_failure(&mut self, now: Instant) -> bool {
        self.consecutive_healthy_frames = 0;
        let expired = self
            .window_start
            .is_none_or(|start| now.saturating_duration_since(start) > self.window);
        if expired {
            self.window_start = Some(now);
            self.consecutive_failures = 1;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        }
        self.consecutive_failures >= self.max_failures
    }

    /// 记录一帧健康渲染与呈现；仅在连续稳定呈现达到阈值帧数后重置连续失败计数。
    pub fn record_healthy_frame(&mut self) {
        if self.consecutive_failures == 0 {
            self.consecutive_healthy_frames = 0;
            return;
        }
        self.consecutive_healthy_frames = self.consecutive_healthy_frames.saturating_add(1);
        if self.consecutive_healthy_frames >= self.healthy_frames_to_reset {
            self.window_start = None;
            self.consecutive_failures = 0;
            self.consecutive_healthy_frames = 0;
        }
    }

    /// 返回当前统计窗内的连续失败次数。
    #[must_use]
    pub const fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }
}

pub fn install_panic_hook(config: CrashReportConfig) {
    install_ffi_panic_flight_observer();
    let config = Arc::new(config);
    std::panic::set_hook(Box::new(move |info| {
        handle_panic_with_guard(info, &config);
    }));
}

struct ReentrancyReset<'a>(&'a AtomicBool);

impl Drop for ReentrancyReset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn handle_panic_with_guard(info: &PanicHookInfo<'_>, config: &CrashReportConfig) {
    if IN_PANIC_HOOK
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        eprintln!("nested panic detected inside crash reporter; aborting secondary handling");
        return;
    }
    let _reset = ReentrancyReset(&IN_PANIC_HOOK);

    let report = build_report(info, config);
    let markdown = report.to_markdown();
    eprintln!("{markdown}");

    if let Some(callback) = config.on_report.as_ref() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            callback(&report);
        }));
    }

    let headless_or_ci = is_headless_or_ci_env();
    if should_show_dialog(config.interactive_dialog, headless_or_ci) {
        let title = format!("{} - Unexpected Error", config.app_name);
        let summary = report.dialog_summary();
        let accepted = show_native_crash_dialog(&title, &summary);
        if accepted && config.copy_to_clipboard {
            let mut clipboard = SystemClipboard::default();
            let _ = clipboard.write_text(&markdown);
        }
    } else if !headless_or_ci && config.copy_to_clipboard {
        let mut clipboard = SystemClipboard::default();
        let _ = clipboard.write_text(&markdown);
    }
}

fn build_report(info: &PanicHookInfo<'_>, config: &CrashReportConfig) -> PanicReport {
    let message = extract_panic_message(info);
    let location = info.location().map_or_else(
        || "unknown location".to_string(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    let thread_name = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_string();
    let timestamp_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| dur.as_secs());
    let backtrace = Backtrace::force_capture().to_string();

    PanicReport {
        app_name: config.app_name.clone(),
        app_version: config.app_version.clone(),
        framework_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        thread_name,
        location,
        message,
        timestamp_unix_secs,
        runtime: runtime_metadata(),
        breadcrumbs: recent_breadcrumbs(),
        backtrace,
        issue_url: config.issue_url.clone(),
    }
}

fn extract_panic_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let prefix: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

// ============================================================================
// 无锁帧飞行记录仪（ADR-0137）：固定 `#[repr(C)]` 布局、零堆分配与 Seqlock 原子同步
// ============================================================================

/// 黑匣子快照二进制魔数（ASCII `"UBFR"` 小端编码）。
pub const FLIGHT_RECORDER_MAGIC: u32 = 0x5246_4255;

/// 黑匣子快照二进制结构版本号。
pub const FLIGHT_RECORDER_VERSION: u32 = 1;

/// 黑匣子中 GPU 后端名称固定字节容量。
pub const FLIGHT_GPU_BACKEND_CAP: usize = 32;

/// 黑匣子中 GPU 适配器名称固定字节容量。
pub const FLIGHT_GPU_ADAPTER_CAP: usize = 128;

/// 黑匣子中最近一次 FFI panic 回调名称固定字节容量。
pub const FLIGHT_FFI_CALLBACK_CAP: usize = 64;

/// [`FrameFlightSnapshot`] 固定字节长度（无隐式对齐填充）。
pub const FRAME_FLIGHT_SNAPSHOT_BYTES: usize = 320;

/// 读侧 Seqlock 最大重试次数，确保写线程在致命崩溃中途死亡时读侧绝不死循环。
const MAX_FLIGHT_SNAPSHOT_RETRIES: usize = 32;

/// 帧主循环执行阶段（`#[repr(u8)]` 固定编码，供无锁黑匣子零拷贝记录）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlightFramePhase {
    /// 空闲或尚未进入主循环。
    #[default]
    Idle = 0,
    /// 事件派发与归约阶段。
    Event = 1,
    /// 声明式视图构建阶段。
    View = 2,
    /// 布局求解阶段。
    Layout = 3,
    /// 图元绘制与合成准备阶段。
    Paint = 4,
    /// DevTools 面板或独立窗口发射阶段。
    DevTools = 5,
    /// 交换链重建或图像获取阶段。
    Swapchain = 6,
    /// 交换链图像呈现阶段。
    Present = 7,
}

impl FlightFramePhase {
    /// 返回稳定的 `u8` 判别值。
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 从 `u8` 判别值还原帧阶段枚举；未知值回退为 [`Self::Idle`]。
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Event,
            2 => Self::View,
            3 => Self::Layout,
            4 => Self::Paint,
            5 => Self::DevTools,
            6 => Self::Swapchain,
            7 => Self::Present,
            _ => Self::Idle,
        }
    }

    /// 返回面向诊断报告的静态英文阶段名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Event => "event",
            Self::View => "view",
            Self::Layout => "layout",
            Self::Paint => "paint",
            Self::DevTools => "devtools",
            Self::Swapchain => "swapchain",
            Self::Present => "present",
        }
    }
}

impl core::fmt::Display for FlightFramePhase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 无锁帧飞行记录仪导出的固定布局只读快照（`#[repr(C)]`、`Copy`、零堆分配）。
///
/// 布局不含隐式填充字节，携带魔数、版本与 Seqlock 偶数序列号，供宿主应用直接
/// 按字节写入跨进程共享内存并在崩溃后安全反序列化。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FrameFlightSnapshot {
    /// 固定魔数（[`FLIGHT_RECORDER_MAGIC`]）。
    pub magic: u32,
    /// 布局版本号（[`FLIGHT_RECORDER_VERSION`]）。
    pub version: u32,
    /// Seqlock 序列号（偶数表示一致性快照；奇数表示写侧在写入途中中断）。
    pub seq: u64,
    /// 当前或最近一次进入的帧号。
    pub frame_number: u64,
    /// GPU 阶段面包屑单调切换序号。
    pub gpu_transition_seq: u64,
    /// 进程启动以来拦截到的 FFI 回调 panic 累计次数。
    pub ffi_panic_count: u64,
    /// 操作系统物理显示 DPI 缩放比（`os_scale`）。
    pub os_scale: f32,
    /// 界面逻辑缩放比（`ui_scale`）。
    pub ui_scale: f32,
    /// 生效总缩放比（`effective_scale`，统一钳制至 `[0.5, 4.0]`）。
    pub effective_scale: f32,
    /// 逻辑视口宽度（dp）。
    pub logical_width: f32,
    /// 逻辑视口高度（dp）。
    pub logical_height: f32,
    /// 物理视口宽度（px）。
    pub physical_width: u32,
    /// 物理视口高度（px）。
    pub physical_height: u32,
    /// GPU 交换链物理宽度（px）。
    pub gpu_extent_width: u32,
    /// GPU 交换链物理高度（px）。
    pub gpu_extent_height: u32,
    /// 显式 8 字节对齐保留字段（恒为 0）。
    pub reserved_pad: u32,
    /// 当前帧主循环阶段（[`FlightFramePhase`] 编码）。
    pub frame_phase: u8,
    /// DevTools 是否处于开启状态（`0` 关闭，`1` 开启）。
    pub devtools_open: u8,
    /// DevTools 窗口停靠态（[`unbound_gpu::DevToolsWindowState`] 编码）。
    pub devtools_window_state: u8,
    /// 当前 GPU 阶段面包屑（[`unbound_gpu::GpuPhaseBreadcrumb`] 编码）。
    pub gpu_phase: u8,
    /// 上一 GPU 阶段面包屑（[`unbound_gpu::GpuPhaseBreadcrumb`] 编码）。
    pub gpu_previous_phase: u8,
    /// 显式对齐保留字节（恒为 0）。
    pub reserved0: [u8; 3],
    /// `gpu_backend` 有效 UTF-8 字节长度。
    pub gpu_backend_len: u16,
    /// `gpu_adapter` 有效 UTF-8 字节长度。
    pub gpu_adapter_len: u16,
    /// `last_ffi_callback` 有效 UTF-8 字节长度。
    pub last_ffi_callback_len: u16,
    /// 显式对齐保留字段（恒为 0）。
    pub reserved1: u16,
    /// GPU 后端名称固定 UTF-8 缓冲区（如 `"Vulkan"`）。
    pub gpu_backend: [u8; FLIGHT_GPU_BACKEND_CAP],
    /// GPU 适配器名称固定 UTF-8 缓冲区。
    pub gpu_adapter: [u8; FLIGHT_GPU_ADAPTER_CAP],
    /// 最近一次被拦截的 FFI panic 回调名称固定 UTF-8 缓冲区。
    pub last_ffi_callback: [u8; FLIGHT_FFI_CALLBACK_CAP],
}

const _: () = assert!(core::mem::size_of::<FrameFlightSnapshot>() == FRAME_FLIGHT_SNAPSHOT_BYTES);

impl Default for FrameFlightSnapshot {
    fn default() -> Self {
        Self {
            magic: FLIGHT_RECORDER_MAGIC,
            version: FLIGHT_RECORDER_VERSION,
            seq: 0,
            frame_number: 0,
            gpu_transition_seq: 0,
            ffi_panic_count: 0,
            os_scale: 1.0,
            ui_scale: 1.0,
            effective_scale: 1.0,
            logical_width: 0.0,
            logical_height: 0.0,
            physical_width: 0,
            physical_height: 0,
            gpu_extent_width: 0,
            gpu_extent_height: 0,
            reserved_pad: 0,
            frame_phase: FlightFramePhase::Idle.as_u8(),
            devtools_open: 0,
            devtools_window_state: unbound_gpu::DevToolsWindowState::Closed.as_u8(),
            gpu_phase: unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
            gpu_previous_phase: unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
            reserved0: [0; 3],
            gpu_backend_len: 0,
            gpu_adapter_len: 0,
            last_ffi_callback_len: 0,
            reserved1: 0,
            gpu_backend: [0; FLIGHT_GPU_BACKEND_CAP],
            gpu_adapter: [0; FLIGHT_GPU_ADAPTER_CAP],
            last_ffi_callback: [0; FLIGHT_FFI_CALLBACK_CAP],
        }
    }
}

impl FrameFlightSnapshot {
    /// 校验快照头部魔数、版本号与缓冲区长度边界是否合法。
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.magic == FLIGHT_RECORDER_MAGIC
            && self.version == FLIGHT_RECORDER_VERSION
            && (self.gpu_backend_len as usize) <= FLIGHT_GPU_BACKEND_CAP
            && (self.gpu_adapter_len as usize) <= FLIGHT_GPU_ADAPTER_CAP
            && (self.last_ffi_callback_len as usize) <= FLIGHT_FFI_CALLBACK_CAP
    }

    /// 快照序列号是否为偶数（表示读侧未观测到并发写撕裂）。
    #[must_use]
    pub const fn is_consistent(&self) -> bool {
        self.is_valid() && (self.seq & 1) == 0
    }

    /// 返回解码后的帧主循环阶段。
    #[must_use]
    pub const fn phase(&self) -> FlightFramePhase {
        FlightFramePhase::from_u8(self.frame_phase)
    }

    /// 返回解码后的当前 GPU 阶段面包屑。
    #[must_use]
    pub const fn gpu_phase(&self) -> unbound_gpu::GpuPhaseBreadcrumb {
        unbound_gpu::GpuPhaseBreadcrumb::from_u8(self.gpu_phase)
    }

    /// 返回解码后的上一 GPU 阶段面包屑。
    #[must_use]
    pub const fn gpu_previous_phase(&self) -> unbound_gpu::GpuPhaseBreadcrumb {
        unbound_gpu::GpuPhaseBreadcrumb::from_u8(self.gpu_previous_phase)
    }

    /// 返回解码后的 DevTools 窗口停靠态。
    #[must_use]
    pub const fn devtools_state(&self) -> unbound_gpu::DevToolsWindowState {
        unbound_gpu::DevToolsWindowState::from_u8(self.devtools_window_state)
    }

    /// 返回 DevTools 是否开启。
    #[must_use]
    pub const fn is_devtools_open(&self) -> bool {
        self.devtools_open != 0
    }

    /// 零堆分配返回 GPU 后端名称字符串切片。
    #[must_use]
    pub fn gpu_backend_str(&self) -> &str {
        let len = (self.gpu_backend_len as usize).min(FLIGHT_GPU_BACKEND_CAP);
        core::str::from_utf8(&self.gpu_backend[..len]).unwrap_or("")
    }

    /// 零堆分配返回 GPU 适配器名称字符串切片。
    #[must_use]
    pub fn gpu_adapter_str(&self) -> &str {
        let len = (self.gpu_adapter_len as usize).min(FLIGHT_GPU_ADAPTER_CAP);
        core::str::from_utf8(&self.gpu_adapter[..len]).unwrap_or("")
    }

    /// 零堆分配返回最近一次被拦截的 FFI panic 回调名称切片。
    #[must_use]
    pub fn last_ffi_callback_str(&self) -> &str {
        let len = (self.last_ffi_callback_len as usize).min(FLIGHT_FFI_CALLBACK_CAP);
        core::str::from_utf8(&self.last_ffi_callback[..len]).unwrap_or("")
    }

    /// 零堆分配编码为固定 320 字节小端字节数组，供共享内存写入。
    #[must_use]
    pub fn to_le_bytes(&self) -> [u8; FRAME_FLIGHT_SNAPSHOT_BYTES] {
        let mut buf = [0u8; FRAME_FLIGHT_SNAPSHOT_BYTES];
        let mut cursor = 0usize;
        let write_slice = |dst: &mut [u8], pos: &mut usize, src: &[u8]| {
            let end = *pos + src.len();
            dst[*pos..end].copy_from_slice(src);
            *pos = end;
        };
        write_slice(&mut buf, &mut cursor, &self.magic.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.version.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.seq.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.frame_number.to_le_bytes());
        write_slice(
            &mut buf,
            &mut cursor,
            &self.gpu_transition_seq.to_le_bytes(),
        );
        write_slice(&mut buf, &mut cursor, &self.ffi_panic_count.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.os_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.ui_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.effective_scale.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.logical_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.logical_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.physical_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.physical_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_extent_width.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_extent_height.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.reserved_pad.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &[self.frame_phase]);
        write_slice(&mut buf, &mut cursor, &[self.devtools_open]);
        write_slice(&mut buf, &mut cursor, &[self.devtools_window_state]);
        write_slice(&mut buf, &mut cursor, &[self.gpu_phase]);
        write_slice(&mut buf, &mut cursor, &[self.gpu_previous_phase]);
        write_slice(&mut buf, &mut cursor, &self.reserved0);
        write_slice(&mut buf, &mut cursor, &self.gpu_backend_len.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_adapter_len.to_le_bytes());
        write_slice(
            &mut buf,
            &mut cursor,
            &self.last_ffi_callback_len.to_le_bytes(),
        );
        write_slice(&mut buf, &mut cursor, &self.reserved1.to_le_bytes());
        write_slice(&mut buf, &mut cursor, &self.gpu_backend);
        write_slice(&mut buf, &mut cursor, &self.gpu_adapter);
        write_slice(&mut buf, &mut cursor, &self.last_ffi_callback);
        debug_assert_eq!(cursor, FRAME_FLIGHT_SNAPSHOT_BYTES);
        buf
    }

    /// 零堆分配从固定字节切片安全解码快照；魔数、版本或长度越界时返回 `None`。
    #[must_use]
    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < FRAME_FLIGHT_SNAPSHOT_BYTES {
            return None;
        }
        let read_u32 = |offset: usize| -> u32 {
            u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        let read_u64 = |offset: usize| -> u64 {
            u64::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ])
        };
        let read_u16 =
            |offset: usize| -> u16 { u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) };
        let read_f32 = |offset: usize| -> f32 { f32::from_bits(read_u32(offset)) };

        let mut gpu_backend = [0u8; FLIGHT_GPU_BACKEND_CAP];
        gpu_backend.copy_from_slice(&bytes[96..128]);
        let mut gpu_adapter = [0u8; FLIGHT_GPU_ADAPTER_CAP];
        gpu_adapter.copy_from_slice(&bytes[128..256]);
        let mut last_ffi_callback = [0u8; FLIGHT_FFI_CALLBACK_CAP];
        last_ffi_callback.copy_from_slice(&bytes[256..320]);

        let snap = Self {
            magic: read_u32(0),
            version: read_u32(4),
            seq: read_u64(8),
            frame_number: read_u64(16),
            gpu_transition_seq: read_u64(24),
            ffi_panic_count: read_u64(32),
            os_scale: read_f32(40),
            ui_scale: read_f32(44),
            effective_scale: read_f32(48),
            logical_width: read_f32(52),
            logical_height: read_f32(56),
            physical_width: read_u32(60),
            physical_height: read_u32(64),
            gpu_extent_width: read_u32(68),
            gpu_extent_height: read_u32(72),
            reserved_pad: read_u32(76),
            frame_phase: bytes[80],
            devtools_open: bytes[81],
            devtools_window_state: bytes[82],
            gpu_phase: bytes[83],
            gpu_previous_phase: bytes[84],
            reserved0: [bytes[85], bytes[86], bytes[87]],
            gpu_backend_len: read_u16(88),
            gpu_adapter_len: read_u16(90),
            last_ffi_callback_len: read_u16(92),
            reserved1: read_u16(94),
            gpu_backend,
            gpu_adapter,
            last_ffi_callback,
        };
        if snap.is_valid() { Some(snap) } else { None }
    }
}

impl core::fmt::Display for FrameFlightSnapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "frame={} phase={} scale=(os={:.2}, ui={:.2}, eff={:.2}) logical={}x{} physical={}x{} devtools=(open={}, state={}) gpu=(phase={}, prev={}, extent={}x{}, seq={}, backend={}, adapter={}) ffi_panics={}",
            self.frame_number,
            self.phase(),
            self.os_scale,
            self.ui_scale,
            self.effective_scale,
            self.logical_width.round() as i64,
            self.logical_height.round() as i64,
            self.physical_width,
            self.physical_height,
            self.is_devtools_open(),
            self.devtools_state(),
            self.gpu_phase(),
            self.gpu_previous_phase(),
            self.gpu_extent_width,
            self.gpu_extent_height,
            self.gpu_transition_seq,
            if self.gpu_backend_str().is_empty() {
                "unknown"
            } else {
                self.gpu_backend_str()
            },
            if self.gpu_adapter_str().is_empty() {
                "unknown"
            } else {
                self.gpu_adapter_str()
            },
            self.ffi_panic_count,
        )?;
        let cb = self.last_ffi_callback_str();
        if !cb.is_empty() {
            write!(f, " last_ffi_callback={cb}")?;
        }
        Ok(())
    }
}

const fn zero_atomic_u8_array<const N: usize>() -> [AtomicU8; N] {
    [const { AtomicU8::new(0) }; N]
}

fn sanitize_scale_bits(val: f32) -> u32 {
    if val.is_finite() && val > 0.0 {
        val.to_bits()
    } else {
        1.0_f32.to_bits()
    }
}

fn sanitize_dim_bits(val: f32) -> u32 {
    if val.is_finite() && val >= 0.0 {
        val.to_bits()
    } else {
        0.0_f32.to_bits()
    }
}

fn store_utf8_prefix(src: &str, dst: &[AtomicU8], len_slot: &AtomicU16) {
    let mut n = src.len().min(dst.len());
    while n > 0 && !src.is_char_boundary(n) {
        n -= 1;
    }
    let raw = src.as_bytes();
    for (slot, byte) in dst.iter().take(n).zip(raw.iter().copied()) {
        slot.store(byte, Ordering::Relaxed);
    }
    for slot in dst.iter().skip(n) {
        slot.store(0, Ordering::Relaxed);
    }
    len_slot.store(n as u16, Ordering::Relaxed);
}

fn load_bytes<const N: usize>(src: &[AtomicU8; N]) -> [u8; N] {
    let mut out = [0u8; N];
    for (dst, atom) in out.iter_mut().zip(src.iter()) {
        *dst = atom.load(Ordering::Relaxed);
    }
    out
}

/// 进程级无锁帧飞行记录仪（ADR-0137）。
///
/// 全字段采用纯原子存储 + Seqlock 偶数序列号保护，读写路径**零堆分配、零互斥锁**，
/// 适用于主循环高频更新、First-Chance VEH / Dump 线程无锁采样与跨进程共享内存同步。
pub struct FrameFlightRecorder {
    seq: AtomicU64,
    frame_number: AtomicU64,
    gpu_transition_seq: AtomicU64,
    ffi_panic_count: AtomicU64,
    os_scale_bits: AtomicU32,
    ui_scale_bits: AtomicU32,
    effective_scale_bits: AtomicU32,
    logical_width_bits: AtomicU32,
    logical_height_bits: AtomicU32,
    physical_width: AtomicU32,
    physical_height: AtomicU32,
    gpu_extent_width: AtomicU32,
    gpu_extent_height: AtomicU32,
    frame_phase: AtomicU8,
    devtools_open: AtomicU8,
    devtools_window_state: AtomicU8,
    gpu_phase: AtomicU8,
    gpu_previous_phase: AtomicU8,
    gpu_backend_len: AtomicU16,
    gpu_adapter_len: AtomicU16,
    last_ffi_callback_len: AtomicU16,
    gpu_backend: [AtomicU8; FLIGHT_GPU_BACKEND_CAP],
    gpu_adapter: [AtomicU8; FLIGHT_GPU_ADAPTER_CAP],
    last_ffi_callback: [AtomicU8; FLIGHT_FFI_CALLBACK_CAP],
}

/// 进程全局无锁帧飞行记录仪单例。
pub static GLOBAL_FLIGHT_RECORDER: FrameFlightRecorder = FrameFlightRecorder::new();

impl Default for FrameFlightRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameFlightRecorder {
    /// 编译期常量构造一个全新黑匣子记录仪实例。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            frame_number: AtomicU64::new(0),
            gpu_transition_seq: AtomicU64::new(0),
            ffi_panic_count: AtomicU64::new(0),
            os_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            ui_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            effective_scale_bits: AtomicU32::new(1.0_f32.to_bits()),
            logical_width_bits: AtomicU32::new(0.0_f32.to_bits()),
            logical_height_bits: AtomicU32::new(0.0_f32.to_bits()),
            physical_width: AtomicU32::new(0),
            physical_height: AtomicU32::new(0),
            gpu_extent_width: AtomicU32::new(0),
            gpu_extent_height: AtomicU32::new(0),
            frame_phase: AtomicU8::new(FlightFramePhase::Idle.as_u8()),
            devtools_open: AtomicU8::new(0),
            devtools_window_state: AtomicU8::new(unbound_gpu::DevToolsWindowState::Closed.as_u8()),
            gpu_phase: AtomicU8::new(unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8()),
            gpu_previous_phase: AtomicU8::new(unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8()),
            gpu_backend_len: AtomicU16::new(0),
            gpu_adapter_len: AtomicU16::new(0),
            last_ffi_callback_len: AtomicU16::new(0),
            gpu_backend: zero_atomic_u8_array(),
            gpu_adapter: zero_atomic_u8_array(),
            last_ffi_callback: zero_atomic_u8_array(),
        }
    }

    fn with_seqlock(&self, update: impl FnOnce(&Self)) {
        loop {
            let cur = self.seq.load(Ordering::Relaxed);
            if (cur & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            if self
                .seq
                .compare_exchange_weak(
                    cur,
                    cur.wrapping_add(1),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                break;
            }
        }
        core::sync::atomic::fence(Ordering::Release);
        update(self);
        self.seq.fetch_add(1, Ordering::Release);
    }

    fn try_with_seqlock(&self, max_spins: usize, update: impl FnOnce(&Self)) -> bool {
        for _ in 0..max_spins {
            let cur = self.seq.load(Ordering::Relaxed);
            if (cur & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            if self
                .seq
                .compare_exchange_weak(
                    cur,
                    cur.wrapping_add(1),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                core::sync::atomic::fence(Ordering::Release);
                update(self);
                self.seq.fetch_add(1, Ordering::Release);
                return true;
            }
        }
        false
    }

    /// 帧入口批量刷新帧号、阶段、缩放、逻辑/物理视口与 DevTools 态（零堆分配）。
    #[expect(
        clippy::too_many_arguments,
        reason = "flat primitive arguments keep the hot frame-loop flight update zero-overhead"
    )]
    pub fn record_frame_state(
        &self,
        frame_number: u64,
        phase: FlightFramePhase,
        os_scale: f32,
        ui_scale: f32,
        effective_scale: f32,
        logical_viewport: [f32; 2],
        physical_viewport: [u32; 2],
        devtools_open: bool,
        devtools_window_state: unbound_gpu::DevToolsWindowState,
    ) {
        self.with_seqlock(|rec| {
            rec.frame_number.store(frame_number, Ordering::Relaxed);
            rec.frame_phase.store(phase.as_u8(), Ordering::Relaxed);
            rec.os_scale_bits
                .store(sanitize_scale_bits(os_scale), Ordering::Relaxed);
            rec.ui_scale_bits
                .store(sanitize_scale_bits(ui_scale), Ordering::Relaxed);
            rec.effective_scale_bits
                .store(sanitize_scale_bits(effective_scale), Ordering::Relaxed);
            rec.logical_width_bits
                .store(sanitize_dim_bits(logical_viewport[0]), Ordering::Relaxed);
            rec.logical_height_bits
                .store(sanitize_dim_bits(logical_viewport[1]), Ordering::Relaxed);
            rec.physical_width
                .store(physical_viewport[0], Ordering::Relaxed);
            rec.physical_height
                .store(physical_viewport[1], Ordering::Relaxed);
            rec.devtools_open
                .store(u8::from(devtools_open), Ordering::Relaxed);
            rec.devtools_window_state
                .store(devtools_window_state.as_u8(), Ordering::Relaxed);
        });
    }

    /// 轻量切换当前帧主循环阶段（零堆分配）。
    pub fn set_phase(&self, phase: FlightFramePhase) {
        self.with_seqlock(|rec| {
            rec.frame_phase.store(phase.as_u8(), Ordering::Relaxed);
        });
    }

    /// 同步最新 GPU 阶段快照至黑匣子（零堆分配）。
    pub fn sync_gpu_report(&self, report: unbound_gpu::DeviceLostReport) {
        self.with_seqlock(|rec| {
            rec.gpu_phase.store(report.phase.as_u8(), Ordering::Relaxed);
            rec.gpu_previous_phase
                .store(report.previous_phase.as_u8(), Ordering::Relaxed);
            rec.gpu_transition_seq
                .store(report.transition_seq, Ordering::Relaxed);
            rec.gpu_extent_width
                .store(report.extent_width, Ordering::Relaxed);
            rec.gpu_extent_height
                .store(report.extent_height, Ordering::Relaxed);
        });
    }

    /// 写入 GPU 后端与适配器静态名称元数据（零堆分配，超长按 UTF-8 字符边界截断）。
    pub fn set_gpu_metadata(&self, backend: &str, adapter: &str) {
        self.with_seqlock(|rec| {
            store_utf8_prefix(backend, &rec.gpu_backend, &rec.gpu_backend_len);
            store_utf8_prefix(adapter, &rec.gpu_adapter, &rec.gpu_adapter_len);
        });
    }

    /// 记录被拦截的 FFI 回调 panic 回调名称与累计次数（零堆分配，有界自旋防死锁）。
    pub fn record_ffi_panic(&self, callback_name: &str, total_count: u64) {
        const MAX_FFI_PANIC_WRITE_SPINS: usize = 64;
        if !self.try_with_seqlock(MAX_FFI_PANIC_WRITE_SPINS, |rec| {
            rec.ffi_panic_count.store(total_count, Ordering::Relaxed);
            store_utf8_prefix(
                callback_name,
                &rec.last_ffi_callback,
                &rec.last_ffi_callback_len,
            );
        }) {
            self.ffi_panic_count.store(total_count, Ordering::Relaxed);
            store_utf8_prefix(
                callback_name,
                &self.last_ffi_callback,
                &self.last_ffi_callback_len,
            );
        }
    }

    /// 返回当前记录仪已写入的最新帧号。
    #[must_use]
    pub fn frame_number(&self) -> u64 {
        self.frame_number.load(Ordering::Relaxed)
    }

    /// 返回当前 Seqlock 序列号。
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// 重置全部记录字段至初始状态（主要用于测试隔离）。
    pub fn reset(&self) {
        self.with_seqlock(|rec| {
            rec.frame_number.store(0, Ordering::Relaxed);
            rec.gpu_transition_seq.store(0, Ordering::Relaxed);
            rec.ffi_panic_count.store(0, Ordering::Relaxed);
            rec.os_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.ui_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.effective_scale_bits
                .store(1.0_f32.to_bits(), Ordering::Relaxed);
            rec.logical_width_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
            rec.logical_height_bits
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
            rec.physical_width.store(0, Ordering::Relaxed);
            rec.physical_height.store(0, Ordering::Relaxed);
            rec.gpu_extent_width.store(0, Ordering::Relaxed);
            rec.gpu_extent_height.store(0, Ordering::Relaxed);
            rec.frame_phase
                .store(FlightFramePhase::Idle.as_u8(), Ordering::Relaxed);
            rec.devtools_open.store(0, Ordering::Relaxed);
            rec.devtools_window_state.store(
                unbound_gpu::DevToolsWindowState::Closed.as_u8(),
                Ordering::Relaxed,
            );
            rec.gpu_phase.store(
                unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
                Ordering::Relaxed,
            );
            rec.gpu_previous_phase.store(
                unbound_gpu::GpuPhaseBreadcrumb::Idle.as_u8(),
                Ordering::Relaxed,
            );
            store_utf8_prefix("", &rec.gpu_backend, &rec.gpu_backend_len);
            store_utf8_prefix("", &rec.gpu_adapter, &rec.gpu_adapter_len);
            store_utf8_prefix("", &rec.last_ffi_callback, &rec.last_ffi_callback_len);
        });
    }

    fn read_raw(&self, seq: u64) -> FrameFlightSnapshot {
        FrameFlightSnapshot {
            magic: FLIGHT_RECORDER_MAGIC,
            version: FLIGHT_RECORDER_VERSION,
            seq,
            frame_number: self.frame_number.load(Ordering::Relaxed),
            gpu_transition_seq: self.gpu_transition_seq.load(Ordering::Relaxed),
            ffi_panic_count: self.ffi_panic_count.load(Ordering::Relaxed),
            os_scale: f32::from_bits(self.os_scale_bits.load(Ordering::Relaxed)),
            ui_scale: f32::from_bits(self.ui_scale_bits.load(Ordering::Relaxed)),
            effective_scale: f32::from_bits(self.effective_scale_bits.load(Ordering::Relaxed)),
            logical_width: f32::from_bits(self.logical_width_bits.load(Ordering::Relaxed)),
            logical_height: f32::from_bits(self.logical_height_bits.load(Ordering::Relaxed)),
            physical_width: self.physical_width.load(Ordering::Relaxed),
            physical_height: self.physical_height.load(Ordering::Relaxed),
            gpu_extent_width: self.gpu_extent_width.load(Ordering::Relaxed),
            gpu_extent_height: self.gpu_extent_height.load(Ordering::Relaxed),
            reserved_pad: 0,
            frame_phase: self.frame_phase.load(Ordering::Relaxed),
            devtools_open: self.devtools_open.load(Ordering::Relaxed),
            devtools_window_state: self.devtools_window_state.load(Ordering::Relaxed),
            gpu_phase: self.gpu_phase.load(Ordering::Relaxed),
            gpu_previous_phase: self.gpu_previous_phase.load(Ordering::Relaxed),
            reserved0: [0; 3],
            gpu_backend_len: self.gpu_backend_len.load(Ordering::Relaxed),
            gpu_adapter_len: self.gpu_adapter_len.load(Ordering::Relaxed),
            last_ffi_callback_len: self.last_ffi_callback_len.load(Ordering::Relaxed),
            reserved1: 0,
            gpu_backend: load_bytes(&self.gpu_backend),
            gpu_adapter: load_bytes(&self.gpu_adapter),
            last_ffi_callback: load_bytes(&self.last_ffi_callback),
        }
    }

    /// 零堆分配、无锁捕获一致性只读快照。
    ///
    /// 若写线程在崩溃中途死亡导致序列号长期为奇数，达到有界重试上限后自动回落为
    /// 尽力读取，保证崩溃/转储线程绝不死锁；若回退读取仍未通过 Seqlock 一致性校验，
    /// 会将快照序列号强制标记为奇数，避免调用方将撕裂快照误判为一致。
    #[must_use]
    pub fn snapshot(&self) -> FrameFlightSnapshot {
        for _ in 0..MAX_FLIGHT_SNAPSHOT_RETRIES {
            let seq1 = self.seq.load(Ordering::Acquire);
            if (seq1 & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            let snap = self.read_raw(seq1);
            core::sync::atomic::fence(Ordering::Acquire);
            let seq2 = self.seq.load(Ordering::Relaxed);
            if seq1 == seq2 {
                return snap;
            }
            core::hint::spin_loop();
        }
        let seq1 = self.seq.load(Ordering::Acquire);
        let mut snap = self.read_raw(seq1);
        core::sync::atomic::fence(Ordering::Acquire);
        let seq2 = self.seq.load(Ordering::Relaxed);
        if (seq1 & 1) != 0 || seq1 != seq2 {
            // 兜底读取期间存在并发写或写线程中途死亡，强制置奇数标记避免误判为一致。
            snap.seq = seq2 | 1;
        }
        snap
    }
}

/// 返回进程级全局无锁帧飞行记录仪引用。
#[must_use]
pub const fn flight_recorder() -> &'static FrameFlightRecorder {
    &GLOBAL_FLIGHT_RECORDER
}

/// 零堆分配捕获全局最新黑匣子快照，并实时合并全局 GPU 阶段面包屑与 FFI panic 计数。
#[must_use]
pub fn capture_flight_snapshot() -> FrameFlightSnapshot {
    let mut snap = GLOBAL_FLIGHT_RECORDER.snapshot();
    let gpu = unbound_gpu::GLOBAL_GPU_PHASE_TRACKER.snapshot();
    if gpu.transition_seq >= snap.gpu_transition_seq {
        snap.gpu_phase = gpu.phase.as_u8();
        snap.gpu_previous_phase = gpu.previous_phase.as_u8();
        snap.gpu_transition_seq = gpu.transition_seq;
        if gpu.extent_width > 0 || gpu.extent_height > 0 {
            snap.gpu_extent_width = gpu.extent_width;
            snap.gpu_extent_height = gpu.extent_height;
        }
    }
    let live_ffi_panics = unbound_platform::crash_guard::ffi_panic_count();
    if live_ffi_panics > snap.ffi_panic_count {
        snap.ffi_panic_count = live_ffi_panics;
    }
    snap
}

/// 供宿主崩溃处理器消费的统一诊断导包（黑匣子快照 + GPU 上下文 + 元数据 + 面包屑）。
#[derive(Clone, Debug, PartialEq)]
pub struct HostBreadcrumbExport {
    /// 最新无锁黑匣子快照。
    pub flight: FrameFlightSnapshot,
    /// 最新 `DeviceLostReport` GPU 阶段快照。
    pub gpu: unbound_gpu::DeviceLostReport,
    /// 运行期元数据摘要。
    pub runtime: RuntimeMetadata,
    /// 最近纯内存崩溃面包屑。
    pub breadcrumbs: Vec<CrashBreadcrumb>,
    /// 进程启动以来累计拦截的 FFI 回调 panic 次数。
    pub ffi_panic_count: u64,
}

impl HostBreadcrumbExport {
    /// 渲染为可直接嵌入宿主崩溃复盘或 Issue 报告的结构化 Markdown 片段。
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::with_capacity(1024);
        let _ = writeln!(out, "## Framework Flight Recorder");
        let _ = writeln!(out, "- {}", self.flight);
        let _ = writeln!(out, "- **GPU Phase Snapshot**: {}", self.gpu);
        let _ = writeln!(
            out,
            "- **FFI Panics Intercepted**: {}",
            self.ffi_panic_count
        );
        if let Some(backend) = self.runtime.gpu_backend.as_deref() {
            let _ = writeln!(out, "- **GPU Backend**: {backend}");
        }
        if let Some(adapter) = self.runtime.gpu_adapter.as_deref() {
            let _ = writeln!(out, "- **GPU Adapter**: {adapter}");
        }
        if let Some(extra) = self.runtime.extra.as_deref() {
            let _ = writeln!(out, "- **Runtime Tag**: {extra}");
        }
        if !self.breadcrumbs.is_empty() {
            let _ = writeln!(
                out,
                "\n### Framework Breadcrumbs ({})",
                self.breadcrumbs.len()
            );
            for crumb in &self.breadcrumbs {
                let _ = writeln!(
                    out,
                    "- frame={} phase={} {}",
                    crumb.frame, crumb.phase, crumb.detail
                );
            }
        }
        out
    }
}

/// 导出供宿主崩溃处理器合并的框架级黑匣子快照、GPU 阶段与内存面包屑。
#[must_use]
pub fn export_breadcrumbs_for_host() -> HostBreadcrumbExport {
    let flight = capture_flight_snapshot();
    let gpu = unbound_gpu::DeviceLostReport::capture();
    let runtime = runtime_metadata();
    let breadcrumbs = recent_breadcrumbs();
    let ffi_panic_count = unbound_platform::crash_guard::ffi_panic_count();
    HostBreadcrumbExport {
        flight,
        gpu,
        runtime,
        breadcrumbs,
        ffi_panic_count,
    }
}

static FFI_PANIC_OBSERVER_INIT: Once = Once::new();

/// 幂等安装平台 FFI panic 闸门观察者：捕获 FFI 回调 panic 时同步更新黑匣子并记录面包屑。
pub fn install_ffi_panic_flight_observer() {
    FFI_PANIC_OBSERVER_INIT.call_once(|| {
        unbound_platform::crash_guard::set_ffi_panic_observer(Some(Arc::new(|report| {
            let count = unbound_platform::crash_guard::ffi_panic_count();
            GLOBAL_FLIGHT_RECORDER.record_ffi_panic(report.callback_name, count);
            record_breadcrumb(
                GLOBAL_FLIGHT_RECORDER.frame_number(),
                "ffi_panic",
                format!(
                    "callback={} ctx={} msg={}",
                    report.callback_name, report.context, report.message
                ),
            );
        })));
    });
}

// ============================================================================
// 统一崩溃记录持久化、三态退出判定、外置提供者桥接与零锁心跳看门狗（#2834）
// ============================================================================

/// Windows 控制台关闭 / `Ctrl+C` 终止退出码（`0xC000013A`）。
pub const STATUS_CONTROL_C_EXIT: i32 = -1_073_741_510;

/// 崩溃记录来源分类。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CrashSource {
    /// Rust Panic 钩子捕获。
    Panic,
    /// 非 Panic 运行期故障（如 GPU 设备丢失熔断、局部视图异常）。
    RuntimeFault,
    /// 主线程卡死看门狗超时记录（静默留痕，不弹原生阻断弹窗）。
    WatchdogHang,
    /// 外置只读提供者桥接记录（如注入型 DLL 的独立 VEH/UEF + minidumper 落盘）。
    External {
        /// 提供者名称（例如 `"crd-dll"`）。
        provider: String,
    },
}

/// 进程退出三态分类（明确区分外部强杀与真实崩溃）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExitClassification {
    /// 正常退出（退出码 0 或显式正常关机标记）。
    NormalExit,
    /// 外部控制台关闭（`0xC000013A`）、`taskkill`/SIGTERM 或无任何崩溃证据的异常退出：
    /// 仅静默留痕，严禁弹窗提示“程序崩溃”。
    ExternalOrUnknownAbruptExit,
    /// 具备确凿崩溃证据（Panic/UEF/Dump/Fatal 标记）的真实崩溃。
    ConfirmedCrash,
}

/// 根据退出码、正常退出标记与是否存在确凿崩溃证据，执行三态退出分类。
#[must_use]
pub const fn classify_exit(
    exit_code: Option<i32>,
    had_clean_shutdown_marker: bool,
    has_crash_evidence: bool,
) -> ExitClassification {
    if has_crash_evidence {
        return ExitClassification::ConfirmedCrash;
    }
    if had_clean_shutdown_marker || matches!(exit_code, Some(0)) {
        return ExitClassification::NormalExit;
    }
    if matches!(exit_code, Some(STATUS_CONTROL_C_EXIT)) {
        return ExitClassification::ExternalOrUnknownAbruptExit;
    }
    ExitClassification::ExternalOrUnknownAbruptExit
}

/// 跨应用统一的崩溃历史卡片记录模型（支持 JSON 持久化与设置页展示/一键导出）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashRecord {
    /// 唯一记录 ID（时间戳 + 序号或文件名派生）。
    pub id: String,
    /// UTC Unix 秒级时间戳。
    pub timestamp_unix_secs: u64,
    /// 应用名称。
    pub app_name: String,
    /// 应用版本。
    pub app_version: String,
    /// 崩溃来源。
    pub source: CrashSource,
    /// 面向设置页卡片列表的简明标题/摘要。
    pub summary: String,
    /// 详细堆栈、故障上下文或日志节选。
    pub detail: String,
    /// 关联的崩溃报告或 minidump 文件路径列表（供一键导出打包）。
    pub attachment_paths: Vec<String>,
    /// 是否需要静默展示（仅写入设置页历史，不主动弹窗打断）。
    pub silent: bool,
}

/// 外置崩溃记录只读提供者（供 CRD 注入 DLL 等外部崩溃目录桥接至统一设置页崩溃历史）。
pub trait ExternalCrashProvider: Send + Sync {
    /// 提供者唯一标识。
    fn provider_name(&self) -> &str;
    /// 只读扫描并列出外部崩溃记录。
    fn load_records(&self) -> Vec<CrashRecord>;
}

/// 基于显式目录路径的崩溃记录持久化存储（遵循 ADR-0062：不隐式推断 OS 路径）。
#[derive(Clone, Debug)]
pub struct CrashRecordStore {
    dir: std::path::PathBuf,
    max_records: usize,
}

impl CrashRecordStore {
    /// 使用显式目录路径创建崩溃记录存储。
    #[must_use]
    pub fn new(dir: impl Into<std::path::PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_records: 64,
        }
    }

    /// 设置最多保留的历史记录条数（超出时淘汰最旧记录）。
    #[must_use]
    pub const fn with_max_records(mut self, max_records: usize) -> Self {
        self.max_records = max_records;
        self
    }

    /// 返回底层存储目录路径。
    #[must_use]
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    fn index_path(&self) -> std::path::PathBuf {
        self.dir.join("crash-records.json")
    }
}

const MAX_CRASH_INDEX_BYTES: u64 = 16 * 1024 * 1024;
static CRASH_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn reject_crash_symlink(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to follow symlink crash path: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn write_crash_file_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    reject_crash_symlink(path)?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        reject_crash_symlink(parent)?;
        std::fs::create_dir_all(parent)?;
        reject_crash_symlink(parent)?;
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let seq = CRASH_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = parent.join(format!(".tmp-crash-{}-{seq}", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn sanitize_markdown_inline(input: &str) -> String {
    input.replace(['\r', '\n', '`'], " ")
}

fn safe_markdown_fence(content: &str) -> String {
    let mut max_run = 2usize;
    let mut run = 0usize;
    for b in content.bytes() {
        if b == b'`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(max_run + 1)
}

fn redact_home_path_prefix(line: &str, prefix: &str, sep: char) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(idx) = rest.find(prefix) {
        let Some((head, after_head)) = rest.split_at_checked(idx) else {
            break;
        };
        out.push_str(head);
        let after_prefix = after_head.strip_prefix(prefix).unwrap_or("");
        if let Some(sep_idx) = after_prefix.find(sep)
            && let Some((user_seg, tail)) = after_prefix.split_at_checked(sep_idx)
            && !user_seg.is_empty()
            && !user_seg.chars().any(char::is_whitespace)
        {
            out.push_str(prefix);
            out.push_str("<user>");
            rest = tail;
            continue;
        }
        out.push_str(prefix);
        rest = after_prefix;
    }
    out.push_str(rest);
    out
}

fn redact_token_value(token: &str) -> Option<&'static str> {
    let trimmed =
        token.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}'));
    if trimmed.starts_with("ghp_")
        || trimmed.starts_with("gho_")
        || trimmed.starts_with("ghs_")
        || trimmed.starts_with("github_pat_")
        || (trimmed.starts_with("sk-") && trimmed.len() >= 12)
    {
        return Some("<redacted>");
    }
    None
}

/// 对崩溃诊断导出文本中的常见敏感凭据与用户主目录路径执行脱敏处理。
#[must_use]
pub fn redact_sensitive_text(input: &str) -> String {
    let mut lines_out = Vec::new();
    for raw_line in input.split('\n') {
        let mut line = redact_home_path_prefix(raw_line, "/Users/", '/');
        line = redact_home_path_prefix(&line, "/home/", '/');
        line = redact_home_path_prefix(&line, "C:\\Users\\", '\\');

        let mut tokens_out: Vec<String> = Vec::new();
        let mut redact_next = false;
        for word in line.split_whitespace() {
            if redact_next {
                tokens_out.push("<redacted>".to_owned());
                redact_next = false;
                continue;
            }
            let lower = word.to_ascii_lowercase();
            if lower == "bearer" || lower == "authorization:" {
                tokens_out.push(word.to_owned());
                redact_next = true;
                continue;
            }
            if let Some(redacted) = redact_token_value(word) {
                tokens_out.push(redacted.to_owned());
                continue;
            }
            if let Some((k, v)) = word.split_once('=') {
                let kl = k.to_ascii_lowercase();
                if !v.is_empty()
                    && (kl.contains("token")
                        || kl.contains("secret")
                        || kl.contains("password")
                        || kl.contains("api_key")
                        || kl.contains("apikey"))
                {
                    tokens_out.push(format!("{k}=<redacted>"));
                    continue;
                }
            }
            tokens_out.push(word.to_owned());
        }
        lines_out.push(tokens_out.join(" "));
    }
    lines_out.join("\n")
}

impl CrashRecordStore {
    /// 静默追加并持久化一条崩溃记录（按最新优先排序并截断至 `max_records`）。
    pub fn append(&self, record: CrashRecord) -> std::io::Result<()> {
        reject_crash_symlink(&self.dir)?;
        std::fs::create_dir_all(&self.dir)?;
        let mut records = self.load_local();
        records.retain(|r| r.id != record.id);
        records.push(record);
        records.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        if records.len() > self.max_records {
            records.truncate(self.max_records);
        }
        let json = serde_json::to_string_pretty(&records)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        write_crash_file_atomic(&self.index_path(), json.as_bytes())
    }

    /// 读取本地持久化的崩溃记录列表（按时间戳降序）。
    #[must_use]
    pub fn load_local(&self) -> Vec<CrashRecord> {
        let path = self.index_path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return Vec::new();
        };
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > MAX_CRASH_INDEX_BYTES
        {
            return Vec::new();
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut records: Vec<CrashRecord> = serde_json::from_str(&raw).unwrap_or_default();
        records.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        records
    }

    /// 合并本地记录与所有外置只读提供者的记录（按 ID 去重、按时间戳降序）。
    #[must_use]
    pub fn load_merged(&self, providers: &[&dyn ExternalCrashProvider]) -> Vec<CrashRecord> {
        let mut merged = self.load_local();
        for provider in providers {
            for rec in provider.load_records() {
                if !merged.iter().any(|existing| existing.id == rec.id) {
                    merged.push(rec);
                }
            }
        }
        merged.sort_by_key(|r| std::cmp::Reverse(r.timestamp_unix_secs));
        merged
    }

    /// 将指定崩溃记录导出为人类可读的诊断 Markdown 文本文件（自动脱敏并拒绝符号链接目标）。
    pub fn export_record_markdown(
        record: &CrashRecord,
        dest: impl AsRef<std::path::Path>,
    ) -> std::io::Result<()> {
        use std::fmt::Write as _;

        let safe_summary = sanitize_markdown_inline(&redact_sensitive_text(&record.summary));
        let safe_id = sanitize_markdown_inline(&record.id);
        let safe_app = sanitize_markdown_inline(&record.app_name);
        let safe_ver = sanitize_markdown_inline(&record.app_version);
        let safe_detail = redact_sensitive_text(&record.detail);
        let fence = safe_markdown_fence(&safe_detail);

        let copy = crate::i18n::AppDialogStrings::for_locale(crate::i18n::global_locale());
        let title = copy.fmt_crash_export_title(&safe_summary);
        let mut md = String::with_capacity(safe_detail.len() + 256);
        let _ = writeln!(md, "# {title}\n");
        let _ = writeln!(md, "- **ID**: `{safe_id}`");
        let _ = writeln!(
            md,
            "- **{}**: {safe_app} {safe_ver}",
            copy.crash_export_app_label
        );
        let _ = writeln!(
            md,
            "- **{}**: {}",
            copy.crash_export_time_unix_label, record.timestamp_unix_secs
        );
        let _ = writeln!(
            md,
            "- **{}**: `{:?}`\n",
            copy.crash_export_source_label, record.source
        );
        let _ = writeln!(
            md,
            "## {}\n\n{fence}text",
            copy.crash_export_details_heading
        );
        md.push_str(&safe_detail);
        let _ = writeln!(md, "\n{fence}");
        if !record.attachment_paths.is_empty() {
            let _ = writeln!(md, "\n## {}\n", copy.crash_export_attachments_heading);
            for p in &record.attachment_paths {
                let safe_path = sanitize_markdown_inline(&redact_sensitive_text(p));
                let _ = writeln!(md, "- `{safe_path}`");
            }
        }
        write_crash_file_atomic(dest.as_ref(), md.as_bytes())
    }
}

/// 零锁原子主线程心跳看门狗原语（供独立托盘/看门狗线程轮询主线程存活状态，严禁锁竞争或弹窗）。
#[derive(Debug)]
pub struct MainThreadWatchdog {
    last_beat_ms: std::sync::atomic::AtomicU64,
    epoch: std::time::Instant,
    hang_threshold_ms: u64,
}

impl MainThreadWatchdog {
    /// 创建看门狗心跳实例并记录初始心跳。
    #[must_use]
    pub fn new(hang_threshold: std::time::Duration) -> Self {
        Self {
            last_beat_ms: std::sync::atomic::AtomicU64::new(0),
            epoch: std::time::Instant::now(),
            hang_threshold_ms: hang_threshold.as_millis().min(u64::MAX as u128) as u64,
        }
    }

    /// 主线程每帧调用：零锁原子更新最新心跳毫秒戳。
    pub fn beat(&self) {
        let ms = self.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64;
        self.last_beat_ms
            .store(ms, std::sync::atomic::Ordering::Release);
    }

    /// 返回自上次心跳以来经过的毫秒数。
    #[must_use]
    pub fn stalled_ms(&self) -> u64 {
        let now_ms = self.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let last = self.last_beat_ms.load(std::sync::atomic::Ordering::Acquire);
        now_ms.saturating_sub(last)
    }

    /// 判断主线程是否已超过卡死判定阈值。
    #[must_use]
    pub fn is_hung(&self) -> bool {
        self.stalled_ms() >= self.hang_threshold_ms
    }
}

// ============================================================================
// 统一崩溃运行时门面（CrashRuntime / CrashPreset）与零分配黑匣子桥接
// ============================================================================

/// 桌面交互应用默认主线程看门狗卡死阈值（秒）。
pub const DEFAULT_DESKTOP_WATCHDOG_SECS: u64 = 10;

/// 调试器宿主默认主线程看门狗卡死阈值（秒，给重型帧抓取留出裕量）。
pub const DEFAULT_DEBUGGER_WATCHDOG_SECS: u64 = 15;

struct FixedBufWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> FixedBufWriter<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn written(&self) -> usize {
        self.pos
    }
}

impl core::fmt::Write for FixedBufWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut remaining = self.buf.len().saturating_sub(self.pos);
        if remaining == 0 {
            return Ok(());
        }
        let mut bytes_to_copy = 0usize;
        for ch in s.chars() {
            let len = ch.len_utf8();
            if len > remaining {
                break;
            }
            bytes_to_copy += len;
            remaining -= len;
        }
        if bytes_to_copy > 0 {
            let src = &s.as_bytes()[..bytes_to_copy];
            self.buf[self.pos..self.pos + bytes_to_copy].copy_from_slice(src);
            self.pos += bytes_to_copy;
        }
        Ok(())
    }
}

/// 零堆分配地将当前帧飞行记录仪快照格式化为单行 UTF-8 诊断摘要。
///
/// 该函数严格无堆分配、无互斥锁，可直接注册到
/// [`set_crash_diagnostic_writer`] 供 Linux POSIX 信号处理器与 Windows 崩溃转储链路使用。
pub fn write_flight_snapshot_summary_zero_alloc(buf: &mut [u8]) -> usize {
    let snap = capture_flight_snapshot();
    let mut writer = FixedBufWriter::new(buf);
    let _ = writeln!(writer, "flight: {snap}");
    writer.written()
}

/// 面向不同类型宿主应用的崩溃处理预设档位。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CrashPreset {
    /// 常规桌面 GUI 应用：开启原生崩溃弹窗、剪贴板复制、原生硬件崩溃守卫与 10s 看门狗。
    DesktopApp,
    /// 静默工具 / CLI / 无头渲染或后台服务：关闭弹窗与剪贴板，保留原生硬件崩溃守卫，不启用看门狗。
    SilentTool,
    /// 调试器 / 诊断宿主：开启弹窗、剪贴板、全内存转储（FullMemoryDump）与 15s 看门狗。
    DebuggerHost,
    /// 裸表面 / 实时渲染宿主：关闭原生弹窗、剪贴板复制、全内存转储与主线程看门狗，保留原生硬件崩溃守卫与无锁帧飞行记录仪。
    BareSurface,
}

/// 崩溃预设档位解析后的策略参数快照。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CrashPresetPolicy {
    /// 是否允许弹出操作系统原生崩溃对话框。
    pub interactive_dialog: bool,
    /// 崩溃确认后是否自动将诊断报告复制到系统剪贴板。
    pub copy_to_clipboard: bool,
    /// 原生崩溃转储是否包含全内存（Windows Minidump）。
    pub include_full_memory_dump: bool,
    /// 是否安装平台原生崩溃守卫（Windows VEH+CRT / Linux POSIX 信号+sigaltstack）。
    pub native_guard: bool,
    /// 主线程卡死看门狗阈值（`None` 表示不启用）。
    pub watchdog_threshold: Option<Duration>,
}

impl CrashPreset {
    /// 返回当前预设档位的默认崩溃治理策略参数。
    #[must_use]
    pub const fn default_policy(self) -> CrashPresetPolicy {
        match self {
            Self::DesktopApp => CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DESKTOP_WATCHDOG_SECS)),
            },
            Self::SilentTool | Self::BareSurface => CrashPresetPolicy {
                interactive_dialog: false,
                copy_to_clipboard: false,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: None,
            },
            Self::DebuggerHost => CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: true,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DEBUGGER_WATCHDOG_SECS)),
            },
        }
    }
}

/// 统一崩溃运行时构建器（显式 Opt-in，遵守 ADR-0062）。
pub struct CrashRuntimeBuilder {
    app_name: String,
    app_version: String,
    crash_dir: Option<std::path::PathBuf>,
    preset: CrashPreset,
    file_prefix: Option<String>,
    issue_url: Option<String>,
    interactive_dialog: Option<bool>,
    copy_to_clipboard: Option<bool>,
    include_full_memory_dump: Option<bool>,
    native_guard: Option<bool>,
    watchdog_threshold: Option<Option<Duration>>,
    max_records: usize,
    external_providers: Vec<Arc<dyn ExternalCrashProvider>>,
    on_panic: Option<CrashReportCallback>,
    on_runtime_fault: Option<RuntimeFaultCallback>,
    on_fatal_crash: Option<CrashNotifyFn>,
}

impl std::fmt::Debug for CrashRuntimeBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrashRuntimeBuilder")
            .field("app_name", &self.app_name)
            .field("app_version", &self.app_version)
            .field("crash_dir", &self.crash_dir)
            .field("preset", &self.preset)
            .field("file_prefix", &self.file_prefix)
            .field("issue_url", &self.issue_url)
            .field("max_records", &self.max_records)
            .field("external_providers", &self.external_providers.len())
            .finish()
    }
}

impl CrashRuntimeBuilder {
    fn new(app_name: impl Into<String>, crash_dir: Option<std::path::PathBuf>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            crash_dir,
            preset: CrashPreset::DesktopApp,
            file_prefix: None,
            issue_url: None,
            interactive_dialog: None,
            copy_to_clipboard: None,
            include_full_memory_dump: None,
            native_guard: None,
            watchdog_threshold: None,
            max_records: 64,
            external_providers: Vec::new(),
            on_panic: None,
            on_runtime_fault: None,
            on_fatal_crash: None,
        }
    }

    /// 设置宿主应用版本号。
    #[must_use]
    pub fn app_version(mut self, version: impl Into<String>) -> Self {
        self.app_version = version.into();
        self
    }

    /// 设置崩溃处理预设档位。
    #[must_use]
    pub fn preset(mut self, preset: CrashPreset) -> Self {
        self.preset = preset;
        self
    }

    /// 设置崩溃转储 / 报告文件前缀（默认使用 `app_name`）。
    #[must_use]
    pub fn file_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.file_prefix = Some(prefix.into());
        self
    }

    /// 设置问题反馈页面地址。
    #[must_use]
    pub fn issue_url(mut self, url: impl Into<String>) -> Self {
        self.issue_url = Some(url.into());
        self
    }

    /// 显式覆盖是否允许交互原生崩溃对话框。
    #[must_use]
    pub fn interactive_dialog(mut self, enabled: bool) -> Self {
        self.interactive_dialog = Some(enabled);
        self
    }

    /// 显式覆盖确认后是否复制到剪贴板。
    #[must_use]
    pub fn copy_to_clipboard(mut self, enabled: bool) -> Self {
        self.copy_to_clipboard = Some(enabled);
        self
    }

    /// 显式覆盖原生崩溃转储是否包含全内存（Windows Minidump）。
    #[must_use]
    pub fn include_full_memory_dump(mut self, enabled: bool) -> Self {
        self.include_full_memory_dump = Some(enabled);
        self
    }

    /// 显式覆盖是否安装平台原生崩溃守卫（Windows VEH+CRT / Linux POSIX 信号+sigaltstack）。
    #[must_use]
    pub fn native_guard(mut self, enabled: bool) -> Self {
        self.native_guard = Some(enabled);
        self
    }

    /// 显式设置主线程卡死看门狗阈值。
    #[must_use]
    pub fn watchdog_threshold(mut self, threshold: Duration) -> Self {
        self.watchdog_threshold = Some(Some(threshold));
        self
    }

    /// 显式禁用主线程看门狗。
    #[must_use]
    pub fn disable_watchdog(mut self) -> Self {
        self.watchdog_threshold = Some(None);
        self
    }

    /// 设置持久化崩溃记录最大保留条数。
    #[must_use]
    pub fn max_records(mut self, max_records: usize) -> Self {
        self.max_records = max_records.max(1);
        self
    }

    /// 注册一个外置只读崩溃记录提供者（例如注入式 DLL 的独立崩溃目录）。
    #[must_use]
    pub fn external_provider(mut self, provider: Arc<dyn ExternalCrashProvider>) -> Self {
        self.external_providers.push(provider);
        self
    }

    /// 注册额外的 Rust Panic 报告回调。
    #[must_use]
    pub fn on_panic(mut self, callback: CrashReportCallback) -> Self {
        self.on_panic = Some(callback);
        self
    }

    /// 注册额外的非 Panic 运行期故障回调。
    #[must_use]
    pub fn on_runtime_fault(mut self, callback: RuntimeFaultCallback) -> Self {
        self.on_runtime_fault = Some(callback);
        self
    }

    /// 注册致命硬件异常 / POSIX 信号零堆分配通知回调。
    #[must_use]
    pub fn on_fatal_crash(mut self, callback: CrashNotifyFn) -> Self {
        self.on_fatal_crash = Some(callback);
        self
    }

    /// 解析当前预设与显式覆写合并后的最终崩溃治理策略（纯计算、无副作用）。
    #[must_use]
    pub fn resolve_policy(&self) -> CrashPresetPolicy {
        let defaults = self.preset.default_policy();
        CrashPresetPolicy {
            interactive_dialog: self
                .interactive_dialog
                .unwrap_or(defaults.interactive_dialog),
            copy_to_clipboard: self.copy_to_clipboard.unwrap_or(defaults.copy_to_clipboard),
            include_full_memory_dump: self
                .include_full_memory_dump
                .unwrap_or(defaults.include_full_memory_dump),
            native_guard: self.native_guard.unwrap_or(defaults.native_guard),
            watchdog_threshold: self
                .watchdog_threshold
                .unwrap_or(defaults.watchdog_threshold),
        }
    }

    /// 一键安装统一崩溃运行时（Panic Hook + Runtime Fault Hook + FFI Flight Observer +
    /// 平台原生崩溃守卫 + 可选记录存储与看门狗）。
    #[must_use]
    pub fn install(self) -> CrashRuntime {
        let policy = self.resolve_policy();
        let interactive_dialog = policy.interactive_dialog;
        let copy_to_clipboard = policy.copy_to_clipboard;
        let include_full_memory_dump = policy.include_full_memory_dump;
        let enable_native_guard = policy.native_guard;
        let watchdog_duration = policy.watchdog_threshold;

        let store = self
            .crash_dir
            .as_ref()
            .map(|dir| CrashRecordStore::new(dir).with_max_records(self.max_records));

        install_ffi_panic_flight_observer();
        set_crash_diagnostic_writer(Some(write_flight_snapshot_summary_zero_alloc));

        // 1. 安装 Rust Panic 钩子（若有显式目录则自动持久化 CrashRecord）
        let mut panic_cfg = CrashReportConfig::new(&self.app_name, &self.app_version)
            .with_interactive_dialog(interactive_dialog)
            .with_copy_to_clipboard(copy_to_clipboard);
        if let Some(ref url) = self.issue_url {
            panic_cfg = panic_cfg.with_issue_url(url.clone());
        }
        let panic_store = store.clone();
        let user_on_panic = self.on_panic;
        if panic_store.is_some() || user_on_panic.is_some() {
            panic_cfg = panic_cfg.with_on_report(Arc::new(move |report| {
                if let Some(ref s) = panic_store {
                    let record = CrashRecord {
                        id: format!(
                            "panic-{}-{}",
                            report.timestamp_unix_secs,
                            std::process::id()
                        ),
                        timestamp_unix_secs: report.timestamp_unix_secs,
                        app_name: report.app_name.clone(),
                        app_version: report.app_version.clone(),
                        source: CrashSource::Panic,
                        summary: format!("{}: {}", report.location, report.message),
                        detail: report.to_markdown(),
                        attachment_paths: Vec::new(),
                        silent: !interactive_dialog,
                    };
                    let _ = s.append(record);
                }
                if let Some(ref cb) = user_on_panic {
                    cb(report);
                }
            }));
        }
        install_panic_hook(panic_cfg);

        // 2. 安装非 Panic 运行期故障钩子
        let mut fault_cfg = RuntimeFaultConfig::new(&self.app_name, &self.app_version)
            .with_interactive_dialog(interactive_dialog)
            .with_copy_to_clipboard(copy_to_clipboard);
        if let Some(ref url) = self.issue_url {
            fault_cfg = fault_cfg.with_issue_url(url.clone());
        }
        let fault_store = store.clone();
        let user_on_fault = self.on_runtime_fault;
        if fault_store.is_some() || user_on_fault.is_some() {
            fault_cfg = fault_cfg.with_on_fault(Arc::new(move |report| {
                if let Some(ref s) = fault_store {
                    let record = CrashRecord {
                        id: format!(
                            "fault-{}-{}-{}",
                            report.fault_kind.label(),
                            report.timestamp_unix_secs,
                            std::process::id()
                        ),
                        timestamp_unix_secs: report.timestamp_unix_secs,
                        app_name: report.app_name.clone(),
                        app_version: report.app_version.clone(),
                        source: CrashSource::RuntimeFault,
                        summary: format!("{}: {}", report.fault_kind.label(), report.summary),
                        detail: report.to_markdown(),
                        attachment_paths: Vec::new(),
                        silent: !interactive_dialog,
                    };
                    let _ = s.append(record);
                }
                if let Some(ref cb) = user_on_fault {
                    cb(report);
                }
            }));
        }
        install_runtime_fault_handler(fault_cfg);

        // 3. 按需安装平台原生崩溃守卫（仅在显式提供 crash_dir 时落盘，memory_only 保持零磁盘 I/O）
        let guard_status = if enable_native_guard {
            let prefix = self.file_prefix.unwrap_or(self.app_name);
            let guard_cfg = CrashGuardConfig {
                dump_dir: self.crash_dir,
                file_prefix: prefix,
                include_full_memory: include_full_memory_dump,
                on_fatal_crash: self.on_fatal_crash,
                ..CrashGuardConfig::default()
            };
            install_crash_guard(guard_cfg)
        } else {
            crash_guard_status()
        };

        let watchdog = watchdog_duration.map(|d| Arc::new(MainThreadWatchdog::new(d)));

        CrashRuntime {
            preset: self.preset,
            policy,
            guard_status,
            store,
            watchdog,
            external_providers: self.external_providers,
        }
    }
}

/// 统一崩溃运行时句柄，由 [`CrashRuntime::builder`] 或 [`CrashRuntime::memory_only`] 安装返回。
pub struct CrashRuntime {
    preset: CrashPreset,
    policy: CrashPresetPolicy,
    guard_status: CrashGuardStatus,
    store: Option<CrashRecordStore>,
    watchdog: Option<Arc<MainThreadWatchdog>>,
    external_providers: Vec<Arc<dyn ExternalCrashProvider>>,
}

impl std::fmt::Debug for CrashRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrashRuntime")
            .field("preset", &self.preset)
            .field("policy", &self.policy)
            .field("guard_status", &self.guard_status)
            .field("has_store", &self.store.is_some())
            .field("has_watchdog", &self.watchdog.is_some())
            .field("external_providers", &self.external_providers.len())
            .finish()
    }
}

impl CrashRuntime {
    /// 创建带显式崩溃目录（持久化 JSON 记录 + 原生转储目录）的崩溃运行时构建器。
    #[must_use]
    pub fn builder(
        app_name: impl Into<String>,
        crash_dir: impl Into<std::path::PathBuf>,
    ) -> CrashRuntimeBuilder {
        CrashRuntimeBuilder::new(app_name, Some(crash_dir.into()))
    }

    /// 创建纯内存模式崩溃运行时构建器（不创建目录、不写入任何磁盘文件，严格遵守 ADR-0062）。
    #[must_use]
    pub fn memory_only(app_name: impl Into<String>) -> CrashRuntimeBuilder {
        CrashRuntimeBuilder::new(app_name, None)
    }

    /// 返回当前生效的崩溃预设档位。
    #[must_use]
    pub const fn preset(&self) -> CrashPreset {
        self.preset
    }

    /// 返回安装时解析生效的崩溃治理策略参数。
    #[must_use]
    pub const fn policy(&self) -> CrashPresetPolicy {
        self.policy
    }

    /// 返回安装完成时的平台原生崩溃守卫状态快照。
    #[must_use]
    pub const fn guard_status(&self) -> CrashGuardStatus {
        self.guard_status
    }

    /// 返回持久化崩溃记录存储引用（`memory_only` 模式下为 `None`）。
    #[must_use]
    pub const fn store(&self) -> Option<&CrashRecordStore> {
        self.store.as_ref()
    }

    /// 返回主线程卡死看门狗引用（禁用或 `SilentTool` / `BareSurface` 预设下为 `None`）。
    #[must_use]
    pub const fn watchdog(&self) -> Option<&Arc<MainThreadWatchdog>> {
        self.watchdog.as_ref()
    }

    /// 零锁刷新主线程心跳（未启用看门狗时为空操作）。
    pub fn beat_watchdog(&self) {
        if let Some(ref wd) = self.watchdog {
            wd.beat();
        }
    }

    /// 判断主线程是否已超过看门狗卡死判定阈值（未启用时恒为 `false`）。
    #[must_use]
    pub fn is_main_thread_hung(&self) -> bool {
        self.watchdog.as_ref().is_some_and(|wd| wd.is_hung())
    }

    /// 读取本地持久化记录与所有已注册外置提供者记录的合并视图（按时间戳降序）。
    #[must_use]
    pub fn load_all_records(&self) -> Vec<CrashRecord> {
        if let Some(ref store) = self.store {
            let refs: Vec<&dyn ExternalCrashProvider> =
                self.external_providers.iter().map(Arc::as_ref).collect();
            return store.load_merged(&refs);
        }
        let mut all = Vec::new();
        for provider in &self.external_providers {
            all.extend(provider.load_records());
        }
        all.sort_by_key(|a| std::cmp::Reverse(a.timestamp_unix_secs));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadcrumb_ring_caps_at_capacity_and_evicts_oldest() {
        let mut ring = CrashBreadcrumbRing::with_capacity(3);
        for frame in 1..=5 {
            ring.push(CrashBreadcrumb {
                frame,
                phase: "view",
                detail: format!("step={frame}"),
            });
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), 3);
        assert_eq!(snap[0].frame, 3);
        assert_eq!(snap[1].frame, 4);
        assert_eq!(snap[2].frame, 5);
    }

    #[test]
    fn panic_report_markdown_contains_all_structured_sections() {
        let report = PanicReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            location: "apps/showcase/src/layout_tree.rs:970:24".to_string(),
            message: "invalid NodeId".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: RuntimeMetadata {
                gpu_backend: Some("Vulkan".to_string()),
                gpu_adapter: Some("Test GPU".to_string()),
                extra: Some("mode=gallery".to_string()),
            },
            breadcrumbs: vec![CrashBreadcrumb {
                frame: 42,
                phase: "layout",
                detail: "nodes=128".to_string(),
            }],
            backtrace: "0: test_frame\n1: main".to_string(),
            issue_url: Some("https://github.com/unbound-ui/unbound-ui/issues/new".to_string()),
        };

        let md = report.to_markdown();
        assert!(md.contains("# Crash Diagnostic Report"));
        assert!(md.contains("unbound-showcase (0.1.0)"));
        assert!(md.contains("`apps/showcase/src/layout_tree.rs:970:24`"));
        assert!(md.contains("GPU Backend**: Vulkan"));
        assert!(md.contains("GPU Adapter**: Test GPU"));
        assert!(md.contains("frame=42 phase=layout nodes=128"));
        assert!(md.contains("## Backtrace"));
        assert!(md.contains("0: test_frame"));
        assert!(md.contains("https://github.com/unbound-ui/unbound-ui/issues/new"));
    }

    #[test]
    fn dialog_summary_truncates_overlong_messages() {
        let long_msg = "x".repeat(MAX_DIALOG_MESSAGE_CHARS + 50);
        let report = PanicReport {
            app_name: "demo".to_string(),
            app_version: "1.0.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            location: "src/main.rs:10:5".to_string(),
            message: long_msg,
            timestamp_unix_secs: 0,
            runtime: RuntimeMetadata::default(),
            breadcrumbs: Vec::new(),
            backtrace: String::new(),
            issue_url: None,
        };
        let summary = report.dialog_summary();
        assert!(summary.contains("src/main.rs:10:5"));
        assert!(summary.contains("..."));
    }

    #[test]
    fn dialog_guard_disables_native_popup_when_headless_or_disabled() {
        assert!(should_show_dialog(true, false));
        assert!(!should_show_dialog(false, false));
        assert!(!should_show_dialog(true, true));
        assert!(!should_show_dialog(false, true));
    }

    #[test]
    fn reentrancy_guard_blocks_nested_entry_and_restores_on_drop() {
        let flag = AtomicBool::new(false);
        assert!(
            flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        );
        {
            let _guard = ReentrancyReset(&flag);
            assert!(
                flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
            );
        }
        assert!(!flag.load(Ordering::SeqCst));
    }

    #[test]
    fn runtime_fault_report_markdown_contains_structured_sections() {
        let report = RuntimeFaultReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            fault_kind: RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                consecutive_failures: 3,
            },
            summary: "Shared GPU device lost 3 times in a row".to_string(),
            detail: "VK_ERROR_DEVICE_LOST".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: RuntimeMetadata {
                gpu_backend: Some("Vulkan".to_string()),
                gpu_adapter: Some("Test GPU".to_string()),
                extra: None,
            },
            breadcrumbs: vec![CrashBreadcrumb {
                frame: 99,
                phase: "gpu_recovery",
                detail: "multi_window_device_lost".to_string(),
            }],
            issue_url: Some("https://github.com/unbound-ui/unbound-ui/issues/new".to_string()),
        };

        let md = report.to_markdown();
        assert!(md.contains("# Runtime Fault Diagnostic Report"));
        assert!(md.contains("`GpuDeviceLostCircuitBreaker`"));
        assert!(md.contains("VK_ERROR_DEVICE_LOST"));
        assert!(md.contains("multi_window_device_lost"));
    }

    #[test]
    fn gpu_recovery_breaker_trips_at_threshold_and_requires_sustained_healthy_frames() {
        let mut breaker =
            GpuRecoveryBreaker::new(3, Duration::from_secs(15)).with_healthy_frames_to_reset(4);
        let t0 = Instant::now();
        assert!(!breaker.record_failure(t0));
        assert_eq!(breaker.consecutive_failures(), 1);
        // 偶发 1~3 帧健康渲染不得提前清零失败计数，避免周期性毒帧绕过熔断
        breaker.record_healthy_frame();
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 1);

        assert!(!breaker.record_failure(t0 + Duration::from_secs(1)));
        assert_eq!(breaker.consecutive_failures(), 2);
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 2);

        assert!(breaker.record_failure(t0 + Duration::from_secs(2)));
        assert_eq!(breaker.consecutive_failures(), 3);

        // 连续稳定 4 帧后才清零熔断计数
        for _ in 0..3 {
            breaker.record_healthy_frame();
            assert_eq!(breaker.consecutive_failures(), 3);
        }
        breaker.record_healthy_frame();
        assert_eq!(breaker.consecutive_failures(), 0);
        assert!(!breaker.record_failure(t0 + Duration::from_secs(3)));
    }

    #[test]
    fn view_panic_fault_kind_reports_expected_label() {
        let kind = RuntimeFaultKind::ViewPanic {
            boundary_key: 0xDEAD_BEEF,
        };
        assert_eq!(kind.label(), "ViewPanic");
    }

    #[test]
    fn build_gpu_runtime_metadata_populates_backend_adapter_and_rtss_flag() {
        let meta = build_gpu_runtime_metadata("Vulkan", "NVIDIA GeForce RTX 5070", true);
        assert_eq!(meta.gpu_backend.as_deref(), Some("Vulkan"));
        assert_eq!(meta.gpu_adapter.as_deref(), Some("NVIDIA GeForce RTX 5070"));
        assert_eq!(meta.extra.as_deref(), Some("rtss_layer_loaded=true"));

        let report = RuntimeFaultReport {
            app_name: "unbound-showcase".to_string(),
            app_version: "0.1.0".to_string(),
            framework_version: "0.1.0".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            thread_name: "main".to_string(),
            fault_kind: RuntimeFaultKind::GpuDeviceLostCircuitBreaker {
                consecutive_failures: 1,
            },
            summary: "RTSS conflict".to_string(),
            detail: "VK_ERROR_DEVICE_LOST".to_string(),
            timestamp_unix_secs: 1_700_000_000,
            runtime: meta,
            breadcrumbs: Vec::new(),
            issue_url: None,
        };
        let md = report.to_markdown();
        assert!(md.contains("- **GPU Backend**: Vulkan"));
        assert!(md.contains("- **GPU Adapter**: NVIDIA GeForce RTX 5070"));
        assert!(md.contains("- **Mode**: rtss_layer_loaded=true"));
        assert!(!md.contains("- **GPU Backend**: unknown"));
        assert!(!md.contains("- **GPU Adapter**: unknown"));

        let clean = build_gpu_runtime_metadata("Vulkan", "AMD Radeon RX 7900", false);
        assert_eq!(clean.extra.as_deref(), Some("rtss_layer_loaded=false"));
    }

    #[test]
    fn exit_classification_distinguishes_external_kill_from_confirmed_crash() {
        assert_eq!(
            classify_exit(Some(0), false, false),
            ExitClassification::NormalExit
        );
        assert_eq!(
            classify_exit(Some(STATUS_CONTROL_C_EXIT), false, false),
            ExitClassification::ExternalOrUnknownAbruptExit
        );
        assert_eq!(
            classify_exit(Some(1), false, false),
            ExitClassification::ExternalOrUnknownAbruptExit
        );
        assert_eq!(
            classify_exit(Some(1), false, true),
            ExitClassification::ConfirmedCrash
        );
    }

    #[test]
    fn crash_record_store_persists_merges_and_exports() {
        struct DummyProvider;
        impl ExternalCrashProvider for DummyProvider {
            fn provider_name(&self) -> &str {
                "crd-dll"
            }
            fn load_records(&self) -> Vec<CrashRecord> {
                vec![CrashRecord {
                    id: "ext-1".to_owned(),
                    timestamp_unix_secs: 200,
                    app_name: "CRD".to_owned(),
                    app_version: "1.0.0".to_owned(),
                    source: CrashSource::External {
                        provider: "crd-dll".to_owned(),
                    },
                    summary: "DLL UEF".to_owned(),
                    detail: "access violation".to_owned(),
                    attachment_paths: vec!["a.dmp".to_owned()],
                    silent: true,
                }]
            }
        }

        let dir =
            std::env::temp_dir().join(format!("unbound_crash_store_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = CrashRecordStore::new(&dir);
        let local_rec = CrashRecord {
            id: "local-1".to_owned(),
            timestamp_unix_secs: 100,
            app_name: "Dunting".to_owned(),
            app_version: "0.9.0".to_owned(),
            source: CrashSource::Panic,
            summary: "Panic in worker".to_owned(),
            detail: "stack".to_owned(),
            attachment_paths: Vec::new(),
            silent: true,
        };
        store.append(local_rec.clone()).expect("append");
        let provider = DummyProvider;
        let merged = store.load_merged(&[&provider]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].id, "ext-1");
        assert_eq!(merged[1].id, "local-1");

        let export_path = dir.join("export.md");
        CrashRecordStore::export_record_markdown(&local_rec, &export_path).expect("export");
        let content = std::fs::read_to_string(&export_path).expect("read");
        assert!(content.contains("Panic in worker"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watchdog_heartbeat_is_zero_lock_and_tracks_stall() {
        let wd = MainThreadWatchdog::new(std::time::Duration::from_millis(50));
        wd.beat();
        assert!(!wd.is_hung());
    }

    #[test]
    fn crash_export_redacts_secrets_home_paths_and_neutralizes_markdown_fences() {
        let dir = std::env::temp_dir().join(format!("unbound-crash-redact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("export.md");
        let record = CrashRecord {
            id: "rec-1".to_owned(),
            timestamp_unix_secs: 1_700_000_000,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "panic\n# injected".to_owned(),
            detail: "Authorization: secret123 Bearer tok_abc ghp_1234567890abcdef api_key=mysecret\npath=/home/alice/work\n```injected\nend".to_owned(),
            attachment_paths: vec!["/Users/bob/secret.log".to_owned()],
            silent: false,
        };
        CrashRecordStore::export_record_markdown(&record, &dest).expect("export succeeds");
        let content = std::fs::read_to_string(&dest).expect("read exported md");
        assert!(!content.contains("secret123"));
        assert!(!content.contains("tok_abc"));
        assert!(!content.contains("ghp_1234567890abcdef"));
        assert!(!content.contains("mysecret"));
        assert!(!content.contains("/home/alice/"));
        assert!(!content.contains("/Users/bob/"));
        assert!(content.contains("/home/<user>/work"));
        assert!(content.contains("/Users/<user>/secret.log"));
        assert!(content.contains("````text"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn crash_store_and_export_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let dir =
            std::env::temp_dir().join(format!("unbound-crash-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"safe").expect("write victim");
        let link = dir.join("export.md");
        symlink(&victim, &link).expect("create symlink");

        let record = CrashRecord {
            id: "rec-2".to_owned(),
            timestamp_unix_secs: 1_700_000_001,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "test".to_owned(),
            detail: "detail".to_owned(),
            attachment_paths: Vec::new(),
            silent: false,
        };
        assert!(CrashRecordStore::export_record_markdown(&record, &link).is_err());
        assert_eq!(std::fs::read(&victim).expect("victim intact"), b"safe");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_export_markdown_localizes_headings_via_typed_catalog() {
        let dir = std::env::temp_dir().join(format!("unbound-crash-i18n-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let record = CrashRecord {
            id: "rec-i18n".to_owned(),
            timestamp_unix_secs: 1_700_000_002,
            app_name: "demo".to_owned(),
            app_version: "1.0.0".to_owned(),
            source: CrashSource::RuntimeFault,
            summary: "panic summary".to_owned(),
            detail: "stack frame".to_owned(),
            attachment_paths: vec!["/tmp/a.log".to_owned()],
            silent: false,
        };

        {
            let _guard = crate::i18n::test_support::GlobalLocaleGuard::with_locale(
                unbound_i18n::Locale::EnUs,
            );
            let en_path = dir.join("en.md");
            CrashRecordStore::export_record_markdown(&record, &en_path).expect("export en");
            let en = std::fs::read_to_string(&en_path).expect("read en");
            let copy = crate::i18n::AppDialogStrings::for_locale(unbound_i18n::Locale::EnUs);
            assert!(en.contains(&copy.fmt_crash_export_title("panic summary")));
            assert!(en.contains(copy.crash_export_details_heading));
            assert!(en.contains(copy.crash_export_attachments_heading));
        }

        {
            let _guard = crate::i18n::test_support::GlobalLocaleGuard::with_locale(
                unbound_i18n::Locale::ZhCn,
            );
            let zh_path = dir.join("zh.md");
            CrashRecordStore::export_record_markdown(&record, &zh_path).expect("export zh");
            let zh = std::fs::read_to_string(&zh_path).expect("read zh");
            let copy = crate::i18n::AppDialogStrings::for_locale(unbound_i18n::Locale::ZhCn);
            assert!(zh.contains(&copy.fmt_crash_export_title("panic summary")));
            assert!(zh.contains(copy.crash_export_details_heading));
            assert!(zh.contains(copy.crash_export_attachments_heading));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flight_snapshot_summary_zero_alloc_writes_structured_line() {
        let mut buf = [0u8; 512];
        let written = write_flight_snapshot_summary_zero_alloc(&mut buf);
        assert!(written > 0);
        let text = std::str::from_utf8(&buf[..written]).expect("valid utf8 summary");
        assert!(text.starts_with("flight: "));
        assert!(text.contains("frame="));

        // 极小缓冲区截断时仍应保持有效 UTF-8 且不越界。
        let mut tiny = [0u8; 12];
        let tiny_written = write_flight_snapshot_summary_zero_alloc(&mut tiny);
        assert!(tiny_written <= tiny.len());
        assert!(std::str::from_utf8(&tiny[..tiny_written]).is_ok());
    }

    #[test]
    fn crash_runtime_memory_only_and_presets_work_without_disk_io() {
        struct MockExternalProvider;
        impl ExternalCrashProvider for MockExternalProvider {
            fn provider_name(&self) -> &str {
                "mock-ext"
            }

            fn load_records(&self) -> Vec<CrashRecord> {
                vec![CrashRecord {
                    id: "mock-ext-1".to_owned(),
                    timestamp_unix_secs: 42,
                    app_name: "MockHost".to_owned(),
                    app_version: "1.0.0".to_owned(),
                    source: CrashSource::External {
                        provider: "mock-ext".to_owned(),
                    },
                    summary: "external record".to_owned(),
                    detail: "details".to_owned(),
                    attachment_paths: Vec::new(),
                    silent: true,
                }]
            }
        }

        let silent_rt = CrashRuntime::memory_only("test-silent")
            .preset(CrashPreset::SilentTool)
            .native_guard(false)
            .external_provider(Arc::new(MockExternalProvider))
            .install();
        assert_eq!(silent_rt.preset(), CrashPreset::SilentTool);
        assert!(silent_rt.store().is_none());
        assert!(silent_rt.watchdog().is_none());
        assert!(!silent_rt.is_main_thread_hung());
        silent_rt.beat_watchdog();
        let records = silent_rt.load_all_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, "mock-ext-1");

        let desktop_rt = CrashRuntime::memory_only("test-desktop")
            .preset(CrashPreset::DesktopApp)
            .native_guard(false)
            .install();
        assert_eq!(desktop_rt.preset(), CrashPreset::DesktopApp);
        assert!(desktop_rt.watchdog().is_some());
        desktop_rt.beat_watchdog();
        assert!(!desktop_rt.is_main_thread_hung());

        let debugger_rt = CrashRuntime::memory_only("test-debugger")
            .preset(CrashPreset::DebuggerHost)
            .native_guard(false)
            .disable_watchdog()
            .install();
        assert_eq!(debugger_rt.preset(), CrashPreset::DebuggerHost);
        assert!(debugger_rt.watchdog().is_none());
    }

    #[test]
    fn crash_preset_bare_surface_policy_and_memory_only_runtime() {
        // 1. 校验 BareSurface 预设默认关闭弹窗/剪贴板/全内存转储/看门狗，保留原生崩溃守卫。
        let bare_defaults = CrashPreset::BareSurface.default_policy();
        assert!(!bare_defaults.interactive_dialog);
        assert!(!bare_defaults.copy_to_clipboard);
        assert!(!bare_defaults.include_full_memory_dump);
        assert!(bare_defaults.native_guard);
        assert!(bare_defaults.watchdog_threshold.is_none());

        // 2. 复用 CrashRuntime::memory_only 接缝校验构建期解析与安装态行为。
        let builder =
            CrashRuntime::memory_only("test-bare-surface").preset(CrashPreset::BareSurface);
        assert_eq!(builder.resolve_policy(), bare_defaults);

        let bare_rt = builder.native_guard(false).install();
        assert_eq!(bare_rt.preset(), CrashPreset::BareSurface);
        assert_eq!(
            bare_rt.policy(),
            CrashPresetPolicy {
                native_guard: false,
                ..bare_defaults
            }
        );
        assert!(bare_rt.store().is_none());
        assert!(bare_rt.watchdog().is_none());
        assert!(!bare_rt.is_main_thread_hung());
        bare_rt.beat_watchdog();

        // 无锁帧飞行记录仪与零堆分配诊断摘要写入器在 BareSurface 下保持可用。
        let mut summary_buf = [0u8; 256];
        let written = write_flight_snapshot_summary_zero_alloc(&mut summary_buf);
        assert!(written > 0);
        let summary = std::str::from_utf8(&summary_buf[..written]).expect("valid utf8 summary");
        assert!(summary.starts_with("flight: "));

        // 3. 校验 BareSurface 仍允许调用方按字段显式覆写。
        let custom_watchdog = Duration::from_secs(30);
        let overridden_rt = CrashRuntime::memory_only("test-bare-surface-override")
            .preset(CrashPreset::BareSurface)
            .native_guard(false)
            .watchdog_threshold(custom_watchdog)
            .install();
        assert_eq!(overridden_rt.preset(), CrashPreset::BareSurface);
        assert_eq!(
            overridden_rt.policy().watchdog_threshold,
            Some(custom_watchdog)
        );
        assert!(overridden_rt.watchdog().is_some());

        // 4. 确认既有预设默认策略保持不变。
        assert_eq!(
            CrashPreset::DesktopApp.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DESKTOP_WATCHDOG_SECS)),
            }
        );
        assert_eq!(
            CrashPreset::SilentTool.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: false,
                copy_to_clipboard: false,
                include_full_memory_dump: false,
                native_guard: true,
                watchdog_threshold: None,
            }
        );
        assert_eq!(
            CrashPreset::DebuggerHost.default_policy(),
            CrashPresetPolicy {
                interactive_dialog: true,
                copy_to_clipboard: true,
                include_full_memory_dump: true,
                native_guard: true,
                watchdog_threshold: Some(Duration::from_secs(DEFAULT_DEBUGGER_WATCHDOG_SECS)),
            }
        );
    }
}
