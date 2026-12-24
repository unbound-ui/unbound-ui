//! 多屏会话持久化、主窗关闭策略与损坏单页容错恢复。
//!
//! 负责进程级多窗口会话快照（`WorkspaceSessionSnapshot`）的版本管理、
//! 多显示器工作区防失踪几何钳制（支持负坐标辅屏），以及单页业务载荷损坏时的
//! 容错跳过与布局树自动归一化（`normalize_tree`）。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::history::{ClosedTabHistory, PersistedClosedHistory};
use crate::id::{ContentId, NodeId, WindowId};
use crate::policy::WorkspacePolicy;
use crate::tree::{LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabSlot, TabSlotKind, normalize_tree};
use crate::workspace::Workspace;

/// 当前支持的工作区会话快照协议版本号。
pub const WORKSPACE_SESSION_SCHEMA_VERSION: u32 = 1;

/// 标题栏在工作区内至少需要保持可见的水平宽度（单位：像素/逻辑点）。
pub const MIN_VISIBLE_TITLEBAR_WIDTH: i32 = 120;

/// 标题栏在工作区内至少需要保持可见的垂直高度（单位：像素/逻辑点）。
pub const MIN_VISIBLE_TITLEBAR_HEIGHT: i32 = 32;

/// 窗口几何尺寸非正时的兜底宽度。
const FALLBACK_WINDOW_WIDTH: i32 = 800;

/// 窗口几何尺寸非正时的兜底高度。
const FALLBACK_WINDOW_HEIGHT: i32 = 600;

/// 主窗口关闭时的进程级行为策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PrimaryClosePolicy {
    /// 主窗口关闭时退出应用或整体最小化至托盘并隐藏全部窗口（默认）。
    #[default]
    ExitOrTrayAllWindows,
    /// 主窗口关闭时将存活的副窗口晋升为新的主窗口。
    PromoteSecondary,
}

/// 显示器工作区或窗口矩形区域（支持负坐标辅屏）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkAreaRect {
    /// 左上角 X 坐标（辅屏位于主屏左侧时可为负数）。
    pub x: i32,
    /// 左上角 Y 坐标（辅屏位于主屏上方时可为负数）。
    pub y: i32,
    /// 矩形宽度。
    pub width: i32,
    /// 矩形高度。
    pub height: i32,
}

impl WorkAreaRect {
    /// 构造一个工作区矩形。
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 返回矩形右边界（使用 `i64` 避免极值坐标相加溢出）。
    pub const fn right(self) -> i64 {
        (self.x as i64) + (self.width as i64)
    }

    /// 返回矩形底边界（使用 `i64` 避免极值坐标相加溢出）。
    pub const fn bottom(self) -> i64 {
        (self.y as i64) + (self.height as i64)
    }

    /// 判断矩形是否具有合法的正宽度与正高度。
    pub const fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }

    /// 计算与另一矩形的水平重叠长度（无重叠时返回 `0`）。
    pub fn overlap_width(self, other: Self) -> i64 {
        if !self.is_valid() || !other.is_valid() {
            return 0;
        }
        let left = i64::from(self.x).max(i64::from(other.x));
        let right = self.right().min(other.right());
        (right - left).max(0)
    }

    /// 计算与另一矩形的垂直重叠长度（无重叠时返回 `0`）。
    pub fn overlap_height(self, other: Self) -> i64 {
        if !self.is_valid() || !other.is_valid() {
            return 0;
        }
        let top = i64::from(self.y).max(i64::from(other.y));
        let bottom = self.bottom().min(other.bottom());
        (bottom - top).max(0)
    }

    /// 计算与另一矩形的交集面积（无交集时返回 `0`）。
    pub fn intersection_area(self, other: Self) -> i64 {
        self.overlap_width(other)
            .saturating_mul(self.overlap_height(other))
    }
}

/// 顶层窗口的持久化几何快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometrySnapshot {
    /// 窗口处于常规态（非最大化）时的边界矩形。
    pub normal_bounds: WorkAreaRect,
    /// 窗口是否处于最大化状态。
    pub is_maximized: bool,
    /// 窗口是否处于置顶状态。
    pub is_pinned: bool,
    /// 窗口所在显示器的可选逻辑标识。
    pub monitor_id: Option<String>,
}

