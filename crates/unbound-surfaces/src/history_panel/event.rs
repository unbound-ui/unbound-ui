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
const KIND_TOGGLE_MODE: u16 = 0x0007;
const KIND_LOCATE_CURRENT: u16 = 0x0008;
const KIND_CLEAR_SEARCH: u16 = 0x0009;
const KIND_JUMP_TO: u16 = 0x0010;
const KIND_TOGGLE_GROUP: u16 = 0x0011;
const KIND_JUMP_TO_NODE: u16 = 0x0020;
const KIND_TOGGLE_GROUP_NODE: u16 = 0x0021;

/// 撤销按钮确定性动作键。
pub const HISTORY_UNDO_KEY: u64 = encode_action_key(KIND_UNDO, 0);
/// 重做按钮确定性动作键。
pub const HISTORY_REDO_KEY: u64 = encode_action_key(KIND_REDO, 0);
/// 清空历史按钮确定性动作键。
///
/// **安全提示**：宿主收到 [`HistoryPanelEvent::Clear`] 后应先弹出 `StandardAlertDialog`
/// （`CancelSafe`）确认或提供撤销恢复，避免误清空历史（BG-HP-03）。
pub const HISTORY_CLEAR_KEY: u64 = encode_action_key(KIND_CLEAR, 0);
/// 全部展开按钮确定性动作键。
pub const HISTORY_EXPAND_ALL_KEY: u64 = encode_action_key(KIND_EXPAND_ALL, 0);
/// 全部折叠按钮确定性动作键。
pub const HISTORY_COLLAPSE_ALL_KEY: u64 = encode_action_key(KIND_COLLAPSE_ALL, 0);
/// 悬浮形态关闭按钮确定性动作键。
pub const HISTORY_CLOSE_KEY: u64 = encode_action_key(KIND_CLOSE, 0);
/// 嵌入/悬浮形态切换按钮确定性动作键（BG-HP-04）。
pub const HISTORY_TOGGLE_MODE_KEY: u64 = encode_action_key(KIND_TOGGLE_MODE, 0);
/// 定位当前节点按钮确定性动作键（BG-HP-07）。
pub const HISTORY_LOCATE_CURRENT_KEY: u64 = encode_action_key(KIND_LOCATE_CURRENT, 0);
/// 清空历史搜索词按钮确定性动作键（BG-HP-07）。
pub const HISTORY_CLEAR_SEARCH_KEY: u64 = encode_action_key(KIND_CLEAR_SEARCH, 0);

/// 将稳定 [`HistoryNodeId`] 哈希为 32 位确定性负载（BG-HP-06，避免绑定位置索引 `row_idx`）。
#[must_use]
pub fn history_node_id_payload(node_id: &HistoryNodeId) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in node_id.as_str().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash ^ (hash >> 32)) as u32
}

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
    /// 请求清空历史记录（宿主应先确认或支持撤销，BG-HP-03）。
    Clear,
    /// 切换指定分组节点的展开/折叠状态。
    ToggleGroup(HistoryNodeId),
    /// 展开全部可折叠分组。
    ExpandAll,
    /// 折叠全部已展开分组。
    CollapseAll,
    /// 更新悬浮形态拖拽偏移（将由状态归约器按视口安全区钳制）。
    SetFloatingOffset(FloatingOffset),
    /// 切换嵌入/悬浮形态（BG-HP-04）。
    ToggleMode,
    /// 定位并滚动至当前激活节点（BG-HP-07）。
    LocateCurrent,
    /// 更新搜索过滤关键字（BG-HP-07）。
    SetSearchQuery(String),
    /// 键盘选中指定节点（不直接跳转，回车后触发 `JumpTo`，BG-HP-07）。
    SelectNode(Option<HistoryNodeId>),
    /// 请求关闭悬浮形态历史面板。
    Close,
}

/// 历史面板确定性动作键编解码器。
#[derive(Copy, Clone, Debug, Default)]
pub struct HistoryPanelActionDecoder;

