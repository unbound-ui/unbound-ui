//! 零侵入启动里程碑追踪与端到端性能观测契约（ADR-0092）。
//!
//! 本模块为框架及上层桌面应用提供统一的启动阶段打点能力：
//!
//! * 由环境变量 `UNBOUND_STARTUP_TRACE=1` 与 `UNBOUND_EXIT_AFTER_FIRST_PRESENT=1`
//!   （并支持 CLI 旗标 `--startup-trace`、`--exit-after-first-present` 覆盖）控制；
//! * 未启用时完全跳过操作系统进程时间查询、堆分配与日志输出，保持零运行时开销；
//! * 启用时将时间零点 `t=0` 锚定到操作系统进程真实创建时间（Windows 通过
//!   `GetProcessTimes`，Linux 通过 `/proc/self/stat` 与 `/proc/uptime` 换算），
//!   覆盖操作系统加载器进入 `main` 之前的真实耗时；
//! * 在首帧呈现与交互就绪节点输出机器可读的单行 JSON 里程碑，完整包含 8 项必选字段，
//!   并提供可替换时钟源与输出写入器的高层测试接缝。

use std::io::Write;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// 启用启动里程碑追踪的环境变量名。
pub const ENV_STARTUP_TRACE: &str = "UNBOUND_STARTUP_TRACE";

/// 启用首帧呈现后自动退出的环境变量名。
pub const ENV_EXIT_AFTER_FIRST_PRESENT: &str = "UNBOUND_EXIT_AFTER_FIRST_PRESENT";

/// 启用启动里程碑追踪的命令行旗标。
pub const ARG_STARTUP_TRACE: &str = "--startup-trace";

/// 启用首帧呈现后自动退出的命令行旗标。
pub const ARG_EXIT_AFTER_FIRST_PRESENT: &str = "--exit-after-first-present";

/// 启动追踪与自动退出开关配置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StartupTraceConfig {
    /// 是否启用 `StartupTrace` 里程碑采集与 JSON 输出。
    pub enabled: bool,
    /// 是否在首帧呈现完成后自动退出进程（用于自动化启动基准测试）。
    pub exit_after_first_present: bool,
}

impl StartupTraceConfig {
    /// 从当前进程命令行参数与环境变量解析启动追踪配置（CLI 优先于环境变量）。
    #[must_use]
    pub fn from_env_and_args() -> Self {
        parse_startup_trace_config_from(std::env::args(), |key| std::env::var(key).ok())
    }

    /// 仅从当前进程环境变量解析启动追踪配置。
    #[must_use]
    pub fn from_env() -> Self {
        parse_startup_trace_config_from(std::iter::empty::<&str>(), |key| std::env::var(key).ok())
    }
}

/// 判定布尔型环境变量或等号参数值（`1`/`true` 为真，`0`/`false` 为假）。
fn parse_bool_flag(raw: &str) -> Option<bool> {
    let trimmed = raw.trim();
    if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
        Some(true)
    } else if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// 纯函数：依据命令行参数序列与环境变量查找闭包解析 [`StartupTraceConfig`]（CLI 优先于环境变量）。
///
/// 遇到 `--` 透传分隔符后停止解析后续参数，保留给业务层自行消费。
#[must_use]
pub fn parse_startup_trace_config_from<I, S, F>(args: I, mut env_lookup: F) -> StartupTraceConfig
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
    F: FnMut(&str) -> Option<String>,
{
    let mut cfg = StartupTraceConfig::default();

    // 1. 先加载环境变量作为默认配置。
    if let Some(val) = env_lookup(ENV_STARTUP_TRACE)
        && let Some(parsed) = parse_bool_flag(&val)
    {
        cfg.enabled = parsed;
    }
    if let Some(val) = env_lookup(ENV_EXIT_AFTER_FIRST_PRESENT)
        && let Some(parsed) = parse_bool_flag(&val)
    {
        cfg.exit_after_first_present = parsed;
    }

    // 2. 再按顺序应用 CLI 旗标，CLI 严格覆盖环境变量。
    for raw_arg in args {
        let arg = raw_arg.as_ref();
        if arg == "--" {
            break;
        }
        if arg == ARG_STARTUP_TRACE {
            cfg.enabled = true;
        } else if let Some(val) = arg.strip_prefix("--startup-trace=") {
            if let Some(parsed) = parse_bool_flag(val) {
                cfg.enabled = parsed;
            }
        } else if arg == ARG_EXIT_AFTER_FIRST_PRESENT {
            cfg.exit_after_first_present = true;
        } else if let Some(val) = arg.strip_prefix("--exit-after-first-present=")
            && let Some(parsed) = parse_bool_flag(val)
        {
            cfg.exit_after_first_present = parsed;
        }
    }

    cfg
}