/// 多屏防失踪几何钳制。
///
/// 规则如下：
/// 1. 若 `monitors` 中无有效工作区，原样返回 `geometry`；
/// 2. 约定 `monitors` 中首个有效工作区为主屏工作区；
/// 3. 若窗口的常规边界标题栏区域在任意可见显示器工作区中具有足够可见交集
///    （标题栏顶部未超出该屏上沿，水平交集至少覆盖 `min(width, 120)`，垂直交集至少覆盖 `min(height, 32)`），
///    则保持原位置与尺寸不变（完整兼容负坐标辅屏）；
/// 4. 若窗口落于所有工作区之外（例如外接显示器已拔出）或标题栏不可拖动，
///    则优先钳制至与主体交集面积最大的可见显示器；若与所有显示器均无交集，则自动拉回主屏工作区，
///    同时保护窗口尺寸不超过目标屏工作区范围。
pub fn clamp_window_to_work_areas(
    geometry: &WindowGeometrySnapshot,
    monitors: &[WorkAreaRect],
) -> WindowGeometrySnapshot {
    let Some(primary_monitor) = monitors.iter().copied().find(|rect| rect.is_valid()) else {
        return geometry.clone();
    };

    let mut bounds = geometry.normal_bounds;
    if bounds.width <= 0 {
        bounds.width = FALLBACK_WINDOW_WIDTH;
    }
    if bounds.height <= 0 {
        bounds.height = FALLBACK_WINDOW_HEIGHT;
    }

    if has_sufficient_titlebar_visibility(bounds, monitors) {
        return WindowGeometrySnapshot {
            normal_bounds: bounds,
            is_maximized: geometry.is_maximized,
            is_pinned: geometry.is_pinned,
            monitor_id: geometry.monitor_id.clone(),
        };
    }

    // 优先选择与窗口主体交集面积最大的可见显示器；若全部无交集（如外接屏拔出），拉回主屏（首个有效显示器）。
    let mut best_target = primary_monitor;
    let mut best_area: i64 = 0;
    for &mon in monitors {
        if !mon.is_valid() {
            continue;
        }
        let area = bounds.intersection_area(mon);
        if area > best_area {
            best_area = area;
            best_target = mon;
        }
    }

    let clamped_bounds = clamp_rect_into_monitor(bounds, best_target);

    WindowGeometrySnapshot {
        normal_bounds: clamped_bounds,
        is_maximized: geometry.is_maximized,
        is_pinned: geometry.is_pinned,
        monitor_id: geometry.monitor_id.clone(),
    }
}

/// 判断窗口标题栏区域是否在任意可见显示器工作区内具备足够的可见交集。
fn has_sufficient_titlebar_visibility(bounds: WorkAreaRect, monitors: &[WorkAreaRect]) -> bool {
    let titlebar_height = bounds.height.min(MIN_VISIBLE_TITLEBAR_HEIGHT);
    let min_visible_width = i64::from(bounds.width.min(MIN_VISIBLE_TITLEBAR_WIDTH));
    let min_visible_height = i64::from(titlebar_height);

    let titlebar_rect = WorkAreaRect::new(bounds.x, bounds.y, bounds.width, titlebar_height);

    monitors
        .iter()
        .copied()
        .filter(|rect| rect.is_valid())
        .any(|mon| {
            let top_within_monitor =
                i64::from(bounds.y) >= i64::from(mon.y) && i64::from(bounds.y) < mon.bottom();
            top_within_monitor
                && titlebar_rect.overlap_width(mon) >= min_visible_width
                && titlebar_rect.overlap_height(mon) >= min_visible_height
        })
}

/// 将矩形尺寸与位置钳制进目标显示器工作区内部。
fn clamp_rect_into_monitor(bounds: WorkAreaRect, target: WorkAreaRect) -> WorkAreaRect {
    let clamped_width = bounds.width.clamp(1, target.width);
    let clamped_height = bounds.height.clamp(1, target.height);

    let max_x = (i64::from(target.x) + i64::from(target.width) - i64::from(clamped_width))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let max_y = (i64::from(target.y) + i64::from(target.height) - i64::from(clamped_height))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;

    let clamped_x = bounds.x.clamp(target.x, max_x);
    let clamped_y = bounds.y.clamp(target.y, max_y);

    WorkAreaRect::new(clamped_x, clamped_y, clamped_width, clamped_height)
}

