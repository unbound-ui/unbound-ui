//! 五步原子布局事务引擎（`Clone → Mutate → Normalize → Validate → Commit`）。
//!
//! 任何一步失败（如归一化后根为空、全局 ID 冲突、权重非法或超嵌套深度上限）均直接丢弃草稿并无副作用回滚，
//! 保证工作区状态始终维持完整结构不变量。

use std::collections::HashSet;

use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ContentId, IdGenerator, NodeId};
use crate::tree::{
    LayoutNode, find_nearest_surviving_group, normalize_tree, validate_tree_and_collect_contents,
};
use crate::undo::{TopologyChangeKind, TopologySnapshot};
use crate::workspace::Workspace;

/// 事务成功提交后的返回结果。
#[derive(Debug, Clone, PartialEq)]
pub struct TransactionCommit {
    /// 本次事务精准产出的内容生命周期事件列表。
    pub events: Vec<WorkspaceLifecycleEvent>,
}

/// 五步原子布局事务（`Clone → Mutate → Normalize → Validate → Commit`）。
pub struct WorkspaceTransaction<'a> {
    workspace: &'a mut Workspace,
    draft_root: LayoutNode,
    draft_ids: IdGenerator,
    draft_focused_group_id: NodeId,
    draft_zoomed_group_id: Option<NodeId>,
    events: Vec<WorkspaceLifecycleEvent>,
    topology_change: Option<TopologyChangeKind>,
    exit_zoom_on_commit: bool,
}

impl<'a> WorkspaceTransaction<'a> {
    /// 步骤 1（`Clone`）：从目标工作区克隆布局树与局部 ID 分配器，开启原子事务。
    pub fn begin(workspace: &'a mut Workspace) -> Self {
        let draft_root = workspace.root.clone();
        let draft_ids = workspace.ids.clone();
        let draft_focused_group_id = workspace.focused_group_id;
        let draft_zoomed_group_id = workspace.zoomed_group_id;
        Self {
            workspace,
            draft_root,
            draft_ids,
            draft_focused_group_id,
            draft_zoomed_group_id,
            events: Vec::new(),
            topology_change: None,
            exit_zoom_on_commit: false,
        }
    }

    /// 步骤 2（`Mutate`）：获取草稿布局树的可变引用以执行拓扑修改。
    pub fn draft_root_mut(&mut self) -> &mut LayoutNode {
        &mut self.draft_root
    }

    /// 获取草稿布局树的只读引用。
    pub fn draft_root(&self) -> &LayoutNode {
        &self.draft_root
    }

    /// 获取事务内局部 ID 分配器的可变引用（若回滚则自动撤销分配）。
    pub fn ids_mut(&mut self) -> &mut IdGenerator {
        &mut self.draft_ids
    }

    /// 以闭包方式同时访问草稿布局树与 ID 分配器，方便执行复合修改。
    pub fn mutate<R, F>(&mut self, f: F) -> R
    where
        F: FnOnce(&mut LayoutNode, &mut IdGenerator) -> R,
    {
        f(&mut self.draft_root, &mut self.draft_ids)
    }

    /// 在事务草稿中指定提交后的期望聚焦标签组。
    pub fn set_focused_group(&mut self, group_id: NodeId) {
        self.draft_focused_group_id = group_id;
    }

    /// 标记本次事务提交时自动退出 Pane Zoom 视图态（用于分屏、停靠等拓扑操作）。
    pub fn mark_exit_zoom(&mut self) {
        self.exit_zoom_on_commit = true;
    }

    /// 标记本次事务属于需要记录到单窗拓扑撤销栈的拓扑变更。
    pub fn record_topology_undo(&mut self, kind: TopologyChangeKind) {
        self.topology_change = Some(kind);
    }

    /// 追加一条待随事务提交产出的生命周期事件。
    pub fn push_event(&mut self, event: WorkspaceLifecycleEvent) {
        self.events.push(event);
    }