/// 判断单个参数是否为 `StartupTrace` 保留的框架旗标。
#[must_use]
fn is_startup_trace_arg(arg: &str) -> bool {
    arg == ARG_STARTUP_TRACE
        || arg == ARG_EXIT_AFTER_FIRST_PRESENT
        || arg.starts_with("--startup-trace=")
        || arg.starts_with("--exit-after-first-present=")
}

/// 纯函数：从参数序列中剥离 `StartupTrace` 保留旗标，遇到 `--` 后原样保留后续全部参数。
#[must_use]
pub fn strip_startup_trace_args<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = Vec::new();
    let mut passthrough = false;
    for raw_arg in args {
        let arg = raw_arg.as_ref();
        if passthrough {
            out.push(arg.to_owned());
            continue;
        }
        if arg == "--" {
            passthrough = true;
            out.push(arg.to_owned());
            continue;
        }
        if !is_startup_trace_arg(arg) {
            out.push(arg.to_owned());
        }
    }
    out
}

/// 启动生命周期的标准里程碑枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartupMilestone {
    /// 进入 `main` 或运行时入口时刻。
    MainEntry,
    /// 原生窗口创建完成时刻。
    WindowCreated,
    /// Vulkan 图形设备与基础渲染管线就绪时刻。
    GpuReady,
    /// 核心字体加载与文本引擎就绪时刻。
    TextReady,
    /// 首帧 CPU 侧视图构建、布局、文本排版与命令录制完成时刻。
    FirstFrameCpu,
    /// 首帧提交并完成呈现时刻。
    FirstPresent,
    /// 首帧后交互就绪（窗口可见且进入事件循环可响应输入）时刻。
    InteractiveReady,
}

/// 机器可读的单行 JSON 启动里程碑报告契约（8 项必选字段）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartupTraceReport {
    /// 从 OS 进程创建到进入 `main` 入口的耗时（毫秒）。
    pub main_entry_ms: f64,
    /// 从 OS 进程创建到原生窗口创建完成的耗时（毫秒）。
    pub window_created_ms: f64,
    /// 从 OS 进程创建到 GPU 设备就绪的耗时（毫秒）。
    pub gpu_ready_ms: f64,
    /// 从 OS 进程创建到文本子系统就绪的耗时（毫秒）。
    pub text_ready_ms: f64,
    /// 从 OS 进程创建到首帧 CPU 侧准备完成的耗时（毫秒）。
    pub first_frame_cpu_ms: f64,
    /// 从 OS 进程创建到首帧呈现完成的耗时（毫秒）。
    pub first_present_ms: f64,
    /// 从 OS 进程创建到交互就绪的耗时（毫秒）。
    pub interactive_ready_ms: f64,
    /// 本次启动是否命中磁盘持久化 `VkPipelineCache`。
    pub pipeline_cache_hit: bool,
}

impl StartupTraceReport {
    /// 序列化为不含换行符的合法单行 JSON 字符串。
    ///
    /// # Errors
    /// 透传 `serde_json` 序列化错误。
    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// 校验全部 7 个时间里程碑均为有限非负数且满足单调非递减约束。
    #[must_use]
    pub fn is_monotonic_non_decreasing(&self) -> bool {
        let values = [
            self.main_entry_ms,
            self.window_created_ms,
            self.gpu_ready_ms,
            self.text_ready_ms,
            self.first_frame_cpu_ms,
            self.first_present_ms,
            self.interactive_ready_ms,
        ];
        if !values.iter().all(|v| v.is_finite() && *v >= 0.0) {
            return false;
        }
        values.windows(2).all(|pair| pair[0] <= pair[1])
    }
}

/// 可替换的启动追踪时钟源抽象（用于 L1 确定性单测注入）。
pub trait StartupClock {
    /// 查询从操作系统进程真实创建时间到追踪器初始化时刻的偏移时长。
    ///
    /// 注意：仅当 `StartupTrace` 处于启用状态时才会调用此方法；禁用态绝不调用。
    fn process_start_offset(&self) -> Duration;

    /// 查询自追踪器初始化以来的单调递增耗时。
    fn elapsed_since_init(&self) -> Duration;
}

