//! 历史面板强类型事件流、确定性动作键编解码器与纯函数归约器。

use serde::{Deserialize, Serialize};

use super::model::{HistoryFlatRow, HistoryNodeId, HistoryTreeSnapshot};
use super::state::{FloatingOffset, HistoryPanelViewState, ViewportSize};

/// 确定性动作键高 16 位魔数标记（`"HP"`），避免与宿主或其他内置界面碰撞。
const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x4850_0000_0000_0000;

/// 动作分类码（位于高 32 位的低 16 位）。
const KIND_UNDO: u16 = 0x0001;
const KIND_REDO: u16 = 0x0002;
const KIND_CLEAR: u16 = 0x0003;
const KIND_EXPAND_ALL: u16 = 0x0004;
const KIND_COLLAPSE_ALL: u16 = 0x0005;
const KIND_CLOSE: u16 = 0x0006;
const KIND_JUMP_TO: u16 = 0x0010;
const KIND_TOGGLE_GROUP: u16 = 0x0011;

/// 撤销按钮确定性动作键。
pub const HISTORY_UNDO_KEY: u64 = encode_action_key(KIND_UNDO, 0);
/// 重做按钮确定性动作键。
pub const HISTORY_REDO_KEY: u64 = encode_action_key(KIND_REDO, 0);
/// 清空历史按钮确定性动作键。
pub const HISTORY_CLEAR_KEY: u64 = encode_action_key(KIND_CLEAR, 0);
/// 全部展开按钮确定性动作键。
pub const HISTORY_EXPAND_ALL_KEY: u64 = encode_action_key(KIND_EXPAND_ALL, 0);
/// 全部折叠按钮确定性动作键。
pub const HISTORY_COLLAPSE_ALL_KEY: u64 = encode_action_key(KIND_COLLAPSE_ALL, 0);
/// 悬浮形态关闭按钮确定性动作键。
pub const HISTORY_CLOSE_KEY: u64 = encode_action_key(KIND_CLOSE, 0);

/// 将动作分类码与 32 位负载编码为确定性节点动作键。
#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

/// 解码由 [`encode_action_key`] 生成的动作键；魔数不匹配时返回 `None`。
#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

/// 历史面板对外发射的强类型事件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HistoryPanelEvent {
    /// 请求跳转至指定历史节点。
    JumpTo(HistoryNodeId),
    /// 请求执行撤销。
    Undo,
    /// 请求执行重做。
    Redo,
    /// 请求清空历史记录。
    Clear,
    /// 切换指定分组节点的展开/折叠状态。
    ToggleGroup(HistoryNodeId),
    /// 展开全部可折叠分组。
    ExpandAll,
    /// 折叠全部已展开分组。
    CollapseAll,
    /// 更新悬浮形态拖拽偏移（将由状态归约器按视口安全区钳制）。
    SetFloatingOffset(FloatingOffset),
    /// 请求关闭悬浮形态历史面板。
    Close,
}

/// 历史面板确定性动作键编解码器。
#[derive(Copy, Clone, Debug, Default)]
pub struct HistoryPanelActionDecoder;

impl HistoryPanelActionDecoder {
    /// 生成展平行索引 `row_idx` 的跳转动作键。
    #[must_use]
    pub const fn jump_to_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_JUMP_TO, row_idx as u32)
    }

    /// 生成展平行索引 `row_idx` 的分组折叠/展开动作键。
    #[must_use]
    pub const fn toggle_group_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_GROUP, row_idx as u32)
    }

    /// 将命中的控件节点键解码为强类型 [`HistoryPanelEvent`]。
    ///
    /// - 越界行索引、对非分组行触发 `ToggleGroup` 或非历史面板动作键均安全返回 `None`。
    #[must_use]
    pub fn decode(key: u64, rows: &[HistoryFlatRow]) -> Option<HistoryPanelEvent> {
        let (kind, payload) = decode_action_key(key)?;
        match kind {
            KIND_UNDO => Some(HistoryPanelEvent::Undo),
            KIND_REDO => Some(HistoryPanelEvent::Redo),
            KIND_CLEAR => Some(HistoryPanelEvent::Clear),
            KIND_EXPAND_ALL => Some(HistoryPanelEvent::ExpandAll),
            KIND_COLLAPSE_ALL => Some(HistoryPanelEvent::CollapseAll),
            KIND_CLOSE => Some(HistoryPanelEvent::Close),
            KIND_JUMP_TO => {
                let row = rows.get(payload as usize)?;
                Some(HistoryPanelEvent::JumpTo(row.node_id.clone()))
            }
            KIND_TOGGLE_GROUP => {
                let row = rows.get(payload as usize)?;
                if !row.is_group {
                    return None;
                }
                Some(HistoryPanelEvent::ToggleGroup(row.node_id.clone()))
            }
            _ => None,
        }
    }
}

/// 将局部 UI 交互事件归约到 [`HistoryPanelViewState`]。
///
/// 仅处理面板自身视图状态（分组折叠/展开、悬浮偏移钳制）；
/// `JumpTo` / `Undo` / `Redo` / `Clear` / `Close` 由下游宿主负责执行真实变更，
/// 本函数对上述宿主事件安全返回 `false` 且不产生副作用。
pub fn apply_history_panel_event(
    state: &mut HistoryPanelViewState,
    snapshot: &HistoryTreeSnapshot,
    event: &HistoryPanelEvent,
    viewport: ViewportSize,
) -> bool {
    match event {
        HistoryPanelEvent::ToggleGroup(node_id) => {
            let _ = state.toggle_group(node_id);
            true
        }
        HistoryPanelEvent::ExpandAll => state.expand_all(snapshot),
        HistoryPanelEvent::CollapseAll => state.collapse_all(),
        HistoryPanelEvent::SetFloatingOffset(offset) => {
            state.set_floating_offset_clamped(*offset, viewport)
        }
        HistoryPanelEvent::JumpTo(_)
        | HistoryPanelEvent::Undo
        | HistoryPanelEvent::Redo
        | HistoryPanelEvent::Clear
        | HistoryPanelEvent::Close => false,
    }
}
