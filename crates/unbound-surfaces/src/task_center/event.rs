use unbound_widgets::{TaskAction, TaskFilter, TaskHudState, TaskId};

use super::state::{TaskCenterTab, TaskCenterViewState};

const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5443_0000_0000_0000;

const KIND_FILTER: u16 = 0x0001;
const KIND_TAB: u16 = 0x0002;
const KIND_TOGGLE_HISTORY: u16 = 0x0003;
const KIND_CLEAR_HISTORY: u16 = 0x0004;
const KIND_CANCEL_TASK: u16 = 0x0005;
const KIND_RETRY_TASK: u16 = 0x0006;
const KIND_DISMISS_TASK: u16 = 0x0007;
const KIND_CLEAR_COMPLETED: u16 = 0x0008;
const KIND_CLEAR_SEARCH: u16 = 0x0009;
const KIND_RESET_FILTERS: u16 = 0x000A;

pub const TASK_CENTER_TOGGLE_HISTORY_KEY: u64 = encode_action_key(KIND_TOGGLE_HISTORY, 0);
pub const TASK_CENTER_CLEAR_HISTORY_KEY: u64 = encode_action_key(KIND_CLEAR_HISTORY, 0);
pub const TASK_CENTER_CLEAR_COMPLETED_KEY: u64 = encode_action_key(KIND_CLEAR_COMPLETED, 0);
pub const TASK_CENTER_CLEAR_SEARCH_KEY: u64 = encode_action_key(KIND_CLEAR_SEARCH, 0);
pub const TASK_CENTER_RESET_FILTERS_KEY: u64 = encode_action_key(KIND_RESET_FILTERS, 0);

#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

pub const TASK_FILTER_ORDER: [TaskFilter; 6] = [
    TaskFilter::All,
    TaskFilter::Active,
    TaskFilter::Warning,
    TaskFilter::Completed,
    TaskFilter::Failed,
    TaskFilter::Cancelled,
];

const fn filter_to_code(filter: TaskFilter) -> u32 {
    match filter {
        TaskFilter::All => 0,
        TaskFilter::Active => 1,
        TaskFilter::Warning => 2,
        TaskFilter::Completed => 3,
        TaskFilter::Failed => 4,
        TaskFilter::Cancelled => 5,
    }
}

const fn code_to_filter(code: u32) -> Option<TaskFilter> {
    match code {
        0 => Some(TaskFilter::All),
        1 => Some(TaskFilter::Active),
        2 => Some(TaskFilter::Warning),
        3 => Some(TaskFilter::Completed),
        4 => Some(TaskFilter::Failed),
        5 => Some(TaskFilter::Cancelled),
        _ => None,
    }
}

const fn tab_to_code(tab: TaskCenterTab) -> u32 {
    match tab {
        TaskCenterTab::Both => 0,
        TaskCenterTab::Active => 1,
        TaskCenterTab::History => 2,
    }
}