/// 生产环境默认时钟源：结合 OS 进程创建时间与 `std::time::Instant` 单调时钟。
#[derive(Clone, Copy, Debug)]
pub struct SystemStartupClock {
    init_instant: Instant,
}

impl Default for SystemStartupClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemStartupClock {
    /// 创建以当前时刻为单调锚点的系统时钟源。
    #[must_use]
    pub fn new() -> Self {
        Self {
            init_instant: Instant::now(),
        }
    }
}

impl StartupClock for SystemStartupClock {
    fn process_start_offset(&self) -> Duration {
        query_os_process_start_offset().unwrap_or(Duration::ZERO)
    }

    fn elapsed_since_init(&self) -> Duration {
        self.init_instant.elapsed()
    }
}

/// 将 Windows `FILETIME`（100 纳秒为单位）的起止差值换算为 [`Duration`]。
///
/// 若系统时钟发生回拨导致 `now_100ns < creation_100ns`，钳制返回 `Duration::ZERO`。
#[must_use]
pub const fn windows_filetime_elapsed_duration(creation_100ns: u64, now_100ns: u64) -> Duration {
    let delta_100ns = now_100ns.saturating_sub(creation_100ns);
    let secs = delta_100ns / 10_000_000;
    let rem_100ns = delta_100ns % 10_000_000;
    Duration::new(secs, (rem_100ns as u32) * 100)
}

/// 从 Linux `/proc/self/stat` 文本中提取第 22 字段 `starttime`（单位：clock ticks）。
///
/// 按内核格式严格跳过进程名 `comm` 的最后一个右括号 `')'`，避免进程名含空格或括号时解析错位。
#[must_use]
pub fn parse_linux_proc_stat_starttime_ticks(stat_content: &str) -> Option<u64> {
    let rparen = stat_content.rfind(')')?;
    let after_comm = stat_content.get(rparen + 1..)?;
    // 跳过 `pid (comm)` 后，首个字段是第 3 字段 `state`（索引 0），
    // 因此第 22 字段 `starttime` 位于 `split_whitespace()` 的索引 19。
    after_comm.split_whitespace().nth(19)?.parse::<u64>().ok()
}

/// 从 Linux `/proc/uptime` 文本中提取首个浮点数（系统开机至今的秒数）。
#[must_use]
pub fn parse_linux_proc_uptime_secs(uptime_content: &str) -> Option<f64> {
    let first = uptime_content.split_whitespace().next()?;
    let secs = first.parse::<f64>().ok()?;
    if secs.is_finite() && secs >= 0.0 {
        Some(secs)
    } else {
        None
    }
}

/// 将 Linux 进程启动 ticks、系统运行秒数与 `CLK_TCK` 换算为进程已运行 [`Duration`]。
///
/// 当 `clk_tck == 0` 或数值无效时返回 `None`；当计算结果为负（时钟微抖动）时钳制为 `Duration::ZERO`。
#[must_use]
pub fn linux_process_elapsed_duration(
    starttime_ticks: u64,
    uptime_secs: f64,
    clk_tck: u64,
) -> Option<Duration> {
    if clk_tck == 0 || !uptime_secs.is_finite() || uptime_secs < 0.0 {
        return None;
    }
    let start_secs = (starttime_ticks as f64) / (clk_tck as f64);
    let elapsed_secs = (uptime_secs - start_secs).max(0.0);
    if !elapsed_secs.is_finite() {
        return None;
    }
    Some(Duration::from_secs_f64(elapsed_secs))
}

/// 查询当前操作系统进程自真实创建时刻至今的耗时。
#[must_use]
pub fn query_os_process_start_offset() -> Option<Duration> {
    #[cfg(windows)]
    {
        query_windows_process_start_offset()
    }
    #[cfg(target_os = "linux")]
    {
        query_linux_process_start_offset()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(windows)]
fn query_windows_process_start_offset() -> Option<Duration> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    impl FileTime {
        const fn as_u64(self) -> u64 {
            ((self.high_date_time as u64) << 32) | (self.low_date_time as u64)
        }
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            process: isize,
            creation_time: *mut FileTime,
            exit_time: *mut FileTime,
            kernel_time: *mut FileTime,
            user_time: *mut FileTime,
        ) -> i32;
        fn GetSystemTimeAsFileTime(system_time_as_file_time: *mut FileTime);
    }

    let mut creation = FileTime::default();
    let mut exit = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    let mut now = FileTime::default();

    // SAFETY: 传入本地栈上对齐且可写的 `FileTime` 指针，句柄来自 `GetCurrentProcess` 伪句柄。
    let ok = unsafe {
        let handle = GetCurrentProcess();
        let res = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        if res != 0 {
            GetSystemTimeAsFileTime(&mut now);
        }
        res != 0
    };

    if !ok {
        return None;
    }
    Some(windows_filetime_elapsed_duration(
        creation.as_u64(),
        now.as_u64(),
    ))
}

