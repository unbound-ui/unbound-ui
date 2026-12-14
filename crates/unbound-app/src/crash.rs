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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use unbound_platform::{ClipboardProvider, SystemClipboard, show_native_crash_dialog};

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
}
