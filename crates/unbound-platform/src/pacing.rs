//! 帧率节拍与呈现等待策略。
//!
//! 两项独立机制在此交汇：
//!
//! * **`VK_KHR_present_wait`** 允许 CPU 阻塞等待刚提交的图像**真正**开始
//!   扫描输出。紧随该时间点采样输入队列可将输入到光子延迟保持在 1 帧
//!   而非 3 帧。
//! * **`VK_EXT_swapchain_maintenance1`** 提供
//!   `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT`：无陈旧帧排队的垂直同步，
//!   确保每次“呈现”的都是最新图像。
//!
//! 节拍器本身是纯算术状态机（双预算模型 + 3 级优先级矩阵）：
//!
//! 1. **常规/动画预算（Base Cap）**：默认 [`FrameRateCap::MatchDisplay`] 对齐窗口当前所在显示器刷新率；
//! 2. **主动交互预算（Interactive Cap）**：在主动交互及短尾窗口（默认 `150 ms`）内启用低延迟上限
//!    （默认 [`InteractiveFrameRateCap::Unlimited`]），且永不低于当前常规预算；
//! 3. **尾帧必达与 0-FPS 休眠**：通过 `pending_frame` 标记确保跨帧合并输入绝不丢失尾帧，
//!    静止无动画且无待绘帧时事件循环彻底休眠（`0 FPS`）。

use std::time::{Duration, Instant};

/// 120 Hz，高频参考刷新间隔。
pub const REFRESH_120: Duration = Duration::from_nanos(8_333_333);

/// 60 Hz，默认兜底刷新间隔。
pub const REFRESH_60: Duration = Duration::from_nanos(16_666_667);

/// 显示器探测失败或驱动上报无效值时的兜底刷新率（Hz）。
pub const DEFAULT_DISPLAY_REFRESH_HZ: f32 = 60.0;

/// 显示器刷新率探测结果的合法下限（Hz），用于过滤虚拟/远程桌面驱动异常值。
pub const MIN_DISPLAY_REFRESH_HZ: f32 = 24.0;

/// 显示器刷新率探测结果的合法上限（Hz）。
pub const MAX_DISPLAY_REFRESH_HZ: f32 = 1000.0;

/// 引擎接受的最小非零帧率上限（FPS）。
pub const MIN_FPS_LIMIT: u32 = 10;

/// 显式开启失焦降频时的参考低帧率目标（10 Hz；ADR-0030 默认关闭失焦降频）。
pub const IDLE_FPS_LIMIT: u32 = 10;

/// 主动交互有界预设档位的参考上限（FPS，用于 `FollowInputWithCap` 预设与向后兼容）。
pub const DEFAULT_INTERACTIVE_FPS_CAP: u32 = 240;

/// 实测呈现 FPS 瞬时遥测上限（覆盖 1000–8000 Hz 高回报率外设与高刷显示器叠加）。
const MAX_MEASURED_PRESENT_FPS: f32 = 8000.0;

/// 主动交互结束后回落常规预算的默认短尾衰减时长（毫秒）。
pub const DEFAULT_INTERACTIVE_TAIL_MS: u64 = 150;

/// 高分辨率定时器可用时的自适应自旋提前量上限（400 µs）。
pub const HIGH_RES_SPIN_LEAD_MAX: Duration = Duration::from_micros(400);

/// 高分辨率定时器不可用时在精确帧截止时间之前提前唤醒系统休眠的回退时长（1200 µs）。
///
/// 当系统仅能提供毫秒级等待粒度（1–2 ms）时，提前唤醒并短自旋等待剩余间隙，
/// 可避免实际帧率偏低；高分辨率定时器可用时改用自适应预算 `min(400 µs, interval / 10)`。
pub const SPIN_LEAD: Duration = Duration::from_micros(1200);

/// 不大于该阈值的间隔禁用自旋：亚毫秒级或 500 Hz+ 忙等待消耗的 CPU 高于其消除的抖动。
const MIN_SPIN_INTERVAL: Duration = Duration::from_millis(2);

/// 实测呈现 FPS 统计中判定为空闲休眠唤醒首帧的间隔阈值（秒）。
const IDLE_WAKE_GAP_SECS: f32 = 0.25;

/// 校验并钳制驱动上报的原始显示器刷新率（Hz）。
///
/// - 非有限值或 `<= 1.0 Hz`（Windows/X11/Wayland 驱动常用 `0` 或 `1` 表示未知）返回 `None`；
/// - 其余正值钳制至 [`MIN_DISPLAY_REFRESH_HZ`]..=[`MAX_DISPLAY_REFRESH_HZ`]（`24.0..=1000.0 Hz`）。
#[must_use]
pub fn clamp_display_refresh_hz(raw_hz: f32) -> Option<f32> {
    if !raw_hz.is_finite() || raw_hz <= 1.0 {
        return None;
    }
    Some(raw_hz.clamp(MIN_DISPLAY_REFRESH_HZ, MAX_DISPLAY_REFRESH_HZ))
}

/// 解析可选的显示器刷新率探测值，非法或缺失时回退至 [`DEFAULT_DISPLAY_REFRESH_HZ`]（`60.0 Hz`）。
#[must_use]
pub fn resolve_display_refresh_hz(raw_hz: Option<f32>) -> f32 {
    raw_hz
        .and_then(clamp_display_refresh_hz)
        .unwrap_or(DEFAULT_DISPLAY_REFRESH_HZ)
}

/// 将配置中的刷新间隔（`Duration`）换算为合法初始显示器刷新率（Hz），零值时回退至 `60.0 Hz`。
#[must_use]
pub fn initial_refresh_hz_from_interval(refresh: Duration) -> f32 {
    if refresh.is_zero() {
        DEFAULT_DISPLAY_REFRESH_HZ
    } else {
        let hz = (1_000_000_000.0_f64 / (refresh.as_nanos().max(1) as f64)) as f32;
        resolve_display_refresh_hz(Some(hz))
    }
}

/// 常规渲染与动画帧率上限策略（Base Cap）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameRateCap {
    /// 自动对齐窗口当前所在显示器刷新率（默认）。
    #[default]
    MatchDisplay,
    /// 固定帧率上限（FPS，运行时钳制至不低于 [`MIN_FPS_LIMIT`]）。
    Fixed(u32),
    /// 不设帧率上限。
    Unlimited,
}

/// 主动交互期间的低延迟帧率上限策略（Interactive Cap）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum InteractiveFrameRateCap {
    /// 主动交互期间对齐当前显示器刷新率。
    MatchDisplay,
    /// 跟随输入频率并设上限（运行时钳制至不低于 [`MIN_FPS_LIMIT`]）。
    FollowInputWithCap(u32),
    /// 主动交互期间不设上限（默认）。
    #[default]
    Unlimited,
}

/// 统一帧率节拍与呈现同步配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FramePacingConfig {
    /// 常规渲染与动画帧率上限（默认 [`FrameRateCap::MatchDisplay`]）。
    pub base_cap: FrameRateCap,
    /// 是否在主动交互窗口内启用低延迟交互预算（默认 `true`）。
    pub low_latency_interaction: bool,
    /// 主动交互期间的帧率上限（默认 [`InteractiveFrameRateCap::Unlimited`]）。
    pub interactive_cap: InteractiveFrameRateCap,
    /// 主动交互结束后回落常规预算的短尾衰减时长（毫秒，默认 `150` ms）。
    pub interactive_tail_ms: u64,
    /// 交换链呈现同步策略（默认 [`unbound_gpu::PresentSyncMode::Auto`]）。
    pub present_sync_mode: unbound_gpu::PresentSyncMode,
    /// 窗口失焦且超过空闲宽限期后的可选目标帧率（FPS）；`None` 表示失焦可见时不降帧（ADR-0030）。
    pub unfocused_idle_fps: Option<u32>,
    /// 窗口失焦后进入降频前的空闲宽限时长（毫秒，默认 `500` ms）。
    pub idle_grace_ms: u64,
    /// 窗口被其他不透明窗口完全遮挡时是否挂起渲染（默认 `true`）。
    pub suspend_when_occluded: bool,
    /// 窗口最小化时是否挂起渲染（默认 `true`）。
    pub suspend_when_minimized: bool,
}

impl Default for FramePacingConfig {
    fn default() -> Self {
        Self {
            base_cap: FrameRateCap::MatchDisplay,
            low_latency_interaction: true,
            interactive_cap: InteractiveFrameRateCap::default(),
            interactive_tail_ms: DEFAULT_INTERACTIVE_TAIL_MS,
            present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
            unfocused_idle_fps: None,
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        }
    }
}

/// 只读帧率节拍遥测快照。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FramePacingTelemetry {
    /// 当前窗口所在显示器探测到的刷新率（Hz，已钳制至 `24.0..=1000.0`）。
    pub display_refresh_hz: f32,
    /// 当前生效帧率上限（Hz）：`None` 表示无上限，`Some(0.0)` 表示 `Suspended` 0-FPS 挂起。
    pub effective_cap_hz: Option<f32>,
    /// 当前节流状态。
    pub throttle_state: RenderThrottleState,
    /// 上层请求的呈现同步策略。
    pub present_sync_mode: unbound_gpu::PresentSyncMode,
    /// 交换链实际解析生效的呈现模式（初始化前为 `None`）。
    pub actual_present_mode: Option<unbound_gpu::PresentMode>,
    /// 当前是否处于主动交互低延迟加速窗口内。
    pub interactive_boost_active: bool,
    /// 实测呈现 FPS（基于真实呈现间隔的 EMA 平滑值；尚未有连续呈现帧时为 `0.0`）。
    pub measured_present_fps: f32,
    /// 最近一次退役帧的整帧 GPU 耗时（毫秒）；硬件不支持时间戳或尚无新鲜样本时为 `None`。
    pub gpu_frame_ms: Option<f32>,
    /// 最近一次退役帧中纹理模糊 Pass 的 GPU 耗时（毫秒）；未执行模糊 Pass 或不支持时为 `None`。
    pub gpu_blur_pass_ms: Option<f32>,
    /// 硬件图形队列族是否支持 `TIMESTAMP_QUERY`。
    pub gpu_timestamp_supported: bool,
    /// 单调递增的退役 GPU 样本序号；仅在活跃渲染提交且读回新鲜退役样本时递增。
    pub gpu_sample_seq: u64,
    /// 最近一次活跃帧的 CPU 渲染耗时（毫秒）。
    pub cpu_frame_ms: f32,
}

