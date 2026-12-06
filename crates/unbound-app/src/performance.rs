//! 运行时自动性能采集器与窗口级托管状态（ADR-0071）。
//!
//! [`PerformanceCollector`] 统一负责：
//! - 区分「单帧实际工作耗时（`work_ms`）」与「呈现间隔（`interval_ms`）」；
//! - 过滤超过 [`IDLE_WAKE_THRESHOLD_MS`]（`250 ms`）的按需重绘休眠唤醒间隔，避免把节能静止误报为
//!   卡顿尖峰或污染 1% Low / P95；
//! - 维护 120 帧滑动窗口与 [`DISPLAY_THROTTLE_MS`]（`150 ms`）数字读数防抖，同时保证曲线逐帧记录；
//! - 管理窗口级浮层 `PerformanceMonitor` 的显隐、热键（默认 `F9`，与 DevTools 的 `F12` 解耦，支持覆写或禁用）与下游自定义指标；
//! - 开启监测器本身绝不触发空闲窗口空转重绘。

use std::collections::VecDeque;

use crate::AppKey;
use unbound_gpu::{FrameStats, FrameTiming, GpuMemoryWatermark};
use unbound_widgets::{
    CpuStageTiming, CustomMetric, DEFAULT_PERF_BUDGET_MS, DEFAULT_PERF_HISTORY_CAP, GpuStageTiming,
    PerformanceChartMetric, PerformanceFrameSample, PerformanceMonitorCorner,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceSnapshot, ResourceWatermarks,
};

/// 超过该呈现间隔（毫秒）即判定为按需重绘空闲休眠唤醒，不计入卡顿尖峰与 1% Low。
pub const IDLE_WAKE_THRESHOLD_MS: f32 = 250.0;
/// 数字读数文本防抖节流间隔（毫秒）；曲线历史仍逐帧推进。
pub const DISPLAY_THROTTLE_MS: f64 = 150.0;
/// 窗口级托管浮动性能监测器的稳定节点键。
pub const MANAGED_PERF_MONITOR_KEY: u64 = 0x554E_4250_4552_464D;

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
    /// 本帧字形实例数。
    pub glyph_count: u32,
    /// 本帧是否走增量补丁上传路径。
    pub incremental_upload: bool,
    /// 引擎缓冲池与 TLSF 内存水位。
    pub gpu_watermark: GpuMemoryWatermark,
    /// 字形图集占用字节数。
    pub glyph_atlas_bytes: u32,
}

/// 运行时性能采集器与窗口级托管配置。
#[derive(Clone, Debug)]
pub struct PerformanceCollector {
    history: VecDeque<PerformanceFrameSample>,
    history_cap: usize,
    budget_ms: f32,
    fps_limit: u32,
    last_frame_at_ms: Option<f64>,
    last_display_refresh_ms: Option<f64>,
    smoothed_fps: f32,
    smoothed_work_ms: f32,
    custom_metrics: Vec<CustomMetric>,
    snapshot: PerformanceSnapshot,
    /// 窗口级浮层状态（显隐、Compact/Standard 形态、停靠角、当前曲线指标）。
    pub monitor_state: PerformanceMonitorState,
    /// 托管浮层快捷键（默认 `F9`；设为 `None` 可禁用默认热键）。
    pub managed_hotkey: Option<AppKey>,
    /// 托管浮层是否启用鼠标穿透。
    pub click_through: bool,
    /// 是否由运行时自动挂载窗口级浮层（默认 `true`）。
    pub managed_overlay: bool,
}

impl Default for PerformanceCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceCollector {
    /// 构造默认性能采集器（120 帧窗口、60 FPS 默认预算、默认 `F9` 托管开关且初始隐藏）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            history: VecDeque::with_capacity(DEFAULT_PERF_HISTORY_CAP),
            history_cap: DEFAULT_PERF_HISTORY_CAP,
            budget_ms: DEFAULT_PERF_BUDGET_MS,
            fps_limit: 0,
            last_frame_at_ms: None,
            last_display_refresh_ms: None,
            smoothed_fps: 0.0,
            smoothed_work_ms: 0.0,
            custom_metrics: Vec::new(),
            snapshot: PerformanceSnapshot::default(),
            monitor_state: PerformanceMonitorState::default(),
            managed_hotkey: Some(AppKey::F(9)),
            click_through: false,
            managed_overlay: true,
        }
    }

    /// 返回当前只读性能快照。
    #[must_use]
    pub const fn snapshot(&self) -> &PerformanceSnapshot {
        &self.snapshot
    }

    /// 性能监测器是否处于激活状态（浮层可见或外部显式订阅）。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.monitor_state.visible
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

    /// 切换浮层显隐并返回新状态。
    pub fn toggle_visible(&mut self) -> bool {
        self.monitor_state.toggle_visible()
    }

    /// 设置浮层显隐。
    pub fn set_visible(&mut self, visible: bool) {
        self.monitor_state.visible = visible;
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

    /// 处理按键事件：命中托管热键时切换浮层显隐并返回 `true`。
    pub fn handle_key(&mut self, key: &AppKey) -> bool {
        if self.managed_hotkey.as_ref() == Some(key) {
            self.monitor_state.toggle_visible();
            return true;
        }
        false
    }

    /// 处理托管浮层子部件点击（折叠/展开、切换曲线指标）；命中返回 `true`。
    pub fn handle_click(&mut self, clicked_key: u64) -> bool {
        if !self.monitor_state.visible {
            return false;
        }
        self.monitor_state
            .handle_click(MANAGED_PERF_MONITOR_KEY, clicked_key)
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

    /// 记录一帧真实遥测数据并更新只读 [`PerformanceSnapshot`]。
    pub fn record_frame(&mut self, input: FrameTelemetryInput) {
        if self.monitor_state.paused {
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

        // 仅在非空闲唤醒的活跃帧上平滑 FPS，避免按需重绘静止 2 秒后误报 0.5 FPS。
        let alpha = 0.18_f32;
        if self.smoothed_work_ms <= 0.0 {
            self.smoothed_work_ms = work_ms;
        } else {
            self.smoothed_work_ms += (work_ms - self.smoothed_work_ms) * alpha;
        }
        if !is_idle_wake && interval_ms > 0.05 {
            let instant_fps = (1000.0 / interval_ms).min(2000.0);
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
            (1000.0 / worst_interval).min(2000.0)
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
