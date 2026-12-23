//! `TopologyUndoStack` 只读历史树投影适配器。
//!
//! 仅复用 `unbound-workspace` 暴露的只读切片访问器
//! [`TopologyUndoStack::undo_entries`] 与 [`TopologyUndoStack::redo_entries`]，
//! 零拷贝修改源撤销栈，不注入时间戳或下游业务枚举。

use unbound_i18n::Locale;
use unbound_workspace::{TopologyChangeKind, TopologySnapshot, TopologyUndoStack};

use crate::i18n::SurfaceStrings;

use super::model::{
    HistoryBadge, HistoryBadgeTone, HistoryNodeId, HistoryNodeProjection, HistoryTreeSnapshot,
};

/// 工作区布局拓扑历史默认域标识。
pub const TOPOLOGY_HISTORY_DOMAIN_ID: &str = "workspace.topology";

/// 将 [`TopologyChangeKind`] 映射为 7 语种本地化标签。
#[must_use]
const fn change_kind_label(kind: TopologyChangeKind, strings: &SurfaceStrings) -> &'static str {
    match kind {
        TopologyChangeKind::Split => strings.history_panel_kind_split,
        TopologyChangeKind::Merge => strings.history_panel_kind_merge,
        TopologyChangeKind::DockWithinWindow => strings.history_panel_kind_dock,
        TopologyChangeKind::ResizeCommit => strings.history_panel_kind_resize,
    }
}

/// 将单条拓扑快照转换为域名无关的 [`HistoryNodeProjection`]。
#[must_use]
fn project_snapshot_entry(
    node_id: HistoryNodeId,
    snapshot: &TopologySnapshot,
    strings: &SurfaceStrings,
    is_active: bool,
    is_redo: bool,
) -> HistoryNodeProjection {
    let mut node = HistoryNodeProjection::new(node_id, change_kind_label(snapshot.kind, strings))
        .with_scope_tag(format!("#{}", snapshot.focused_group_id.raw()))
        .with_active(is_active)
        .with_redo(is_redo);

    if is_active {
        node = node.with_badge(HistoryBadge::primary(strings.history_panel_badge_active));
    } else if is_redo {
        node = node.with_badge(HistoryBadge::new(
            strings.history_panel_badge_redo,
            HistoryBadgeTone::Neutral,
        ));
    }

    node
}

/// 将 [`TopologyUndoStack`] 只读适配为域名无关的 [`HistoryTreeSnapshot`]。
///
/// 排序约定：
/// - `undo_entries()` 保持从最旧到最新的入栈顺序，末项标记为当前激活节点；
/// - `redo_entries()` 在源栈中按撤销压入顺序存储（最先撤销的在首、最近撤销的在末），
///   投影时按逆序紧跟在激活节点之后，使时间线从最旧一路延伸到最远的重做步骤。
#[must_use]
pub fn topology_undo_to_history_snapshot(
    stack: &TopologyUndoStack,
    locale: Locale,
    domain_id: impl Into<String>,
    dataset_epoch: u64,
) -> HistoryTreeSnapshot {
    let strings = SurfaceStrings::for_locale(locale);
    let undo_slice = stack.undo_entries();
    let redo_slice = stack.redo_entries();
    let mut roots = Vec::with_capacity(undo_slice.len() + redo_slice.len());
    let mut active_id = None;

    for (idx, snapshot) in undo_slice.iter().enumerate() {
        let is_active = idx + 1 == undo_slice.len();
        let node_id = HistoryNodeId::new(format!("undo:{idx}"));
        if is_active {
            active_id = Some(node_id.clone());
        }
        roots.push(project_snapshot_entry(
            node_id, snapshot, &strings, is_active, false,
        ));
    }

    for (offset, snapshot) in redo_slice.iter().rev().enumerate() {
        let node_id = HistoryNodeId::new(format!("redo:{offset}"));
        roots.push(project_snapshot_entry(
            node_id, snapshot, &strings, false, true,
        ));
    }

    HistoryTreeSnapshot::new(roots)
        .with_domain_id(domain_id)
        .with_active_id(active_id)
        .with_counts(undo_slice.len(), redo_slice.len())
        .with_dataset_epoch(dataset_epoch)
}