const fn code_to_tab(code: u32) -> Option<TaskCenterTab> {
    match code {
        0 => Some(TaskCenterTab::Both),
        1 => Some(TaskCenterTab::Active),
        2 => Some(TaskCenterTab::History),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskCenterEvent {
    SelectFilter(TaskFilter),
    SetSearchQuery(String),
    ResetFilters,
    SelectTab(TaskCenterTab),
    ToggleHistory(bool),
    TriggerAction(TaskAction),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TaskActionDecodeError {
    TaskIdCollision { payload: u32 },
}

#[derive(Copy, Clone, Debug, Default)]
pub struct TaskCenterActionDecoder;

#[must_use]
pub const fn task_id_payload(task_id: TaskId) -> u32 {
    let mut x = task_id;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x ^ (x >> 32)) as u32
}

impl TaskCenterActionDecoder {
    #[must_use]
    pub const fn filter_key(filter: TaskFilter) -> u64 {
        encode_action_key(KIND_FILTER, filter_to_code(filter))
    }

    #[must_use]
    pub const fn tab_key(tab: TaskCenterTab) -> u64 {
        encode_action_key(KIND_TAB, tab_to_code(tab))
    }

    #[must_use]
    pub const fn toggle_history_key() -> u64 {
        TASK_CENTER_TOGGLE_HISTORY_KEY
    }

    #[must_use]
    pub const fn clear_history_key() -> u64 {
        TASK_CENTER_CLEAR_HISTORY_KEY
    }

    #[must_use]
    pub const fn clear_completed_key() -> u64 {
        TASK_CENTER_CLEAR_COMPLETED_KEY
    }

    #[must_use]
    pub const fn clear_search_key() -> u64 {
        TASK_CENTER_CLEAR_SEARCH_KEY
    }

    #[must_use]
    pub const fn reset_filters_key() -> u64 {
        TASK_CENTER_RESET_FILTERS_KEY
    }

    #[must_use]
    pub const fn cancel_key(task_id: TaskId) -> u64 {
        encode_action_key(KIND_CANCEL_TASK, task_id_payload(task_id))
    }

    #[must_use]
    pub const fn retry_key(task_id: TaskId) -> u64 {
        encode_action_key(KIND_RETRY_TASK, task_id_payload(task_id))
    }

    #[must_use]
    pub const fn dismiss_key(task_id: TaskId) -> u64 {
        encode_action_key(KIND_DISMISS_TASK, task_id_payload(task_id))
    }

    #[must_use]
    pub fn decode(
        key: u64,
        state: &TaskHudState,
        view_state: &TaskCenterViewState,
    ) -> Option<TaskCenterEvent> {
        Self::decode_checked(key, state, view_state).ok().flatten()
    }

    pub fn decode_checked(
        key: u64,
        state: &TaskHudState,
        view_state: &TaskCenterViewState,
    ) -> Result<Option<TaskCenterEvent>, TaskActionDecodeError> {
        let Some((kind, payload)) = decode_action_key(key) else {
            return Ok(None);
        };
        match kind {
            KIND_FILTER => Ok(code_to_filter(payload).map(TaskCenterEvent::SelectFilter)),
            KIND_TAB => Ok(code_to_tab(payload).map(TaskCenterEvent::SelectTab)),
            KIND_TOGGLE_HISTORY => Ok(Some(TaskCenterEvent::ToggleHistory(
                !view_state.show_history,
            ))),
            KIND_CLEAR_SEARCH => Ok(Some(TaskCenterEvent::SetSearchQuery(String::new()))),
            KIND_RESET_FILTERS => Ok(Some(TaskCenterEvent::ResetFilters)),
            KIND_CLEAR_COMPLETED => {
                if !view_state.has_terminal_active_tasks(state) {
                    return Ok(None);
                }
                Ok(Some(TaskCenterEvent::TriggerAction(
                    TaskAction::ClearCompleted,
                )))
            }
            KIND_CLEAR_HISTORY => {
                if state.history().is_empty() {
                    return Ok(None);
                }
                Ok(Some(TaskCenterEvent::TriggerAction(
                    TaskAction::ClearHistory,
                )))
            }
            KIND_CANCEL_TASK => {
                let Some(item) = find_active_by_payload(state, payload)? else {
                    return Ok(None);
                };
                if !item.cancellable || !item.status.is_active() {
                    return Ok(None);
                }
                Ok(Some(TaskCenterEvent::TriggerAction(TaskAction::Cancel(
                    item.id,
                ))))
            }
            KIND_RETRY_TASK => {
                let Some(item) = find_any_by_payload(state, payload)? else {
                    return Ok(None);
                };
                if !item.retryable || !item.status.is_terminal() {
                    return Ok(None);
                }
                Ok(Some(TaskCenterEvent::TriggerAction(TaskAction::Retry(
                    item.id,
                ))))
            }
            KIND_DISMISS_TASK => {
                let Some(item) = find_active_by_payload(state, payload)? else {
                    return Ok(None);
                };
                if !item.status.is_terminal() && !item.cancellable {
                    return Ok(None);
                }
                Ok(Some(TaskCenterEvent::TriggerAction(TaskAction::Dismiss(
                    item.id,
                ))))
            }
            _ => Ok(None),
        }
    }
}

fn find_active_by_payload(
    state: &TaskHudState,
    payload: u32,
) -> Result<Option<&unbound_widgets::TaskActivityItem>, TaskActionDecodeError> {
    let mut matched = None;
    for item in state.filtered_tasks(TaskFilter::All) {
        if task_id_payload(item.id) == payload {
            if matched.is_some() {
                return Err(TaskActionDecodeError::TaskIdCollision { payload });
            }
            matched = Some(item);
        }
    }
    Ok(matched)
}

fn find_any_by_payload(
    state: &TaskHudState,
    payload: u32,
) -> Result<Option<&unbound_widgets::TaskActivityItem>, TaskActionDecodeError> {
    let mut matched = None;
    for item in state.filtered_tasks(TaskFilter::All) {
        if task_id_payload(item.id) == payload {
            if matched.is_some() {
                return Err(TaskActionDecodeError::TaskIdCollision { payload });
            }
            matched = Some(item);
        }
    }
    for item in state.history().iter().rev() {
        if task_id_payload(item.id) == payload {
            if matched.is_some() {
                return Err(TaskActionDecodeError::TaskIdCollision { payload });
            }
            matched = Some(item);
        }
    }
    Ok(matched)
}

pub fn apply_task_center_event(
    view_state: &mut TaskCenterViewState,
    event: TaskCenterEvent,
) -> Option<TaskAction> {
    match event {
        TaskCenterEvent::SelectFilter(filter) => {
            view_state.filter = filter;
            None
        }
        TaskCenterEvent::SetSearchQuery(query) => {
            view_state.search_query = query;
            None
        }
        TaskCenterEvent::ResetFilters => {
            view_state.filter = TaskFilter::All;
            view_state.search_query.clear();
            None
        }
        TaskCenterEvent::SelectTab(tab) => {
            view_state.active_tab = tab;
            None
        }
        TaskCenterEvent::ToggleHistory(show) => {
            view_state.show_history = show;
            None
        }
        TaskCenterEvent::TriggerAction(action) => Some(action),
    }
}