impl HistoryPanelActionDecoder {
    /// 生成展平行索引 `row_idx` 的跳转动作键（兼容保留；新视图请优先使用 [`Self::jump_to_node_key`]）。
    #[must_use]
    pub const fn jump_to_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_JUMP_TO, row_idx as u32)
    }

    /// 生成展平行索引 `row_idx` 的分组折叠/展开动作键（兼容保留；新视图请优先使用 [`Self::toggle_group_node_key`]）。
    #[must_use]
    pub const fn toggle_group_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_GROUP, row_idx as u32)
    }

    /// 生成基于稳定 [`HistoryNodeId`] 哈希的跳转动作键（BG-HP-06）。
    #[must_use]
    pub fn jump_to_node_key(node_id: &HistoryNodeId) -> u64 {
        encode_action_key(KIND_JUMP_TO_NODE, history_node_id_payload(node_id))
    }

    /// 生成基于稳定 [`HistoryNodeId`] 哈希的分组折叠/展开动作键（BG-HP-06）。
    #[must_use]
    pub fn toggle_group_node_key(node_id: &HistoryNodeId) -> u64 {
        encode_action_key(KIND_TOGGLE_GROUP_NODE, history_node_id_payload(node_id))
    }

    /// 生成悬浮形态下按下 `Esc` 键对应的关闭事件（BG-HP-04）。
    ///
    /// 若当前处于 `search_query` 非空态，优先清空搜索词再关闭（遵循全局 Esc 礼让栈）。
    #[must_use]
    pub fn escape_event(state: &HistoryPanelViewState) -> Option<HistoryPanelEvent> {
        if !state.search_query.is_empty() {
            return Some(HistoryPanelEvent::SetSearchQuery(String::new()));
        }
        if state.mode == super::state::HistoryPanelMode::Floating {
            return Some(HistoryPanelEvent::Close);
        }
        None
    }

    /// 将命中的控件节点键解码为强类型 [`HistoryPanelEvent`]。
    ///
    /// - 支持稳定 [`HistoryNodeId`] 哈希键与兼容行索引键；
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
            KIND_TOGGLE_MODE => Some(HistoryPanelEvent::ToggleMode),
            KIND_LOCATE_CURRENT => Some(HistoryPanelEvent::LocateCurrent),
            KIND_CLEAR_SEARCH => Some(HistoryPanelEvent::SetSearchQuery(String::new())),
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
            KIND_JUMP_TO_NODE => {
                let row = find_row_by_payload(rows, payload)?;
                Some(HistoryPanelEvent::JumpTo(row.node_id.clone()))
            }
            KIND_TOGGLE_GROUP_NODE => {
                let row = find_row_by_payload(rows, payload)?;
                if !row.is_group {
                    return None;
                }
                Some(HistoryPanelEvent::ToggleGroup(row.node_id.clone()))
            }
            _ => None,
        }
    }
}

fn find_row_by_payload(rows: &[HistoryFlatRow], payload: u32) -> Option<&HistoryFlatRow> {
    let mut matched = None;
    for row in rows {
        if history_node_id_payload(&row.node_id) == payload {
            if matched.is_some() {
                return None;
            }
            matched = Some(row);
        }
    }
    matched
}

/// 将局部 UI 交互事件归约到 [`HistoryPanelViewState`]。
///
/// 仅处理面板自身视图状态（分组折叠/展开、悬浮偏移钳制、形态切换、搜索与定位）；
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
        HistoryPanelEvent::ToggleMode => {
            let _ = state.toggle_mode();
            true
        }
        HistoryPanelEvent::LocateCurrent => {
            let prev_scroll = state.scroll_offset_y;
            let prev_selected = state.selected_node_id.clone();
            let rows = snapshot.flatten_visible(&state.expanded_ids);
            state.locate_current(snapshot, &rows).is_some()
                && ((state.scroll_offset_y - prev_scroll).abs() > f32::EPSILON
                    || state.selected_node_id != prev_selected)
        }
        HistoryPanelEvent::SetSearchQuery(query) => {
            if state.search_query == *query {
                false
            } else {
                state.search_query.clone_from(query);
                true
            }
        }
        HistoryPanelEvent::SelectNode(node_id) => {
            if state.selected_node_id == *node_id {
                false
            } else {
                state.selected_node_id.clone_from(node_id);
                true
            }
        }
        HistoryPanelEvent::JumpTo(_)
        | HistoryPanelEvent::Undo
        | HistoryPanelEvent::Redo
        | HistoryPanelEvent::Clear
        | HistoryPanelEvent::Close => false,
    }
}

/// 在展平行列表内响应上下键移动选中节点并返回新的节点标识（BG-HP-07）。
#[must_use]
pub fn move_history_selection(
    state: &mut HistoryPanelViewState,
    rows: &[HistoryFlatRow],
    delta: isize,
) -> Option<HistoryNodeId> {
    if rows.is_empty() {
        state.selected_node_id = None;
        return None;
    }
    let next_idx = match state
        .selected_node_id
        .as_ref()
        .and_then(|id| rows.iter().position(|r| &r.node_id == id))
    {
        Some(current_idx) => {
            if delta < 0 {
                current_idx.saturating_sub(delta.unsigned_abs())
            } else {
                current_idx
                    .saturating_add(delta as usize)
                    .min(rows.len() - 1)
            }
        }
        None => {
            if delta < 0 {
                rows.len() - 1
            } else {
                0
            }
        }
    };
    let next_id = rows[next_idx].node_id.clone();
    state.selected_node_id = Some(next_id.clone());
    Some(next_id)
}
