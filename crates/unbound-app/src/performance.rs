use std::collections::HashMap;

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

pub const IDLE_WAKE_THRESHOLD_MS: f32 = 250.0;
pub const DISPLAY_THROTTLE_MS: f64 = 150.0;
pub const MANAGED_PERF_MONITOR_KEY: u64 = 0x554E_4250_4552_464D;
pub const PERF_MONITOR_FOCUS_SCOPE_ID: ScopeId = ScopeId::from_raw(MANAGED_PERF_MONITOR_KEY);

#[must_use]
pub const fn is_perf_monitor_focus_id(id: FocusId) -> bool {
    unbound_widgets::performance_monitor::is_performance_monitor_focus_key(
        MANAGED_PERF_MONITOR_KEY,
        id.raw(),
    )
}

#[must_use]
pub const fn is_perf_monitor_key(key: u64) -> bool {
    unbound_widgets::performance_monitor::is_performance_monitor_key(MANAGED_PERF_MONITOR_KEY, key)
}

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
pub const MAX_RECORDING_SAMPLES: usize = 7200;
pub const MAX_RECORDING_SPIKES: usize = 256;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TelemetryConsumer {
    F9Hud,
    DevToolsPerf,
    ControlPlane,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TelemetryConsumers(u8);

impl TelemetryConsumers {
    pub const NONE: Self = Self(0);
    pub const F9_HUD: Self = Self(1 << 0);
    pub const DEVTOOLS_PERF: Self = Self(1 << 1);
    pub const CONTROL_PLANE: Self = Self(1 << 2);

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn contains_consumer(self, consumer: TelemetryConsumer) -> bool {
        self.contains(Self::from_consumer(consumer))
    }

    #[must_use]
    pub const fn from_consumer(consumer: TelemetryConsumer) -> Self {
        match consumer {
            TelemetryConsumer::F9Hud => Self::F9_HUD,
            TelemetryConsumer::DevToolsPerf => Self::DEVTOOLS_PERF,
            TelemetryConsumer::ControlPlane => Self::CONTROL_PLANE,
        }
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn set(&mut self, consumer: TelemetryConsumer, active: bool) {
        let bit = Self::from_consumer(consumer).0;
        if active {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

#[derive(Copy, Clone, Debug, Default)]
pub struct FrameTelemetryInput {
    pub now_ms: f64,
    pub work_ms: f32,
    pub cpu: CpuStageTiming,
    pub gpu_timing: Option<FrameTiming>,
    pub gpu_stats: FrameStats,
    pub visible_primitives: u32,
    pub retired_draw_calls: u32,
    pub glyph_count: u32,
    pub incremental_upload: bool,
    pub gpu_watermark: GpuMemoryWatermark,
    pub glyph_atlas_bytes: u32,
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingCustomMetricOp {
    Upsert(CustomMetric),
    SetGroup {
        group: String,
        metrics: Vec<CustomMetric>,
    },
    Remove(String),
    ClearGroup(String),
    ClearAll,
}

#[derive(Clone, Debug)]
pub struct PerformanceCollector {
    consumers: TelemetryConsumers,
    history_cap: usize,
    budget_ms: f32,
    fps_limit: u32,
    last_frame_at_ms: Option<f64>,
    last_display_refresh_ms: Option<f64>,
    last_memory_sample_ms: Option<f64>,
    memory_sample_interval_ms: f64,
    smoothed_fps: f32,
    smoothed_work_ms: f32,
    scratch_active_works: Vec<f32>,
    scratch_active_intervals: Vec<f32>,
    snapshot: PerformanceSnapshot,
    recording: Option<RecordingSession>,
    last_recording_summary: Option<PerformanceRecordingSummary>,
    tlsf_topology_requested: bool,
    latest_tlsf_topology: Option<TlsfTopologySnapshot>,
    latest_ram_ledger: RamLedger,
    latest_vram_ledger: VramLedgerSnapshot,
    baselines: HashMap<String, PerformanceBaselineSample>,
    pub monitor_state: PerformanceMonitorState,
    pub click_through: bool,
    pub managed_overlay: bool,
    pub drag_offset: Vec2,
    pub(crate) drag_active: bool,
    drag_start_pointer: Vec2,
    drag_start_offset: Vec2,
    pub(crate) last_hover_key: Option<u64>,
    pub(crate) tooltip_anchors: Vec<(u64, String, Rect)>,
}

impl Default for PerformanceCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceCollector {
    #[must_use]
    pub fn new() -> Self {
        let snapshot = PerformanceSnapshot {
            history: Vec::with_capacity(DEFAULT_PERF_HISTORY_CAP),
            ..PerformanceSnapshot::default()
        };
        Self {
            consumers: TelemetryConsumers::NONE,
            history_cap: DEFAULT_PERF_HISTORY_CAP,
            budget_ms: DEFAULT_PERF_BUDGET_MS,
            fps_limit: 0,
            last_frame_at_ms: None,
            last_display_refresh_ms: None,
            last_memory_sample_ms: None,
            memory_sample_interval_ms: DEFAULT_RAM_SAMPLE_INTERVAL_MS,
            smoothed_fps: 0.0,
            smoothed_work_ms: 0.0,
            scratch_active_works: Vec::with_capacity(DEFAULT_PERF_HISTORY_CAP),
            scratch_active_intervals: Vec::with_capacity(DEFAULT_PERF_HISTORY_CAP),
            snapshot,
            recording: None,
            last_recording_summary: None,
            tlsf_topology_requested: false,
            latest_tlsf_topology: None,
            latest_ram_ledger: RamLedger::default(),
            latest_vram_ledger: VramLedgerSnapshot::default(),
            baselines: HashMap::new(),
            monitor_state: PerformanceMonitorState::default(),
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

    #[must_use]
    pub fn tooltip_anchor(&self, key: u64) -> Option<(&str, Rect)> {
        self.tooltip_anchors
            .iter()
            .find(|(k, _, _)| *k == key)
            .map(|(_, text, rect)| (text.as_str(), *rect))
    }

    #[must_use]
    pub const fn snapshot(&self) -> &PerformanceSnapshot {
        &self.snapshot
    }

    pub fn set_consumer_active(&mut self, consumer: TelemetryConsumer, active: bool) {
        self.consumers.set(consumer, active);
        if matches!(consumer, TelemetryConsumer::F9Hud) {
            self.monitor_state.visible = active;
        }
    }

    #[must_use]
    pub const fn consumers(&self) -> TelemetryConsumers {
        if self.monitor_state.visible {
            self.consumers.union(TelemetryConsumers::F9_HUD)
        } else {
            self.consumers
        }
    }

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

    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self.mode(), TelemetryMode::Off)
    }

    #[must_use]
    pub const fn is_overlay_visible(&self) -> bool {
        self.monitor_state.visible
    }

    pub fn start_recording(&mut self, label: Option<String>, now_ms: f64) {
        let mut session = RecordingSession::new(label, now_ms, self.budget_ms);
        session.note_ram_bytes(self.latest_ram_ledger.working_set_bytes);
        session.note_vram_bytes(self.latest_vram_ledger.tracked_total_bytes());
        self.recording = Some(session);
        self.tlsf_topology_requested = true;
    }

    pub fn stop_recording(&mut self, now_ms: f64) -> Option<PerformanceRecordingSummary> {
        let session = self.recording.take()?;
        let summary = session.finish(now_ms, false, self.latest_tlsf_topology.is_some());
        self.last_recording_summary = Some(summary.clone());
        Some(summary)
    }

    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    #[must_use]
    pub const fn last_recording_summary(&self) -> Option<&PerformanceRecordingSummary> {
        self.last_recording_summary.as_ref()
    }

    pub fn request_tlsf_topology(&mut self) {
        self.tlsf_topology_requested = true;
    }

    pub fn take_tlsf_topology_request(&mut self) -> bool {
        core::mem::take(&mut self.tlsf_topology_requested)
    }

    pub fn store_tlsf_topology(&mut self, snapshot: TlsfTopologySnapshot) {
        self.latest_tlsf_topology = Some(snapshot);
    }

    #[must_use]
    pub const fn latest_tlsf_topology(&self) -> Option<&TlsfTopologySnapshot> {
        self.latest_tlsf_topology.as_ref()
    }

    pub fn update_ram_ledger(&mut self, ledger: RamLedger) {
        if let Some(session) = self.recording.as_mut() {
            session.note_ram_bytes(ledger.working_set_bytes);
        }
        self.latest_ram_ledger = ledger;
    }

    #[must_use]
    pub const fn latest_ram_ledger(&self) -> &RamLedger {
        &self.latest_ram_ledger
    }

    pub fn update_vram_ledger(&mut self, ledger: VramLedgerSnapshot) {
        if let Some(session) = self.recording.as_mut() {
            session.note_vram_bytes(ledger.tracked_total_bytes());
        }
        self.latest_vram_ledger = ledger;
    }

    #[must_use]
    pub const fn latest_vram_ledger(&self) -> &VramLedgerSnapshot {
        &self.latest_vram_ledger
    }

    #[must_use]
    pub fn should_sample_memory(&self, now_ms: f64) -> bool {
        if !self.is_active() {
            return false;
        }
        self.last_memory_sample_ms
            .is_none_or(|last| (now_ms - last) >= self.memory_sample_interval_ms)
    }

    pub fn mark_memory_sampled(&mut self, now_ms: f64) {
        self.last_memory_sample_ms = Some(now_ms);
    }

    pub fn set_memory_sample_interval_ms(&mut self, interval_ms: f64) {
        self.memory_sample_interval_ms = interval_ms.max(50.0);
    }

    pub fn note_frame_timestamp(&mut self, now_ms: f64) {
        self.last_frame_at_ms = Some(now_ms);
    }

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

    pub fn save_baseline(&mut self, name: String) {
        let sample = self.current_baseline_sample(name.clone());
        self.baselines.insert(name, sample);
    }

    #[must_use]
    pub fn baseline(&self, name: &str) -> Option<&PerformanceBaselineSample> {
        self.baselines.get(name)
    }

    #[must_use]
    pub fn diff_against_baseline(&self, name: &str) -> Option<PerformanceDiffReport> {
        let before = self.baselines.get(name)?;
        let after = self.current_baseline_sample(name.to_owned());
        Some(compute_performance_diff(before, &after))
    }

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

    pub fn set_budget_ms(&mut self, budget_ms: f32) {
        self.budget_ms = budget_ms.max(0.5);
        self.snapshot.budget_ms = self.budget_ms;
    }

    pub fn upsert_custom_metric(&mut self, metric: CustomMetric) {
        if let Some(existing) = self
            .snapshot
            .custom_metrics
            .iter_mut()
            .find(|m| m.label == metric.label && m.group == metric.group)
        {
            *existing = metric;
        } else {
            self.snapshot.custom_metrics.push(metric);
        }
    }

    pub fn set_custom_metrics_group(
        &mut self,
        group: impl Into<String>,
        metrics: Vec<CustomMetric>,
    ) {
        let group = group.into();
        self.snapshot
            .custom_metrics
            .retain(|m| m.group.as_deref() != Some(group.as_str()));
        for mut metric in metrics {
            metric.group = Some(group.clone());
            self.upsert_custom_metric(metric);
        }
    }

    pub fn remove_custom_metric(&mut self, label: &str) {
        self.snapshot.custom_metrics.retain(|m| m.label != label);
    }

    pub fn clear_custom_metric_group(&mut self, group: &str) {
        self.snapshot
            .custom_metrics
            .retain(|m| m.group.as_deref() != Some(group));
    }

    pub fn set_custom_metric(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        detail: Option<String>,
    ) {
        let mut metric = CustomMetric::new(label, value);
        if let Some(detail) = detail {
            metric = metric.with_detail(detail);
        }
        self.upsert_custom_metric(metric);
    }

    pub fn clear_custom_metrics(&mut self) {
        self.snapshot.custom_metrics.clear();
    }

    pub(crate) fn apply_pending_custom_metric_op(&mut self, op: PendingCustomMetricOp) {
        match op {
            PendingCustomMetricOp::Upsert(metric) => self.upsert_custom_metric(metric),
            PendingCustomMetricOp::SetGroup { group, metrics } => {
                self.set_custom_metrics_group(group, metrics);
            }
            PendingCustomMetricOp::Remove(label) => self.remove_custom_metric(&label),
            PendingCustomMetricOp::ClearGroup(group) => self.clear_custom_metric_group(&group),
            PendingCustomMetricOp::ClearAll => self.clear_custom_metrics(),
        }
    }

    pub fn toggle_visible(&mut self) -> bool {
        let next = self.monitor_state.toggle_visible();
        self.consumers.set(TelemetryConsumer::F9Hud, next);
        next
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.monitor_state.visible = visible;
        self.consumers.set(TelemetryConsumer::F9Hud, visible);
    }

    pub fn set_corner(&mut self, corner: PerformanceMonitorCorner) {
        self.monitor_state.corner = corner;
    }

    pub fn set_mode(&mut self, mode: PerformanceMonitorMode) {
        self.monitor_state.mode = mode;
    }

    pub fn set_metric(&mut self, metric: PerformanceChartMetric) {
        self.monitor_state.metric = metric;
    }

    pub fn toggle_overlay_if_enabled(&mut self) -> bool {
        if self.managed_overlay {
            let _ = self.toggle_visible();
            return true;
        }
        false
    }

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

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag_active
    }

    pub fn begin_drag(&mut self, pointer: Vec2) {
        self.drag_active = true;
        self.drag_start_pointer = pointer;
        self.drag_start_offset = self.drag_offset;
    }

    pub fn update_drag(&mut self, pointer: Vec2) {
        if !self.drag_active {
            return;
        }
        self.drag_offset = self.drag_start_offset + (pointer - self.drag_start_pointer);
    }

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

    pub fn cancel_drag(&mut self) {
        if self.drag_active {
            self.drag_active = false;
            self.drag_offset = self.drag_start_offset;
        }
    }

    pub fn clear_drag_offset(&mut self) {
        self.drag_active = false;
        self.drag_offset = Vec2::ZERO;
        self.drag_start_offset = Vec2::ZERO;
    }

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

    pub fn handle_click(&mut self, clicked_key: u64) -> bool {
        self.handle_action(clicked_key) != PerformanceMonitorAction::None
    }

    pub fn check_idle(&mut self, now_ms: f64) {
        let Some(last) = self.last_frame_at_ms else {
            self.snapshot.is_idle = true;
            return;
        };
        if (now_ms - last) as f32 > IDLE_WAKE_THRESHOLD_MS {
            self.snapshot.is_idle = true;
        }
    }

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
        if self.history_cap > 0 {
            if self.snapshot.history.len() < self.history_cap {
                self.snapshot.history.push(sample);
            } else {
                let len = self.snapshot.history.len();
                if len > self.history_cap {
                    self.snapshot.history.drain(..(len - self.history_cap + 1));
                    self.snapshot.history.push(sample);
                } else {
                    self.snapshot.history.rotate_left(1);
                    self.snapshot.history[len - 1] = sample;
                }
            }
        }
        if let Some(session) = self.recording.as_mut() {
            session.record_sample(sample, input.now_ms);
        }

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

    fn compute_window_stats(&mut self) -> (f32, f32, f32) {
        self.scratch_active_works.clear();
        self.scratch_active_intervals.clear();
        for sample in &self.snapshot.history {
            if !sample.is_idle_wake {
                self.scratch_active_works.push(sample.work_ms);
                if sample.interval_ms > 0.05 {
                    self.scratch_active_intervals.push(sample.interval_ms);
                }
            }
        }

        if self.scratch_active_works.is_empty() {
            let fallback = self.snapshot.history.last().map_or(0.0, |s| s.work_ms);
            return (fallback, fallback, self.smoothed_fps);
        }

        let avg =
            self.scratch_active_works.iter().sum::<f32>() / self.scratch_active_works.len() as f32;
        self.scratch_active_works.sort_unstable_by(f32::total_cmp);
        let p95_idx = ((self.scratch_active_works.len() as f32 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(self.scratch_active_works.len() - 1);
        let p95 = self.scratch_active_works[p95_idx];

        let fps_1_low = if self.scratch_active_intervals.is_empty() {
            self.smoothed_fps
        } else {
            self.scratch_active_intervals
                .sort_unstable_by(f32::total_cmp);
            let low_idx = ((self.scratch_active_intervals.len() as f32 * 0.99).ceil() as usize)
                .saturating_sub(1)
                .min(self.scratch_active_intervals.len() - 1);
            let worst_interval = self.scratch_active_intervals[low_idx].max(0.1);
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

        collector.set_consumer_active(TelemetryConsumer::ControlPlane, true);
        collector.set_consumer_active(TelemetryConsumer::DevToolsPerf, false);
        assert_eq!(collector.mode(), TelemetryMode::Live);

        collector.start_recording(Some("scroll_test".to_owned()), 200.0);
        assert_eq!(collector.mode(), TelemetryMode::Recording);
        assert!(collector.is_recording());
        assert!(collector.take_tlsf_topology_request());
        collector.set_consumer_active(TelemetryConsumer::ControlPlane, false);
        assert_eq!(collector.mode(), TelemetryMode::Recording);

        collector.record_frame(sample_input(216.6, 5.0));
        collector.record_frame(sample_input(233.3, 24.5));
        let summary = collector.stop_recording(250.0).expect("recording summary");
        assert_eq!(summary.label.as_deref(), Some("scroll_test"));
        assert_eq!(summary.frame_count, 2);
        assert_eq!(summary.dropped_frame_count, 1);
        assert_eq!(summary.spikes.len(), 1);
        assert!((summary.spikes[0].work_ms - 24.5).abs() < 1e-4);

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
        for i in 0..10 {
            collector.record_frame(sample_input(i as f64 * 16.67, 4.0));
        }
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

        collector.record_frame(sample_input(32.0, 12.0));
        assert_eq!(collector.snapshot().history.len(), 2);
        assert!(
            (collector.snapshot().frame_ms - initial_ms).abs() < 1e-4,
            "displayed frame_ms should stay throttled within 150ms"
        );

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
    fn toggle_overlay_and_custom_metrics_work() {
        let mut collector = PerformanceCollector::new();
        assert!(!collector.is_active());
        assert!(collector.toggle_overlay_if_enabled());
        assert!(collector.is_active());
        assert!(collector.is_overlay_visible());

        collector.managed_overlay = false;
        assert!(!collector.toggle_overlay_if_enabled());

        collector.set_custom_metric("DecodeQ", "3", None);
        assert_eq!(collector.snapshot().custom_metrics.len(), 1);
        collector.set_custom_metric("DecodeQ", "5", Some("active".to_owned()));
        assert_eq!(collector.snapshot().custom_metrics.len(), 1);
        assert_eq!(collector.snapshot().custom_metrics[0].value, "5");
        collector.clear_custom_metrics();
        assert!(collector.snapshot().custom_metrics.is_empty());
    }

    #[test]
    fn custom_metric_group_lifecycle_and_isolation() {
        let mut collector = PerformanceCollector::new();

        collector.set_custom_metric("Ungrouped", "1", None);
        collector.upsert_custom_metric(
            CustomMetric::new("QueueDepth", "4")
                .with_group("Worker")
                .with_severity(unbound_widgets::PerfSeverity::Good)
                .with_detail("idle"),
        );
        collector.upsert_custom_metric(
            CustomMetric::new("QueueDepth", "9")
                .with_group("Network")
                .with_severity(unbound_widgets::PerfSeverity::Caution)
                .with_detail("burst"),
        );
        assert_eq!(collector.snapshot().custom_metrics.len(), 3);

        collector.upsert_custom_metric(
            CustomMetric::new("QueueDepth", "12")
                .with_group("Worker")
                .with_severity(unbound_widgets::PerfSeverity::Critical)
                .with_detail("saturated"),
        );
        assert_eq!(collector.snapshot().custom_metrics.len(), 3);
        let worker_metric = collector
            .snapshot()
            .custom_metrics
            .iter()
            .find(|m| m.group.as_deref() == Some("Worker") && m.label == "QueueDepth")
            .expect("worker metric");
        assert_eq!(worker_metric.value, "12");
        assert_eq!(
            worker_metric.severity,
            Some(unbound_widgets::PerfSeverity::Critical)
        );
        assert_eq!(worker_metric.detail.as_deref(), Some("saturated"));

        collector.set_custom_metrics_group(
            "Worker",
            vec![
                CustomMetric::new("ActiveJobs", "2")
                    .with_severity(unbound_widgets::PerfSeverity::Info),
                CustomMetric::new("PendingJobs", "0")
                    .with_severity(unbound_widgets::PerfSeverity::Good),
            ],
        );
        let worker_metrics: Vec<&CustomMetric> = collector
            .snapshot()
            .custom_metrics
            .iter()
            .filter(|m| m.group.as_deref() == Some("Worker"))
            .collect();
        assert_eq!(worker_metrics.len(), 2);
        assert_eq!(worker_metrics[0].label, "ActiveJobs");
        assert_eq!(worker_metrics[1].label, "PendingJobs");

        let net_metric = collector
            .snapshot()
            .custom_metrics
            .iter()
            .find(|m| m.group.as_deref() == Some("Network"))
            .expect("network metric preserved");
        assert_eq!(net_metric.label, "QueueDepth");
        assert_eq!(net_metric.value, "9");

        collector.remove_custom_metric("ActiveJobs");
        assert!(
            collector
                .snapshot()
                .custom_metrics
                .iter()
                .all(|m| m.label != "ActiveJobs")
        );

        collector.clear_custom_metric_group("Worker");
        assert!(
            collector
                .snapshot()
                .custom_metrics
                .iter()
                .all(|m| m.group.as_deref() != Some("Worker"))
        );
        assert_eq!(collector.snapshot().custom_metrics.len(), 2);

        collector.clear_custom_metrics();
        assert!(collector.snapshot().custom_metrics.is_empty());
    }

    struct CountingAllocator;

    thread_local! {
        static COUNTING_ENABLED: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
        static THREAD_ALLOC_COUNT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    fn record_thread_alloc() {
        let _ = COUNTING_ENABLED.try_with(|enabled| {
            if enabled.get() {
                let _ = THREAD_ALLOC_COUNT.try_with(|count| count.set(count.get() + 1));
            }
        });
    }

    // SAFETY: 仅在测试二进制中转发至标准系统分配器并在当前线程计数，不改变内存布局与对齐保证。
    unsafe impl std::alloc::GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            record_thread_alloc();
            // SAFETY: 参数 layout 由 Rust 分配器契约保证合法，直接委托给 System。
            unsafe { std::alloc::System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
            // SAFETY: ptr 与 layout 均来自同一 System 分配器，直接委托释放。
            unsafe { std::alloc::System.dealloc(ptr, layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
            record_thread_alloc();
            // SAFETY: 参数 layout 由 Rust 分配器契约保证合法，直接委托给 System。
            unsafe { std::alloc::System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(
            &self,
            ptr: *mut u8,
            layout: std::alloc::Layout,
            new_size: usize,
        ) -> *mut u8 {
            record_thread_alloc();
            // SAFETY: ptr、layout 与 new_size 由 Rust 分配器契约保证合法，直接委托给 System。
            unsafe { std::alloc::System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static TEST_COUNTING_ALLOCATOR: CountingAllocator = CountingAllocator;

    #[test]
    fn steady_state_record_frame_and_snapshot_perform_zero_heap_allocations() {
        let mut collector = PerformanceCollector::new();
        collector.upsert_custom_metric(
            CustomMetric::new("Pipeline", "3.2 ms")
                .with_group("Runtime")
                .with_severity(unbound_widgets::PerfSeverity::Good)
                .with_detail("steady"),
        );

        let warmup_frames = DEFAULT_PERF_HISTORY_CAP + 32;
        let mut now_ms = 0.0_f64;
        for i in 0..warmup_frames {
            now_ms += 16.67;
            let work_ms = 4.0 + (i % 7) as f32 * 0.5;
            collector.record_frame(sample_input(now_ms, work_ms));
        }

        let snap_ptr = core::ptr::from_ref(collector.snapshot());
        assert_eq!(collector.snapshot().history.len(), DEFAULT_PERF_HISTORY_CAP);

        THREAD_ALLOC_COUNT.with(|count| count.set(0));
        COUNTING_ENABLED.with(|enabled| enabled.set(true));

        let mut acc_fps = 0.0_f32;
        for i in 0..300_u32 {
            now_ms += 16.67;
            let work_ms = 3.5 + (i % 9) as f32 * 0.4;
            collector.record_frame(sample_input(now_ms, work_ms));
            let snap = collector.snapshot();
            assert!(core::ptr::eq(core::ptr::from_ref(snap), snap_ptr));
            acc_fps += snap.fps + snap.frame_ms_p95 + snap.fps_1_percent_low;
        }

        COUNTING_ENABLED.with(|enabled| enabled.set(false));
        let alloc_count = THREAD_ALLOC_COUNT.with(core::cell::Cell::get);

        assert!(acc_fps.is_finite() && acc_fps > 0.0);
        assert_eq!(
            alloc_count, 0,
            "steady-state record_frame + compute_window_stats + snapshot must perform 0 heap allocations, got {alloc_count}"
        );
    }
}
