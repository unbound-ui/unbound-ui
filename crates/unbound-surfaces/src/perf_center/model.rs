//! 性能诊断中心只读数据投影、宿主扩展槽与纯内存实验开关模型。
//!
//! 严格复用 `unbound_widgets::performance_monitor::telemetry_types` 与
//! `unbound_app::performance` 的现有遥测快照类型，零重复定义遥测结构体，
//! 零引入下游专属火焰树、贴图或瓦片池业务预算。

use serde::{Deserialize, Serialize};
use unbound_app::performance::TelemetryConsumers;
use unbound_widgets::performance_monitor::telemetry_types::{
    DroppedFrameSpike, MetricAvailability, RamLedger, TelemetryMode, VramLedgerSnapshot,
};
use unbound_widgets::{PerfSeverity, PerformanceSnapshot};

/// 性能诊断中心主分区页签。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PerformanceCenterSection {
    /// 4 KPI 概览、状态横幅与宿主扩展 KPI。
    #[default]
    Overview,
    /// CPU/GPU 阶段耗时拆解、RAM/VRAM 账本、卡顿尖峰与宿主诊断卡片。
    Details,
    /// 宿主注册的纯内存实验开关（绝不落盘）。
    Experiments,
}

impl PerformanceCenterSection {
    /// 全部固定分区顺序。
    pub const ALL: [Self; 3] = [Self::Overview, Self::Details, Self::Experiments];

    /// 返回稳定索引（用于分段切换控件映射）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Overview => 0,
            Self::Details => 1,
            Self::Experiments => 2,
        }
    }

    /// 由分段索引还原分区枚举；越界返回 `None`。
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

/// 宿主注入的自定义 KPI 扩展槽项。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionKpi {
    /// 宿主内唯一稳定标识。
    pub id: String,
    /// 已本地化的 KPI 标题。
    pub label: String,
    /// 已格式化的 KPI 读数文本。
    pub value: String,
    /// 可选补充说明。
    pub detail: Option<String>,
    /// 可选严重度（用于徽章或语义着色）。
    pub severity: Option<PerfSeverityKey>,
}

impl PerfExtensionKpi {
    /// 创建一条自定义 KPI 扩展项。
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

    /// 附加补充说明文本。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// 附加语义严重度。
    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = Some(severity);
        self
    }
}

/// 可序列化的严重度轻量镜像（仅用于扩展槽纯数据传递）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PerfSeverityKey {
    /// 空闲态。
    #[default]
    Idle,
    /// 健康态。
    Good,
    /// 信息提示态。
    Info,
    /// 警戒态。
    Caution,
    /// 严重告警态。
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

/// 宿主诊断卡片中的单条键值对条目。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionMetricRow {
    /// 指标名称。
    pub label: String,
    /// 指标值。
    pub value: String,
    /// 可选严重度提示。
    pub severity: Option<PerfSeverityKey>,
}

impl PerfExtensionMetricRow {
    /// 创建一条诊断卡片指标行。
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            severity: None,
        }
    }

    /// 附加语义严重度。
    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = Some(severity);
        self
    }
}

/// 宿主注入的自定义诊断卡片扩展槽。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExtensionCard {
    /// 宿主内唯一稳定标识。
    pub id: String,
    /// 卡片标题。
    pub title: String,
    /// 可选摘要说明。
    pub summary: Option<String>,
    /// 可选严重度提示。
    pub severity: PerfSeverityKey,
    /// 卡片内展示的键值条目列表。
    pub rows: Vec<PerfExtensionMetricRow>,
}

impl PerfExtensionCard {
    /// 创建一张空的宿主诊断卡片。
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

    /// 附加摘要说明。
    #[must_use]
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// 设置卡片严重度。
    #[must_use]
    pub const fn with_severity(mut self, severity: PerfSeverityKey) -> Self {
        self.severity = severity;
        self
    }

    /// 追加一条指标行。
    #[must_use]
    pub fn with_row(mut self, row: PerfExtensionMetricRow) -> Self {
        self.rows.push(row);
        self
    }
}