impl Default for FramePacingTelemetry {
    fn default() -> Self {
        Self {
            display_refresh_hz: DEFAULT_DISPLAY_REFRESH_HZ,
            effective_cap_hz: Some(DEFAULT_DISPLAY_REFRESH_HZ),
            throttle_state: RenderThrottleState::Active,
            present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
            actual_present_mode: None,
            interactive_boost_active: false,
            measured_present_fps: 0.0,
            gpu_frame_ms: None,
            gpu_blur_pass_ms: None,
            gpu_timestamp_supported: false,
            gpu_sample_seq: 0,
            cpu_frame_ms: 0.0,
        }
    }
}

/// CPU 与显示器同步的方式。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PresentSync {
    /// 在 `vkWaitForPresentKHR` 上阻塞直至图像扫描输出。
    ///
    /// 这是低延迟路径：在真实呈现后立即采样输入队列，使响应能被紧接着的
    /// 下一帧捕获。
    WaitForPresent,
    /// 提交呈现后立即继续；由驱动决定图像何时显示。
    ///
    /// 当 `VK_KHR_present_wait` 不可用时使用。
    Immediate,
    /// 窗口不可见：完全不执行任何渲染。
    Suspended,
}

/// 由设备扩展列表推导出的呈现策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct PresentWaitPolicy {
    /// `VK_KHR_present_wait` 可用。
    pub has_present_wait: bool,
    /// `VK_EXT_swapchain_maintenance1` 可用。
    pub has_maintenance1: bool,
}

impl PresentWaitPolicy {
    /// 根据设备扩展列表构建呈现策略。
    #[must_use]
    pub fn from_extensions(extensions: &[String]) -> Self {
        let has = |name: &str| extensions.iter().any(|e| e == name);
        Self {
            has_present_wait: has("VK_KHR_present_wait"),
            has_maintenance1: has("VK_EXT_swapchain_maintenance1"),
        }
    }

    /// 要使用的同步模式。
    ///
    /// 仅 `present_wait` 即可让 CPU 获知图像何时上屏，而 `maintenance1` 决定渲染器选取的呈现模式。
    #[must_use]
    pub const fn sync(&self) -> PresentSync {
        if self.has_present_wait {
            PresentSync::WaitForPresent
        } else {
            PresentSync::Immediate
        }
    }

    /// 当 CPU 可以在呈现信号上阻塞时返回 `true`。
    #[must_use]
    pub const fn can_wait_for_present(&self) -> bool {
        self.has_present_wait
    }
}

/// 针对同一扩展列表的渲染器呈现策略。
#[must_use]
#[expect(deprecated)]
pub fn renderer_present_config(
    extensions: &[String],
    allow_tearing: bool,
) -> unbound_gpu::PresentConfig {
    unbound_gpu::PresentConfig::from_capabilities(extensions, allow_tearing)
}

/// 按 [`unbound_gpu::PresentSyncMode`] 构建与平台节拍器一致的渲染器呈现策略。
#[must_use]
pub fn renderer_present_config_for_sync(
    extensions: &[String],
    sync_mode: unbound_gpu::PresentSyncMode,
) -> unbound_gpu::PresentConfig {
    unbound_gpu::PresentConfig::from_sync_mode(extensions, sync_mode)
}

/// 窗口遮挡与空闲节流状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RenderThrottleState {
    /// 窗口可见且处于活跃态，按完整目标刷新率运行。
    Active,
    /// 窗口失焦且已超过空闲宽限期，降频至指定 FPS。
    ThrottledFps(u32),
    /// 窗口最小化、隐藏或被完全遮挡，彻底暂停帧唤醒与 GPU 提交。
    Suspended,
}

impl RenderThrottleState {
    /// 兼容别名：等同于 [`Self::Active`]。
    #[allow(non_upper_case_globals)]
    pub const FullSpeed: Self = Self::Active;
    /// 兼容别名：等同于 [`Self::Suspended`]。
    #[allow(non_upper_case_globals)]
    pub const PausedZeroCost: Self = Self::Suspended;
}

/// 帧节流策略：控制活跃态、失焦空闲态与遮挡/最小化暂停行为。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RenderThrottlePolicy {
    /// 活跃态目标帧率（FPS；`0` 表示无限制）。
    pub active_fps: u32,
    /// 失焦且超过空闲宽限期后的可选目标帧率（FPS）；`None` 表示失焦但仍可见时不降帧（ADR-0030）。
    pub unfocused_idle_fps: Option<u32>,
    /// 窗口失焦后进入降频前的空闲宽限时长（毫秒）。
    pub idle_grace_ms: u64,
    /// 窗口被其他不透明窗口完全遮挡时是否暂停渲染。
    pub suspend_when_occluded: bool,
    /// 窗口最小化时是否暂停渲染。
    pub suspend_when_minimized: bool,
}

impl Default for RenderThrottlePolicy {
    fn default() -> Self {
        Self {
            active_fps: 60,
            unfocused_idle_fps: None,
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        }
    }
}

#[inline]
const fn interval_from_fps(fps: u32) -> Duration {
    if fps == 0 {
        Duration::ZERO
    } else {
        let nanos = 1_000_000_000u64 / (fps as u64);
        Duration::from_nanos(if nanos == 0 { 1 } else { nanos })
    }
}

#[inline]
fn interval_from_hz(hz: f32) -> Duration {
    if !hz.is_finite() || hz <= 0.0 {
        return Duration::ZERO;
    }
    let nanos = (1_000_000_000.0_f64 / f64::from(hz)).round().max(1.0) as u64;
    Duration::from_nanos(nanos)
}

#[inline]
fn fps_from_interval(interval: Duration) -> u32 {
    if interval.is_zero() {
        return 0;
    }
    let nanos = interval.as_nanos().max(1) as u64;
    ((1_000_000_000u64 + nanos / 2) / nanos).max(1) as u32
}

#[inline]
fn hz_from_interval(interval: Duration) -> Option<f32> {
    if interval.is_zero() {
        return None;
    }
    let nanos = interval.as_nanos().max(1) as f64;
    clamp_display_refresh_hz((1_000_000_000.0_f64 / nanos) as f32)
}

#[inline]
fn max_cap_hz(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(lhs), Some(rhs)) => Some(lhs.max(rhs)),
        _ => None,
    }
}

/// 双预算动态帧率节拍器，决定下一帧何时到期及是否允许进入渲染。
#[derive(Copy, Clone, Debug)]
pub struct FramePacer {
    /// 帧率节拍与呈现同步策略配置。
    config: FramePacingConfig,
    /// 当前窗口所在显示器探测到的刷新率（Hz，已钳制至 `24.0..=1000.0`）。
    display_refresh_hz: f32,
    /// 上一帧呈现的节拍相位基准。
    last_present: Option<Instant>,
    /// 上一次 `on_present` 时实际生效的帧间隔（用于检测模式/配置切换导致的间隔跳变）。
    last_effective_interval: Option<Duration>,
    /// 存在尚未上屏的脏标/交互/重绘请求（保证尾帧必达、防止输入合并丢帧）。
    pending_frame: bool,
    /// 窗口当前是否可见。
    visible: bool,
    /// 应用是否处于连续动画保活状态。
    ///
    /// 静止页面将其设为 `false`；若同时 `pending_frame == false`，事件循环彻底休眠（`0 FPS`）。
    animating: bool,
    /// 窗口当前是否拥有焦点。
    focused: bool,
    /// 窗口当前是否被其他不透明窗口完全遮挡。
    occluded: bool,
    /// 窗口当前是否处于最小化状态。
    minimized: bool,
    /// 最近一次用户活动或显式唤醒时间戳（用于失焦空闲宽限期判断）。
    last_activity: Option<Instant>,
    /// 最近一次主动交互时间戳（用于 150 ms 短尾低延迟窗口判断）。
    last_interaction: Option<Instant>,
    /// 当前平台是否具备亚毫秒高分辨率等待定时器（决定自适应 `spin_lead` 档位）。
    high_res_timer_available: bool,
    /// 交换链实际解析生效的呈现模式（仅供遥测只读透传）。
    actual_present_mode: Option<unbound_gpu::PresentMode>,
    /// 上一次真实呈现时刻（用于计算实测呈现 FPS）。
    last_real_present: Option<Instant>,
    /// 实测呈现 FPS（EMA 平滑值）。
    measured_present_fps: f32,
    /// 最近一次退役帧的整帧 GPU 耗时（毫秒）。
    gpu_frame_ms: Option<f32>,
    /// 最近一次退役帧的纹理模糊 Pass GPU 耗时（毫秒）。
    gpu_blur_pass_ms: Option<f32>,
    /// 硬件图形队列族是否支持 `TIMESTAMP_QUERY`。
    gpu_timestamp_supported: bool,
    /// 单调递增的退役 GPU 样本序号。
    gpu_sample_seq: u64,
    /// 最近一次活跃帧的 CPU 渲染耗时（毫秒）。
    cpu_frame_ms: f32,
    /// Monotonic origin timestamp used to compute millisecond timestamps for headroom tracking.
    headroom_origin: Instant,
    /// Zero-allocation frame headroom and blur quality tier hysteresis monitor.
    headroom: crate::headroom::FrameHeadroomMonitor,
}

impl FramePacer {
    /// 按给定 [`FramePacingConfig`] 与显示器刷新率创建双预算节拍器。
    #[must_use]
    pub fn with_config(config: FramePacingConfig, display_refresh_hz: f32) -> Self {
        Self {
            config,
            display_refresh_hz: resolve_display_refresh_hz(Some(display_refresh_hz)),
            last_present: None,
            last_effective_interval: None,
            pending_frame: false,
            visible: true,
            animating: true,
            focused: true,
            occluded: false,
            minimized: false,
            last_activity: None,
            last_interaction: None,
            high_res_timer_available: false,
            actual_present_mode: None,
            last_real_present: None,
            measured_present_fps: 0.0,
            gpu_frame_ms: None,
            gpu_blur_pass_ms: None,
            gpu_timestamp_supported: false,
            gpu_sample_seq: 0,
            cpu_frame_ms: 0.0,
            headroom_origin: Instant::now(),
            headroom: crate::headroom::FrameHeadroomMonitor::new(),
        }
    }

