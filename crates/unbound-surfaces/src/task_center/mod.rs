pub mod event;
pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use event::{
    TASK_CENTER_CLEAR_COMPLETED_KEY, TASK_CENTER_CLEAR_HISTORY_KEY, TASK_CENTER_CLEAR_SEARCH_KEY,
    TASK_CENTER_RESET_FILTERS_KEY, TASK_CENTER_TOGGLE_HISTORY_KEY, TASK_FILTER_ORDER,
    TaskActionDecodeError, TaskCenterActionDecoder, TaskCenterEvent, apply_task_center_event,
    decode_action_key, encode_action_key, task_id_payload,
};
pub use state::{
    TASK_CENTER_SCROLL_PERSIST_KEY, TaskCenterCounts, TaskCenterTab, TaskCenterViewState,
    matches_search_query,
};
pub use view::{
    TASK_CENTER_DEFAULT_KEY, TaskCenterViewConfig, render_task_center_view,
    render_task_center_view_keyed, task_center_search_key,
};
