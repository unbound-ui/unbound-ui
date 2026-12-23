//! 性能诊断中心纯内存视图状态（零磁盘 I/O）。

use unbound_widgets::ScrollPersistence;

use super::model::{PerfExperimentFlag, PerformanceCenterSection};

/// 性能诊断中心视图状态。
///
/// 所有字段均为纯内存态：主内容区滚动策略显式声明为 [`ScrollPersistence::Ephemeral`]，
/// 实验开关条目遵守零落盘契约，重置后恢复至各自 `default_enabled`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerformanceCenterViewState {
    /// 当前选中的主分区。
    pub selected_section: PerformanceCenterSection,
    /// 主滚动容器持久化策略（显式声明，避免隐式持久化诊断瞬态）。
    pub content_scroll_persistence: ScrollPersistence,
    /// 宿主注册的纯内存实验开关列表。
    pub experiment_flags: Vec<PerfExperimentFlag>,
    /// 最近一次手动触发体检的计数（纯内存状态，供宿主观察与单测验证）。
    pub checkup_request_count: u64,
    /// 当前是否处于等待宿主完成体检的状态（BG-PC-02）。
    pub checkup_in_progress: bool,
    /// 最近一次清空卡顿记录的计数（纯内存状态，供宿主观察与单测验证）。
    pub clear_incidents_count: u64,
    /// 卡顿/尖峰列表是否已展开全部条目（BG-PC-03）。
    pub incidents_expanded: bool,
    /// 是否仅筛选严重卡顿尖峰（`work_ms > budget_ms * 1.5`，BG-PC-04）。
    pub severe_incidents_only: bool,
}

impl Default for PerformanceCenterViewState {
    fn default() -> Self {
        Self {
            selected_section: PerformanceCenterSection::Overview,
            content_scroll_persistence: ScrollPersistence::Ephemeral,
            experiment_flags: Vec::new(),
            checkup_request_count: 0,
            checkup_in_progress: false,
            clear_incidents_count: 0,
            incidents_expanded: false,
            severe_incidents_only: false,
        }
    }
}

impl PerformanceCenterViewState {
    /// 创建默认视图状态（默认落在 [`PerformanceCenterSection::Overview`]）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 预注册纯内存实验开关列表。
    #[must_use]
    pub fn with_experiment_flags(mut self, flags: Vec<PerfExperimentFlag>) -> Self {
        self.experiment_flags = flags;
        self
    }

    /// 显式覆写主滚动容器的 [`ScrollPersistence`] 策略。
    #[must_use]
    pub fn with_scroll_persistence(mut self, persistence: ScrollPersistence) -> Self {
        self.content_scroll_persistence = persistence;
        self
    }

    /// 返回指定 ID 的实验开关当前值；未注册则返回 `None`。
    #[must_use]
    pub fn experiment_flag_enabled(&self, id: &str) -> Option<bool> {
        self.experiment_flags
            .iter()
            .find(|flag| flag.id == id)
            .map(|flag| flag.enabled)
    }

    /// 切换指定 ID 的纯内存实验开关；若存在则返回切换后的值。
    pub fn toggle_experiment_flag(&mut self, id: &str) -> Option<bool> {
        let flag = self
            .experiment_flags
            .iter_mut()
            .find(|flag| flag.id == id)?;
        flag.enabled = !flag.enabled;
        Some(flag.enabled)
    }

    /// 是否存在偏离 `default_enabled` 的实验开关（用于禁用「重置实验开关」按钮，BG-PC-01）。
    #[must_use]
    pub fn has_modified_experiment_flags(&self) -> bool {
        self.experiment_flags
            .iter()
            .any(|flag| flag.enabled != flag.default_enabled)
    }

    /// 返回偏离 `default_enabled` 的实验开关数量。
    #[must_use]
    pub fn modified_experiment_flag_count(&self) -> usize {
        self.experiment_flags
            .iter()
            .filter(|flag| flag.enabled != flag.default_enabled)
            .count()
    }

    /// 将全部实验开关重置为各自的 `default_enabled`（返回实际发生变化的个数）。
    pub fn reset_experiment_flags(&mut self) -> usize {
        let mut changed = 0usize;
        for flag in &mut self.experiment_flags {
            if flag.enabled != flag.default_enabled {
                flag.reset();
                changed += 1;
            }
        }
        changed
    }
}