/// 纯内存实验开关条目（零落盘契约）。
///
/// 仅在当前进程会话内存中维护 `enabled` 状态，重置操作会将其恢复至 `default_enabled`。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerfExperimentFlag {
    /// 稳定标识（用于 [`super::PerformanceCenterEvent::ToggleExperimentFlag`]）。
    pub id: String,
    /// 显示标题。
    pub label: String,
    /// 可选说明文本。
    pub description: Option<String>,
    /// 默认值（重置时恢复至此值）。
    pub default_enabled: bool,
    /// 当前会话内存态开关值。
    pub enabled: bool,
}

impl PerfExperimentFlag {
    /// 创建一个纯内存实验开关条目（初始态等于 `default_enabled`）。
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

    /// 附加开关说明。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 将当前值恢复为 `default_enabled`。
    pub fn reset(&mut self) {
        self.enabled = self.default_enabled;
    }
}

/// 性能诊断中心的聚合只读数据快照（复用框架现有遥测类型）。
#[derive(Clone, Debug, PartialEq)]
pub struct PerfCenterSnapshot<'a> {
    /// 当前采集模式。
    pub mode: TelemetryMode,
    /// 活跃消费者位掩码。
    pub consumers: TelemetryConsumers,
    /// 核心性能快照（复用 `unbound_widgets::PerformanceSnapshot`）。
    pub performance: &'a PerformanceSnapshot,
    /// 可选跨平台 RAM 账本（复用 `telemetry_types::RamLedger`）。
    pub ram_ledger: Option<&'a RamLedger>,
    /// 可选 GPU VRAM 账本快照（复用 `telemetry_types::VramLedgerSnapshot`）。
    pub vram_ledger: Option<&'a VramLedgerSnapshot>,
    /// 宿主记录的掉帧尖峰切片（复用 `telemetry_types::DroppedFrameSpike`）。
    pub incidents: &'a [DroppedFrameSpike],
    /// 宿主扩展 KPI 切片。
    pub extension_kpis: &'a [PerfExtensionKpi],
    /// 宿主扩展诊断卡片切片。
    pub extension_cards: &'a [PerfExtensionCard],
}

/// 4 KPI 概览的纯计算摘要（无 UI 依赖，便于单元测试精确断言）。
#[derive(Clone, Debug, PartialEq)]
pub struct PerfOverviewSummary {
    /// 是否处于空采样 / 静止态。
    pub is_empty: bool,
    /// 是否超过单帧预算（高负载告警）。
    pub is_over_budget: bool,
    /// 综合严重度。
    pub severity: PerfSeverity,
    /// 当前平滑 FPS。
    pub fps: f32,
    /// 当前单帧工作耗时（毫秒）。
    pub frame_ms: f32,
    /// 目标帧预算（毫秒）。
    pub budget_ms: f32,
    /// 活跃帧预算达标率百分比（`0.0..=100.0`；无有效活跃样本时为 `None`）。
    pub compliance_percent: Option<f32>,
    /// 历史滑动窗口内超预算帧数。
    pub dropped_in_history: usize,
    /// 宿主传回的尖峰/卡顿记录数量。
    pub incident_count: usize,
    /// RAM 工作集字节数（仅在 `process_availability` 可用时为 `Some`）。
    pub ram_working_set_bytes: Option<u64>,
    /// 框架已追踪 RAM 总字节数。
    pub ram_framework_tracked_bytes: Option<u64>,
    /// VRAM 已追踪总字节数。
    pub vram_tracked_bytes: Option<u64>,
    /// 驱动上报 VRAM 使用字节数（仅在 `availability` 可用时为 `Some`）。
    pub vram_usage_bytes: Option<u64>,
}

/// 基于 [`PerfCenterSnapshot`] 计算 4 KPI 概览摘要（绝不将不可用指标伪造为 `0`）。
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

/// 将字节数格式化为可读的 MiB / KiB 字符串（零切片索引）。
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
