//! 运行时三档按需性能采集器、多消费者掩码、录制会话与基线 Diff 引擎（ADR-0071）。
//!
//! [`PerformanceCollector`] 统一负责：
//! - **三档按需采集态（[`TelemetryMode`]）**：
//!   - `Off`：无任何活跃消费者且未录制 -> `is_active() == false`、关闭 GPU 时间戳、跳过每帧深拷贝与 OS 探测；
//!   - `Live`：任一消费者活跃（`F9_HUD` / `DEVTOOLS_PERF` / `CONTROL_PLANE`）-> 非阻塞 GPU 时间戳 + CPU 五阶段计时 + `>= 250ms` 节流 RAM/VRAM 水位探测；
//!   - `Recording`：显式 `start_recording()` 激活 -> 记录录制区间样本、掉帧尖峰与按需导出 [`TlsfTopologySnapshot`]；
//! - 区分「单帧实际工作耗时（`work_ms`）」与「呈现间隔（`interval_ms`）」，过滤超过 [`IDLE_WAKE_THRESHOLD_MS`]（`250 ms`）的按需重绘休眠唤醒；
//! - 维护 120 帧滑动窗口与 [`DISPLAY_THROTTLE_MS`]（`150 ms`）数字读数防抖，同时保证曲线逐帧记录；
//! - 提供命名基线保存与确定性增量对比（[`compute_performance_diff`]）；
//! - 开启监测器或录制会话本身绝不触发空闲窗口空转重绘。

use std::collections::{HashMap, VecDeque};

use crate::AppKey;
use crate::telemetry::DEFAULT_RAM_SAMPLE_INTERVAL_MS;
use unbound_abi::Edges;
use unbound_devtools::FocusPayload;
use unbound_gpu::{FrameStats, FrameTiming, GpuMemoryWatermark, TlsfTopologySnapshot};
use unbound_input::{FocusId, ScopeId};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    CpuStageTiming, CustomMetric, DEFAULT_PERF_BUDGET_MS, DEFAULT_PERF_HISTORY_CAP,
    DEFAULT_PERF_MARGIN, FocusVisualSpec, GpuStageTiming, PerformanceChartMetric,
    PerformanceFrameSample, PerformanceMonitorAction, PerformanceMonitorCorner,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
    WidgetOutput, clamp_performance_monitor_rect, place_performance_monitor_with_safe_insets,
};

pub use unbound_widgets::{
    DroppedFrameSpike, PerformanceBaselineSample, PerformanceDiffReport, PerformanceMetricDelta,
    PerformanceRecordingSummary, RamLedger, TelemetryMode, VramLedgerSnapshot,
};

/// 超过该呈现间隔（毫秒）即判定为按需重绘空闲休眠唤醒，不计入卡顿尖峰与 1% Low。
pub const IDLE_WAKE_THRESHOLD_MS: f32 = 250.0;
/// 数字读数文本防抖节流间隔（毫秒）；曲线历史仍逐帧推进。
pub const DISPLAY_THROTTLE_MS: f64 = 150.0;
/// 窗口级托管浮动性能监测器的稳定节点键。
pub const MANAGED_PERF_MONITOR_KEY: u64 = 0x554E_4250_4552_464D;
/// 窗口级托管浮动性能监测器的独立地标焦点作用域标识（`is_landmark = true`）。
pub const PERF_MONITOR_FOCUS_SCOPE_ID: ScopeId = ScopeId::from_raw(MANAGED_PERF_MONITOR_KEY);

/// 判断给定焦点标识是否属于 `F9` 托管性能监测器浮层内的可聚焦控制项。
#[must_use]
pub const fn is_perf_monitor_focus_id(id: FocusId) -> bool {
    unbound_widgets::performance_monitor::is_performance_monitor_focus_key(
        MANAGED_PERF_MONITOR_KEY,
        id.raw(),
    )
}

/// 判断给定节点键是否属于 `F9` 托管性能监测器浮层本体或任一子控件。
#[must_use]
pub const fn is_perf_monitor_key(key: u64) -> bool {
    unbound_widgets::performance_monitor::is_performance_monitor_key(MANAGED_PERF_MONITOR_KEY, key)
}

/// 基于 `PerformanceMonitor` 纯发射输出构建无头 [`FocusPayload`]（遵循 ADR-0087）。
///
/// 严守动态入环契约：
/// - `click_through == true` 时返回空 [`FocusPayload`]（零焦点作用域、零焦点节点、零焦点环视觉）；
/// - `!click_through` 时透传 `focus_emits` 并为全部可见交互子控件登记双层 `FocusVisualSpec`。
pub(crate) fn build_perf_monitor_focus_payload(
    out: &WidgetOutput,
    mode: PerformanceMonitorMode,
    click_through: bool,
) -> FocusPayload {
    let mut payload = FocusPayload::new();
    if click_through {
        return payload;
    }
    payload.focus_emits.extend(out.focus_emits.iter().copied());
    match mode {
        PerformanceMonitorMode::Compact => {
            if let Some(ref hit) = out.hit
                && is_perf_monitor_focus_id(FocusId::new(hit.node))
            {
                let radius = (hit.bounds.size.y * 0.5).min(16.0);
                payload.push_visual(
                    FocusId::new(hit.node),
                    FocusVisualSpec::standard(hit.bounds, radius),
                    None,
                );
            }
        }
        PerformanceMonitorMode::Standard | PerformanceMonitorMode::Expanded => {
            for sub in &out.sub_hits {
                let fid = FocusId::new(sub.node);
                if is_perf_monitor_focus_id(fid) {
                    payload.push_visual(fid, FocusVisualSpec::standard(sub.bounds, 4.0), None);
                }
            }
        }
    }
    payload
}
/// 单次录制会话保留的最大帧样本上限（约 60 FPS 下 2 分钟），防止长时录制无限膨胀。
pub const MAX_RECORDING_SAMPLES: usize = 7200;
/// 单次录制会话保留的最大掉帧尖峰记录上限。
pub const MAX_RECORDING_SPIKES: usize = 256;

/// 性能遥测的独立消费者标识。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TelemetryConsumer {
    /// 窗口级托管 F9 性能监测浮层。
    F9Hud,
    /// DevTools 性能分析视图（含停靠态与独立窗口态）。
    DevToolsPerf,
    /// 外部 Control Plane / `unbound-agent` 订阅者。
    ControlPlane,
}

/// 性能遥测活跃消费者位掩码（支持 `F9_HUD` / `DEVTOOLS_PERF` / `CONTROL_PLANE` 独立启停）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TelemetryConsumers(u8);