    /// 步骤 3–5（`Normalize → Validate → Commit`）：
    /// 依次执行自底向上归一化、全局不变量校验、孤儿内容检测与原子提交；
    /// 任一步失败均直接返回 `Err(WorkspaceError)`，不对原工作区产生任何副作用。
    pub fn commit(mut self) -> Result<TransactionCommit, WorkspaceError> {
        // 步骤 3：Normalize（清理空组、坍缩单子分屏、展平同向子分屏、重归一化权重）。
        let normalized_root = normalize_tree(self.draft_root, &self.workspace.policy)
            .ok_or(WorkspaceError::EmptyRoot)?;

        // 计算提交后的聚焦组：若期望聚焦组被关闭或坍缩，则回落至就近存活兄弟组。
        let new_focused_group_id = find_nearest_surviving_group(
            &self.workspace.root,
            self.draft_focused_group_id,
            &normalized_root,
        )
        .ok_or(WorkspaceError::EmptyRoot)?;

        // 计算提交后的 Pane Zoom 状态：显式要求退出或目标组消失时自动退出 Zoom。
        let new_zoomed_group_id = if self.exit_zoom_on_commit {
            None
        } else {
            self.draft_zoomed_group_id
                .filter(|&zid| normalized_root.find_group(zid).is_some())
        };

        // 步骤 4：Validate（全局 ID 唯一性、权重合法性与和为 1.0、固定区顺序、嵌套深度），
        // 并直接复用校验阶段构建的 `new_content_set`，避免重复遍历布局树。
        let new_content_set =
            validate_tree_and_collect_contents(&normalized_root, &self.workspace.policy)?;

        // 检测未在 Closed / DetachedForTransfer 中显式声明却在归一化后消失的孤儿内容。
        // 仅当存在关闭/摘离事件时按需构建 `accounted_removed`，并直接流式遍历旧树。
        let mut accounted_removed: Option<HashSet<ContentId>> = None;
        for event in &self.events {
            match event {
                WorkspaceLifecycleEvent::Closed { content_ids, .. }
                | WorkspaceLifecycleEvent::DetachedForTransfer { content_ids, .. } => {
                    let set = accounted_removed.get_or_insert_with(HashSet::new);
                    set.extend(content_ids.iter().copied());
                }
                WorkspaceLifecycleEvent::MovedWithinWindow { .. }
                | WorkspaceLifecycleEvent::AttachedFromTransfer { .. }
                | WorkspaceLifecycleEvent::UnpinnedByDrag { .. }
                | WorkspaceLifecycleEvent::PrunedOrphans { .. } => {}
            }
        }
        let mut orphans = Vec::new();
        self.workspace.root.for_each_content_id(&mut |cid| {
            let accounted = accounted_removed
                .as_ref()
                .is_some_and(|set| set.contains(&cid));
            if !new_content_set.contains(&cid) && !accounted {
                orphans.push(cid);
            }
        });
        if !orphans.is_empty() {
            self.events.push(WorkspaceLifecycleEvent::PrunedOrphans {
                content_ids: orphans,
            });
        }

        // 步骤 5：Commit（全部校验通过后才写入主状态与拓扑撤销栈）。
        // 通过 `std::mem::replace` 移动旧根进撤销快照，消除一次整树深拷贝。
        let previous_root = std::mem::replace(&mut self.workspace.root, normalized_root);
        if let Some(kind) = self.topology_change {
            self.workspace.undo_stack.push(TopologySnapshot {
                root: previous_root,
                focused_group_id: self.workspace.focused_group_id,
                kind,
            });
        }
        self.workspace.ids = self.draft_ids;
        self.workspace.focused_group_id = new_focused_group_id;
        self.workspace.zoomed_group_id = new_zoomed_group_id;

        Ok(TransactionCommit {
            events: self.events,
        })
    }
}