/// 单个窗口的持久化会话快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowSessionSnapshot {
    /// 窗口唯一标识。
    pub window_id: WindowId,
    /// 窗口几何快照。
    pub geometry: WindowGeometrySnapshot,
    /// 窗口布局树根节点。
    pub root: LayoutNode,
    /// 关闭前聚焦的标签组标识。
    pub focused_group_id: NodeId,
    /// 关闭前处于 Pane Zoom 状态的标签组标识（若有）。
    pub zoomed_group_id: Option<NodeId>,
}

impl WindowSessionSnapshot {
    /// 从存活的 `Workspace` 与当前窗口几何快照构造窗口会话快照。
    pub fn from_workspace(workspace: &Workspace, geometry: WindowGeometrySnapshot) -> Self {
        Self {
            window_id: workspace.window_id(),
            geometry,
            root: workspace.root().clone(),
            focused_group_id: workspace.focused_group_id(),
            zoomed_group_id: workspace.zoomed_group_id(),
        }
    }
}

/// 进程级完整工作区会话快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSessionSnapshot {
    /// 快照结构协议版本号。
    pub schema_version: u32,
    /// 主窗口关闭策略。
    pub primary_close_policy: PrimaryClosePolicy,
    /// 主窗口会话快照。
    pub primary_window: WindowSessionSnapshot,
    /// 全部副窗口会话快照。
    pub secondary_windows: Vec<WindowSessionSnapshot>,
    /// 经过隐私过滤的进程级关闭历史快照。
    pub closed_history: PersistedClosedHistory,
    /// 每页透明业务载荷映射（键为 `ContentId`，值为不透明序列化字符串）。
    pub page_payloads: BTreeMap<ContentId, String>,
}

impl WorkspaceSessionSnapshot {
    /// 使用当前默认协议版本号构造工作区会话快照。
    pub fn new(
        primary_close_policy: PrimaryClosePolicy,
        primary_window: WindowSessionSnapshot,
        secondary_windows: Vec<WindowSessionSnapshot>,
        closed_history: &ClosedTabHistory,
        page_payloads: BTreeMap<ContentId, String>,
    ) -> Self {
        Self {
            schema_version: WORKSPACE_SESSION_SCHEMA_VERSION,
            primary_close_policy,
            primary_window,
            secondary_windows,
            closed_history: closed_history.to_persisted_snapshot(),
            page_payloads,
        }
    }
}

/// 容错恢复过程中被跳过的损坏页面记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCorruptedPage {
    /// 所属窗口标识。
    pub window_id: WindowId,
    /// 被跳过页面的内容标识。
    pub content_id: ContentId,
    /// 校验失败或损坏原因。
    pub reason: String,
}

/// 单个窗口恢复后的运行时结果。
#[derive(Debug, Clone, PartialEq)]
pub struct RestoredWindowSession {
    /// 窗口唯一标识。
    pub window_id: WindowId,
    /// 是否为主窗口。
    pub is_main_window: bool,
    /// 经归一化与不变量校验后的工作区状态机。
    pub workspace: Workspace,
    /// 经多屏防失踪钳制后的窗口几何快照。
    pub geometry: WindowGeometrySnapshot,
    /// 该窗口存活页面对应的透明业务载荷。
    pub payloads: BTreeMap<ContentId, String>,
}

/// 进程级工作区会话容错恢复的完整输出。
#[derive(Debug, Clone, PartialEq)]
pub struct RestoredWorkspaceSession {
    /// 恢复后的主窗口关闭策略。
    pub primary_close_policy: PrimaryClosePolicy,
    /// 恢复后的主窗口。
    pub primary_window: RestoredWindowSession,
    /// 恢复后的全部存活副窗口。
    pub secondary_windows: Vec<RestoredWindowSession>,
    /// 恢复后的进程级关闭历史栈。
    pub closed_history: ClosedTabHistory,
    /// 恢复期间因载荷损坏或校验拒绝而被跳过的单页列表。
    pub skipped_pages: Vec<SkippedCorruptedPage>,
    /// 因全部页面损坏导致归一化为空而被跳过重建的副窗口列表。
    pub dropped_secondary_windows: Vec<WindowId>,
}