impl TelemetryConsumers {
    /// 无任何活跃消费者。
    pub const NONE: Self = Self(0);
    /// F9 托管性能浮层消费者位。
    pub const F9_HUD: Self = Self(1 << 0);
    /// DevTools 性能分析消费者位。
    pub const DEVTOOLS_PERF: Self = Self(1 << 1);
    /// Control Plane / Agent 消费者位。
    pub const CONTROL_PLANE: Self = Self(1 << 2);

    /// 返回是否无任何活跃消费者。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 返回底层位掩码值。
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// 检查是否包含给定掩码中的全部消费者位。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// 检查指定消费者是否处于活跃状态。
    #[must_use]
    pub const fn contains_consumer(self, consumer: TelemetryConsumer) -> bool {
        self.contains(Self::from_consumer(consumer))
    }

    /// 将单个消费者枚举映射为对应位掩码。
    #[must_use]
    pub const fn from_consumer(consumer: TelemetryConsumer) -> Self {
        match consumer {
            TelemetryConsumer::F9Hud => Self::F9_HUD,
            TelemetryConsumer::DevToolsPerf => Self::DEVTOOLS_PERF,
            TelemetryConsumer::ControlPlane => Self::CONTROL_PLANE,
        }
    }

    /// 合并两个消费者位掩码。
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 单独开启或关闭指定消费者位。
    pub fn set(&mut self, consumer: TelemetryConsumer, active: bool) {
        let bit = Self::from_consumer(consumer).0;
        if active {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

/// 单帧采集输入数据包。
#[derive(Copy, Clone, Debug, Default)]
pub struct FrameTelemetryInput {
    /// 单调时钟时间戳（毫秒）。
    pub now_ms: f64,
    /// 本帧实际 CPU/渲染工作耗时（毫秒）。
    pub work_ms: f32,
    /// CPU 分阶段耗时。
    pub cpu: CpuStageTiming,
    /// 按需非阻塞读回的退役槽位 GPU 耗时；未开启或硬件不支持时为 `None`。
    pub gpu_timing: Option<FrameTiming>,
    /// 本帧 GPU 渲染统计。
    pub gpu_stats: FrameStats,
    /// 退役槽位零阻塞读回的可见图元数。
    pub visible_primitives: u32,
    /// 退役槽位零阻塞读回的绘制调用数。
    pub retired_draw_calls: u32,
    /// 本帧宿主字形实例数（已排除诊断覆盖层）。
    pub glyph_count: u32,
    /// 本帧是否走增量补丁上传路径。
    pub incremental_upload: bool,
    /// 引擎缓冲池与 TLSF 内存水位。
    pub gpu_watermark: GpuMemoryWatermark,
    /// 字形图集占用字节数。
    pub glyph_atlas_bytes: u32,
}

/// 活跃录制会话的内部累加状态。
#[derive(Clone, Debug)]
struct RecordingSession {
    label: Option<String>,
    started_at_ms: f64,
    budget_ms: f32,
    frame_count: u32,
    dropped_frame_count: u32,
    samples: Vec<PerformanceFrameSample>,
    spikes: Vec<DroppedFrameSpike>,
    peak_primitives: u32,
    peak_draw_calls: u32,
    total_upload_bytes: u64,
    peak_ram_working_set_bytes: Option<u64>,
    peak_vram_used_bytes: Option<u64>,
}

impl RecordingSession {
    fn new(label: Option<String>, started_at_ms: f64, budget_ms: f32) -> Self {
        Self {
            label,
            started_at_ms,
            budget_ms,
            frame_count: 0,
            dropped_frame_count: 0,
            samples: Vec::new(),
            spikes: Vec::new(),
            peak_primitives: 0,
            peak_draw_calls: 0,
            total_upload_bytes: 0,
            peak_ram_working_set_bytes: None,
            peak_vram_used_bytes: None,
        }
    }

    fn record_sample(&mut self, sample: PerformanceFrameSample, now_ms: f64) {
        let frame_index = self.frame_count;
        self.frame_count = self.frame_count.saturating_add(1);
        self.peak_primitives = self.peak_primitives.max(sample.primitives);
        self.peak_draw_calls = self.peak_draw_calls.max(sample.draw_calls);
        self.total_upload_bytes = self
            .total_upload_bytes
            .saturating_add(u64::from(sample.upload_bytes));

        if !sample.is_idle_wake && sample.work_ms > self.budget_ms {
            self.dropped_frame_count = self.dropped_frame_count.saturating_add(1);
            if self.spikes.len() < MAX_RECORDING_SPIKES {
                self.spikes.push(DroppedFrameSpike {
                    frame_index,
                    timestamp_ms: now_ms,
                    work_ms: sample.work_ms,
                    gpu_ms: sample.gpu_ms,
                    primitives: sample.primitives,
                    draw_calls: sample.draw_calls,
                });
            }
        }

        if self.samples.len() < MAX_RECORDING_SAMPLES {
            self.samples.push(sample);
        }
    }

    fn note_ram_bytes(&mut self, working_set: Option<u64>) {
        if let Some(bytes) = working_set {
            self.peak_ram_working_set_bytes = Some(
                self.peak_ram_working_set_bytes
                    .map_or(bytes, |prev| prev.max(bytes)),
            );
        }
    }

    fn note_vram_bytes(&mut self, used: u64) {
        if used > 0 {
            self.peak_vram_used_bytes = Some(
                self.peak_vram_used_bytes
                    .map_or(used, |prev| prev.max(used)),
            );
        }
    }

    fn finish(
        self,
        ended_at_ms: f64,
        has_frame_capture: bool,
        has_tlsf_topology: bool,
    ) -> PerformanceRecordingSummary {
        let mut active_works: Vec<f32> = self
            .samples
            .iter()
            .filter(|s| !s.is_idle_wake && s.work_ms.is_finite())
            .map(|s| s.work_ms)
            .collect();
        let mut active_intervals: Vec<f32> = self
            .samples
            .iter()
            .filter(|s| !s.is_idle_wake && s.interval_ms.is_finite() && s.interval_ms > 0.05)
            .map(|s| s.interval_ms)
            .collect();
        let gpu_samples: Vec<f32> = self
            .samples
            .iter()
            .filter_map(|s| s.gpu_ms.filter(|ms| ms.is_finite()))
            .collect();

        let active_frame_count = u32::try_from(active_works.len()).unwrap_or(u32::MAX);
        let (avg_work_ms, p95_work_ms, max_work_ms) = if active_works.is_empty() {
            (0.0, 0.0, 0.0)
        } else {
            let sum: f32 = active_works.iter().copied().sum();
            let avg = sum / active_works.len() as f32;
            active_works.sort_unstable_by(f32::total_cmp);
            let p95_idx = ((active_works.len() as f32 * 0.95).ceil() as usize)
                .saturating_sub(1)
                .min(active_works.len() - 1);
            let p95 = active_works[p95_idx];
            let max_v = active_works.last().copied().unwrap_or(0.0);
            (avg, p95, max_v)
        };

        let (avg_fps, fps_1_percent_low) = if active_intervals.is_empty() {
            (0.0, 0.0)
        } else {
            let avg_interval =
                active_intervals.iter().copied().sum::<f32>() / active_intervals.len() as f32;
            let avg_fps = if avg_interval > 0.05 {
                (1000.0 / avg_interval).min(8000.0)
            } else {
                0.0
            };
            active_intervals.sort_unstable_by(f32::total_cmp);
            let low_idx = ((active_intervals.len() as f32 * 0.99).ceil() as usize)
                .saturating_sub(1)
                .min(active_intervals.len() - 1);
            let worst_interval = active_intervals[low_idx].max(0.1);
            let fps_1_low = (1000.0 / worst_interval).min(8000.0);
            (avg_fps, fps_1_low)
        };

        let (avg_gpu_ms, max_gpu_ms) = if gpu_samples.is_empty() {
            (None, None)
        } else {
            let sum: f32 = gpu_samples.iter().copied().sum();
            let avg = sum / gpu_samples.len() as f32;
            let max_v = gpu_samples.iter().copied().fold(0.0_f32, f32::max);
            (Some(avg), Some(max_v))
        };

        PerformanceRecordingSummary {
            label: self.label,
            started_at_ms: self.started_at_ms,
            ended_at_ms,
            duration_ms: (ended_at_ms - self.started_at_ms).max(0.0),
            frame_count: self.frame_count,
            active_frame_count,
            dropped_frame_count: self.dropped_frame_count,
            budget_ms: self.budget_ms,
            avg_fps,
            fps_1_percent_low,
            avg_work_ms,
            p95_work_ms,
            max_work_ms,
            avg_gpu_ms,
            max_gpu_ms,
            peak_primitives: self.peak_primitives,
            peak_draw_calls: self.peak_draw_calls,
            total_upload_bytes: self.total_upload_bytes,
            spikes: self.spikes,
            peak_ram_working_set_bytes: self.peak_ram_working_set_bytes,
            peak_vram_used_bytes: self.peak_vram_used_bytes,
            has_frame_capture,
            has_tlsf_topology,
        }
    }
}

/// 静态纯函数：确定性计算两次性能基线样本之间的全量增量对比报告。
#[must_use]
pub fn compute_performance_diff(
    before: &PerformanceBaselineSample,
    after: &PerformanceBaselineSample,
) -> PerformanceDiffReport {
    let gpu_ms = match (before.gpu_ms, after.gpu_ms) {
        (Some(b), Some(a)) => Some(PerformanceMetricDelta::compute(f64::from(b), f64::from(a))),
        _ => None,
    };
    let ram_working_set_bytes = match (before.ram_working_set_bytes, after.ram_working_set_bytes) {
        (Some(b), Some(a)) => Some(PerformanceMetricDelta::compute(b as f64, a as f64)),
        _ => None,
    };

    PerformanceDiffReport {
        baseline_name: before.name.clone(),
        fps: PerformanceMetricDelta::compute(f64::from(before.fps), f64::from(after.fps)),
        fps_1_percent_low: PerformanceMetricDelta::compute(
            f64::from(before.fps_1_percent_low),
            f64::from(after.fps_1_percent_low),
        ),
        frame_ms_avg: PerformanceMetricDelta::compute(
            f64::from(before.frame_ms_avg),
            f64::from(after.frame_ms_avg),
        ),
        frame_ms_p95: PerformanceMetricDelta::compute(
            f64::from(before.frame_ms_p95),
            f64::from(after.frame_ms_p95),
        ),
        gpu_ms,
        submitted_primitives: PerformanceMetricDelta::compute(
            f64::from(before.submitted_primitives),
            f64::from(after.submitted_primitives),
        ),
        visible_primitives: PerformanceMetricDelta::compute(
            f64::from(before.visible_primitives),
            f64::from(after.visible_primitives),
        ),
        draw_calls: PerformanceMetricDelta::compute(
            f64::from(before.draw_calls),
            f64::from(after.draw_calls),
        ),
        upload_bytes: PerformanceMetricDelta::compute(
            f64::from(before.upload_bytes),
            f64::from(after.upload_bytes),
        ),
        glyph_count: PerformanceMetricDelta::compute(
            f64::from(before.glyph_count),
            f64::from(after.glyph_count),
        ),
        ram_working_set_bytes,
        vram_tracked_bytes: PerformanceMetricDelta::compute(
            before.vram_tracked_bytes as f64,
            after.vram_tracked_bytes as f64,
        ),
    }
}

/// 运行时性能采集器与窗口级托管配置。
#[derive(Clone, Debug)]
pub struct PerformanceCollector {
    consumers: TelemetryConsumers,
    history: VecDeque<PerformanceFrameSample>,
    history_cap: usize,
    budget_ms: f32,
    fps_limit: u32,
    last_frame_at_ms: Option<f64>,
    last_display_refresh_ms: Option<f64>,
    last_memory_sample_ms: Option<f64>,
    memory_sample_interval_ms: f64,
    smoothed_fps: f32,
    smoothed_work_ms: f32,
    custom_metrics: Vec<CustomMetric>,
    snapshot: PerformanceSnapshot,
    recording: Option<RecordingSession>,
    last_recording_summary: Option<PerformanceRecordingSummary>,
    tlsf_topology_requested: bool,
    latest_tlsf_topology: Option<TlsfTopologySnapshot>,
    latest_ram_ledger: RamLedger,
    latest_vram_ledger: VramLedgerSnapshot,
    baselines: HashMap<String, PerformanceBaselineSample>,
    /// 窗口级浮层状态（显隐、Compact/Standard 形态、停靠角、当前曲线指标）。
    pub monitor_state: PerformanceMonitorState,
    /// 托管浮层快捷键（默认 `F9`；设为 `None` 可禁用默认热键）。
    pub managed_hotkey: Option<AppKey>,
    /// 托管浮层是否启用鼠标穿透。
    pub click_through: bool,
    /// 是否由运行时自动挂载窗口级浮层（默认 `true`）。
    pub managed_overlay: bool,
    /// 用户拖拽 F9 浮层产生的纯内存偏移量（零磁盘持久化，点击停靠角轮换按钮时归零）。
    pub drag_offset: Vec2,
    /// 当前是否正在拖拽 F9 浮层。
    pub(crate) drag_active: bool,
    /// 拖拽起点指针坐标。
    drag_start_pointer: Vec2,
    /// 拖拽起点对应的历史偏移量。
    drag_start_offset: Vec2,
    /// 上次指针命中的 F9 节点键（用于精确驱动悬停重绘）。
    pub(crate) last_hover_key: Option<u64>,
    /// 当前帧活跃的 F9 Tooltip 锚点（`(key, text, rect)`），与 `sub_a11y` 同源单一真值。
    pub(crate) tooltip_anchors: Vec<(u64, String, Rect)>,
}

impl Default for PerformanceCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceCollector {
    /// 构造默认性能采集器（120 帧窗口、60 FPS 默认预算、默认 `F9` 托管开关且初始处于 `Off` 态）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            consumers: TelemetryConsumers::NONE,
            history: VecDeque::with_capacity(DEFAULT_PERF_HISTORY_CAP),
            history_cap: DEFAULT_PERF_HISTORY_CAP,
            budget_ms: DEFAULT_PERF_BUDGET_MS,
            fps_limit: 0,
            last_frame_at_ms: None,
            last_display_refresh_ms: None,
            last_memory_sample_ms: None,
            memory_sample_interval_ms: DEFAULT_RAM_SAMPLE_INTERVAL_MS,
            smoothed_fps: 0.0,
            smoothed_work_ms: 0.0,
            custom_metrics: Vec::new(),
            snapshot: PerformanceSnapshot::default(),
            recording: None,
            last_recording_summary: None,
            tlsf_topology_requested: false,
            latest_tlsf_topology: None,
            latest_ram_ledger: RamLedger::default(),
            latest_vram_ledger: VramLedgerSnapshot::default(),
            baselines: HashMap::new(),
            monitor_state: PerformanceMonitorState::default(),
            managed_hotkey: Some(AppKey::F(9)),
            click_through: false,
            managed_overlay: true,
            drag_offset: Vec2::ZERO,
            drag_active: false,
            drag_start_pointer: Vec2::ZERO,
            drag_start_offset: Vec2::ZERO,
            last_hover_key: None,
            tooltip_anchors: Vec::new(),
        }
    }

    /// 按节点键查询当前帧活跃的 F9 Tooltip 文本与锚点矩形（与 `sub_a11y` 同源）。
    #[must_use]
    pub fn tooltip_anchor(&self, key: u64) -> Option<(&str, Rect)> {
        self.tooltip_anchors
            .iter()
            .find(|(k, _, _)| *k == key)
            .map(|(_, text, rect)| (text.as_str(), *rect))
    }

    /// 返回当前只读性能快照。
    #[must_use]
    pub const fn snapshot(&self) -> &PerformanceSnapshot {
        &self.snapshot
    }

    /// 独立开启或关闭某一性能遥测消费者（`F9Hud` / `DevToolsPerf` / `ControlPlane`）。
    ///
    /// 当目标为 [`TelemetryConsumer::F9Hud`] 时同步更新 `monitor_state.visible`。
    pub fn set_consumer_active(&mut self, consumer: TelemetryConsumer, active: bool) {
        self.consumers.set(consumer, active);
        if matches!(consumer, TelemetryConsumer::F9Hud) {
            self.monitor_state.visible = active;
        }
    }

    /// 返回当前活跃消费者位掩码（含 `monitor_state.visible` 兼容状态）。
    #[must_use]
    pub const fn consumers(&self) -> TelemetryConsumers {
        if self.monitor_state.visible {
            self.consumers.union(TelemetryConsumers::F9_HUD)
        } else {
            self.consumers
        }
    }

    /// 返回当前三档按需采集模式（`Off` / `Live` / `Recording`）。
    #[must_use]
    pub const fn mode(&self) -> TelemetryMode {
        if self.recording.is_some() {
            TelemetryMode::Recording
        } else if !self.consumers.is_empty() || self.monitor_state.visible {
            TelemetryMode::Live
        } else {
            TelemetryMode::Off
        }
    }

    /// 采集器是否处于活跃采集态（`Live` 或 `Recording`；用于控制 GPU 时间戳与遥测采样开关）。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.mode(), TelemetryMode::Off)
    }

