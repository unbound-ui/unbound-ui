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