/// 工作区会话恢复阶段的结构化错误。
#[derive(Debug, Clone, PartialEq)]
pub enum SessionRestoreError {
    /// 快照协议版本号不受当前引擎支持。
    UnsupportedSchemaVersion {
        /// 快照中记录的版本号。
        found: u32,
        /// 当前支持的协议版本号。
        supported: u32,
    },
    /// 主窗口在跳过损坏页面并归一化后不存在任何可恢复页面。
    PrimaryWindowEmpty,
    /// 指定窗口在过滤并归一化后仍违反工作区布局不变量。
    InvalidLayout {
        /// 出错的窗口标识。
        window_id: WindowId,
        /// 底层工作区校验错误。
        error: WorkspaceError,
    },
}

impl fmt::Display for SessionRestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSchemaVersion { found, supported } => {
                write!(
                    f,
                    "unsupported workspace session schema version {found}, expected {supported}"
                )
            }
            Self::PrimaryWindowEmpty => {
                write!(
                    f,
                    "primary window has no valid pages left after tolerant recovery"
                )
            }
            Self::InvalidLayout { window_id, error } => {
                write!(
                    f,
                    "restored layout validation failed for {window_id}: {error}"
                )
            }
        }
    }
}

impl std::error::Error for SessionRestoreError {}

/// 对持久化工作区会话执行容错恢复。
///
/// 流程如下：
/// 1. 校验 `snapshot.schema_version` 是否匹配 `WORKSPACE_SESSION_SCHEMA_VERSION`；
/// 2. 逐窗扫描布局树中的每个页面 `ContentId`，调用 `validate_payload` 校验透明业务载荷；
/// 3. 单页载荷损坏或回调返回 `Err(reason)` 时仅跳过该单页并记录至 `skipped_pages`，
///    随后触发 `normalize_tree` 自动坍缩空标签组与单子分屏，绝不导致整个会话恢复崩溃；
/// 4. 对每个恢复窗口的几何边界执行 `clamp_window_to_work_areas` 多屏防失踪钳制；
/// 5. 若某副窗口所有页面均损坏而归一化为空，则将其记录至 `dropped_secondary_windows` 并继续恢复其余窗口；
/// 6. 恢复进程级关闭历史栈（自动按 `policy.closed_history_limit` 限制容量）。
pub fn restore_session_tolerant<F>(
    snapshot: &WorkspaceSessionSnapshot,
    monitors: &[WorkAreaRect],
    policy: &WorkspacePolicy,
    mut validate_payload: F,
) -> Result<RestoredWorkspaceSession, SessionRestoreError>
where
    F: FnMut(ContentId, Option<&str>) -> Result<(), String>,
{
    if snapshot.schema_version != WORKSPACE_SESSION_SCHEMA_VERSION {
        return Err(SessionRestoreError::UnsupportedSchemaVersion {
            found: snapshot.schema_version,
            supported: WORKSPACE_SESSION_SCHEMA_VERSION,
        });
    }

    let mut skipped_pages = Vec::new();
    let mut dropped_secondary_windows = Vec::new();

    let primary_window = restore_single_window(
        &snapshot.primary_window,
        true,
        &snapshot.page_payloads,
        monitors,
        policy,
        &mut validate_payload,
        &mut skipped_pages,
    )?
    .ok_or(SessionRestoreError::PrimaryWindowEmpty)?;

    let mut secondary_windows = Vec::with_capacity(snapshot.secondary_windows.len());
    for secondary in &snapshot.secondary_windows {
        match restore_single_window(
            secondary,
            false,
            &snapshot.page_payloads,
            monitors,
            policy,
            &mut validate_payload,
            &mut skipped_pages,
        )? {
            Some(restored) => secondary_windows.push(restored),
            None => dropped_secondary_windows.push(secondary.window_id),
        }
    }

    let closed_history = ClosedTabHistory::from_persisted_snapshot(
        &snapshot.closed_history,
        policy.closed_history_limit,
    );

    Ok(RestoredWorkspaceSession {
        primary_close_policy: snapshot.primary_close_policy,
        primary_window,
        secondary_windows,
        closed_history,
        skipped_pages,
        dropped_secondary_windows,
    })
}

