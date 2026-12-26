use serde::{Deserialize, Serialize};

use super::model::{HistoryFlatRow, HistoryNodeId, HistoryTreeSnapshot};
use super::state::{FloatingOffset, HistoryPanelViewState, ViewportSize};

const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x4850_0000_0000_0000;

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

pub const HISTORY_UNDO_KEY: u64 = encode_action_key(KIND_UNDO, 0);
pub const HISTORY_REDO_KEY: u64 = encode_action_key(KIND_REDO, 0);
pub const HISTORY_CLEAR_KEY: u64 = encode_action_key(KIND_CLEAR, 0);
pub const HISTORY_EXPAND_ALL_KEY: u64 = encode_action_key(KIND_EXPAND_ALL, 0);
pub const HISTORY_COLLAPSE_ALL_KEY: u64 = encode_action_key(KIND_COLLAPSE_ALL, 0);
pub const HISTORY_CLOSE_KEY: u64 = encode_action_key(KIND_CLOSE, 0);
pub const HISTORY_TOGGLE_MODE_KEY: u64 = encode_action_key(KIND_TOGGLE_MODE, 0);
pub const HISTORY_LOCATE_CURRENT_KEY: u64 = encode_action_key(KIND_LOCATE_CURRENT, 0);
pub const HISTORY_CLEAR_SEARCH_KEY: u64 = encode_action_key(KIND_CLEAR_SEARCH, 0);

#[must_use]
pub fn history_node_id_payload(node_id: &HistoryNodeId) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in node_id.as_str().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash ^ (hash >> 32)) as u32
}

#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HistoryPanelEvent {
    JumpTo(HistoryNodeId),
    Undo,
    Redo,
    Clear,
    ToggleGroup(HistoryNodeId),
    ExpandAll,
    CollapseAll,
    SetFloatingOffset(FloatingOffset),
    ToggleMode,
    LocateCurrent,
    SetSearchQuery(String),
    SelectNode(Option<HistoryNodeId>),
    Close,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct HistoryPanelActionDecoder;

impl HistoryPanelActionDecoder {
    #[must_use]
    pub const fn jump_to_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_JUMP_TO, row_idx as u32)
    }

    #[must_use]
    pub const fn toggle_group_key(row_idx: usize) -> u64 {
        encode_action_key(KIND_TOGGLE_GROUP, row_idx as u32)
    }

    #[must_use]
    pub fn jump_to_node_key(node_id: &HistoryNodeId) -> u64 {
        encode_action_key(KIND_JUMP_TO_NODE, history_node_id_payload(node_id))
    }

    #[must_use]
    pub fn toggle_group_node_key(node_id: &HistoryNodeId) -> u64 {
        encode_action_key(KIND_TOGGLE_GROUP_NODE, history_node_id_payload(node_id))
    }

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
            state.locate_current_in_snapshot(snapshot).is_some()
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