    /// 托管 F9 性能浮层自身是否可见（与采集器总活跃状态解耦，专供浮层发射与热区命中）。
    #[must_use]
    pub const fn is_overlay_visible(&self) -> bool {
        self.monitor_state.visible
    }

    /// 开启一次性能录制会话并立即切入 [`TelemetryMode::Recording`] 态。
    ///
    /// 同时自动登记一次按需 TLSF 拓扑导出请求。
    pub fn start_recording(&mut self, label: Option<String>, now_ms: f64) {
        let mut session = RecordingSession::new(label, now_ms, self.budget_ms);
        session.note_ram_bytes(self.latest_ram_ledger.working_set_bytes);
        session.note_vram_bytes(self.latest_vram_ledger.tracked_total_bytes());
        self.recording = Some(session);
        self.tlsf_topology_requested = true;
    }

    /// 停止当前性能录制会话并返回结构化摘要；若当前未在录制则返回 `None`。
    pub fn stop_recording(&mut self, now_ms: f64) -> Option<PerformanceRecordingSummary> {
        let session = self.recording.take()?;
        let summary = session.finish(now_ms, false, self.latest_tlsf_topology.is_some());
        self.last_recording_summary = Some(summary.clone());
        Some(summary)
    }

    /// 当前是否处于 [`TelemetryMode::Recording`] 录制状态。
    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// 查看最近一次已完成录制的摘要报告。
    #[must_use]
    pub const fn last_recording_summary(&self) -> Option<&PerformanceRecordingSummary> {
        self.last_recording_summary.as_ref()
    }

