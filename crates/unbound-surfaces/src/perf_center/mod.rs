//! 性能诊断中心内置界面模块（载体无关、零磁盘 I/O）。
//!
//! 严格复用 `unbound_widgets::performance_monitor::telemetry_types` 与
//! `unbound_app::performance` 的只读遥测快照、RAM/VRAM 账本与消费者定义，
//! 开放宿主扩展槽与纯内存实验开关（零落盘契约）。

pub mod event;
pub mod model;
pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use event::{
    PERF_CENTER_CLEAR_INCIDENTS_KEY, PERF_CENTER_INCIDENTS_FILTER_ALL_KEY,
    PERF_CENTER_INCIDENTS_FILTER_SEVERE_KEY, PERF_CENTER_RESET_FLAGS_KEY,
    PERF_CENTER_SECTION_SWITCHER_KEY, PERF_CENTER_TOGGLE_INCIDENTS_KEY,
    PERF_CENTER_TRIGGER_CHECKUP_KEY, PerformanceCenterActionDecoder, PerformanceCenterEvent,
    apply_performance_center_event, decode_action_key, encode_action_key, perf_flag_id_payload,
};
pub use model::{
    PerfCenterSnapshot, PerfExperimentFlag, PerfExtensionCard, PerfExtensionKpi,
    PerfExtensionMetricRow, PerfOverviewSummary, PerfSeverityKey, PerformanceCenterSection,
    compute_overview_summary, format_bytes,
};
pub use state::PerformanceCenterViewState;
pub use view::{
    NoopPerformanceCenterHooks, PerformanceCenterHooks, PerformanceCenterViewConfig,
    render_performance_center_view,
};
