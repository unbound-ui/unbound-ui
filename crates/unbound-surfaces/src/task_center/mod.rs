//! 载体无关的任务中心面板子模块（与 [`unbound_widgets::TaskHudState`] 同源真相源）。
//!
//! 严格遵循四件套契约（零磁盘 I/O、不强绑标签栏）：
//! - [`TaskCenterViewState`]：纯内存筛选/搜索/分区/滚动状态，直接借用 `&TaskHudState`；
//! - [`TaskCenterEvent`] / [`TaskCenterActionDecoder`] / [`apply_task_center_event`]：
//!   强类型事件与确定性动作键编解码器；
//! - [`TaskCenterViewConfig`]：区块与扩展槽位展示配置；
//! - [`render_task_center_view`] / [`render_task_center_view_keyed`]：声明式视图渲染入口。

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
