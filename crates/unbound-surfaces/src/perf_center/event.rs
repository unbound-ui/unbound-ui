use super::model::PerformanceCenterSection;
use super::state::PerformanceCenterViewState;

const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5043_0000_0000_0000;

const KIND_SELECT_SECTION: u16 = 0x0001;
const KIND_TOGGLE_EXPERIMENT_FLAG: u16 = 0x0002;
const KIND_RESET_EXPERIMENT_FLAGS: u16 = 0x0003;
const KIND_TRIGGER_CHECKUP: u16 = 0x0004;
const KIND_CLEAR_INCIDENTS: u16 = 0x0005;
const KIND_TOGGLE_INCIDENTS_EXPANDED: u16 = 0x0006;
const KIND_SET_INCIDENTS_FILTER: u16 = 0x0007;
const KIND_TOGGLE_EXPERIMENT_FLAG_ID: u16 = 0x0008;

pub const PERF_CENTER_RESET_FLAGS_KEY: u64 = encode_action_key(KIND_RESET_EXPERIMENT_FLAGS, 0);
pub const PERF_CENTER_TRIGGER_CHECKUP_KEY: u64 = encode_action_key(KIND_TRIGGER_CHECKUP, 0);
pub const PERF_CENTER_CLEAR_INCIDENTS_KEY: u64 = encode_action_key(KIND_CLEAR_INCIDENTS, 0);
pub const PERF_CENTER_TOGGLE_INCIDENTS_KEY: u64 =
    encode_action_key(KIND_TOGGLE_INCIDENTS_EXPANDED, 0);
pub const PERF_CENTER_INCIDENTS_FILTER_ALL_KEY: u64 =
    encode_action_key(KIND_SET_INCIDENTS_FILTER, 0);
pub const PERF_CENTER_INCIDENTS_FILTER_SEVERE_KEY: u64 =
    encode_action_key(KIND_SET_INCIDENTS_FILTER, 1);
pub const PERF_CENTER_SECTION_SWITCHER_KEY: u64 = encode_action_key(KIND_SELECT_SECTION, 0xFFFF);

#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

#[must_use]
pub const fn perf_flag_id_payload(flag_id: &str) -> u32 {
    let bytes = flag_id.as_bytes();
    let mut hash: u32 = 0x811C_9DC5;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PerformanceCenterEvent {
    SelectSection(PerformanceCenterSection),
    ToggleExperimentFlag(String),
    ResetExperimentFlags,
    TriggerCheckup,
    ClearIncidents,
    ToggleIncidentsExpanded,
    SetSevereIncidentsOnly(bool),
}

#[derive(Copy, Clone, Debug, Default)]
pub struct PerformanceCenterActionDecoder;

impl PerformanceCenterActionDecoder {
    #[must_use]
    pub const fn select_section_key(section: PerformanceCenterSection) -> u64 {
        encode_action_key(KIND_SELECT_SECTION, section.index() as u32)
    }

    #[must_use]
    pub const fn experiment_flag_key(flag_index: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_EXPERIMENT_FLAG, flag_index as u32)
    }

    #[must_use]
    pub const fn experiment_flag_id_key(flag_id: &str) -> u64 {
        encode_action_key(
            KIND_TOGGLE_EXPERIMENT_FLAG_ID,
            perf_flag_id_payload(flag_id),
        )
    }

    #[must_use]
    pub fn decode_key(
        key: u64,
        state: &PerformanceCenterViewState,
    ) -> Option<PerformanceCenterEvent> {
        let (kind, payload) = decode_action_key(key)?;
        match kind {
            KIND_SELECT_SECTION => PerformanceCenterSection::from_index(payload as usize)
                .map(PerformanceCenterEvent::SelectSection),
            KIND_TOGGLE_EXPERIMENT_FLAG => state
                .experiment_flags
                .get(payload as usize)
                .map(|flag| PerformanceCenterEvent::ToggleExperimentFlag(flag.id.clone())),
            KIND_TOGGLE_EXPERIMENT_FLAG_ID => {
                let mut matched = None;
                for flag in &state.experiment_flags {
                    if perf_flag_id_payload(&flag.id) == payload {
                        if matched.is_some() {
                            return None;
                        }
                        matched = Some(flag);
                    }
                }
                matched.map(|flag| PerformanceCenterEvent::ToggleExperimentFlag(flag.id.clone()))
            }
            KIND_RESET_EXPERIMENT_FLAGS => Some(PerformanceCenterEvent::ResetExperimentFlags),
            KIND_TRIGGER_CHECKUP => Some(PerformanceCenterEvent::TriggerCheckup),
            KIND_CLEAR_INCIDENTS => Some(PerformanceCenterEvent::ClearIncidents),
            KIND_TOGGLE_INCIDENTS_EXPANDED => Some(PerformanceCenterEvent::ToggleIncidentsExpanded),
            KIND_SET_INCIDENTS_FILTER => match payload {
                0 => Some(PerformanceCenterEvent::SetSevereIncidentsOnly(false)),
                1 => Some(PerformanceCenterEvent::SetSevereIncidentsOnly(true)),
                _ => None,
            },
            _ => None,
        }
    }
}

pub fn apply_performance_center_event(
    state: &mut PerformanceCenterViewState,
    event: &PerformanceCenterEvent,
) -> bool {
    match event {
        PerformanceCenterEvent::SelectSection(section) => {
            if state.selected_section == *section {
                false
            } else {
                state.selected_section = *section;
                true
            }
        }
        PerformanceCenterEvent::ToggleExperimentFlag(flag_id) => {
            state.toggle_experiment_flag(flag_id).is_some()
        }
        PerformanceCenterEvent::ResetExperimentFlags => state.reset_experiment_flags() > 0,
        PerformanceCenterEvent::TriggerCheckup => {
            state.checkup_request_count = state.checkup_request_count.saturating_add(1);
            state.checkup_in_progress = true;
            true
        }
        PerformanceCenterEvent::ClearIncidents => {
            state.clear_incidents_count = state.clear_incidents_count.saturating_add(1);
            true
        }
        PerformanceCenterEvent::ToggleIncidentsExpanded => {
            state.incidents_expanded = !state.incidents_expanded;
            true
        }
        PerformanceCenterEvent::SetSevereIncidentsOnly(only) => {
            if state.severe_incidents_only == *only {
                false
            } else {
                state.severe_incidents_only = *only;
                true
            }
        }
    }
}