    /// 登记一次按需 TLSF 持久池拓扑快照导出请求。
    pub fn request_tlsf_topology(&mut self) {
        self.tlsf_topology_requested = true;
    }

    /// 取出并重置挂起的 TLSF 拓扑快照导出请求。
    pub fn take_tlsf_topology_request(&mut self) -> bool {
        core::mem::take(&mut self.tlsf_topology_requested)
    }

    /// 写回最近一次导出的 TLSF 块级拓扑快照。
    pub fn store_tlsf_topology(&mut self, snapshot: TlsfTopologySnapshot) {
        self.latest_tlsf_topology = Some(snapshot);
    }

    /// 只读访问最近一次导出的 TLSF 块级拓扑快照。
    #[must_use]
    pub const fn latest_tlsf_topology(&self) -> Option<&TlsfTopologySnapshot> {
        self.latest_tlsf_topology.as_ref()
    }

    /// 写回最新采样的跨平台 RAM 账本，并在录制态同步更新峰值工作集。
    pub fn update_ram_ledger(&mut self, ledger: RamLedger) {
        if let Some(session) = self.recording.as_mut() {
            session.note_ram_bytes(ledger.working_set_bytes);
        }
        self.latest_ram_ledger = ledger;
    }

    /// 只读访问最近一次采样的跨平台 RAM 账本。
    #[must_use]
    pub const fn latest_ram_ledger(&self) -> &RamLedger {
        &self.latest_ram_ledger
    }

