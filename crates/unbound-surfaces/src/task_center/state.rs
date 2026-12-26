use unbound_app::const_fnv1a_hash;
use unbound_widgets::{
    ScrollPersistence, ScrollableArea, TaskActivityItem, TaskFilter, TaskHudState,
};

pub const TASK_CENTER_SCROLL_PERSIST_KEY: &str = "unbound_surfaces.task_center.scroll";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TaskCenterTab {
    #[default]
    Both,
    Active,
    History,
}

impl TaskCenterTab {
    pub const ALL: [Self; 3] = [Self::Both, Self::Active, Self::History];
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskCenterCounts {
    pub active_visible: usize,
    pub history_visible: usize,
    pub active_total: usize,
    pub history_total: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskCenterViewState {
    pub filter: TaskFilter,
    pub search_query: String,
    pub active_tab: TaskCenterTab,
    pub show_history: bool,
    pub content_scroll: ScrollableArea,
}

impl Default for TaskCenterViewState {
    fn default() -> Self {
        Self::with_scroll_persistence(ScrollPersistence::Ephemeral)
    }
}

impl TaskCenterViewState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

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

    #[must_use]
    pub const fn with_filter(mut self, filter: TaskFilter) -> Self {
        self.filter = filter;
        self
    }

    #[must_use]
    pub fn with_search_query(mut self, query: impl Into<String>) -> Self {
        self.search_query = query.into();
        self
    }

    #[must_use]
    pub const fn with_tab(mut self, tab: TaskCenterTab) -> Self {
        self.active_tab = tab;
        self
    }

    #[must_use]
    pub const fn with_show_history(mut self, show_history: bool) -> Self {
        self.show_history = show_history;
        self
    }

    #[must_use]
    pub fn matches_query(&self, item: &TaskActivityItem) -> bool {
        matches_search_query(item, &self.search_query)
    }

    #[must_use]
    pub fn filtered_active_tasks<'a>(&self, state: &'a TaskHudState) -> Vec<&'a TaskActivityItem> {
        let matcher = QueryMatcher::new(&self.search_query);
        state
            .filtered_tasks(self.filter)
            .into_iter()
            .filter(|item| matcher.matches(item))
            .collect()
    }

    #[must_use]
    pub fn filtered_history_tasks<'a>(&self, state: &'a TaskHudState) -> Vec<&'a TaskActivityItem> {
        let matcher = QueryMatcher::new(&self.search_query);
        state
            .filtered_history(self.filter)
            .into_iter()
            .rev()
            .filter(|item| matcher.matches(item))
            .collect()
    }

    #[must_use]
    pub fn counts(&self, state: &TaskHudState) -> TaskCenterCounts {
        let matcher = QueryMatcher::new(&self.search_query);
        let active_all = state.filtered_tasks(TaskFilter::All);
        let history_all = state.history();
        let active_visible = active_all
            .iter()
            .filter(|item| self.filter.matches(item.status) && matcher.matches(item))
            .count();
        let history_visible = history_all
            .iter()
            .filter(|item| self.filter.matches(item.status) && matcher.matches(item))
            .count();
        TaskCenterCounts {
            active_visible,
            history_visible,
            active_total: active_all.len(),
            history_total: history_all.len(),
        }
    }

    #[must_use]
    pub const fn shows_active_section(&self) -> bool {
        matches!(self.active_tab, TaskCenterTab::Both | TaskCenterTab::Active)
    }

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

    #[must_use]
    pub fn has_active_filters(&self) -> bool {
        self.filter != TaskFilter::All || !self.search_query.trim().is_empty()
    }

    #[must_use]
    pub fn filter_count(&self, state: &TaskHudState, filter: TaskFilter) -> usize {
        let matcher = QueryMatcher::new(&self.search_query);
        let active_n = if self.shows_active_section() {
            state
                .filtered_tasks(filter)
                .into_iter()
                .filter(|item| matcher.matches(item))
                .count()
        } else {
            0
        };
        let history_n = if self.active_tab != TaskCenterTab::Active {
            state
                .filtered_history(filter)
                .into_iter()
                .filter(|item| matcher.matches(item))
                .count()
        } else {
            0
        };
        active_n + history_n
    }

    #[must_use]
    pub fn has_terminal_active_tasks(&self, state: &TaskHudState) -> bool {
        state
            .filtered_tasks(TaskFilter::All)
            .into_iter()
            .any(|item| item.status.is_terminal())
    }

    pub(crate) fn collect_render_projection<'a, const N: usize>(
        &self,
        state: &'a TaskHudState,
        filters: &[TaskFilter; N],
    ) -> TaskCenterRenderProjection<'a, N> {
        let matcher = QueryMatcher::new(&self.search_query);
        let active_all = state.filtered_tasks(TaskFilter::All);
        let history_all = state.history();
        let active_total = active_all.len();
        let history_total = history_all.len();

        let mut active_items = Vec::new();
        let mut has_terminal_active = false;
        let mut filter_counts = [0usize; N];
        let count_active_in_filters = self.shows_active_section();
        let count_history_in_filters = self.active_tab != TaskCenterTab::Active;

        for item in active_all {
            if item.status.is_terminal() {
                has_terminal_active = true;
            }
            if matcher.matches(item) {
                if self.filter.matches(item.status) {
                    active_items.push(item);
                }
                if count_active_in_filters {
                    for (idx, filter) in filters.iter().enumerate() {
                        if filter.matches(item.status) {
                            filter_counts[idx] += 1;
                        }
                    }
                }
            }
        }

        let mut history_items = Vec::new();
        for item in history_all.iter().rev() {
            if matcher.matches(item) {
                if self.filter.matches(item.status) {
                    history_items.push(item);
                }
                if count_history_in_filters {
                    for (idx, filter) in filters.iter().enumerate() {
                        if filter.matches(item.status) {
                            filter_counts[idx] += 1;
                        }
                    }
                }
            }
        }

        TaskCenterRenderProjection {
            active_items,
            history_items,
            active_total,
            history_total,
            has_terminal_active,
            filter_counts,
        }
    }
}

