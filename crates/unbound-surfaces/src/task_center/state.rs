//! 任务中心纯内存瞬态视图状态与同源只读筛选投影。
//!
//! 严格遵循单向真相源与 ADR-0062 显式滚动持久化契约：
//! - 绝不复制平行任务列表或任务状态机，所有列表投影均直接借用 `&TaskHudState`；
//! - 主滚动容器显式声明 [`ScrollPersistence`]（默认 [`ScrollPersistence::Ephemeral`]）。

use unbound_app::const_fnv1a_hash;
use unbound_widgets::{
    ScrollPersistence, ScrollableArea, TaskActivityItem, TaskFilter, TaskHudState,
};

/// 任务中心主滚动区确定性语义标识键（ADR-0062）。
pub const TASK_CENTER_SCROLL_PERSIST_KEY: &str = "unbound_surfaces.task_center.scroll";

/// 任务中心分区展示模式（支持单独聚焦活跃任务、历史归档或同屏双区展示）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskCenterTab {
    /// 同时展示活跃任务区与历史归档区（默认）。
    #[default]
    Both,
    /// 仅展示活跃/留存任务区。
    Active,
    /// 仅展示历史归档区。
    History,
}

impl TaskCenterTab {
    /// 全部标签页变体列表（顺序稳定）。
    pub const ALL: [Self; 3] = [Self::Both, Self::Active, Self::History];
}

/// 任务中心各状态筛选计数摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskCenterCounts {
    /// 当前筛选与搜索条件命中的活跃/留存任务数。
    pub active_visible: usize,
    /// 当前筛选与搜索条件命中的历史归档任务数。
    pub history_visible: usize,
    /// `TaskHudState` 中全部活跃/留存任务总数（未筛选）。
    pub active_total: usize,
    /// `TaskHudState` 中全部历史归档任务总数（未筛选）。
    pub history_total: usize,
}

/// 任务中心纯内存瞬态视图状态。
#[derive(Clone, Debug, PartialEq)]
pub struct TaskCenterViewState {
    /// 当前状态筛选条件（默认 [`TaskFilter::All`]）。
    pub filter: TaskFilter,
    /// 当前搜索关键字（大小写不敏感匹配标题、阶段、说明、扩展详情与徽章）。
    pub search_query: String,
    /// 当前分区展示模式（默认 [`TaskCenterTab::Both`]）。
    pub active_tab: TaskCenterTab,
    /// 是否展开历史归档区块（当 `active_tab == TaskCenterTab::Both` 时生效）。
    pub show_history: bool,
    /// 主内容滚动容器（显式声明 ADR-0062 `ScrollPersistence`）。
    pub content_scroll: ScrollableArea,
}

impl Default for TaskCenterViewState {
    fn default() -> Self {
        Self::with_scroll_persistence(ScrollPersistence::Ephemeral)
    }
}

impl TaskCenterViewState {
    /// 创建默认视图状态（`TaskFilter::All`、`TaskCenterTab::Both`、`ScrollPersistence::Ephemeral`）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 使用指定滚动持久化策略创建视图状态（显式遵守 ADR-0062）。
    #[must_use]
    pub fn with_scroll_persistence(persistence: ScrollPersistence) -> Self {
        let content_scroll = ScrollableArea::both(
            const_fnv1a_hash(TASK_CENTER_SCROLL_PERSIST_KEY, 0, 0),
            Default::default(),
            Default::default(),
            persistence,
        );
        Self {
            filter: TaskFilter::All,
            search_query: String::new(),
            active_tab: TaskCenterTab::Both,
            show_history: true,
            content_scroll,
        }
    }