    /// 写回最新采样的 GPU VRAM 账本与驱动预算快照，并在录制态同步更新峰值显存占用。
    pub fn update_vram_ledger(&mut self, ledger: VramLedgerSnapshot) {
        if let Some(session) = self.recording.as_mut() {
            session.note_vram_bytes(ledger.tracked_total_bytes());
        }
        self.latest_vram_ledger = ledger;
    }

    /// 只读访问最近一次采样的 GPU VRAM 账本快照。
    #[must_use]
    pub const fn latest_vram_ledger(&self) -> &VramLedgerSnapshot {
        &self.latest_vram_ledger
    }

    /// 检查当前时刻是否到达 RAM/VRAM 节流采样窗口（默认 `>= 250 ms`）。
    ///
    /// 在 `Off` 态下恒返回 `false`，避免空转触发 OS / Vulkan 查询。
    #[must_use]
    pub fn should_sample_memory(&self, now_ms: f64) -> bool {
        if !self.is_active() {
            return false;
        }
        self.last_memory_sample_ms
            .is_none_or(|last| (now_ms - last) >= self.memory_sample_interval_ms)
    }

    /// 记录最近一次 RAM/VRAM 探测时间戳。
    pub fn mark_memory_sampled(&mut self, now_ms: f64) {
        self.last_memory_sample_ms = Some(now_ms);
    }

    /// 自定义内存水位探测节流间隔（毫秒，最低钳位为 `50 ms`）。
    pub fn set_memory_sample_interval_ms(&mut self, interval_ms: f64) {
        self.memory_sample_interval_ms = interval_ms.max(50.0);
    }

    /// 仅记录最近一帧时间戳（供 `Off` 态零开销跳过全量采集时保持间隔基线）。
    pub fn note_frame_timestamp(&mut self, now_ms: f64) {
        self.last_frame_at_ms = Some(now_ms);
    }

    /// 按当前快照与内存账本构造基线样本。
    #[must_use]
    pub fn current_baseline_sample(&self, name: String) -> PerformanceBaselineSample {
        PerformanceBaselineSample {
            name,
            captured_at_ms: self.last_frame_at_ms.unwrap_or(0.0),
            fps: self.snapshot.fps,
            fps_1_percent_low: self.snapshot.fps_1_percent_low,
            frame_ms_avg: self.snapshot.frame_ms_avg,
            frame_ms_p95: self.snapshot.frame_ms_p95,
            gpu_ms: self.snapshot.gpu.map(|g| g.total_ms),
            submitted_primitives: self.snapshot.submitted_primitives,
            visible_primitives: self.snapshot.visible_primitives,
            draw_calls: self.snapshot.draw_calls,
            upload_bytes: self.snapshot.upload_bytes,
            glyph_count: self.snapshot.glyph_count,
            ram_working_set_bytes: self.latest_ram_ledger.working_set_bytes,
            vram_tracked_bytes: self.latest_vram_ledger.tracked_total_bytes(),
        }
    }

    /// 将当前性能指标保存为命名基线（同名覆盖）。
    pub fn save_baseline(&mut self, name: String) {
        let sample = self.current_baseline_sample(name.clone());
        self.baselines.insert(name, sample);
    }

    /// 按名称查询已保存的基线样本。
    #[must_use]
    pub fn baseline(&self, name: &str) -> Option<&PerformanceBaselineSample> {
        self.baselines.get(name)
    }

    /// 将当前实时性能指标与指定命名基线执行确定性增量对比。
    #[must_use]
    pub fn diff_against_baseline(&self, name: &str) -> Option<PerformanceDiffReport> {
        let before = self.baselines.get(name)?;
        let after = self.current_baseline_sample(name.to_owned());
        Some(compute_performance_diff(before, &after))
    }

    /// 设置信息性帧率上限并同步派生目标帧预算（`0` 表示无限制，使用默认 `16.67 ms` 参考线）。
    pub fn set_fps_limit(&mut self, fps_limit: u32) {
        self.fps_limit = fps_limit;
        self.budget_ms = if fps_limit > 0 {
            1000.0 / fps_limit as f32
        } else {
            DEFAULT_PERF_BUDGET_MS
        };
        self.snapshot.fps_limit = fps_limit;
        self.snapshot.budget_ms = self.budget_ms;
    }

    /// 显式覆盖目标单帧预算（毫秒）。
    pub fn set_budget_ms(&mut self, budget_ms: f32) {
        self.budget_ms = budget_ms.max(0.5);
        self.snapshot.budget_ms = self.budget_ms;
    }

    /// 设置或更新一条下游业务自定义指标（按 `label` 去重覆盖）。
    pub fn set_custom_metric(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        detail: Option<String>,
    ) {
        let label = label.into();
        let value = value.into();
        if let Some(existing) = self.custom_metrics.iter_mut().find(|m| m.label == label) {
            existing.value = value;
            existing.detail = detail;
        } else {
            self.custom_metrics.push(CustomMetric {
                label,
                value,
                detail,
                severity: None,
                group: None,
            });
        }
        self.snapshot.custom_metrics = self.custom_metrics.clone();
    }

    /// 清空全部下游自定义指标。
    pub fn clear_custom_metrics(&mut self) {
        self.custom_metrics.clear();
        self.snapshot.custom_metrics.clear();
    }

    /// 切换 F9 浮层显隐并同步更新 `F9_HUD` 消费者位，返回新显隐状态。
    pub fn toggle_visible(&mut self) -> bool {
        let next = self.monitor_state.toggle_visible();
        self.consumers.set(TelemetryConsumer::F9Hud, next);
        next
    }

    /// 设置 F9 浮层显隐并同步更新 `F9_HUD` 消费者位。
    pub fn set_visible(&mut self, visible: bool) {
        self.monitor_state.visible = visible;
        self.consumers.set(TelemetryConsumer::F9Hud, visible);
    }

    /// 设置托管浮层停靠角。
    pub fn set_corner(&mut self, corner: PerformanceMonitorCorner) {
        self.monitor_state.corner = corner;
    }

    /// 设置托管浮层形态。
    pub fn set_mode(&mut self, mode: PerformanceMonitorMode) {
        self.monitor_state.mode = mode;
    }