pub(crate) struct TaskCenterRenderProjection<'a, const N: usize> {
    pub active_items: Vec<&'a TaskActivityItem>,
    pub history_items: Vec<&'a TaskActivityItem>,
    pub active_total: usize,
    pub history_total: usize,
    pub has_terminal_active: bool,
    pub filter_counts: [usize; N],
}

enum QueryMatcher<'a> {
    Empty,
    Ascii(&'a [u8]),
    Unicode(String),
}

impl<'a> QueryMatcher<'a> {
    fn new(query: &'a str) -> Self {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            Self::Empty
        } else if trimmed.is_ascii() {
            Self::Ascii(trimmed.as_bytes())
        } else {
            Self::Unicode(trimmed.to_lowercase())
        }
    }

    fn matches(&self, item: &TaskActivityItem) -> bool {
        match self {
            Self::Empty => true,
            Self::Ascii(needle) => {
                contains_ascii_ignore_case(&item.title, needle)
                    || item
                        .stage_label
                        .as_deref()
                        .is_some_and(|s| contains_ascii_ignore_case(s, needle))
                    || item
                        .message
                        .as_deref()
                        .is_some_and(|s| contains_ascii_ignore_case(s, needle))
                    || item
                        .detail
                        .as_deref()
                        .is_some_and(|s| contains_ascii_ignore_case(s, needle))
                    || item
                        .badge
                        .as_deref()
                        .is_some_and(|s| contains_ascii_ignore_case(s, needle))
            }
            Self::Unicode(needle) => {
                contains_unicode_ignore_case(&item.title, needle)
                    || item
                        .stage_label
                        .as_deref()
                        .is_some_and(|s| contains_unicode_ignore_case(s, needle))
                    || item
                        .message
                        .as_deref()
                        .is_some_and(|s| contains_unicode_ignore_case(s, needle))
                    || item
                        .detail
                        .as_deref()
                        .is_some_and(|s| contains_unicode_ignore_case(s, needle))
                    || item
                        .badge
                        .as_deref()
                        .is_some_and(|s| contains_unicode_ignore_case(s, needle))
            }
        }
    }
}

#[must_use]
pub fn matches_search_query(item: &TaskActivityItem, query: &str) -> bool {
    QueryMatcher::new(query).matches(item)
}

fn contains_ascii_ignore_case(haystack: &str, needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let bytes = haystack.as_bytes();
    if bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn contains_unicode_ignore_case(haystack: &str, lowered_needle: &str) -> bool {
    haystack.contains(lowered_needle) || haystack.to_lowercase().contains(lowered_needle)
}
