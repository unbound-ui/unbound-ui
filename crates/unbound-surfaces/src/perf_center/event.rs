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

/// 「重置实验开关」按钮确定性动作键。
pub const PERF_CENTER_RESET_FLAGS_KEY: u64 = encode_action_key(KIND_RESET_EXPERIMENT_FLAGS, 0);
/// 「运行体检」按钮确定性动作键。
pub const PERF_CENTER_TRIGGER_CHECKUP_KEY: u64 = encode_action_key(KIND_TRIGGER_CHECKUP, 0);
/// 「清空卡顿记录」按钮确定性动作键。
pub const PERF_CENTER_CLEAR_INCIDENTS_KEY: u64 = encode_action_key(KIND_CLEAR_INCIDENTS, 0);
/// 分区切换分段控件容器节点键。
pub const PERF_CENTER_SECTION_SWITCHER_KEY: u64 = encode_action_key(KIND_SELECT_SECTION, 0xFFFF);

/// 将动作分类码与 32 位负载编码为确定性节点动作键。
#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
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

    /// 生成切换第 `flag_index` 个纯内存实验开关的确定性动作键。
    #[must_use]
    pub const fn experiment_flag_key(flag_index: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_EXPERIMENT_FLAG, flag_index as u32)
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
            KIND_RESET_EXPERIMENT_FLAGS => Some(PerformanceCenterEvent::ResetExperimentFlags),
            KIND_TRIGGER_CHECKUP => Some(PerformanceCenterEvent::TriggerCheckup),
            KIND_CLEAR_INCIDENTS => Some(PerformanceCenterEvent::ClearIncidents),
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
            true
        }
        PerformanceCenterEvent::ClearIncidents => {
            state.clear_incidents_count = state.clear_incidents_count.saturating_add(1);
            true
        }
    }
}
