use unbound_widgets::ScrollPersistence;

use super::model::{PerfExperimentFlag, PerformanceCenterSection};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerformanceCenterViewState {
    pub selected_section: PerformanceCenterSection,
    pub content_scroll_persistence: ScrollPersistence,
    pub experiment_flags: Vec<PerfExperimentFlag>,
    pub checkup_request_count: u64,
    pub checkup_in_progress: bool,
    pub clear_incidents_count: u64,
    pub incidents_expanded: bool,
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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_experiment_flags(mut self, flags: Vec<PerfExperimentFlag>) -> Self {
        self.experiment_flags = flags;
        self
    }

    #[must_use]
    pub fn with_scroll_persistence(mut self, persistence: ScrollPersistence) -> Self {
        self.content_scroll_persistence = persistence;
        self
    }

    #[must_use]
    pub fn experiment_flag_enabled(&self, id: &str) -> Option<bool> {
        self.experiment_flags
            .iter()
            .find(|flag| flag.id == id)
            .map(|flag| flag.enabled)
    }

    pub fn toggle_experiment_flag(&mut self, id: &str) -> Option<bool> {
        let flag = self
            .experiment_flags
            .iter_mut()
            .find(|flag| flag.id == id)?;
        flag.enabled = !flag.enabled;
        Some(flag.enabled)
    }

    #[must_use]
    pub fn has_modified_experiment_flags(&self) -> bool {
        self.experiment_flags
            .iter()
            .any(|flag| flag.enabled != flag.default_enabled)
    }

    #[must_use]
    pub fn modified_experiment_flag_count(&self) -> usize {
        self.experiment_flags
            .iter()
            .filter(|flag| flag.enabled != flag.default_enabled)
            .count()
    }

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