    /// 设置当前曲线展示指标。
    pub fn set_metric(&mut self, metric: PerformanceChartMetric) {
        self.monitor_state.metric = metric;
    }

    /// 覆写或禁用默认托管热键（传 `None` 禁用）。
    pub fn set_hotkey(&mut self, hotkey: Option<AppKey>) {
        self.managed_hotkey = hotkey;
    }

    /// 响应统一命令 `PERF_MONITOR_TOGGLE`：若未禁用托管热键则切换浮层显隐与 `F9_HUD` 消费者位，并返回 `true`。
    pub fn toggle_overlay_if_enabled(&mut self) -> bool {
        if self.managed_hotkey.is_some() {
            let _ = self.toggle_visible();
            return true;
        }
        false
    }

    /// 处理按键事件：命中托管热键时切换 F9 浮层显隐与 `F9_HUD` 消费者位，并返回 `true`。
    pub fn handle_key(&mut self, key: &AppKey) -> bool {
        if self.managed_hotkey.as_ref() == Some(key) {
            let _ = self.toggle_visible();
            return true;
        }
        false
    }

    /// 处理托管浮层子部件激活并返回完整语义动作（折叠/展开、暂停、停靠角、指标切换与复制摘要）。
    pub fn handle_action(&mut self, clicked_key: u64) -> PerformanceMonitorAction {
        if !self.monitor_state.visible {
            return PerformanceMonitorAction::None;
        }
        let action = self
            .monitor_state
            .handle_action(MANAGED_PERF_MONITOR_KEY, clicked_key);
        if matches!(action, PerformanceMonitorAction::CornerChanged(_)) {
            self.clear_drag_offset();
        }
        action
    }