    /// 按显式刷新间隔创建节拍器（固定上限或 `Duration::ZERO` 无上限）。
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        let display_hz = hz_from_interval(interval).unwrap_or(DEFAULT_DISPLAY_REFRESH_HZ);
        let base_cap = if interval.is_zero() {
            FrameRateCap::Unlimited
        } else {
            FrameRateCap::Fixed(fps_from_interval(interval).max(MIN_FPS_LIMIT))
        };
        Self::with_config(
            FramePacingConfig {
                base_cap,
                ..FramePacingConfig::default()
            },
            display_hz,
        )
    }

    /// 创建 120 Hz 节拍器。
    #[must_use]
    pub fn at_120_hz() -> Self {
        Self::new(REFRESH_120)
    }

    /// 创建 60 Hz 节拍器。
    #[must_use]
    pub fn at_60_hz() -> Self {
        Self::new(REFRESH_60)
    }

    /// 更新双预算帧率节拍配置。
    pub fn set_pacing_config(&mut self, config: FramePacingConfig) {
        self.config = config;
    }

    /// 返回当前生效的双预算帧率节拍配置。
    #[must_use]
    pub const fn pacing_config(&self) -> FramePacingConfig {
        self.config
    }

    /// 同步当前窗口所在显示器的实测刷新率（Hz），自动钳制至 `24.0..=1000.0 Hz`（无效值回退 `60.0 Hz`）。
    pub fn set_display_refresh_hz(&mut self, refresh_hz: f32) {
        self.display_refresh_hz = resolve_display_refresh_hz(Some(refresh_hz));
    }

    /// 返回当前节拍器持有的显示器刷新率（Hz）。
    #[must_use]
    pub const fn display_refresh_hz(&self) -> f32 {
        self.display_refresh_hz
    }

    /// 告知节拍器当前后端是否具备高分辨率等待定时器。
    pub fn set_high_res_timer_available(&mut self, available: bool) {
        self.high_res_timer_available = available;
    }

    /// 当前是否已启用高分辨率定时器自适应自旋档位。
    #[must_use]
    pub const fn high_res_timer_available(&self) -> bool {
        self.high_res_timer_available
    }

    /// 更新交换链实际解析生效的呈现模式（用于只读遥测快照）。
    pub fn set_actual_present_mode(&mut self, mode: Option<unbound_gpu::PresentMode>) {
        self.actual_present_mode = mode;
    }

    /// 计算常规预算（Base Cap）对应的目标上限（Hz）；`None` 表示无上限。
    #[must_use]
    pub fn base_cap_hz(&self) -> Option<f32> {
        let raw = match self.config.base_cap {
            FrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
            FrameRateCap::Fixed(fps) => Some(fps.max(MIN_FPS_LIMIT) as f32),
            FrameRateCap::Unlimited => None,
        };
        if self.config.present_sync_mode.is_strict_vsync() {
            Some(raw.map_or(self.display_refresh_hz, |hz| {
                hz.min(self.display_refresh_hz)
            }))
        } else {
            raw
        }
    }

    /// 返回常规预算对应的基础帧间隔。
    #[must_use]
    pub fn interval(&self) -> Duration {
        match self.base_cap_hz() {
            Some(hz) => interval_from_hz(hz),
            None => Duration::ZERO,
        }
    }

    /// 设置固定帧率上限（FPS）。
    ///
    /// * `0` 表示**无限制**（[`FrameRateCap::Unlimited`]）；
    /// * 其余值钳制到不低于 [`MIN_FPS_LIMIT`] 并设为 [`FrameRateCap::Fixed`]。
    pub fn set_fps_limit(&mut self, fps: u32) {
        self.config.base_cap = if fps == 0 {
            FrameRateCap::Unlimited
        } else {
            FrameRateCap::Fixed(fps.max(MIN_FPS_LIMIT))
        };
    }

    /// 配置自适应空闲降频与遮挡暂停策略。
    pub fn set_throttle_policy(&mut self, policy: RenderThrottlePolicy) {
        self.set_fps_limit(policy.active_fps);
        self.config.unfocused_idle_fps = policy.unfocused_idle_fps;
        self.config.idle_grace_ms = policy.idle_grace_ms;
        self.config.suspend_when_occluded = policy.suspend_when_occluded;
        self.config.suspend_when_minimized = policy.suspend_when_minimized;
    }

    /// 返回与当前配置等价的节流策略视图。
    #[must_use]
    pub fn throttle_policy(&self) -> RenderThrottlePolicy {
        RenderThrottlePolicy {
            active_fps: self.fps_limit(),
            unfocused_idle_fps: self.config.unfocused_idle_fps,
            idle_grace_ms: self.config.idle_grace_ms,
            suspend_when_occluded: self.config.suspend_when_occluded,
            suspend_when_minimized: self.config.suspend_when_minimized,
        }
    }

    /// 更新窗口焦点状态。
    ///
    /// 窗口从失焦恢复焦点时清除上一帧相位，确保首帧零延迟绘制。
    pub fn set_focused(&mut self, focused: bool) {
        let regained = !self.focused && focused;
        self.focused = focused;
        if regained {
            self.last_present = None;
        }
    }

    /// 窗口当前是否拥有焦点。
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.focused
    }

    /// 更新窗口完全遮挡状态。
    ///
    /// 进入遮挡暂停时清除旧截止时间，解除遮挡时触发即时首帧重绘。
    pub fn set_occluded(&mut self, occluded: bool) {
        let changed = self.occluded != occluded;
        self.occluded = occluded;
        if changed && (occluded || self.config.suspend_when_occluded) {
            self.last_present = None;
        }
    }

    /// 窗口当前是否被完全遮挡。
    #[must_use]
    pub const fn is_occluded(&self) -> bool {
        self.occluded
    }

    /// 更新窗口最小化状态。
    ///
    /// 进入最小化暂停时清除旧截止时间，从最小化恢复时触发即时首帧重绘。
    pub fn set_minimized(&mut self, minimized: bool) {
        let changed = self.minimized != minimized;
        self.minimized = minimized;
        if changed && (minimized || self.config.suspend_when_minimized) {
            self.last_present = None;
        }
    }

    /// 窗口当前是否处于最小化状态。
    #[must_use]
    pub const fn is_minimized(&self) -> bool {
        self.minimized
    }

    /// 记录一次常规用户活动时间戳（仅刷新失焦宽限期，不触发交互加速，不置位 `pending_frame`）。
    pub fn note_activity(&mut self, now: Instant) {
        self.last_activity = Some(now);
    }

    /// 标记存在待上屏脏内容（保证尾帧必达，不绕过节拍门控，也不延长失焦宽限期或交互加速窗）。
    pub fn note_dirty(&mut self) {
        self.pending_frame = true;
    }

    /// 记录一次主动交互（拖拽、指针捕获/原始移动、滚轮/缩放、点击、按键含长按重复、文件拖放或应用显式声明）。
    ///
    /// 同时置位 `pending_frame = true` 并刷新 150 ms 交互低延迟短尾窗口，但仍受活跃上限门控约束。
    pub fn note_interaction(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
        self.last_interaction = Some(now);
    }

    /// 语义化请求一帧常规调度（用于跨线程唤醒、常规重绘请求与可见性恢复）。
    ///
    /// 置位 `pending_frame = true` 并刷新活跃时间戳，不绕过节拍门控；若窗口刚从空闲休眠唤醒且
    /// 距上次呈现已满有效间隔，下一轮 `should_render(now)` 将立即返回 `true` 实现首帧零延迟。
    pub fn request_frame(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
    }

    /// 清除待绘帧标记（由事件循环在进入 `app.frame()` 前消费，防止 `SceneDiff::Identical` 短路时死循环）。
    pub fn clear_pending_frame(&mut self) {
        self.pending_frame = false;
    }

    /// 当前是否存在待上屏的挂起帧。
    #[must_use]
    pub const fn pending_frame(&self) -> bool {
        self.pending_frame
    }

    /// 当前是否存在需要调度的工作（连续动画或待绘脏帧）。
    #[must_use]
    pub const fn has_scheduled_work(&self) -> bool {
        self.animating || self.pending_frame
    }

    /// 返回上一次呈现相位基准时间戳。
    #[must_use]
    pub const fn last_present(&self) -> Option<Instant> {
        self.last_present
    }

    /// 当前时刻是否处于主动交互低延迟加速窗口内（仅在活跃态且开启 `low_latency_interaction` 时为 `true`）。
    #[must_use]
    pub fn is_interactive_boost_active(&self, now: Instant) -> bool {
        if !self.config.low_latency_interaction
            || self.throttle_state(now) != RenderThrottleState::Active
        {
            return false;
        }
        let tail = Duration::from_millis(self.config.interactive_tail_ms);
        self.last_interaction
            .is_some_and(|last| now.saturating_duration_since(last) < tail)
    }

    /// 当前是否处于彻底暂停状态（不可见、策略允许下的最小化或完全遮挡）。
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        !self.visible
            || (self.minimized && self.config.suspend_when_minimized)
            || (self.occluded && self.config.suspend_when_occluded)
    }

    /// 计算在时刻 `now` 的节流状态（严格执行 3 级优先级矩阵的第 1/2 级）。
    #[must_use]
    pub fn throttle_state(&self, now: Instant) -> RenderThrottleState {
        if self.is_suspended() {
            return RenderThrottleState::Suspended;
        }
        if self.focused {
            return RenderThrottleState::Active;
        }
        let Some(idle_fps) = self.config.unfocused_idle_fps else {
            return RenderThrottleState::Active;
        };
        let grace = Duration::from_millis(self.config.idle_grace_ms);
        let in_grace = self
            .last_activity
            .is_some_and(|last| now.saturating_duration_since(last) < grace);
        if in_grace {
            RenderThrottleState::Active
        } else {
            RenderThrottleState::ThrottledFps(idle_fps.max(1))
        }
    }

    /// 计算在时刻 `now` 生效的帧率上限（Hz）。
    ///
    /// - `Suspended` → `Some(0.0)`；
    /// - 失焦空闲降帧 → `Some(idle_fps)`（覆盖 Base 与 Interactive）；
    /// - 活跃态 → Base Cap 与（若处于交互加速窗口内）Interactive Cap 取最大值（保证交互永不低于常规上限）；
    /// - `StrictVSync` → 最终上限与 `display_refresh_hz` 取最小值；
    /// - `Unlimited`（非 `StrictVSync`）→ `None`。
    #[must_use]
    pub fn effective_cap_hz(&self, now: Instant) -> Option<f32> {
        match self.throttle_state(now) {
            RenderThrottleState::Suspended => Some(0.0),
            RenderThrottleState::ThrottledFps(fps) => {
                let hz = fps.max(1) as f32;
                if self.config.present_sync_mode.is_strict_vsync() {
                    Some(hz.min(self.display_refresh_hz))
                } else {
                    Some(hz)
                }
            }
            RenderThrottleState::Active => {
                let raw_base = match self.config.base_cap {
                    FrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
                    FrameRateCap::Fixed(fps) => Some(fps.max(MIN_FPS_LIMIT) as f32),
                    FrameRateCap::Unlimited => None,
                };
                let active = if self.is_interactive_boost_active(now) {
                    let interactive_target = match self.config.interactive_cap {
                        InteractiveFrameRateCap::MatchDisplay => Some(self.display_refresh_hz),
                        InteractiveFrameRateCap::FollowInputWithCap(cap) => {
                            Some(cap.max(MIN_FPS_LIMIT) as f32)
                        }
                        InteractiveFrameRateCap::Unlimited => None,
                    };
                    // 不变量：主动交互预算永不低于当前常规预算。
                    max_cap_hz(raw_base, interactive_target)
                } else {
                    raw_base
                };
                if self.config.present_sync_mode.is_strict_vsync() {
                    Some(active.map_or(self.display_refresh_hz, |hz| {
                        hz.min(self.display_refresh_hz)
                    }))
                } else {
                    active
                }
            }
        }
    }

    /// 计算在时刻 `now` 实际生效的帧间隔；处于暂停状态时返回 `None`，无上限返回 `Some(Duration::ZERO)`。
    #[must_use]
    pub fn effective_interval(&self, now: Instant) -> Option<Duration> {
        match self.throttle_state(now) {
            RenderThrottleState::Suspended => None,
            RenderThrottleState::ThrottledFps(fps) => {
                if self.config.present_sync_mode.is_strict_vsync() {
                    let hz = (fps.max(1) as f32).min(self.display_refresh_hz);
                    Some(interval_from_hz(hz))
                } else {
                    Some(interval_from_fps(fps.max(1)))
                }
            }
            RenderThrottleState::Active => match self.effective_cap_hz(now) {
                None => Some(Duration::ZERO),
                Some(hz) => Some(interval_from_hz(hz)),
            },
        }
    }

    /// 生成时刻 `now` 的只读帧率节拍遥测快照。
    #[must_use]
    pub fn telemetry(&self, now: Instant) -> FramePacingTelemetry {
        FramePacingTelemetry {
            display_refresh_hz: self.display_refresh_hz,
            effective_cap_hz: self.effective_cap_hz(now),
            throttle_state: self.throttle_state(now),
            present_sync_mode: self.config.present_sync_mode,
            actual_present_mode: self.actual_present_mode,
            interactive_boost_active: self.is_interactive_boost_active(now),
            measured_present_fps: self.measured_present_fps,
            gpu_frame_ms: self.gpu_frame_ms,
            gpu_blur_pass_ms: self.gpu_blur_pass_ms,
            gpu_timestamp_supported: self.gpu_timestamp_supported,
            gpu_sample_seq: self.gpu_sample_seq,
            cpu_frame_ms: self.cpu_frame_ms,
        }
    }

    /// 设置当前渲染设备是否支持 `TIMESTAMP_QUERY`。
    ///
    /// 当不支持时清空 GPU 耗时且不推进 `gpu_sample_seq`。
    pub fn set_gpu_timestamp_supported(&mut self, supported: bool) {
        self.gpu_timestamp_supported = supported;
        if !supported {
            self.gpu_frame_ms = None;
            self.gpu_blur_pass_ms = None;
        }
    }

    /// Records CPU and optional fresh retired GPU timing for an active frame at `now`.
    ///
    /// - When hardware `TIMESTAMP_QUERY` is unsupported, `gpu_frame_ms` and `gpu_blur_pass_ms`
    ///   stay `None` and `gpu_sample_seq` is never advanced.
    /// - Updates the internal [`crate::headroom::FrameHeadroomMonitor`] using the active budget.
    pub fn record_active_frame_timing_at(
        &mut self,
        now: Instant,
        cpu_frame_ms: f32,
        gpu_timing: Option<unbound_gpu::LightweightGpuTiming>,
        timestamp_supported: bool,
    ) {
        self.cpu_frame_ms = if cpu_frame_ms.is_finite() {
            cpu_frame_ms.max(0.0)
        } else {
            0.0
        };
        self.gpu_timestamp_supported = timestamp_supported;
        if !timestamp_supported {
            self.gpu_frame_ms = None;
            self.gpu_blur_pass_ms = None;
        } else if let Some(sample) = gpu_timing
            && sample.timestamp_query_supported
            && sample.sample_seq > self.gpu_sample_seq
        {
            self.gpu_frame_ms = Some(sample.frame_ms);
            self.gpu_blur_pass_ms = sample.blur_pass_ms;
            self.gpu_sample_seq = sample.sample_seq;
        }

        let throttled_exempt = matches!(
            self.throttle_state(now),
            RenderThrottleState::Suspended | RenderThrottleState::ThrottledFps(_)
        );
        let now_ms = now
            .saturating_duration_since(self.headroom_origin)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        self.headroom
            .record_active_frame(crate::headroom::FrameHeadroomSample {
                cpu_frame_ms: self.cpu_frame_ms,
                gpu_frame_ms: self.gpu_frame_ms,
                gpu_blur_pass_ms: self.gpu_blur_pass_ms,
                gpu_timestamp_supported: self.gpu_timestamp_supported,
                gpu_sample_seq: self.gpu_sample_seq,
                effective_cap_hz: self.effective_cap_hz(now),
                display_refresh_hz: self.display_refresh_hz,
                throttled_exempt,
                now_ms,
            });
    }

    /// 记录一次真实活跃渲染提交的 CPU 耗时与（可选）新鲜退役 GPU 耗时样本。
    ///
    /// - 硬件不支持 `TIMESTAMP_QUERY` 时强制保持 `gpu_frame_ms` / `gpu_blur_pass_ms` 为 `None`，
    ///   严禁用墙钟 `cpu_frame_ms` 替代或推进 `gpu_sample_seq`；
    /// - 仅当 `gpu_timing` 的 `sample_seq` 严格大于当前序号时才覆盖 GPU 耗时并推进 `gpu_sample_seq`。
    pub fn record_active_frame_timing(
        &mut self,
        cpu_frame_ms: f32,
        gpu_timing: Option<unbound_gpu::LightweightGpuTiming>,
        timestamp_supported: bool,
    ) {
        self.record_active_frame_timing_at(
            Instant::now(),
            cpu_frame_ms,
            gpu_timing,
            timestamp_supported,
        );
    }

    /// Returns a read-only frame headroom snapshot evaluated at `now`.
    #[must_use]
    pub fn frame_headroom(&self, now: Instant) -> crate::headroom::FrameHeadroomSnapshot {
        let throttled_exempt = matches!(
            self.throttle_state(now),
            RenderThrottleState::Suspended | RenderThrottleState::ThrottledFps(_)
        );
        let now_ms = now
            .saturating_duration_since(self.headroom_origin)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        let budget_ms = crate::headroom::FrameHeadroomSample {
            cpu_frame_ms: self.cpu_frame_ms,
            gpu_frame_ms: self.gpu_frame_ms,
            gpu_blur_pass_ms: self.gpu_blur_pass_ms,
            gpu_timestamp_supported: self.gpu_timestamp_supported,
            gpu_sample_seq: self.gpu_sample_seq,
            effective_cap_hz: self.effective_cap_hz(now),
            display_refresh_hz: self.display_refresh_hz,
            throttled_exempt,
            now_ms,
        }
        .effective_budget_ms();
        self.headroom
            .snapshot_at(now_ms, budget_ms, throttled_exempt)
    }

    /// 当前常规帧率上限（整数 FPS；无限制时为 `0`）。
    #[must_use]
    pub fn fps_limit(&self) -> u32 {
        match self.base_cap_hz() {
            None => 0,
            Some(hz) => (hz.round() as u32).max(MIN_FPS_LIMIT),
        }
    }

    /// 告知节拍器应用是否仍处于连续动画状态。
    ///
    /// 当 `animating == false` 且 `pending_frame == false` 时，[`Self::next_deadline`] 返回 `None`，
    /// 事件循环进入 `0 FPS` 休眠直至新事件到达。
    pub fn set_animating(&mut self, animating: bool) {
        self.animating = animating;
    }

    /// 应用是否处于连续动画状态。
    #[must_use]
    pub const fn animating(&self) -> bool {
        self.animating
    }

    /// 窗口变为可见或隐藏。
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if !visible {
            // 隐藏窗口绝不能保留过去的截止时间。
            self.last_present = None;
        }
    }

    /// 窗口可见时返回 `true`。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    /// 计算给定有效帧间隔下的自适应自旋提前量。
    ///
    /// - 间隔 `<= 2 ms` 或无上限（`Duration::ZERO`）禁用自旋；
    /// - 高分辨率定时器可用时取 `min(400 µs, interval / 10)`；
    /// - 高分辨率定时器不可用时回退至 `1200 µs`（[`SPIN_LEAD`]）。
    #[must_use]
    pub fn spin_lead_for_interval(&self, interval: Duration) -> Duration {
        if interval <= MIN_SPIN_INTERVAL {
            return Duration::ZERO;
        }
        if self.high_res_timer_available {
            HIGH_RES_SPIN_LEAD_MAX.min(interval / 10)
        } else {
            SPIN_LEAD
        }
    }

    /// 按当前有效帧间隔推进相位基准；间隔跳变时平滑重置为 `now`。
    fn advance_phase(&mut self, now: Instant) {
        let interval = self
            .effective_interval(now)
            .unwrap_or_else(|| self.interval());
        let interval_jumped = self
            .last_effective_interval
            .is_some_and(|prev| prev != interval);
        self.last_effective_interval = Some(interval);

        self.last_present = Some(match self.last_present {
            Some(previous) if !interval.is_zero() && !interval_jumped => {
                let next = previous + interval;
                if now > next + interval { now } else { next }
            }
            _ => now,
        });
    }

    /// 记录一帧已完成呈现。
    ///
    /// 1. 清除 `pending_frame` 并更新实测呈现 FPS（EMA）；
    /// 2. 当有效帧间隔在 `Base ↔ Interactive` 或配置变更导致**间隔跳变**时，平滑重置相位基准为 `now`，
    ///    不跨模式累加旧相位；
    /// 3. 稳态同间隔下从上一相位基准精确推进一个间隔（卡顿超过整帧时重置为 `now`）。
    pub fn on_present(&mut self, now: Instant) {
        self.pending_frame = false;

        if let Some(prev_real) = self.last_real_present {
            let dt_secs = now.saturating_duration_since(prev_real).as_secs_f32();
            if dt_secs > 0.000_05 && dt_secs <= IDLE_WAKE_GAP_SECS {
                let instant_fps = (1.0 / dt_secs).min(MAX_MEASURED_PRESENT_FPS);
                if self.measured_present_fps <= 0.0 {
                    self.measured_present_fps = instant_fps;
                } else {
                    const ALPHA: f32 = 0.18;
                    self.measured_present_fps += (instant_fps - self.measured_present_fps) * ALPHA;
                }
            }
        }
        self.last_real_present = Some(now);
        self.advance_phase(now);
    }

    /// 记录一帧因 `SceneDiff::Identical` 短路而跳过 GPU 呈现。
    ///
    /// 仅清除 `pending_frame` 并推进相位基准 `last_present`，避免动画态下主循环以 `wait == 0` 忙等；
    /// 绝不更新 `last_real_present` 与 `measured_present_fps`，防止未呈现短路帧污染实测呈现 FPS。
    pub fn on_skipped_present(&mut self, now: Instant) {
        self.pending_frame = false;
        self.advance_phase(now);
    }

    /// 若节拍器存在活跃工作（`animating || pending_frame`）且未挂起，返回下一帧到期的时刻。
    #[must_use]
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if !self.has_scheduled_work() {
            return None;
        }
        let interval = self.effective_interval(now)?;
        let Some(last) = self.last_present else {
            return Some(now);
        };
        Some((last + interval).max(now))
    }

    /// 事件循环应当唤醒的时刻（`next_deadline` 提前自适应 `spin_lead`）。
    #[must_use]
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let interval = self.effective_interval(now)?;
        let deadline = self.next_deadline(now)?;
        let lead = self.spin_lead_for_interval(interval);
        if lead.is_zero() {
            return Some(deadline);
        }
        Some(deadline.checked_sub(lead).unwrap_or(now))
    }

    /// 精确截止时间是否已足够接近、适合对该窗口执行短自旋等待。
    #[must_use]
    pub fn within_spin_lead(&self, now: Instant) -> bool {
        if !self.has_scheduled_work() {
            return false;
        }
        let Some(interval) = self.effective_interval(now) else {
            return false;
        };
        let Some(last) = self.last_present else {
            return false;
        };
        let lead = self.spin_lead_for_interval(interval);
        if lead.is_zero() {
            return false;
        }
        let deadline = last + interval;
        now < deadline && deadline.saturating_duration_since(now) <= lead
    }

    /// 忙等待至精确截止时间并返回命中的瞬间（仅在 [`Self::within_spin_lead`] 为真时调用）。
    #[must_use]
    pub fn spin_to_deadline(&self) -> Instant {
        let Some(last) = self.last_present else {
            return Instant::now();
        };
        let mut now = Instant::now();
        let Some(interval) = self.effective_interval(now) else {
            return now;
        };
        let deadline = last + interval;
        while now < deadline {
            std::hint::spin_loop();
            now = Instant::now();
        }
        now
    }

    /// 当存在活跃工作（`animating || pending_frame`）、未挂起且已到节拍时返回 `true`。
    #[must_use]
    pub fn should_render(&self, now: Instant) -> bool {
        if !self.has_scheduled_work() {
            return false;
        }
        let Some(interval) = self.effective_interval(now) else {
            return false;
        };
        match self.last_present {
            // 尚未呈现过任何帧：立即绘制首帧。
            None => true,
            Some(last) => now.saturating_duration_since(last) >= interval,
        }
    }

    /// 硬同步点即时调度：仅限用于窗口尺寸变化、Swapchain 重建首帧与 Win32 模态拖拽 live-paint。
    ///
    /// 常规输入、脏标与跨线程唤醒请使用 [`Self::note_dirty`] / [`Self::note_interaction`] /
    /// [`Self::request_frame`]，禁止绕过节拍门控。
    pub fn request_immediate(&mut self, now: Instant) {
        self.pending_frame = true;
        self.last_activity = Some(now);
        let interval = self
            .effective_interval(now)
            .unwrap_or_else(|| self.interval());
        self.last_present = if interval.is_zero() {
            Some(now)
        } else {
            now.checked_sub(interval)
        };
    }
}

