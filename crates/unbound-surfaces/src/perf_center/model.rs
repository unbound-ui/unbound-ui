use serde::{Deserialize, Serialize};
use unbound_app::performance::TelemetryConsumers;
use unbound_widgets::performance_monitor::telemetry_types::{
    DroppedFrameSpike, MetricAvailability, RamLedger, TelemetryMode, VramLedgerSnapshot,
};
use unbound_widgets::{PerfSeverity, PerformanceSnapshot};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PerformanceCenterSection {
    #[default]
    Overview,
    Details,
    Experiments,
}

impl PerformanceCenterSection {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Details, Self::Experiments];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Overview => 0,
            Self::Details => 1,
            Self::Experiments => 2,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Overview),
            1 => Some(Self::Details),
            2 => Some(Self::Experiments),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionKpi {
    pub id: String,
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    pub severity: Option<PerfSeverityKey>,
}

impl PerfExtensionKpi {
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            detail: None,
            severity: None,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = Some(severity);
        self
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PerfSeverityKey {
    #[default]
    Idle,
    Good,
    Info,
    Caution,
    Critical,
}

impl From<PerfSeverity> for PerfSeverityKey {
    fn from(severity: PerfSeverity) -> Self {
        match severity {
            PerfSeverity::Idle => Self::Idle,
            PerfSeverity::Good => Self::Good,
            PerfSeverity::Info => Self::Info,
            PerfSeverity::Caution => Self::Caution,
            PerfSeverity::Critical => Self::Critical,
        }
    }
}

impl From<PerfSeverityKey> for PerfSeverity {
    fn from(key: PerfSeverityKey) -> Self {
        match key {
            PerfSeverityKey::Idle => Self::Idle,
            PerfSeverityKey::Good => Self::Good,
            PerfSeverityKey::Info => Self::Info,
            PerfSeverityKey::Caution => Self::Caution,
            PerfSeverityKey::Critical => Self::Critical,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionMetricRow {
    pub label: String,
    pub value: String,
    pub severity: Option<PerfSeverityKey>,
}

impl PerfExtensionMetricRow {
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            severity: None,
        }
    }

    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = Some(severity);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionCard {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    pub severity: PerfSeverityKey,
    pub rows: Vec<PerfExtensionMetricRow>,
}

impl PerfExtensionCard {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            summary: None,
            severity: PerfSeverityKey::Info,
            rows: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = severity;
        self
    }

    #[must_use]
    pub fn with_row(mut self, row: PerfExtensionMetricRow) -> Self {
        self.rows.push(row);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExperimentFlag {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub default_enabled: bool,
    pub enabled: bool,
}

impl PerfExperimentFlag {
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>, default_enabled: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            default_enabled,
            enabled: default_enabled,
        }
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn reset(&mut self) {
        self.enabled = self.default_enabled;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerfCenterSnapshot<'a> {
    pub mode: TelemetryMode,
    pub consumers: TelemetryConsumers,
    pub performance: &'a PerformanceSnapshot,
    pub ram_ledger: Option<&'a RamLedger>,
    pub vram_ledger: Option<&'a VramLedgerSnapshot>,
    pub incidents: &'a [DroppedFrameSpike],
    pub extension_kpis: &'a [PerfExtensionKpi],
    pub extension_cards: &'a [PerfExtensionCard],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerfOverviewSummary {
    pub is_empty: bool,
    pub is_over_budget: bool,
    pub severity: PerfSeverity,
    pub fps: f32,
    pub frame_ms: f32,
    pub budget_ms: f32,
    pub compliance_percent: Option<f32>,
    pub dropped_in_history: usize,
    pub incident_count: usize,
    pub ram_working_set_bytes: Option<u64>,
    pub ram_framework_tracked_bytes: Option<u64>,
    pub vram_tracked_bytes: Option<u64>,
    pub vram_usage_bytes: Option<u64>,
}

#[must_use]
pub(crate) fn sanitize_budget_ms(budget_ms: f32) -> f32 {
    if budget_ms.is_finite() {
        budget_ms.max(0.1)
    } else {
        16.67
    }
}

#[must_use]
fn sanitize_non_negative_f32(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

pub fn compute_overview_summary(snapshot: &PerfCenterSnapshot<'_>) -> PerfOverviewSummary {
    let perf = snapshot.performance;
    let budget = sanitize_budget_ms(perf.budget_ms);
    let safe_fps = sanitize_non_negative_f32(perf.fps);
    let safe_frame_ms = sanitize_non_negative_f32(perf.frame_ms);

    let mut active_count = 0usize;
    let mut dropped_in_history = 0usize;
    for sample in &perf.history {
        if !sample.is_idle_wake {
            active_count += 1;
            if sample.work_ms.is_finite() && sample.work_ms > budget {
                dropped_in_history += 1;
            }
        }
    }

    let compliance_percent = if active_count == 0 {
        None
    } else {
        let on_time = active_count.saturating_sub(dropped_in_history);
        Some((on_time as f32 / active_count as f32) * 100.0)
    };
    let is_empty = perf.is_idle && active_count == 0 && safe_frame_ms <= 0.0;
    let is_over_budget = !is_empty && (safe_frame_ms > budget || dropped_in_history > 0);
    let severity = if is_empty {
        PerfSeverity::Idle
    } else if safe_frame_ms > budget * 1.5 || snapshot.incidents.len() >= 5 {
        PerfSeverity::Critical
    } else if is_over_budget || !snapshot.incidents.is_empty() {
        PerfSeverity::Caution
    } else {
        PerfSeverity::Good
    };

    let (ram_working_set_bytes, ram_framework_tracked_bytes) = match snapshot.ram_ledger {
        Some(ledger) => {
            let ws = if ledger.process_availability == MetricAvailability::Available {
                ledger.working_set_bytes
            } else {
                None
            };
            (ws, Some(ledger.framework_tracked_total_bytes()))
        }
        None => (None, None),
    };
    let (vram_tracked_bytes, vram_usage_bytes) = match snapshot.vram_ledger {
        Some(vram) => {
            let usage = if vram.availability == MetricAvailability::Available {
                Some(vram.vram.usage_bytes)
            } else {
                None
            };
            (Some(vram.tracked_total_bytes()), usage)
        }
        None => (None, None),
    };

    PerfOverviewSummary {
        is_empty,
        is_over_budget,
        severity,
        fps: safe_fps,
        frame_ms: safe_frame_ms,
        budget_ms: if perf.budget_ms.is_finite() && perf.budget_ms >= 0.0 {
            perf.budget_ms
        } else {
            budget
        },
        compliance_percent,
        dropped_in_history,
        incident_count: snapshot.incidents.len(),
        ram_working_set_bytes,
        ram_framework_tracked_bytes,
        vram_tracked_bytes,
        vram_usage_bytes,
    }
}

#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let value = bytes as f64;
    if value >= GIB {
        format!("{:.2} GiB", value / GIB)
    } else if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.0} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}