    /// 设置初始状态筛选条件。
    #[must_use]
    pub const fn with_filter(mut self, filter: TaskFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置初始搜索关键字。
    #[must_use]
    pub fn with_search_query(mut self, query: impl Into<String>) -> Self {
        self.search_query = query.into();
        self
    }

    /// 设置初始分区展示模式。
    #[must_use]
    pub const fn with_tab(mut self, tab: TaskCenterTab) -> Self {
        self.active_tab = tab;
        self
    }

    /// 设置是否展开历史归档区块。
    #[must_use]
    pub const fn with_show_history(mut self, show_history: bool) -> Self {
        self.show_history = show_history;
        self
    }

    /// 判断单条任务是否匹配当前搜索关键字（空或纯空白关键字始终返回 `true`）。
    #[must_use]
    pub fn matches_query(&self, item: &TaskActivityItem) -> bool {
        matches_search_query(item, &self.search_query)
    }

    /// 直接从 [`TaskHudState`] 借用并筛选活跃/留存任务列表（零状态复制）。
    #[must_use]
    pub fn filtered_active_tasks<'a>(&self, state: &'a TaskHudState) -> Vec<&'a TaskActivityItem> {
        state
            .filtered_tasks(self.filter)
            .into_iter()
            .filter(|item| self.matches_query(item))
            .collect()
    }

    /// 直接从 [`TaskHudState`] 借用并筛选历史归档任务列表（按最新归档优先逆序返回，零状态复制）。
    #[must_use]
    pub fn filtered_history_tasks<'a>(&self, state: &'a TaskHudState) -> Vec<&'a TaskActivityItem> {
        state
            .filtered_history(self.filter)
            .into_iter()
            .rev()
            .filter(|item| self.matches_query(item))
            .collect()
    }

    /// 统计当前同源 [`TaskHudState`] 在筛选与搜索前后的任务数量摘要。
    #[must_use]
    pub fn counts(&self, state: &TaskHudState) -> TaskCenterCounts {
        let active_all = state.filtered_tasks(TaskFilter::All);
        let history_all = state.history();
        let active_visible = self.filtered_active_tasks(state).len();
        let history_visible = self.filtered_history_tasks(state).len();
        TaskCenterCounts {
            active_visible,
            history_visible,
            active_total: active_all.len(),
            history_total: history_all.len(),
        }
    }

    /// 判断当前视图配置下是否应当渲染活跃任务区。
    #[must_use]
    pub const fn shows_active_section(&self) -> bool {
        matches!(self.active_tab, TaskCenterTab::Both | TaskCenterTab::Active)
    }

    /// 判断当前视图配置下是否应当渲染历史归档区。
    #[must_use]
    pub const fn shows_history_section(&self, config_enabled: bool) -> bool {
        if !config_enabled {
            return false;
        }
        match self.active_tab {
            TaskCenterTab::Both => self.show_history,
            TaskCenterTab::Active => false,
            TaskCenterTab::History => true,
        }
    }

    /// 判断当前是否激活了状态筛选或非空搜索词。
    #[must_use]
    pub fn has_active_filters(&self) -> bool {
        self.filter != TaskFilter::All || !self.search_query.trim().is_empty()
    }

    /// 统计指定筛选条件在当前分区可见范围内（受 `active_tab` 约束、不受当前 `filter` 约束）的任务数量。
    #[must_use]
    pub fn filter_count(&self, state: &TaskHudState, filter: TaskFilter) -> usize {
        let active_n = if self.shows_active_section() {
            state
                .filtered_tasks(filter)
                .into_iter()
                .filter(|item| self.matches_query(item))
                .count()
        } else {
            0
        };
        let history_n = if self.active_tab != TaskCenterTab::Active {
            state
                .filtered_history(filter)
                .into_iter()
                .filter(|item| self.matches_query(item))
                .count()
        } else {
            0
        };
        active_n + history_n
    }

    /// 判断当前活跃/留存任务列表中是否存在可被 `ClearCompleted` 归档的终态任务。
    #[must_use]
    pub fn has_terminal_active_tasks(&self, state: &TaskHudState) -> bool {
        state
            .filtered_tasks(TaskFilter::All)
            .into_iter()
            .any(|item| item.status.is_terminal())
    }
}

/// 大小写不敏感匹配（支持 Unicode）任务标题、阶段说明、消息、扩展详情与自定义徽章槽位。
#[must_use]
pub fn matches_search_query(item: &TaskActivityItem, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    contains_ignore_case(&item.title, &needle)
        || item
            .stage_label
            .as_deref()
            .is_some_and(|s| contains_ignore_case(s, &needle))
        || item
            .message
            .as_deref()
            .is_some_and(|s| contains_ignore_case(s, &needle))
        || item
            .detail
            .as_deref()
            .is_some_and(|s| contains_ignore_case(s, &needle))
        || item
            .badge
            .as_deref()
            .is_some_and(|s| contains_ignore_case(s, &needle))
}

fn contains_ignore_case(haystack: &str, lowered_needle: &str) -> bool {
    haystack.to_lowercase().contains(lowered_needle) || haystack.contains(lowered_needle)
}