/// 恢复单个窗口；若该窗口所有页面均损坏导致归一化为空树，则返回 `Ok(None)`。
fn restore_single_window<F>(
    window_snapshot: &WindowSessionSnapshot,
    is_main_window: bool,
    all_payloads: &BTreeMap<ContentId, String>,
    monitors: &[WorkAreaRect],
    policy: &WorkspacePolicy,
    validate_payload: &mut F,
    skipped_pages: &mut Vec<SkippedCorruptedPage>,
) -> Result<Option<RestoredWindowSession>, SessionRestoreError>
where
    F: FnMut(ContentId, Option<&str>) -> Result<(), String>,
{
    let mut kept_payloads = BTreeMap::new();
    let window_id = window_snapshot.window_id;

    let pruned = prune_layout_slots(window_snapshot.root.clone(), &mut |content_id| {
        let payload = all_payloads.get(&content_id).map(String::as_str);
        match validate_payload(content_id, payload) {
            Ok(()) => {
                if let Some(raw) = payload {
                    kept_payloads.insert(content_id, raw.to_owned());
                }
                false
            }
            Err(reason) => {
                skipped_pages.push(SkippedCorruptedPage {
                    window_id,
                    content_id,
                    reason,
                });
                true
            }
        }
    });

    let Some(pruned_root) = pruned else {
        return Ok(None);
    };
    let Some(normalized_root) = normalize_tree(pruned_root, policy) else {
        return Ok(None);
    };

    let mut workspace =
        Workspace::from_tree(window_id, is_main_window, normalized_root, policy.clone())
            .map_err(|error| SessionRestoreError::InvalidLayout { window_id, error })?;

    // 尽力恢复原聚焦窗格与 Pane Zoom 状态；若原组已坍缩则保留 `from_tree` 自动选定的存活窗格。
    let _ = workspace.focus_group(window_snapshot.focused_group_id);
    if let Some(zoomed_id) = window_snapshot.zoomed_group_id {
        let _ = workspace.toggle_zoom(Some(zoomed_id));
    }

    let clamped_geometry = clamp_window_to_work_areas(&window_snapshot.geometry, monitors);

    Ok(Some(RestoredWindowSession {
        window_id,
        is_main_window,
        workspace,
        geometry: clamped_geometry,
        payloads: kept_payloads,
    }))
}

/// 递归过滤布局树中满足 `should_remove(content_id)` 条件的页面槽位。
pub(crate) fn prune_layout_slots(
    node: LayoutNode,
    should_remove: &mut impl FnMut(ContentId) -> bool,
) -> Option<LayoutNode> {
    prune_layout_slots_inner(node, should_remove, 0)
}