/// 统一评估单窗口在当前事件循环迭代中是否允许进入渲染（供 Win32 / Wayland / X11 三端复用）。
///
/// - `redraw_requested` 收敛为 `pacer.request_frame(now)`，不再绕过节拍门控；
/// - `app_wake_due`（离散定时器到期）仅标脏 `pacer.note_dirty()`，不再绕过节拍门控；
/// - 最终严格由 `pacer.should_render(now)` 放行。
#[must_use]
pub fn evaluate_window_render_gate(
    pacer: &mut FramePacer,
    redraw_requested: bool,
    app_wake_due: bool,
    now: Instant,
) -> bool {
    if redraw_requested {
        pacer.request_frame(now);
    }
    if app_wake_due {
        pacer.note_dirty();
    }
    pacer.should_render(now)
}

/// 将来自应用上下文的帧率配置变更、主动交互声明与实际呈现模式同步至 `FramePacer`。
///
/// 若 `PresentSyncMode` 变更需要重建交换链，自动标记 `pacer.note_dirty()` 并返回 `true`。
#[must_use]
pub fn apply_frame_pacing_context_sync(
    pacer: &mut FramePacer,
    pending_config: Option<FramePacingConfig>,
    interactive_notified: bool,
    actual_present_mode: Option<unbound_gpu::PresentMode>,
    now: Instant,
) -> bool {
    let mut needs_swapchain_recreate = false;
    if let Some(new_cfg) = pending_config {
        let prev_sync = pacer.pacing_config().present_sync_mode;
        pacer.set_pacing_config(new_cfg);
        if prev_sync.needs_swapchain_recreate(new_cfg.present_sync_mode) {
            pacer.note_dirty();
            needs_swapchain_recreate = true;
        }
    }
    if interactive_notified {
        pacer.note_interaction(now);
    }
    pacer.set_actual_present_mode(actual_present_mode);
    needs_swapchain_recreate
}

