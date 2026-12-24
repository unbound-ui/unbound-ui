//! 性能诊断中心强类型事件、确定性动作键编解码器与纯函数归约器。

use super::model::PerformanceCenterSection;
use super::state::PerformanceCenterViewState;

/// 确定性动作键高 16 位魔数标记（`"PC"`），避免与宿主或其他内置界面碰撞。
const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5043_0000_0000_0000;

/// 动作分类码（位于高 32 位的低 16 位）。
const KIND_SELECT_SECTION: u16 = 0x0001;
const KIND_TOGGLE_EXPERIMENT_FLAG: u16 = 0x0002;
const KIND_RESET_EXPERIMENT_FLAGS: u16 = 0x0003;
const KIND_TRIGGER_CHECKUP: u16 = 0x0004;
const KIND_CLEAR_INCIDENTS: u16 = 0x0005;
const KIND_TOGGLE_INCIDENTS_EXPANDED: u16 = 0x0006;
const KIND_SET_INCIDENTS_FILTER: u16 = 0x0007;
const KIND_TOGGLE_EXPERIMENT_FLAG_ID: u16 = 0x0008;

/// 「重置实验开关」按钮确定性动作键。
pub const PERF_CENTER_RESET_FLAGS_KEY: u64 = encode_action_key(KIND_RESET_EXPERIMENT_FLAGS, 0);
/// 「运行体检」按钮确定性动作键。
pub const PERF_CENTER_TRIGGER_CHECKUP_KEY: u64 = encode_action_key(KIND_TRIGGER_CHECKUP, 0);
/// 「清空卡顿记录」按钮确定性动作键（建议宿主在破坏性清空前二次确认，BG-PC-01）。
pub const PERF_CENTER_CLEAR_INCIDENTS_KEY: u64 = encode_action_key(KIND_CLEAR_INCIDENTS, 0);
/// 「展开/收起全部卡顿记录」按钮确定性动作键（BG-PC-03）。
pub const PERF_CENTER_TOGGLE_INCIDENTS_KEY: u64 =
    encode_action_key(KIND_TOGGLE_INCIDENTS_EXPANDED, 0);
/// 卡顿筛选「全部」按钮确定性动作键（BG-PC-04）。
pub const PERF_CENTER_INCIDENTS_FILTER_ALL_KEY: u64 =
    encode_action_key(KIND_SET_INCIDENTS_FILTER, 0);
/// 卡顿筛选「严重」按钮确定性动作键（BG-PC-04）。
pub const PERF_CENTER_INCIDENTS_FILTER_SEVERE_KEY: u64 =
    encode_action_key(KIND_SET_INCIDENTS_FILTER, 1);
/// 分区切换分段控件容器节点键。
pub const PERF_CENTER_SECTION_SWITCHER_KEY: u64 = encode_action_key(KIND_SELECT_SECTION, 0xFFFF);

/// 将动作分类码与 32 位负载编码为确定性节点动作键。
#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

/// 将实验开关稳定 ID 哈希为 32 位负载（FNV-1a 32 位，避免下标重排导致错位，BG-PC-06）。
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

/// 解码由 [`encode_action_key`] 生成的动作键；魔数不匹配则返回 `None`。
#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

/// 性能诊断中心对外发射的强类型事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PerformanceCenterEvent {
    /// 切换主分区。
    SelectSection(PerformanceCenterSection),
    /// 切换指定 ID 的纯内存实验开关。
    ToggleExperimentFlag(String),
    /// 将全部实验开关重置为默认值。
    ResetExperimentFlags,
    /// 请求宿主运行一次性能体检。
    TriggerCheckup,
    /// 请求宿主清空当前卡顿/尖峰记录。
    ClearIncidents,
    /// 切换卡顿/尖峰列表展开/收起态（BG-PC-03）。
    ToggleIncidentsExpanded,
    /// 设置卡顿/尖峰筛选模式（`true` 表示仅严重条目，BG-PC-04）。
    SetSevereIncidentsOnly(bool),
}

/// 性能诊断中心确定性动作键编解码器。
#[derive(Copy, Clone, Debug, Default)]
pub struct PerformanceCenterActionDecoder;

impl PerformanceCenterActionDecoder {
    /// 生成切换指定主分区的确定性动作键。
    #[must_use]
    pub const fn select_section_key(section: PerformanceCenterSection) -> u64 {
        encode_action_key(KIND_SELECT_SECTION, section.index() as u32)
    }

    /// 生成切换第 `flag_index` 个纯内存实验开关的确定性动作键（保留向后兼容）。
    #[must_use]
    pub const fn experiment_flag_key(flag_index: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_EXPERIMENT_FLAG, flag_index as u32)
    }

    /// 生成基于稳定 `flag_id` 哈希的实验开关确定性动作键（BG-PC-06）。
    #[must_use]
    pub const fn experiment_flag_id_key(flag_id: &str) -> u64 {
        encode_action_key(
            KIND_TOGGLE_EXPERIMENT_FLAG_ID,
            perf_flag_id_payload(flag_id),
        )
    }

    /// 将命中的节点动作键解码为强类型 [`PerformanceCenterEvent`]。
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

/// 纯函数归约器：将 [`PerformanceCenterEvent`] 应用于 [`PerformanceCenterViewState`]。
///
/// 返回 `true` 表示状态已发生变更。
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