fn prune_layout_slots_inner(
    node: LayoutNode,
    should_remove: &mut impl FnMut(ContentId) -> bool,
    depth: usize,
) -> Option<LayoutNode> {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return None;
    }
    match node {
        LayoutNode::TabGroup(mut group) => {
            let mut kept_slots = Vec::with_capacity(group.slots.len());
            for slot in group.slots.drain(..) {
                match slot.kind {
                    TabSlotKind::Page(cid) => {
                        if !should_remove(cid) {
                            kept_slots.push(slot);
                        }
                    }
                    TabSlotKind::Nested(sub) => {
                        if let Some(pruned_sub) =
                            prune_layout_slots_inner(*sub, should_remove, depth + 1)
                        {
                            kept_slots.push(TabSlot {
                                id: slot.id,
                                pinned: slot.pinned,
                                custom_title: slot.custom_title,
                                color_group_id: slot.color_group_id,
                                kind: TabSlotKind::Nested(Box::new(pruned_sub)),
                            });
                        }
                    }
                }
            }

            if kept_slots.is_empty() {
                return None;
            }

            group.slots = kept_slots;
            let active_valid = group
                .active_slot
                .is_some_and(|sid| group.slots.iter().any(|s| s.id == sid));
            if !active_valid {
                group.active_slot = group.slots.first().map(|s| s.id);
            }
            Some(LayoutNode::TabGroup(group))
        }
        LayoutNode::Split(mut split) => {
            let mut kept_children = Vec::with_capacity(split.children.len());
            let mut kept_weights = Vec::with_capacity(split.weights.len());

            for (idx, child) in split.children.into_iter().enumerate() {
                let weight = split.weights.get(idx).copied().unwrap_or(1.0);
                if let Some(pruned_child) =
                    prune_layout_slots_inner(child, should_remove, depth + 1)
                {
                    kept_children.push(pruned_child);
                    kept_weights.push(weight);
                }
            }

            if kept_children.is_empty() {
                return None;
            }

            split.children = kept_children;
            split.weights = kept_weights;
            Some(LayoutNode::Split(split))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{ClosedTabCapturePolicy, ClosedTabPayload, RestoreAnchor};
    use crate::id::SlotId;
    use crate::tree::{SplitNode, SplitOrientation, TabGroupNode};

    fn make_geometry(x: i32, y: i32, width: i32, height: i32) -> WindowGeometrySnapshot {
        WindowGeometrySnapshot {
            normal_bounds: WorkAreaRect::new(x, y, width, height),
            is_maximized: false,
            is_pinned: false,
            monitor_id: Some("display-1".to_owned()),
        }
    }

    fn make_split_tree() -> LayoutNode {
        let left = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(2),
            vec![
                TabSlot::page(SlotId::new(1), ContentId::new(101)),
                TabSlot::page(SlotId::new(2), ContentId::new(102)),
            ],
        ));
        let right = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(3),
            vec![TabSlot::page(SlotId::new(3), ContentId::new(103))],
        ));
        LayoutNode::Split(SplitNode::new_equal(
            NodeId::new(1),
            SplitOrientation::Horizontal,
            vec![left, right],
        ))
    }

    #[test]
    fn primary_close_policy_defaults_to_exit_or_tray() {
        assert_eq!(
            PrimaryClosePolicy::default(),
            PrimaryClosePolicy::ExitOrTrayAllWindows
        );
    }

    #[test]
    fn clamp_preserves_window_on_negative_coordinate_secondary_monitor() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let left_monitor = WorkAreaRect::new(-1920, 0, 1920, 1080);
        let geom = make_geometry(-1600, 120, 1200, 800);

        let clamped = clamp_window_to_work_areas(&geom, &[primary, left_monitor]);
        assert_eq!(clamped.normal_bounds, geom.normal_bounds);
    }

    #[test]
    fn clamp_pulls_unplugged_monitor_window_back_to_primary_and_caps_size() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        // 模拟原本位于右侧 4K 外接屏的超大窗口，拔屏后仅剩主屏。
        let geom = make_geometry(2400, 100, 2560, 1440);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(0, 0, 1920, 1080));
    }

    #[test]
    fn clamp_pulls_negative_unplugged_monitor_window_back_to_primary() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        // 原位于左侧负坐标辅屏，拔屏后落于主屏之外。
        let geom = make_geometry(-1400, 80, 1000, 700);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(0, 80, 1000, 700));
    }

    #[test]
    fn clamp_fixes_window_whose_titlebar_is_off_top_edge() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let geom = make_geometry(200, -60, 900, 600);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(200, 0, 900, 600));
    }

    #[test]
    fn restore_session_tolerant_skips_corrupted_page_and_normalizes_split() {
        let policy = WorkspacePolicy::default();
        let primary_monitor = WorkAreaRect::new(0, 0, 1920, 1080);

        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(2500, 50, 1280, 720),
            root: make_split_tree(),
            focused_group_id: NodeId::new(3),
            zoomed_group_id: None,
        };

        let mut history = ClosedTabHistory::default();
        history.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(901),
                title: "Notes".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: Some("state-ok".to_owned()),
                persistable: true,
            },
            RestoreAnchor {
                window_id: WindowId::new(1),
                group_id: NodeId::new(2),
                tab_index: 0,
            },
            ClosedTabCapturePolicy::normal(),
            1_700_000_000_000,
        );
        history.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(902),
                title: "Secret".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: Some("secret-token".to_owned()),
                persistable: false,
            },
            RestoreAnchor {
                window_id: WindowId::new(1),
                group_id: NodeId::new(2),
                tab_index: 1,
            },
            ClosedTabCapturePolicy::ephemeral(),
            1_700_000_001_000,
        );

        let mut payloads = BTreeMap::new();
        payloads.insert(ContentId::new(101), "{\"kind\":\"editor\"}".to_owned());
        payloads.insert(ContentId::new(102), "{\"kind\":\"terminal\"}".to_owned());
        payloads.insert(ContentId::new(103), "CORRUPTED_JSON".to_owned());

        let snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::PromoteSecondary,
            primary_win,
            Vec::new(),
            &history,
            payloads,
        );

        // 验证可完整经过 JSON 往返序列化。
        let json = serde_json::to_string(&snapshot).expect("serialize session snapshot");
        let decoded: WorkspaceSessionSnapshot =
            serde_json::from_str(&json).expect("deserialize session snapshot");

        let restored = restore_session_tolerant(
            &decoded,
            &[primary_monitor],
            &policy,
            |_cid, raw| match raw {
                Some(text) if text.starts_with('{') => Ok(()),
                _ => Err("invalid json payload".to_owned()),
            },
        )
        .expect("tolerant restore should succeed");

        // 损坏页 103 被跳过，右侧窗格清空后原 Split 应被 normalize_tree 坍缩为单一左窗格。
        assert_eq!(restored.skipped_pages.len(), 1);
        assert_eq!(restored.skipped_pages[0].content_id, ContentId::new(103));
        assert!(matches!(
            restored.primary_window.workspace.root(),
            LayoutNode::TabGroup(group) if group.id == NodeId::new(2) && group.slots.len() == 2
        ));
        // 原聚焦组 3 已坍缩，应自动回落到存活组 2。
        assert_eq!(
            restored.primary_window.workspace.focused_group_id(),
            NodeId::new(2)
        );
        // 拔屏窗口应已拉回主屏。
        assert_eq!(
            restored.primary_window.geometry.normal_bounds,
            WorkAreaRect::new(640, 50, 1280, 720)
        );
        // 隐私历史记录不应落盘，恢复后仅剩 1 条可持久化记录。
        assert_eq!(restored.closed_history.len(), 1);
        assert_eq!(
            restored.primary_close_policy,
            PrimaryClosePolicy::PromoteSecondary
        );
    }

    #[test]
    fn restore_session_tolerant_rejects_unsupported_schema_version() {
        let policy = WorkspacePolicy::default();
        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(0, 0, 1200, 800),
            root: make_split_tree(),
            focused_group_id: NodeId::new(2),
            zoomed_group_id: None,
        };
        let mut snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::ExitOrTrayAllWindows,
            primary_win,
            Vec::new(),
            &ClosedTabHistory::default(),
            BTreeMap::new(),
        );
        snapshot.schema_version = 999;

        let err = restore_session_tolerant(&snapshot, &[], &policy, |_, _| Ok(()))
            .expect_err("future schema version must fail");
        assert_eq!(
            err,
            SessionRestoreError::UnsupportedSchemaVersion {
                found: 999,
                supported: WORKSPACE_SESSION_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn restore_session_tolerant_drops_fully_corrupted_secondary_window() {
        let policy = WorkspacePolicy::default();
        let primary_monitor = WorkAreaRect::new(0, 0, 1920, 1080);

        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(100, 100, 1000, 700),
            root: LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(1),
                vec![TabSlot::page(SlotId::new(1), ContentId::new(1))],
            )),
            focused_group_id: NodeId::new(1),
            zoomed_group_id: None,
        };
        let broken_secondary = WindowSessionSnapshot {
            window_id: WindowId::new(2),
            geometry: make_geometry(200, 200, 800, 600),
            root: LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(10),
                vec![TabSlot::page(SlotId::new(10), ContentId::new(2))],
            )),
            focused_group_id: NodeId::new(10),
            zoomed_group_id: None,
        };

        let mut payloads = BTreeMap::new();
        payloads.insert(ContentId::new(1), "ok".to_owned());
        payloads.insert(ContentId::new(2), "bad".to_owned());

        let snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::ExitOrTrayAllWindows,
            primary_win,
            vec![broken_secondary],
            &ClosedTabHistory::default(),
            payloads,
        );

        let restored = restore_session_tolerant(
            &snapshot,
            &[primary_monitor],
            &policy,
            |_cid, raw| match raw {
                Some("ok") => Ok(()),
                _ => Err("corrupted secondary page".to_owned()),
            },
        )
        .expect("broken secondary window should not crash primary restore");

        assert!(restored.secondary_windows.is_empty());
        assert_eq!(restored.dropped_secondary_windows, vec![WindowId::new(2)]);
        assert_eq!(restored.skipped_pages.len(), 1);
        assert_eq!(restored.skipped_pages[0].window_id, WindowId::new(2));
    }
}