/// 汇总多窗口异构刷新率节拍器与应用离散定时器的全局最早唤醒时刻。
///
/// - 仅纳入未挂起窗口的 `next_wake(now)`；
/// - 当 `app_next_wake <= now`（离散定时器已到期但被 `should_render` 门控或全窗挂起暂未消费）时：
///   - 若存在未挂起窗口的 `platform_deadline`（`app_wake_due` 已置位 `pending_frame`），
///     直接服从 `platform_deadline`，杜绝 `wait == 0` 忙等；
///   - 若全部窗口均处于 `Suspended`，忽略已过期定时器并返回 `None` 进入彻底休眠，待窗口恢复后消费。
#[must_use]
pub fn compute_global_next_wake<'a>(
    pacers: impl IntoIterator<Item = &'a FramePacer>,
    app_next_wake: Option<Instant>,
    now: Instant,
) -> Option<Instant> {
    let mut has_unsuspended = false;
    let mut platform_deadline: Option<Instant> = None;
    for p in pacers {
        if !p.is_suspended() {
            has_unsuspended = true;
            if let Some(wake) = p.next_wake(now) {
                platform_deadline = Some(platform_deadline.map_or(wake, |cur| cur.min(wake)));
            }
        }
    }
    let effective_app_wake = app_next_wake.filter(|&timer| {
        if timer > now {
            has_unsuspended
        } else {
            has_unsuspended && platform_deadline.is_none()
        }
    });
    match (platform_deadline, effective_app_wake) {
        (Some(frame), Some(timer)) => Some(frame.min(timer)),
        (frame, timer) => frame.or(timer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::{PresentMode, PresentSyncMode};

    #[test]
    fn present_wait_is_preferred_when_the_extension_exists() {
        let policy = PresentWaitPolicy {
            has_present_wait: true,
            has_maintenance1: true,
        };
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
        assert!(policy.can_wait_for_present());
    }

    #[test]
    fn the_policy_is_derived_from_the_extension_list() {
        let extensions = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];
        let policy = PresentWaitPolicy::from_extensions(&extensions);
        assert!(policy.has_present_wait);
        assert!(!policy.has_maintenance1);
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
    }

    #[test]
    fn the_platform_and_the_renderer_agree_on_the_present_mode() {
        let extensions = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];
        let policy = PresentWaitPolicy::from_extensions(&extensions);
        let config = renderer_present_config(&extensions, false);
        assert_eq!(policy.sync(), PresentSync::WaitForPresent);
        assert_eq!(config.mode, PresentMode::FifoLatestReady);
        assert!(config.present_fence);
        assert!(config.wait_for_present);

        let sync_cfg = renderer_present_config_for_sync(&extensions, PresentSyncMode::StrictVSync);
        assert_eq!(sync_cfg.mode, PresentMode::Fifo);
        assert!(sync_cfg.wait_for_present);
    }

    #[test]
    fn without_any_extension_the_policy_falls_back_to_immediate() {
        let policy = PresentWaitPolicy::from_extensions(&[]);
        assert_eq!(policy.sync(), PresentSync::Immediate);
        assert!(!policy.can_wait_for_present());
    }

    #[test]
    fn fps_limits_are_clamped_and_zero_means_unlimited() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_fps_limit(5);
        assert_eq!(pacer.fps_limit(), MIN_FPS_LIMIT, "5 must clamp to 10");
        pacer.set_fps_limit(IDLE_FPS_LIMIT);
        assert_eq!(pacer.fps_limit(), IDLE_FPS_LIMIT);
        pacer.set_fps_limit(144);
        assert_eq!(pacer.fps_limit(), 144);
        pacer.set_fps_limit(0);
        assert_eq!(pacer.fps_limit(), 0);
        let now = Instant::now();
        pacer.on_present(now);
        assert!(pacer.should_render(now), "unlimited renders immediately");
        assert_eq!(pacer.next_deadline(now), Some(now));
    }

    #[test]
    fn the_pacer_waits_for_the_refresh_interval() {
        let mut pacer = FramePacer::at_120_hz();
        let now = Instant::now();
        assert!(
            pacer.should_render(now),
            "the first frame is due immediately"
        );
        pacer.on_present(now);
        assert!(!pacer.should_render(now + Duration::from_millis(2)));
        assert!(pacer.should_render(now + Duration::from_millis(9)));
    }

    #[test]
    fn a_hidden_window_never_renders() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_visible(false);
        assert!(!pacer.should_render(Instant::now()));
        assert!(pacer.next_deadline(Instant::now()).is_none());
    }

    #[test]
    fn hard_sync_request_immediate_bypasses_cadence() {
        let mut pacer = FramePacer::at_120_hz();
        let now = Instant::now();
        pacer.on_present(now);
        assert!(!pacer.should_render(now + Duration::from_millis(1)));
        pacer.request_immediate(now + Duration::from_millis(1));
        assert!(pacer.should_render(now + Duration::from_millis(1)));
    }

    #[test]
    fn the_next_deadline_follows_the_refresh_rate() {
        let mut pacer = FramePacer::new(REFRESH_60);
        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let delta = deadline.duration_since(now);
        assert!(
            delta > REFRESH_60 - Duration::from_micros(1)
                && delta < REFRESH_60 + Duration::from_micros(1),
            "deadline drifted by {delta:?}"
        );
    }

    #[test]
    fn a_late_wake_up_does_not_accumulate_into_a_frame_rate_deficit() {
        let mut pacer = FramePacer::new(REFRESH_120);
        let start = Instant::now();
        pacer.on_present(start);
        pacer.on_present(start + REFRESH_120 + Duration::from_micros(500));
        assert_eq!(
            pacer.next_deadline(start).expect("deadline"),
            start + REFRESH_120 * 2
        );
    }

    #[test]
    fn a_hitch_restarts_the_phase_instead_of_catching_up() {
        let mut pacer = FramePacer::new(REFRESH_120);
        let start = Instant::now();
        pacer.on_present(start);
        let late = start + REFRESH_120 * 3;
        pacer.on_present(late);
        assert_eq!(pacer.next_deadline(late), Some(late + REFRESH_120));
    }

    #[test]
    fn the_event_loop_wakes_early_enough_to_spin() {
        let mut pacer = FramePacer::new(REFRESH_60);
        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let wake = pacer.next_wake(now).expect("wake");
        assert_eq!(wake + SPIN_LEAD, deadline);
        assert!(!pacer.within_spin_lead(now));
        assert!(pacer.within_spin_lead(wake));
    }

    #[test]
    fn adaptive_spin_lead_respects_high_res_timer_and_high_refresh_cutoff() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        // 高分辨率定时器不可用：回退 1200 µs
        assert_eq!(pacer.spin_lead_for_interval(REFRESH_60), SPIN_LEAD);
        // 高分辨率定时器可用：60 Hz（16.67 ms / 10 = 1.67 ms）钳制至 400 µs
        pacer.set_high_res_timer_available(true);
        assert_eq!(
            pacer.spin_lead_for_interval(REFRESH_60),
            HIGH_RES_SPIN_LEAD_MAX
        );
        // 400 Hz（2.5 ms）：interval / 10 = 250 µs < 400 µs
        let interval_400hz = Duration::from_micros(2500);
        assert_eq!(
            pacer.spin_lead_for_interval(interval_400hz),
            Duration::from_micros(250)
        );
        // <= 2 ms（500 Hz）与 Unlimited（0）禁用自旋
        assert_eq!(
            pacer.spin_lead_for_interval(Duration::from_millis(2)),
            Duration::ZERO
        );
        assert_eq!(pacer.spin_lead_for_interval(Duration::ZERO), Duration::ZERO);

        let now = Instant::now();
        pacer.on_present(now);
        let deadline = pacer.next_deadline(now).expect("deadline");
        let wake = pacer.next_wake(now).expect("wake");
        assert_eq!(wake + HIGH_RES_SPIN_LEAD_MAX, deadline);
    }

    #[test]
    fn dual_budget_switches_between_base_and_interactive_with_150ms_tail() {
        assert_eq!(
            InteractiveFrameRateCap::default(),
            InteractiveFrameRateCap::Unlimited
        );
        assert_eq!(
            FramePacingConfig::default().interactive_cap,
            InteractiveFrameRateCap::Unlimited
        );
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        assert_eq!(pacer.effective_cap_hz(t0), Some(60.0));
        assert!(!pacer.is_interactive_boost_active(t0));

        // 主动交互默认进入 Unlimited 交互预算
        pacer.note_interaction(t0);
        assert!(pacer.is_interactive_boost_active(t0));
        assert_eq!(pacer.effective_cap_hz(t0), None);
        assert_eq!(pacer.effective_interval(t0), Some(Duration::ZERO));

        // 149 ms 内仍维持无上限交互预算
        let t_tail = t0 + Duration::from_millis(149);
        assert!(pacer.is_interactive_boost_active(t_tail));
        assert_eq!(pacer.effective_cap_hz(t_tail), None);

        // 150 ms 到期回落常规 60 Hz 预算
        let t_after = t0 + Duration::from_millis(150);
        assert!(!pacer.is_interactive_boost_active(t_after));
        assert_eq!(pacer.effective_cap_hz(t_after), Some(60.0));

        // 关闭低延迟交互开关时，即使调用 note_interaction 也保持常规预算
        let mut cfg = pacer.pacing_config();
        cfg.low_latency_interaction = false;
        pacer.set_pacing_config(cfg);
        pacer.note_interaction(t_after);
        assert!(!pacer.is_interactive_boost_active(t_after));
        assert_eq!(pacer.effective_cap_hz(t_after), Some(60.0));
    }

    #[test]
    fn priority_matrix_enforces_suspended_unfocused_interactive_floor_and_strict_vsync() {
        let t0 = Instant::now();

        // 1. 不变量：交互加速永不低于当前 Base Cap（300 Hz Base > 240 Hz Interactive）
        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                base_cap: FrameRateCap::Fixed(300),
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                unfocused_idle_fps: Some(15),
                idle_grace_ms: 500,
                ..FramePacingConfig::default()
            },
            120.0,
        );
        pacer.note_interaction(t0);
        assert_eq!(pacer.effective_cap_hz(t0), Some(300.0));

        // Base 为 Unlimited 时，交互期间仍为 Unlimited
        let mut cfg = pacer.pacing_config();
        cfg.base_cap = FrameRateCap::Unlimited;
        pacer.set_pacing_config(cfg);
        assert_eq!(pacer.effective_cap_hz(t0), None);

        // 2. StrictVSync 硬件硬顶钳制至显示器刷新率（120 Hz）
        cfg.present_sync_mode = PresentSyncMode::StrictVSync;
        pacer.set_pacing_config(cfg);
        assert_eq!(pacer.effective_cap_hz(t0), Some(120.0));

        // 3. Level 2 失焦空闲降帧覆盖 Base 与 Interactive
        cfg.present_sync_mode = PresentSyncMode::Auto;
        cfg.base_cap = FrameRateCap::MatchDisplay;
        pacer.set_pacing_config(cfg);
        pacer.set_focused(false);
        let t_idle = t0 + Duration::from_millis(500);
        assert_eq!(
            pacer.throttle_state(t_idle),
            RenderThrottleState::ThrottledFps(15)
        );
        assert_eq!(pacer.effective_cap_hz(t_idle), Some(15.0));
        assert!(!pacer.is_interactive_boost_active(t_idle));

        // 4. Level 1 Suspended（0 FPS）覆盖全部
        pacer.set_occluded(true);
        assert_eq!(pacer.throttle_state(t_idle), RenderThrottleState::Suspended);
        assert_eq!(pacer.effective_cap_hz(t_idle), Some(0.0));
        assert!(pacer.effective_interval(t_idle).is_none());
    }

    #[test]
    fn pending_frame_guarantees_tail_frame_and_coalesces_1000hz_input() {
        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                ..FramePacingConfig::default()
            },
            60.0,
        );
        pacer.set_animating(false);
        let t0 = Instant::now();

        // 静止无待绘帧：0-FPS 休眠
        assert!(!pacer.should_render(t0));
        assert!(pacer.next_deadline(t0).is_none());
        assert!(pacer.next_wake(t0).is_none());

        // 空闲首帧零延迟出帧
        pacer.note_interaction(t0);
        assert!(pacer.pending_frame());
        assert!(pacer.should_render(t0));
        pacer.on_present(t0);
        assert!(!pacer.pending_frame());

        // 1000 Hz 拖拽输入在 240 Hz（4.167 ms）预算内跨帧合并，不击穿上限
        let mut rendered_frames = 1u32;
        for ms in 1..=100u64 {
            let now = t0 + Duration::from_millis(ms);
            pacer.note_interaction(now);
            if pacer.should_render(now) {
                pacer.on_present(now);
                rendered_frames += 1;
            }
        }
        // 100 ms 内 240 Hz 最多约 25 帧（远低于 100 帧的 1000 Hz 击穿）
        assert!(
            rendered_frames <= 26,
            "expected coalesced <= 26 frames in 100ms at 240Hz, got {rendered_frames}"
        );

        // 停止输入前确保在帧间隔内有一笔未呈现尾输入，严格验证 next_deadline 返回 Some 且尾帧必达
        let mut t_last_input = t0 + Duration::from_millis(101);
        pacer.note_interaction(t_last_input);
        if pacer.should_render(t_last_input) {
            pacer.on_present(t_last_input);
            t_last_input += Duration::from_millis(1);
            pacer.note_interaction(t_last_input);
        }
        assert!(!pacer.should_render(t_last_input));
        let tail_deadline = pacer
            .next_deadline(t_last_input)
            .expect("tail frame must schedule a wake deadline");
        assert!(pacer.should_render(tail_deadline));
        pacer.on_present(tail_deadline);
        // 尾帧上屏后彻底回到 0-FPS 休眠
        assert!(!pacer.pending_frame());
        assert!(
            pacer
                .next_deadline(t0 + Duration::from_millis(120))
                .is_none()
        );
    }

    #[test]
    fn interval_jump_resets_phase_smoothly_without_accumulating_old_cadence() {
        let mut pacer = FramePacer::with_config(
            FramePacingConfig {
                interactive_cap: InteractiveFrameRateCap::FollowInputWithCap(240),
                ..FramePacingConfig::default()
            },
            60.0,
        );
        let t0 = Instant::now();
        // Base 60 Hz 呈现一帧
        pacer.on_present(t0);

        // 5 ms 后触发主动交互切入 240 Hz（4.167 ms），由于 5 ms >= 4.167 ms 立即到期
        let t_boost = t0 + Duration::from_millis(5);
        pacer.note_interaction(t_boost);
        assert!(pacer.should_render(t_boost));
        pacer.on_present(t_boost);

        // 相位应重置为 t_boost（而非 t0 + 4.167 ms），因此下一截止时间约为 t_boost + 4.167 ms
        let next = pacer.next_deadline(t_boost).expect("boost deadline");
        let delta = next.duration_since(t_boost);
        let expected_240 = interval_from_hz(240.0);
        assert!(
            delta >= expected_240 - Duration::from_micros(5)
                && delta <= expected_240 + Duration::from_micros(5),
            "expected phase reset to ~{expected_240:?}, got {delta:?}"
        );
    }

    #[test]
    fn abnormal_display_refresh_rates_are_clamped_or_fall_back_to_60hz() {
        assert_eq!(clamp_display_refresh_hz(0.0), None);
        assert_eq!(clamp_display_refresh_hz(1.0), None);
        assert_eq!(clamp_display_refresh_hz(-60.0), None);
        assert_eq!(clamp_display_refresh_hz(f32::NAN), None);
        assert_eq!(clamp_display_refresh_hz(f32::INFINITY), None);
        assert_eq!(clamp_display_refresh_hz(12.0), Some(MIN_DISPLAY_REFRESH_HZ));
        assert_eq!(
            clamp_display_refresh_hz(2400.0),
            Some(MAX_DISPLAY_REFRESH_HZ)
        );
        assert_eq!(clamp_display_refresh_hz(144.0), Some(144.0));

        assert_eq!(resolve_display_refresh_hz(None), DEFAULT_DISPLAY_REFRESH_HZ);
        assert_eq!(
            resolve_display_refresh_hz(Some(0.0)),
            DEFAULT_DISPLAY_REFRESH_HZ
        );
        assert_eq!(
            resolve_display_refresh_hz(Some(1.0)),
            DEFAULT_DISPLAY_REFRESH_HZ
        );
        assert_eq!(resolve_display_refresh_hz(Some(240.0)), 240.0);
    }

    #[test]
    fn telemetry_snapshot_reports_refresh_cap_mode_boost_and_measured_fps() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 144.0);
        pacer.set_actual_present_mode(Some(PresentMode::Mailbox));
        let t0 = Instant::now();
        pacer.on_present(t0);
        let t1 = t0 + Duration::from_micros(6_944);
        pacer.on_present(t1);
        pacer.note_interaction(t1);

        let snap = pacer.telemetry(t1);
        assert_eq!(snap.display_refresh_hz, 144.0);
        assert_eq!(snap.effective_cap_hz, None);
        assert_eq!(snap.throttle_state, RenderThrottleState::Active);
        assert_eq!(snap.present_sync_mode, PresentSyncMode::Auto);
        assert_eq!(snap.actual_present_mode, Some(PresentMode::Mailbox));
        assert!(snap.interactive_boost_active);
        assert!(
            snap.measured_present_fps > 130.0 && snap.measured_present_fps < 160.0,
            "expected ~144 FPS, got {}",
            snap.measured_present_fps
        );
    }

    #[test]
    fn event_loop_gate_blocks_redraw_and_app_wake_bypass_and_coordinates_multi_window() {
        let t0 = Instant::now();
        let mut win_60 = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let mut win_144 = FramePacer::with_config(FramePacingConfig::default(), 144.0);
        win_60.set_high_res_timer_available(true);
        win_144.set_high_res_timer_available(true);
        win_60.on_present(t0);
        win_144.on_present(t0);

        // 2 ms 后：redraw_requested 与 app_wake_due 均不得击穿 60 Hz 或 144 Hz 门控
        let t_early = t0 + Duration::from_millis(2);
        assert!(!evaluate_window_render_gate(
            &mut win_60,
            true,
            true,
            t_early
        ));
        assert!(!evaluate_window_render_gate(
            &mut win_144,
            true,
            true,
            t_early
        ));
        assert!(win_60.pending_frame());
        assert!(win_144.pending_frame());

        // 全局最小唤醒应选 144 Hz 窗口的 next_wake（更早）
        let global_wake =
            compute_global_next_wake([&win_60, &win_144], None, t_early).expect("global wake");
        assert_eq!(global_wake, win_144.next_wake(t_early).expect("144 wake"));

        // 7 ms 后：144 Hz（6.94 ms）到期放行，60 Hz（16.67 ms）仍受门控阻塞
        let t_mid = t0 + Duration::from_millis(7);
        assert!(!evaluate_window_render_gate(
            &mut win_60,
            false,
            false,
            t_mid
        ));
        assert!(evaluate_window_render_gate(
            &mut win_144,
            false,
            false,
            t_mid
        ));
    }

    #[test]
    fn throttle_lifecycle_transitions_from_active_to_idle_to_suspended_and_recovers() {
        let mut pacer = FramePacer::at_120_hz();
        pacer.set_throttle_policy(RenderThrottlePolicy {
            active_fps: 120,
            unfocused_idle_fps: Some(10),
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        });
        let t0 = Instant::now();
        pacer.note_activity(t0);
        pacer.on_present(t0);

        // 1. 活跃态按 120fps 推进
        assert_eq!(pacer.throttle_state(t0), RenderThrottleState::Active);
        let active_deadline = pacer.next_deadline(t0).expect("active deadline");
        assert!(active_deadline.duration_since(t0) <= Duration::from_millis(9));

        // 2. 失焦但仍在 500ms 宽限期内：仍为 Active
        pacer.set_focused(false);
        let t_grace = t0 + Duration::from_millis(250);
        assert_eq!(pacer.throttle_state(t_grace), RenderThrottleState::Active);

        // 3. 失焦超过 500ms 宽限期：降频至 10fps（100ms 间隔）
        let t_idle = t0 + Duration::from_millis(500);
        assert_eq!(
            pacer.throttle_state(t_idle),
            RenderThrottleState::ThrottledFps(10)
        );
        pacer.on_present(t_idle);
        assert!(!pacer.should_render(t_idle + Duration::from_millis(50)));
        assert!(pacer.should_render(t_idle + Duration::from_millis(100)));
        let idle_deadline = pacer.next_deadline(t_idle).expect("idle deadline");
        assert_eq!(
            idle_deadline.duration_since(t_idle),
            Duration::from_millis(100)
        );

        // 4. 完全遮挡：彻底暂停，无定时唤醒
        let t_occ = t_idle + Duration::from_millis(20);
        pacer.set_occluded(true);
        assert_eq!(pacer.throttle_state(t_occ), RenderThrottleState::Suspended);
        assert!(!pacer.should_render(t_occ + Duration::from_secs(10)));
        assert!(pacer.next_deadline(t_occ).is_none());
        assert!(pacer.next_wake(t_occ).is_none());

        // 5. 解除遮挡并重新获得焦点：立即恢复 Active 且首帧立即可渲染
        let t_recover = t_occ + Duration::from_millis(10);
        pacer.set_occluded(false);
        pacer.set_focused(true);
        assert_eq!(pacer.throttle_state(t_recover), RenderThrottleState::Active);
        assert!(
            pacer.should_render(t_recover),
            "first frame after recovery must render immediately"
        );
    }

    #[test]
    fn minimized_window_suspends_only_when_policy_enables_it() {
        let mut pacer = FramePacer::at_60_hz();
        let now = Instant::now();
        pacer.on_present(now);

        pacer.set_minimized(true);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Suspended);
        assert!(!pacer.should_render(now + Duration::from_secs(1)));
        assert!(pacer.next_wake(now).is_none());

        // 策略关闭最小化暂停时恢复正常渲染
        let mut policy = pacer.throttle_policy();
        policy.suspend_when_minimized = false;
        pacer.set_throttle_policy(policy);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Active);
        assert!(pacer.should_render(now));

        // 恢复最小化状态
        policy.suspend_when_minimized = true;
        pacer.set_throttle_policy(policy);
        pacer.set_minimized(false);
        assert_eq!(pacer.throttle_state(now), RenderThrottleState::Active);
        assert!(pacer.should_render(now));
    }

    #[test]
    fn default_policy_keeps_unfocused_visible_window_active_and_suspends_when_hidden_or_occluded() {
        let policy = RenderThrottlePolicy::default();
        assert_eq!(policy.unfocused_idle_fps, None);

        let mut pacer = FramePacer::at_120_hz();
        let t0 = Instant::now();
        pacer.note_activity(t0);
        pacer.on_present(t0);

        pacer.set_focused(false);
        let t_later = t0 + Duration::from_secs(10);
        assert_eq!(pacer.throttle_state(t_later), RenderThrottleState::Active);
        assert_eq!(pacer.effective_interval(t_later), Some(REFRESH_120));

        pacer.set_occluded(true);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
        assert!(!pacer.should_render(t_later));
        assert!(pacer.next_deadline(t_later).is_none());
        assert!(pacer.next_wake(t_later).is_none());

        pacer.set_occluded(false);
        assert!(!pacer.is_suspended());
        assert_eq!(pacer.throttle_state(t_later), RenderThrottleState::Active);
        assert!(pacer.should_render(t_later));

        pacer.set_visible(false);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
        pacer.set_visible(true);
        pacer.set_minimized(true);
        assert!(pacer.is_suspended());
        assert_eq!(
            pacer.throttle_state(t_later),
            RenderThrottleState::Suspended
        );
    }

    #[test]
    fn expired_app_wake_due_gated_by_pacer_does_not_busy_spin() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        pacer.set_animating(false);

        // 2 ms 后离散定时器到期，但未达 60 Hz 节拍门控；evaluate_window_render_gate 仅标脏 pending_frame。
        let t_early = t0 + Duration::from_millis(2);
        assert!(!evaluate_window_render_gate(
            &mut pacer, false, true, t_early
        ));
        assert!(pacer.pending_frame());

        // 应用尚未消费定时器，app.next_wake() 仍返回过期时间戳 t_expired <= t_early。
        let t_expired = t0 + Duration::from_millis(1);
        let wake = compute_global_next_wake([&pacer], Some(t_expired), t_early)
            .expect("unsuspended window with pending_frame must schedule future frame wake");
        assert!(
            wake > t_early,
            "compute_global_next_wake must not return expired app_next_wake (0ms busy spin)"
        );
        assert_eq!(wake, pacer.next_wake(t_early).expect("pacer wake"));
    }

    #[test]
    fn suspended_windows_with_expired_app_wake_sleep_instead_of_infinite_spin() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        pacer.set_minimized(true);
        assert!(pacer.is_suspended());

        let t_now = t0 + Duration::from_millis(20);
        let t_expired = t0 + Duration::from_millis(5);
        assert_eq!(
            compute_global_next_wake([&pacer], Some(t_expired), t_now),
            None,
            "all-suspended windows must return None even when app_next_wake is already expired"
        );
        // 未来定时器在全窗挂起时同样不唤醒主循环，待外部事件恢复窗口后消费。
        assert_eq!(
            compute_global_next_wake([&pacer], Some(t_now + Duration::from_millis(10)), t_now),
            None
        );
    }

    #[test]
    fn on_skipped_present_advances_phase_without_polluting_measured_fps() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        pacer.set_animating(true);
        let t0 = Instant::now();
        pacer.on_present(t0);
        // 再呈现一帧建立稳定的 60 FPS 实测基准。
        let t1 = t0 + Duration::from_micros(16_667);
        pacer.on_present(t1);
        let baseline_fps = pacer.telemetry(t1).measured_present_fps;
        assert!(
            (baseline_fps - 60.0).abs() < 2.0,
            "expected ~60 FPS baseline, got {baseline_fps}"
        );

        // 随后一帧因 SceneDiff::Identical 短路：调用 on_skipped_present。
        let t2 = t1 + Duration::from_micros(16_667);
        assert!(pacer.should_render(t2));
        pacer.on_skipped_present(t2);

        // 相位必须推进：同一时刻不再触发 should_render，next_wake 指向下一节拍（无 0ms 紧循环）。
        assert!(
            !pacer.should_render(t2),
            "on_skipped_present must advance phase so animating loop does not tight-spin"
        );
        let next_wake = pacer
            .next_wake(t2)
            .expect("animating pacer schedules next tick");
        assert!(next_wake > t2);

        // 实测呈现 FPS 绝不被短路帧污染。
        assert_eq!(
            pacer.telemetry(t2).measured_present_fps,
            baseline_fps,
            "on_skipped_present must not pollute measured_present_fps"
        );
    }

    #[test]
    fn measured_present_fps_clamps_at_8000_and_default_unlimited_respects_strict_vsync() {
        // 4000 Hz（250 µs 间隔）实测 FPS 绝不截断在旧的 2000 FPS 上限。
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();
        pacer.on_present(t0);
        let t1 = t0 + Duration::from_micros(250);
        pacer.on_present(t1);
        let fps_4k = pacer.telemetry(t1).measured_present_fps;
        assert!(
            (fps_4k - 4000.0).abs() < 10.0,
            "expected ~4000 FPS without 2000 clamp, got {fps_4k}"
        );

        // 10000 Hz（100 µs 间隔 > 50 µs 下限）钳制至 8000.0 FPS。
        let mut fast = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        fast.on_present(t0);
        let t_fast = t0 + Duration::from_micros(100);
        fast.on_present(t_fast);
        let fps_clamped = fast.telemetry(t_fast).measured_present_fps;
        assert!(
            (fps_clamped - 8000.0).abs() < 1.0,
            "expected clamp at 8000.0 FPS, got {fps_clamped}"
        );

        // 默认 Unlimited 在 StrictVSync 下仍钳制到显示器刷新率。
        let mut vsync = FramePacer::with_config(
            FramePacingConfig {
                present_sync_mode: PresentSyncMode::StrictVSync,
                ..FramePacingConfig::default()
            },
            60.0,
        );
        vsync.note_interaction(t0);
        assert!(vsync.is_interactive_boost_active(t0));
        assert_eq!(vsync.effective_cap_hz(t0), Some(60.0));
    }

    #[test]
    fn frame_pacing_telemetry_defaults_gpu_fields_safely() {
        let snap = FramePacingTelemetry::default();
        assert_eq!(snap.gpu_frame_ms, None);
        assert_eq!(snap.gpu_blur_pass_ms, None);
        assert!(!snap.gpu_timestamp_supported);
        assert_eq!(snap.gpu_sample_seq, 0);
        assert_eq!(snap.cpu_frame_ms, 0.0);
    }

    #[test]
    fn active_frame_timing_advances_gpu_sample_seq_only_on_fresh_samples() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = Instant::now();

        let s1 = unbound_gpu::LightweightGpuTiming {
            frame_ms: 4.5,
            blur_pass_ms: Some(1.2),
            timestamp_query_supported: true,
            sample_seq: 1,
        };
        pacer.record_active_frame_timing(2.3, Some(s1), true);
        let snap1 = pacer.telemetry(t0);
        assert_eq!(snap1.gpu_frame_ms, Some(4.5));
        assert_eq!(snap1.gpu_blur_pass_ms, Some(1.2));
        assert!(snap1.gpu_timestamp_supported);
        assert_eq!(snap1.gpu_sample_seq, 1);
        assert!((snap1.cpu_frame_ms - 2.3).abs() < 1e-4);

        // 重复或旧序号不得覆盖 GPU 耗时或推进序号，但 CPU 耗时仍应刷新。
        let stale = unbound_gpu::LightweightGpuTiming {
            frame_ms: 9.9,
            blur_pass_ms: None,
            timestamp_query_supported: true,
            sample_seq: 1,
        };
        pacer.record_active_frame_timing(3.1, Some(stale), true);
        let snap2 = pacer.telemetry(t0);
        assert_eq!(snap2.gpu_frame_ms, Some(4.5));
        assert_eq!(snap2.gpu_blur_pass_ms, Some(1.2));
        assert_eq!(snap2.gpu_sample_seq, 1);
        assert!((snap2.cpu_frame_ms - 3.1).abs() < 1e-4);

        // 短路呈现/空闲不得推进 gpu_sample_seq。
        pacer.on_skipped_present(t0 + Duration::from_millis(16));
        let snap_idle = pacer.telemetry(t0 + Duration::from_millis(16));
        assert_eq!(snap_idle.gpu_sample_seq, 1);

        // 硬件不支持 TIMESTAMP_QUERY 时强制清为 None，严禁用 cpu_frame_ms 替代。
        pacer.record_active_frame_timing(8.0, Some(s1), false);
        let snap_unsupported = pacer.telemetry(t0 + Duration::from_millis(32));
        assert!(!snap_unsupported.gpu_timestamp_supported);
        assert_eq!(snap_unsupported.gpu_frame_ms, None);
        assert_eq!(snap_unsupported.gpu_blur_pass_ms, None);
        assert_eq!(snap_unsupported.gpu_sample_seq, 1);
        assert!((snap_unsupported.cpu_frame_ms - 8.0).abs() < 1e-4);
    }

    #[test]
    fn frame_pacer_exposes_frame_headroom_and_exempts_throttled_frames() {
        let mut pacer = FramePacer::with_config(FramePacingConfig::default(), 60.0);
        let t0 = pacer.headroom_origin + Duration::from_millis(100);

        let initial = pacer.frame_headroom(t0);
        assert_eq!(initial.active_frame_seq, 0);
        assert_eq!(
            initial.gpu_pressure,
            crate::headroom::FramePressureLevel::Unavailable
        );
        assert_eq!(initial.bottleneck, crate::headroom::FrameBottleneck::None);
        assert!(!initial.throttled_exempt);

        // Record 3 GPU-dominated over-budget samples -> downgrade High -> Medium.
        for i in 1..=3 {
            let now = t0 + Duration::from_millis(i * 100);
            let sample = unbound_gpu::LightweightGpuTiming {
                frame_ms: 16.0,
                blur_pass_ms: Some(5.0),
                timestamp_query_supported: true,
                sample_seq: i,
            };
            pacer.record_active_frame_timing_at(now, 2.0, Some(sample), true);
        }

        let after_drop = pacer.frame_headroom(t0 + Duration::from_millis(300));
        assert_eq!(after_drop.active_frame_seq, 3);
        assert_eq!(after_drop.gpu_sample_seq, 3);
        assert_eq!(
            after_drop.bottleneck,
            crate::headroom::FrameBottleneck::GpuBound
        );
        assert_eq!(
            after_drop.recommended_gpu_quality_tier,
            unbound_gpu::BlurQualityTier::Medium
        );
        assert_eq!(after_drop.recent_gpu_stutter_count, 3);

        // Suspended frames are exempt and must not advance active_frame_seq.
        pacer.set_visible(false);
        let exempt_at = t0 + Duration::from_millis(400);
        pacer.record_active_frame_timing_at(exempt_at, 50.0, None, false);
        let exempt_snap = pacer.frame_headroom(exempt_at);
        assert!(exempt_snap.throttled_exempt);
        assert_eq!(exempt_snap.active_frame_seq, 3);
    }
}