    /// 返回当前是否正在拖拽 `F9` 浮层。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag_active
    }

    /// 启动 `F9` 浮层左键拖拽会话（记录起点指针与当前偏移）。
    pub fn begin_drag(&mut self, pointer: Vec2) {
        self.drag_active = true;
        self.drag_start_pointer = pointer;
        self.drag_start_offset = self.drag_offset;
    }

    /// 更新 `F9` 浮层拖拽中的实时内存偏移量。
    pub fn update_drag(&mut self, pointer: Vec2) {
        if !self.drag_active {
            return;
        }
        self.drag_offset = self.drag_start_offset + (pointer - self.drag_start_pointer);
    }

    /// 结束 `F9` 浮层拖拽并将最终矩形夹紧到安全区内（仅更新内存偏移，零磁盘持久化）。
    pub fn end_drag(&mut self, viewport: Rect, safe_insets: Edges) {
        if !self.drag_active {
            return;
        }
        self.drag_active = false;
        let base = place_performance_monitor_with_safe_insets(
            viewport,
            self.monitor_state.corner,
            self.monitor_state.mode,
            DEFAULT_PERF_MARGIN,
            safe_insets,
        );
        let moved = Rect::new(
            base.origin.x + self.drag_offset.x,
            base.origin.y + self.drag_offset.y,
            base.size.x,
            base.size.y,
        );
        let clamped =
            clamp_performance_monitor_rect(moved, viewport, DEFAULT_PERF_MARGIN, safe_insets);
        self.drag_offset = clamped.origin - base.origin;
    }

    /// 取消进行中的 `F9` 浮层拖拽（恢复至拖拽起始偏移）。
    pub fn cancel_drag(&mut self) {
        if self.drag_active {
            self.drag_active = false;
            self.drag_offset = self.drag_start_offset;
        }
    }

    /// 清除自定义拖拽偏移，回到当前停靠角标准位置。
    pub fn clear_drag_offset(&mut self) {
        self.drag_active = false;
        self.drag_offset = Vec2::ZERO;
        self.drag_start_offset = Vec2::ZERO;
    }

    /// 计算 `F9` 托管浮层当前帧的有效矩形（安全区停靠 + 内存拖拽偏移 + 安全区夹紧）。
    #[must_use]
    pub fn effective_overlay_rect(&self, viewport: Rect, safe_insets: Edges) -> Rect {
        let base = place_performance_monitor_with_safe_insets(
            viewport,
            self.monitor_state.corner,
            self.monitor_state.mode,
            DEFAULT_PERF_MARGIN,
            safe_insets,
        );
        let moved = Rect::new(
            base.origin.x + self.drag_offset.x,
            base.origin.y + self.drag_offset.y,
            base.size.x,
            base.size.y,
        );
        clamp_performance_monitor_rect(moved, viewport, DEFAULT_PERF_MARGIN, safe_insets)
    }

    /// 处理托管浮层子部件点击（折叠/展开、切换曲线指标）；命中返回 `true`。
    pub fn handle_click(&mut self, clicked_key: u64) -> bool {
        self.handle_action(clicked_key) != PerformanceMonitorAction::None
    }

    /// 检查当前是否已进入按需重绘空闲静止状态（不改动上次有效工作耗时）。
    pub fn check_idle(&mut self, now_ms: f64) {
        let Some(last) = self.last_frame_at_ms else {
            self.snapshot.is_idle = true;
            return;
        };
        if (now_ms - last) as f32 > IDLE_WAKE_THRESHOLD_MS {
            self.snapshot.is_idle = true;
        }
    }

    /// 记录一帧真实遥测数据并更新只读 [`PerformanceSnapshot`]（录制态同步写入录制会话）。
    pub fn record_frame(&mut self, input: FrameTelemetryInput) {
        if self.monitor_state.paused && self.recording.is_none() {
            self.last_frame_at_ms = Some(input.now_ms);
            return;
        }
        let interval_ms = self
            .last_frame_at_ms
            .map_or(input.work_ms.max(0.1), |prev| {
                ((input.now_ms - prev).max(0.01)) as f32
            });
        let is_idle_wake = self.last_frame_at_ms.is_some() && interval_ms > IDLE_WAKE_THRESHOLD_MS;
        self.last_frame_at_ms = Some(input.now_ms);

        let work_ms = input.work_ms.max(0.0);
        let gpu_stage = input.gpu_timing.map(GpuStageTiming::from);
        let gpu_ms = gpu_stage.map(|g| g.total_ms);
        let draw_calls = if input.retired_draw_calls > 0 {
            input.retired_draw_calls
        } else if input.gpu_stats.recorded_draw_calls > 0 {
            input.gpu_stats.recorded_draw_calls
        } else {
            input.gpu_stats.draw_calls
        };
        let visible = if input.visible_primitives > 0 {
            input.visible_primitives
        } else {
            input.gpu_stats.visible.max(input.gpu_stats.submitted)
        };

        let sample = PerformanceFrameSample {
            work_ms,
            interval_ms,
            gpu_ms,
            upload_bytes: input.gpu_stats.bytes_uploaded,
            draw_calls,
            primitives: input.gpu_stats.submitted,
            is_idle_wake,
        };
        self.history.push_back(sample);
        while self.history.len() > self.history_cap {
            self.history.pop_front();
        }
        if let Some(session) = self.recording.as_mut() {
            session.record_sample(sample, input.now_ms);
        }

        // 仅在非空闲唤醒的活跃帧上平滑 FPS，避免按需重绘静止 2 秒后误报 0.5 FPS。
        let alpha = 0.18_f32;
        if self.smoothed_work_ms <= 0.0 {
            self.smoothed_work_ms = work_ms;
        } else {
            self.smoothed_work_ms += (work_ms - self.smoothed_work_ms) * alpha;
        }
        if !is_idle_wake && interval_ms > 0.05 {
            let instant_fps = (1000.0 / interval_ms).min(8000.0);
            if self.smoothed_fps <= 0.0 {
                self.smoothed_fps = instant_fps;
            } else {
                self.smoothed_fps += (instant_fps - self.smoothed_fps) * alpha;
            }
        }

        let mut watermarks = ResourceWatermarks::from(input.gpu_watermark);
        watermarks.glyph_atlas_bytes = input.glyph_atlas_bytes;

        // 曲线历史与即时计数始终逐帧推进；数字读数按 150ms 节流防抖。
        let should_refresh_display = self
            .last_display_refresh_ms
            .is_none_or(|last| (input.now_ms - last) >= DISPLAY_THROTTLE_MS);

        self.snapshot.is_idle = false;
        self.snapshot.budget_ms = self.budget_ms;
        self.snapshot.fps_limit = self.fps_limit;
        self.snapshot.cpu = input.cpu;
        self.snapshot.gpu = gpu_stage;
        self.snapshot.submitted_primitives = input.gpu_stats.submitted;
        self.snapshot.visible_primitives = visible;
        self.snapshot.glyph_count = input.glyph_count;
        self.snapshot.draw_calls = draw_calls;
        self.snapshot.upload_bytes = input.gpu_stats.bytes_uploaded;
        self.snapshot.incremental_upload = input.incremental_upload;
        self.snapshot.watermarks = watermarks;
        self.snapshot.history = self.history.iter().copied().collect();
        self.snapshot.custom_metrics = self.custom_metrics.clone();

        if should_refresh_display {
            self.last_display_refresh_ms = Some(input.now_ms);
            let (avg_work, p95_work, fps_1_low) = self.compute_window_stats();
            self.snapshot.fps = self.smoothed_fps;
            self.snapshot.frame_ms = self.smoothed_work_ms;
            self.snapshot.frame_ms_avg = avg_work;
            self.snapshot.frame_ms_p95 = p95_work;
            self.snapshot.fps_1_percent_low = fps_1_low;
        }
    }

    /// 基于滑动窗口内非休眠活跃帧计算 `(avg_work_ms, p95_work_ms, fps_1_percent_low)`。
    fn compute_window_stats(&self) -> (f32, f32, f32) {
        let mut active_works: Vec<f32> = self
            .history
            .iter()
            .filter(|s| !s.is_idle_wake)
            .map(|s| s.work_ms)
            .collect();
        let mut active_intervals: Vec<f32> = self
            .history
            .iter()
            .filter(|s| !s.is_idle_wake && s.interval_ms > 0.05)
            .map(|s| s.interval_ms)
            .collect();

        if active_works.is_empty() {
            let fallback = self.history.back().map_or(0.0, |s| s.work_ms);
            return (fallback, fallback, self.smoothed_fps);
        }

        let avg = active_works.iter().sum::<f32>() / active_works.len() as f32;
        active_works.sort_unstable_by(f32::total_cmp);
        let p95_idx = ((active_works.len() as f32 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(active_works.len() - 1);
        let p95 = active_works[p95_idx];

        let fps_1_low = if active_intervals.is_empty() {
            self.smoothed_fps
        } else {
            active_intervals.sort_unstable_by(f32::total_cmp);
            let low_idx = ((active_intervals.len() as f32 * 0.99).ceil() as usize)
                .saturating_sub(1)
                .min(active_intervals.len() - 1);
            let worst_interval = active_intervals[low_idx].max(0.1);
            (1000.0 / worst_interval).min(8000.0)
        };

        (avg, p95, fps_1_low)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input(now_ms: f64, work_ms: f32) -> FrameTelemetryInput {
        FrameTelemetryInput {
            now_ms,
            work_ms,
            gpu_stats: FrameStats {
                submitted: 320,
                visible: 280,
                draw_calls: 2,
                bytes_uploaded: 4096,
                ..FrameStats::default()
            },
            visible_primitives: 280,
            retired_draw_calls: 2,
            glyph_count: 150,
            incremental_upload: true,
            ..FrameTelemetryInput::default()
        }
    }

    #[test]
    fn telemetry_mode_transitions_and_consumer_bitmask_are_independent() {
        let mut collector = PerformanceCollector::new();
        assert_eq!(collector.mode(), TelemetryMode::Off);
        assert!(!collector.is_active());
        assert!(!collector.is_overlay_visible());
        assert!(!collector.should_sample_memory(100.0));

        // 仅打开 DevTools 性能消费者 -> Live 态，但 F9 浮层仍不可见。
        collector.set_consumer_active(TelemetryConsumer::DevToolsPerf, true);
        assert_eq!(collector.mode(), TelemetryMode::Live);
        assert!(collector.is_active());
        assert!(!collector.is_overlay_visible());
        assert!(
            collector
                .consumers()
                .contains(TelemetryConsumers::DEVTOOLS_PERF)
        );
        assert!(collector.should_sample_memory(100.0));

        // 叠加 Control Plane 消费者后关闭 DevTools -> 仍保持 Live。
        collector.set_consumer_active(TelemetryConsumer::ControlPlane, true);
        collector.set_consumer_active(TelemetryConsumer::DevToolsPerf, false);
        assert_eq!(collector.mode(), TelemetryMode::Live);

        // 开启录制 -> Recording 态；此时关闭全部普通消费者仍保持 Recording。
        collector.start_recording(Some("scroll_test".to_owned()), 200.0);
        assert_eq!(collector.mode(), TelemetryMode::Recording);
        assert!(collector.is_recording());
        assert!(collector.take_tlsf_topology_request());
        collector.set_consumer_active(TelemetryConsumer::ControlPlane, false);
        assert_eq!(collector.mode(), TelemetryMode::Recording);

        // 录制期间记录正常帧与超时尖峰。
        collector.record_frame(sample_input(216.6, 5.0));
        collector.record_frame(sample_input(233.3, 24.5));
        let summary = collector.stop_recording(250.0).expect("recording summary");
        assert_eq!(summary.label.as_deref(), Some("scroll_test"));
        assert_eq!(summary.frame_count, 2);
        assert_eq!(summary.dropped_frame_count, 1);
        assert_eq!(summary.spikes.len(), 1);
        assert!((summary.spikes[0].work_ms - 24.5).abs() < 1e-4);

        // 停止录制且无剩余消费者 -> 回落至 Off 态。
        assert_eq!(collector.mode(), TelemetryMode::Off);
        assert!(!collector.is_active());
    }

    #[test]
    fn compute_performance_diff_is_deterministic() {
        let before = PerformanceBaselineSample {
            name: "before".to_owned(),
            captured_at_ms: 100.0,
            fps: 60.0,
            fps_1_percent_low: 50.0,
            frame_ms_avg: 10.0,
            frame_ms_p95: 15.0,
            gpu_ms: Some(4.0),
            submitted_primitives: 500,
            visible_primitives: 400,
            draw_calls: 4,
            upload_bytes: 8000,
            glyph_count: 200,
            ram_working_set_bytes: Some(100_000_000),
            vram_tracked_bytes: 50_000_000,
        };
        let after = PerformanceBaselineSample {
            name: "after".to_owned(),
            captured_at_ms: 200.0,
            fps: 90.0,
            fps_1_percent_low: 75.0,
            frame_ms_avg: 8.0,
            frame_ms_p95: 12.0,
            gpu_ms: Some(3.0),
            submitted_primitives: 600,
            visible_primitives: 450,
            draw_calls: 2,
            upload_bytes: 4000,
            glyph_count: 250,
            ram_working_set_bytes: Some(110_000_000),
            vram_tracked_bytes: 40_000_000,
        };

        let diff = compute_performance_diff(&before, &after);
        assert_eq!(diff.baseline_name, "before");
        assert!((diff.fps.delta - 30.0).abs() < 1e-6);
        assert!((diff.fps.delta_percent.expect("pct") - 50.0).abs() < 1e-6);
        assert!((diff.frame_ms_avg.delta - (-2.0)).abs() < 1e-6);
        assert!((diff.frame_ms_avg.delta_percent.expect("pct") - (-20.0)).abs() < 1e-6);
        assert!((diff.gpu_ms.expect("gpu").delta - (-1.0)).abs() < 1e-6);
        assert!((diff.draw_calls.delta - (-2.0)).abs() < 1e-6);
        assert!((diff.ram_working_set_bytes.expect("ram").delta - 10_000_000.0).abs() < 1e-3);
        assert!((diff.vram_tracked_bytes.delta - (-10_000_000.0)).abs() < 1e-3);
    }

    #[test]
    fn save_baseline_and_diff_against_baseline_roundtrip() {
        let mut collector = PerformanceCollector::new();
        collector.set_consumer_active(TelemetryConsumer::ControlPlane, true);
        collector.record_frame(sample_input(0.0, 5.0));
        collector.save_baseline("v1".to_owned());
        collector.record_frame(sample_input(200.0, 10.0));
        let report = collector.diff_against_baseline("v1").expect("diff report");
        assert_eq!(report.baseline_name, "v1");
        assert!(collector.diff_against_baseline("missing").is_none());
    }

    #[test]
    fn idle_wake_interval_does_not_pollute_1_percent_low_or_fps() {
        let mut collector = PerformanceCollector::new();
        // 连续 10 帧稳定 60 FPS（间隔 16.67 ms，工作耗时 4.0 ms）
        for i in 0..10 {
            collector.record_frame(sample_input(i as f64 * 16.67, 4.0));
        }
        // 静止休眠 2000 ms 后被鼠标移动唤醒一帧
        collector.record_frame(sample_input(2200.0, 4.2));
        let snap = collector.snapshot();
        assert!(snap.history.last().expect("sample").is_idle_wake);
        assert!(
            snap.fps > 45.0,
            "idle wake must not drop FPS to 0.5, got {}",
            snap.fps
        );
        assert!(
            snap.fps_1_percent_low > 45.0,
            "idle wake must not pollute 1% Low, got {}",
            snap.fps_1_percent_low
        );
        assert!(
            snap.frame_ms_p95 < 10.0,
            "idle wake must not spike P95 work time, got {}",
            snap.frame_ms_p95
        );
    }

    #[test]
    fn display_text_is_throttled_while_history_updates_every_frame() {
        let mut collector = PerformanceCollector::new();
        collector.record_frame(sample_input(0.0, 4.0));
        let initial_ms = collector.snapshot().frame_ms;

        // 32 ms 后（< 150 ms 节流窗）写入一帧不同耗时
        collector.record_frame(sample_input(32.0, 12.0));
        assert_eq!(collector.snapshot().history.len(), 2);
        assert!(
            (collector.snapshot().frame_ms - initial_ms).abs() < 1e-4,
            "displayed frame_ms should stay throttled within 150ms"
        );

        // 超过 150 ms 后刷新显示读数
        collector.record_frame(sample_input(180.0, 12.0));
        assert_eq!(collector.snapshot().history.len(), 3);
        assert!(collector.snapshot().frame_ms > initial_ms);
    }

    #[test]
    fn check_idle_marks_idle_without_erasing_last_work_time() {
        let mut collector = PerformanceCollector::new();
        collector.record_frame(sample_input(100.0, 5.5));
        assert!(!collector.snapshot().is_idle);
        collector.check_idle(500.0);
        assert!(collector.snapshot().is_idle);
        assert!((collector.snapshot().frame_ms - 5.5).abs() < 0.01);
    }

    #[test]
    fn hotkey_and_custom_metrics_work() {
        let mut collector = PerformanceCollector::new();
        assert!(!collector.is_active());
        // F12 已独占分配给 UI DevTools，不应触发 PerformanceMonitor。
        assert!(!collector.handle_key(&AppKey::F(12)));
        assert!(!collector.is_active());
        assert!(collector.handle_key(&AppKey::F(9)));
        assert!(collector.is_active());
        assert!(collector.is_overlay_visible());

        collector.set_hotkey(None);
        assert!(!collector.handle_key(&AppKey::F(9)));

        collector.set_custom_metric("DecodeQ", "3", None);
        assert_eq!(collector.snapshot().custom_metrics.len(), 1);
        collector.set_custom_metric("DecodeQ", "5", Some("active".to_owned()));
        assert_eq!(collector.snapshot().custom_metrics.len(), 1);
        assert_eq!(collector.snapshot().custom_metrics[0].value, "5");
        collector.clear_custom_metrics();
        assert!(collector.snapshot().custom_metrics.is_empty());
    }
}