#[cfg(target_os = "linux")]
fn query_linux_process_start_offset() -> Option<Duration> {
    // Linux `_SC_CLK_TCK` 常量值为 2。
    const SC_CLK_TCK: i32 = 2;

    unsafe extern "C" {
        fn sysconf(name: i32) -> isize;
    }

    let stat_content = std::fs::read_to_string("/proc/self/stat").ok()?;
    let uptime_content = std::fs::read_to_string("/proc/uptime").ok()?;
    let starttime_ticks = parse_linux_proc_stat_starttime_ticks(&stat_content)?;
    let uptime_secs = parse_linux_proc_uptime_secs(&uptime_content)?;
    // SAFETY: `sysconf(_SC_CLK_TCK)` 为无副作用的只读 POSIX 查询。
    let raw_tck = unsafe { sysconf(SC_CLK_TCK) };
    let clk_tck = u64::try_from(raw_tck)
        .ok()
        .filter(|&v| v > 0)
        .unwrap_or(100);
    linux_process_elapsed_duration(starttime_ticks, uptime_secs, clk_tck)
}

/// 将 [`Duration`] 转换为保留三位小数（微秒精度）的毫秒浮点数。
#[inline]
#[must_use]
fn duration_to_rounded_ms(duration: Duration) -> f64 {
    let raw_ms = duration.as_secs_f64() * 1_000.0;
    (raw_ms * 1_000.0).round() / 1_000.0
}

/// 启用态内部状态，仅在 `StartupTraceConfig::enabled == true` 时构造。
#[derive(Debug)]
struct ActiveTrace<C: StartupClock> {
    clock: C,
    base_offset: Duration,
    last_recorded_ms: f64,
    main_entry_ms: Option<f64>,
    window_created_ms: Option<f64>,
    gpu_ready_ms: Option<f64>,
    text_ready_ms: Option<f64>,
    first_frame_cpu_ms: Option<f64>,
    first_present_ms: Option<f64>,
    interactive_ready_ms: Option<f64>,
    pipeline_cache_hit: bool,
    emitted: bool,
}

impl<C: StartupClock> ActiveTrace<C> {
    fn new(clock: C) -> Self {
        let base_offset = clock.process_start_offset();
        Self {
            clock,
            base_offset,
            last_recorded_ms: 0.0,
            main_entry_ms: None,
            window_created_ms: None,
            gpu_ready_ms: None,
            text_ready_ms: None,
            first_frame_cpu_ms: None,
            first_present_ms: None,
            interactive_ready_ms: None,
            pipeline_cache_hit: false,
            emitted: false,
        }
    }

    #[inline]
    fn sample_monotonic_ms(&mut self) -> f64 {
        let total = self
            .base_offset
            .saturating_add(self.clock.elapsed_since_init());
        let ms = duration_to_rounded_ms(total).max(self.last_recorded_ms);
        self.last_recorded_ms = ms;
        ms
    }

    fn mark(&mut self, milestone: StartupMilestone) -> f64 {
        let ms = self.sample_monotonic_ms();
        match milestone {
            StartupMilestone::MainEntry => self.main_entry_ms = Some(ms),
            StartupMilestone::WindowCreated => self.window_created_ms = Some(ms),
            StartupMilestone::GpuReady => self.gpu_ready_ms = Some(ms),
            StartupMilestone::TextReady => self.text_ready_ms = Some(ms),
            StartupMilestone::FirstFrameCpu => self.first_frame_cpu_ms = Some(ms),
            StartupMilestone::FirstPresent => self.first_present_ms = Some(ms),
            StartupMilestone::InteractiveReady => self.interactive_ready_ms = Some(ms),
        }
        ms
    }

    /// 构造完整 8 字段里程碑报告，未显式打点的中间阶段承接前驱值以严格保证单调非递减。
    fn build_report(&self) -> StartupTraceReport {
        let floor = duration_to_rounded_ms(self.base_offset);
        let main_entry_ms = self.main_entry_ms.unwrap_or(floor).max(0.0);
        let window_created_ms = self
            .window_created_ms
            .unwrap_or(main_entry_ms)
            .max(main_entry_ms);
        let gpu_ready_ms = self
            .gpu_ready_ms
            .unwrap_or(window_created_ms)
            .max(window_created_ms);
        let text_ready_ms = self.text_ready_ms.unwrap_or(gpu_ready_ms).max(gpu_ready_ms);
        let first_frame_cpu_ms = self
            .first_frame_cpu_ms
            .unwrap_or(text_ready_ms)
            .max(text_ready_ms);
        let first_present_ms = self
            .first_present_ms
            .unwrap_or(first_frame_cpu_ms)
            .max(first_frame_cpu_ms);
        let interactive_ready_ms = self
            .interactive_ready_ms
            .unwrap_or(first_present_ms)
            .max(first_present_ms);

        StartupTraceReport {
            main_entry_ms,
            window_created_ms,
            gpu_ready_ms,
            text_ready_ms,
            first_frame_cpu_ms,
            first_present_ms,
            interactive_ready_ms,
            pipeline_cache_hit: self.pipeline_cache_hit,
        }
    }
}

/// 零侵入启动里程碑追踪器。
///
/// 当 [`StartupTraceConfig::enabled`] 为 `false` 时，内部不持有活跃状态，
/// 不会执行任何 OS 进程时间查询或输出写入。
#[derive(Debug)]
pub struct StartupTrace<C: StartupClock = SystemStartupClock> {
    config: StartupTraceConfig,
    active: Option<ActiveTrace<C>>,
}

impl StartupTrace<SystemStartupClock> {
    /// 构造完全禁用的零开销追踪器。
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            config: StartupTraceConfig {
                enabled: false,
                exit_after_first_present: false,
            },
            active: None,
        }
    }

    /// 按当前进程命令行参数与环境变量构造追踪器（未启用时不查询 OS 进程时间）。
    #[must_use]
    pub fn from_env_and_args() -> Self {
        Self::from_config(StartupTraceConfig::from_env_and_args())
    }

    /// 仅按当前进程环境变量构造追踪器（未启用时不查询 OS 进程时间）。
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_config(StartupTraceConfig::from_env())
    }

    /// 按显式配置构造使用系统时钟的追踪器。
    #[must_use]
    pub fn from_config(config: StartupTraceConfig) -> Self {
        Self::from_config_with_clock_factory(config, SystemStartupClock::new)
    }
}

impl<C: StartupClock> StartupTrace<C> {
    /// 使用自定义时钟源工厂构造追踪器：仅当 `config.enabled == true` 时调用工厂与 OS 偏移查询。
    #[must_use]
    pub fn from_config_with_clock_factory<F>(config: StartupTraceConfig, clock_factory: F) -> Self
    where
        F: FnOnce() -> C,
    {
        let active = if config.enabled {
            Some(ActiveTrace::new(clock_factory()))
        } else {
            None
        };
        Self { config, active }
    }

    /// 使用已构造的自定义时钟源初始化追踪器：仅当 `config.enabled == true` 时查询 `process_start_offset`。
    #[must_use]
    pub fn from_config_with_clock(config: StartupTraceConfig, clock: C) -> Self {
        Self::from_config_with_clock_factory(config, || clock)
    }

    /// 返回当前生效配置。
    #[inline]
    #[must_use]
    pub const fn config(&self) -> StartupTraceConfig {
        self.config
    }

    /// 当前追踪器是否处于启用状态。
    #[inline]
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.active.is_some()
    }

    /// 当前是否请求在首帧呈现后自动退出进程。
    #[inline]
    #[must_use]
    pub const fn exit_after_first_present(&self) -> bool {
        self.config.exit_after_first_present
    }

    /// 记录指定里程碑耗时（毫秒）；禁用态直接返回 `None` 且不访问时钟。
    #[inline]
    pub fn mark(&mut self, milestone: StartupMilestone) -> Option<f64> {
        self.active.as_mut().map(|active| active.mark(milestone))
    }

    /// 记录进入 `main` 入口时刻。
    #[inline]
    pub fn mark_main_entry(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::MainEntry)
    }

    /// 记录原生窗口创建完成时刻。
    #[inline]
    pub fn mark_window_created(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::WindowCreated)
    }

    /// 记录 GPU 设备就绪时刻。
    #[inline]
    pub fn mark_gpu_ready(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::GpuReady)
    }

    /// 记录文本子系统就绪时刻。
    #[inline]
    pub fn mark_text_ready(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::TextReady)
    }

    /// 记录首帧 CPU 侧准备完成时刻。
    #[inline]
    pub fn mark_first_frame_cpu(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::FirstFrameCpu)
    }

    /// 记录首帧呈现完成时刻。
    #[inline]
    pub fn mark_first_present(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::FirstPresent)
    }

    /// 记录交互就绪时刻。
    #[inline]
    pub fn mark_interactive_ready(&mut self) -> Option<f64> {
        self.mark(StartupMilestone::InteractiveReady)
    }

    /// 记录本次启动是否命中磁盘 `VkPipelineCache`；禁用态为空操作。
    #[inline]
    pub fn set_pipeline_cache_hit(&mut self, hit: bool) {
        if let Some(active) = self.active.as_mut() {
            active.pipeline_cache_hit = hit;
        }
    }

    /// 生成当前里程碑快照报告；禁用态返回 `None`。
    #[must_use]
    pub fn report(&self) -> Option<StartupTraceReport> {
        self.active.as_ref().map(ActiveTrace::build_report)
    }

    /// 将单行 JSON 里程碑写入指定输出流（含末尾换行）。
    ///
    /// 禁用态返回 `Ok(false)` 且不写入任何字节；启用态写入后返回 `Ok(true)`。
    ///
    /// # Errors
    /// 当序列化或写入底层流失败时返回 I/O 错误。
    pub fn emit_to<W: Write + ?Sized>(&mut self, writer: &mut W) -> std::io::Result<bool> {
        let Some(active) = self.active.as_mut() else {
            return Ok(false);
        };
        let report = active.build_report();
        let line = serde_json::to_string(&report)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        writeln!(writer, "{line}")?;
        writer.flush()?;
        active.emitted = true;
        Ok(true)
    }

    /// 仅在尚未输出过时向指定输出流写入一次单行 JSON 里程碑（幂等防重）。
    ///
    /// # Errors
    /// 当序列化或写入底层流失败时返回 I/O 错误。
    pub fn emit_once_to<W: Write + ?Sized>(&mut self, writer: &mut W) -> std::io::Result<bool> {
        let Some(active) = self.active.as_ref() else {
            return Ok(false);
        };
        if active.emitted {
            return Ok(false);
        }
        self.emit_to(writer)
    }

    /// 向标准错误输出（stderr）写入一次单行 JSON 里程碑。
    ///
    /// # Errors
    /// 当写入 stderr 失败时返回 I/O 错误。
    pub fn emit_once_stderr(&mut self) -> std::io::Result<bool> {
        if !self.is_enabled() {
            return Ok(false);
        }
        let mut stderr = std::io::stderr().lock();
        self.emit_once_to(&mut stderr)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use super::*;

    /// 测试用可控时钟源：记录所有调用次数并按脚本返回递增耗时。
    struct MockClock {
        offset: Duration,
        elapsed_ms: Rc<Cell<u64>>,
        offset_calls: Rc<Cell<usize>>,
        elapsed_calls: Rc<Cell<usize>>,
    }

    impl MockClock {
        fn new(
            offset_ms: u64,
            elapsed_ms: Rc<Cell<u64>>,
            offset_calls: Rc<Cell<usize>>,
            elapsed_calls: Rc<Cell<usize>>,
        ) -> Self {
            Self {
                offset: Duration::from_millis(offset_ms),
                elapsed_ms,
                offset_calls,
                elapsed_calls,
            }
        }
    }

    impl StartupClock for MockClock {
        fn process_start_offset(&self) -> Duration {
            self.offset_calls.set(self.offset_calls.get() + 1);
            self.offset
        }

        fn elapsed_since_init(&self) -> Duration {
            self.elapsed_calls.set(self.elapsed_calls.get() + 1);
            Duration::from_millis(self.elapsed_ms.get())
        }
    }

    #[test]
    fn disabled_trace_has_zero_clock_queries_and_no_output() {
        let elapsed_ms = Rc::new(Cell::new(0));
        let offset_calls = Rc::new(Cell::new(0));
        let elapsed_calls = Rc::new(Cell::new(0));
        let factory_calls = Cell::new(0usize);

        let mut trace =
            StartupTrace::from_config_with_clock_factory(StartupTraceConfig::default(), || {
                factory_calls.set(factory_calls.get() + 1);
                MockClock::new(
                    12,
                    Rc::clone(&elapsed_ms),
                    Rc::clone(&offset_calls),
                    Rc::clone(&elapsed_calls),
                )
            });

        assert!(!trace.is_enabled());
        assert!(!trace.exit_after_first_present());
        assert_eq!(trace.mark_main_entry(), None);
        assert_eq!(trace.mark_window_created(), None);
        assert_eq!(trace.mark_gpu_ready(), None);
        assert_eq!(trace.mark_text_ready(), None);
        assert_eq!(trace.mark_first_frame_cpu(), None);
        assert_eq!(trace.mark_first_present(), None);
        assert_eq!(trace.mark_interactive_ready(), None);
        trace.set_pipeline_cache_hit(true);
        assert_eq!(trace.report(), None);

        let mut buf = Vec::new();
        let emitted = trace.emit_to(&mut buf).expect("disabled emit must succeed");
        assert!(!emitted);
        assert!(buf.is_empty());
        assert_eq!(factory_calls.get(), 0);
        assert_eq!(offset_calls.get(), 0);
        assert_eq!(elapsed_calls.get(), 0);
    }

    #[test]
    fn enabled_trace_emits_valid_single_line_json_with_all_required_fields() {
        let elapsed_ms = Rc::new(Cell::new(0));
        let offset_calls = Rc::new(Cell::new(0));
        let elapsed_calls = Rc::new(Cell::new(0));

        let clock = MockClock::new(
            15,
            Rc::clone(&elapsed_ms),
            Rc::clone(&offset_calls),
            Rc::clone(&elapsed_calls),
        );
        let cfg = StartupTraceConfig {
            enabled: true,
            exit_after_first_present: true,
        };
        let mut trace = StartupTrace::from_config_with_clock(cfg, clock);
        assert!(trace.is_enabled());
        assert!(trace.exit_after_first_present());
        assert_eq!(offset_calls.get(), 1);

        elapsed_ms.set(2);
        assert_eq!(trace.mark_main_entry(), Some(17.0));
        elapsed_ms.set(8);
        assert_eq!(trace.mark_window_created(), Some(23.0));
        elapsed_ms.set(19);
        assert_eq!(trace.mark_gpu_ready(), Some(34.0));
        elapsed_ms.set(21);
        assert_eq!(trace.mark_text_ready(), Some(36.0));
        elapsed_ms.set(25);
        assert_eq!(trace.mark_first_frame_cpu(), Some(40.0));
        elapsed_ms.set(31);
        assert_eq!(trace.mark_first_present(), Some(46.0));
        elapsed_ms.set(33);
        assert_eq!(trace.mark_interactive_ready(), Some(48.0));
        trace.set_pipeline_cache_hit(true);

        let mut buf = Vec::new();
        assert!(trace.emit_once_to(&mut buf).expect("emit must succeed"));
        // 再次调用 emit_once_to 必须幂等跳过。
        assert!(
            !trace
                .emit_once_to(&mut buf)
                .expect("second emit must no-op")
        );

        let output = String::from_utf8(buf).expect("json must be valid utf-8");
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 1, "output must be a single json line");

        let parsed_value: serde_json::Value =
            serde_json::from_str(lines[0]).expect("output must be valid json");
        let obj = parsed_value
            .as_object()
            .expect("json root must be an object");
        for key in [
            "main_entry_ms",
            "window_created_ms",
            "gpu_ready_ms",
            "text_ready_ms",
            "first_frame_cpu_ms",
            "first_present_ms",
            "interactive_ready_ms",
            "pipeline_cache_hit",
        ] {
            assert!(obj.contains_key(key), "missing required key: {key}");
        }

        let report: StartupTraceReport =
            serde_json::from_str(lines[0]).expect("report must deserialize cleanly");
        assert!(report.is_monotonic_non_decreasing());
        assert_eq!(report.main_entry_ms, 17.0);
        assert_eq!(report.window_created_ms, 23.0);
        assert_eq!(report.gpu_ready_ms, 34.0);
        assert_eq!(report.text_ready_ms, 36.0);
        assert_eq!(report.first_frame_cpu_ms, 40.0);
        assert_eq!(report.first_present_ms, 46.0);
        assert_eq!(report.interactive_ready_ms, 48.0);
        assert!(report.pipeline_cache_hit);
    }

    #[test]
    fn report_enforces_monotonic_non_decreasing_when_milestones_skipped_or_clock_regresses() {
        let elapsed_ms = Rc::new(Cell::new(10));
        let offset_calls = Rc::new(Cell::new(0));
        let elapsed_calls = Rc::new(Cell::new(0));

        let clock = MockClock::new(
            5,
            Rc::clone(&elapsed_ms),
            Rc::clone(&offset_calls),
            Rc::clone(&elapsed_calls),
        );
        let mut trace = StartupTrace::from_config_with_clock(
            StartupTraceConfig {
                enabled: true,
                exit_after_first_present: false,
            },
            clock,
        );

        trace.mark_main_entry();
        // 模拟时钟回退与跳过中间阶段（如无头模式跳过 window_created）。
        elapsed_ms.set(4);
        trace.mark_gpu_ready();
        elapsed_ms.set(20);
        trace.mark_first_present();

        let report = trace.report().expect("enabled trace must produce report");
        assert!(report.is_monotonic_non_decreasing());
        assert_eq!(report.main_entry_ms, 15.0);
        assert_eq!(report.window_created_ms, 15.0);
        assert_eq!(report.gpu_ready_ms, 15.0);
        assert_eq!(report.text_ready_ms, 15.0);
        assert_eq!(report.first_frame_cpu_ms, 15.0);
        assert_eq!(report.first_present_ms, 25.0);
        assert_eq!(report.interactive_ready_ms, 25.0);
        assert!(!report.pipeline_cache_hit);
    }

    #[test]
    fn config_parsing_cli_overrides_env_and_respects_passthrough_separator() {
        let env = BTreeMap::from([
            (ENV_STARTUP_TRACE, "1".to_owned()),
            (ENV_EXIT_AFTER_FIRST_PRESENT, "true".to_owned()),
        ]);

        // 仅环境变量生效。
        let from_env = parse_startup_trace_config_from(["app"], |k| env.get(k).cloned());
        assert_eq!(
            from_env,
            StartupTraceConfig {
                enabled: true,
                exit_after_first_present: true,
            }
        );

        // CLI 显式关闭覆写环境变量；`--` 后的参数不被框架消费。
        let overridden = parse_startup_trace_config_from(
            [
                "app",
                "--startup-trace=0",
                "--exit-after-first-present=false",
                "--",
                "--startup-trace",
            ],
            |k| env.get(k).cloned(),
        );
        assert_eq!(
            overridden,
            StartupTraceConfig {
                enabled: false,
                exit_after_first_present: false,
            }
        );

        let stripped = strip_startup_trace_args([
            "app",
            "--startup-trace",
            "--exit-after-first-present=1",
            "--custom",
            "--",
            "--startup-trace",
        ]);
        assert_eq!(stripped, vec!["app", "--custom", "--", "--startup-trace"]);
    }

    #[test]
    fn windows_filetime_conversion_handles_normal_and_clock_skew() {
        // 125.5 ms = 1_255_000 个 100ns 单位。
        let creation = 133_000_000_000_000_000u64;
        let now = creation + 1_255_000;
        assert_eq!(
            windows_filetime_elapsed_duration(creation, now),
            Duration::from_micros(125_500)
        );
        // 回拨时钳制为 0。
        assert_eq!(
            windows_filetime_elapsed_duration(now, creation),
            Duration::ZERO
        );
    }

    #[test]
    fn linux_proc_stat_parsing_handles_spaces_and_parentheses_in_comm() {
        // 构造带空格与嵌套括号的进程名，并令第 22 字段 starttime = 123456。
        let sample = "4242 (my (app) binary) S 1 4242 4242 0 -1 4194304 100 0 0 0 10 5 0 0 20 0 4 0 123456 999999 500";
        assert_eq!(parse_linux_proc_stat_starttime_ticks(sample), Some(123_456));
        assert_eq!(
            parse_linux_proc_uptime_secs("1235.06 4800.12\n"),
            Some(1235.06)
        );

        // 123456 / 100 = 1234.56s；1235.06 - 1234.56 = 0.50s = 500ms。
        let elapsed = linux_process_elapsed_duration(123_456, 1235.06, 100)
            .expect("valid linux timing must convert");
        let diff_ms = (elapsed.as_secs_f64() * 1000.0 - 500.0).abs();
        assert!(diff_ms < 0.01, "expected ~500ms, got {diff_ms}");

        // 系统运行时间略小于启动时刻时钳制为 0。
        assert_eq!(
            linux_process_elapsed_duration(200_000, 100.0, 100),
            Some(Duration::ZERO)
        );
        assert_eq!(linux_process_elapsed_duration(100, 10.0, 0), None);
    }
}
