//! 浏览器式实时 Tab 拆窗拖出与标签栏即时吸回纯逻辑引擎（ADR-0054）。
//!
//! 本模块零 GPU、零平台依赖，将工作区标签拖拽建模为与现代浏览器（Chrome / Edge）一致的
//! 实时双态状态机：
//! - [`LiveTabDragPhase::AttachedInTabStrip`]：标签位于某个窗口的可见标签栏内，水平拖动实时重排；
//! - [`LiveTabDragPhase::DetachedLiveWindow`]：垂直偏离超过脱离阈值（默认 `36dp`）瞬间拆出为
//!   100% 不透明独立真窗口并精确锚定光标跟随；拖入任意其他窗口（含原窗口、外层与内层嵌套）
//!   标签栏的 `±8dp` 磁吸带时立即回收独立窗并无缝吸回目标槽位。
//! - `8dp ~ 36dp` 形成滞回带，防止边界抽搐；起拖前保存完整多窗拓扑快照，松手前任意时刻取消
//!   （`Esc` / 右键 / 系统中断）均可完整原子回滚。

use std::collections::HashMap;
use std::fmt;

use crate::docking::{
    BaselineHitSnapshot, DockCandidate, DockEdge, GroupHitSnapshot, LayoutRect, Point2D,
    SnapshotLayoutMetrics,
};
use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ColorGroupId, ContentId, NodeId, SlotId, WindowId};
use crate::persistence::WorkAreaRect;
use crate::policy::DragPolicy;
use crate::tree::{
    LayoutNode, SplitOrientation, TabColorGroup, TabGroupNode, TabSlot, TabSlotKind,
};
use crate::workspace::Workspace;

/// 默认标签栏即时吸回上下磁吸容差（单位：dp）。
pub const DEFAULT_TAB_REATTACH_MARGIN_DP: f64 = 8.0;

/// 参与浏览器式实时拆窗/吸回会话的单个窗口状态。
#[derive(Clone, Debug)]
pub struct LiveWindowEntry {
    /// 窗口唯一标识。
    pub window_id: WindowId,
    /// 是否为主窗口。
    pub is_main_window: bool,
    /// 窗口当前在统一逻辑坐标系下的外框矩形（dp）。
    pub bounds: LayoutRect,
    /// 窗口常规（非最大化）尺寸与位置（dp）；源窗最大化拆出新窗时继承此尺寸。
    pub normal_bounds: LayoutRect,
    /// 窗口当前工作区实例。
    pub workspace: Workspace,
    /// 窗口布局度量（标签栏高度与嵌套内缩）。
    pub metrics: SnapshotLayoutMetrics,
}

impl LiveWindowEntry {
    /// 构造常规窗口条目（默认 `normal_bounds == bounds`）。
    #[must_use]
    pub fn new(
        window_id: WindowId,
        is_main_window: bool,
        bounds: LayoutRect,
        workspace: Workspace,
        metrics: SnapshotLayoutMetrics,
    ) -> Self {
        Self {
            window_id,
            is_main_window,
            bounds,
            normal_bounds: bounds,
            workspace,
            metrics,
        }
    }

    /// 显式指定常规尺寸（适用于最大化源窗还原拆出场景）。
    #[must_use]
    pub fn with_normal_bounds(mut self, normal_bounds: LayoutRect) -> Self {
        self.normal_bounds = normal_bounds;
        self
    }

    /// 计算该窗口当前是否仅含唯一顶层普通标签（单标签窗口拖动时直接移动整窗）。
    #[must_use]
    pub fn is_single_tab_window(&self) -> bool {
        self.workspace.root().top_level_slot_count() == 1
    }
}

/// 拆出真窗悬停至其他窗格内容区边缘或按住 `Alt` 时的简洁停靠落点指示（仅绘制在目标窗内）。
#[derive(Clone, Debug, PartialEq)]
pub struct LiveDockIndicator {
    /// 目标窗口标识。
    pub target_window_id: WindowId,
    /// 命中的目标标签组标识。
    pub target_group_id: NodeId,
    /// 停靠候选（仅边缘分屏 `SplitPane` 或 `Alt` 嵌套 `Nest`）。
    pub candidate: DockCandidate,
    /// 目标窗口内高亮显示的半透明强调色落点矩形（统一逻辑坐标系 dp）。
    pub indicator_rect: LayoutRect,
    /// 是否为 `Alt` 嵌套指示。
    pub is_nest: bool,
}

/// 浏览器式实时 Tab 拖拽当前所处阶段。
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragPhase {
    /// 贴附在某个窗口的可见标签栏内，水平拖动实时重排。
    AttachedInTabStrip {
        /// 当前所在窗口标识。
        window_id: WindowId,
        /// 当前所在标签组标识（支持外层与内层嵌套标签栏）。
        group_id: NodeId,
        /// 当前被拖动的标签槽位标识。
        slot_id: SlotId,
        /// 当前插入槽位索引。
        insert_index: usize,
        /// 当前标签栏逻辑矩形（用于脱离阈值与滞回计算）。
        tab_bar_rect: LayoutRect,
        /// 当前所在标签栏是否为垂直标签栏（决定主轴镜像方向与 2px 插入线方向）。
        is_vertical: bool,
    },
    /// 已拆出为 100% 不透明独立真窗口（或正在拖动单标签整窗），锚定光标实时跟随。
    DetachedLiveWindow {
        /// 当前跟随光标移动的真窗口标识。
        live_window_id: WindowId,
        /// 该真窗口内承载被拖标签的标签组标识。
        group_id: NodeId,
        /// 当前被拖动的标签槽位标识。
        slot_id: SlotId,
        /// 真窗口当前外框逻辑矩形（dp）。
        window_bounds: LayoutRect,
        /// 是否为临时拆出的新窗口（`false` 表示拖动原有的单标签窗口本身）。
        is_ephemeral_window: bool,
        /// 当前在目标窗口内容区边缘或 `Alt` 悬停触发的简洁落点指示（无幽灵卡片）。
        hover_indicator: Option<LiveDockIndicator>,
    },
}

/// 启动浏览器式实时 Tab 拖拽的初始化参数。
#[derive(Clone, Debug)]
pub struct LiveTabDragStartParams {
    /// 发起拖拽的源窗口标识。
    pub source_window: WindowId,
    /// 被拖拽标签槽位标识。
    pub slot_id: SlotId,
    /// 指针按下时的统一逻辑坐标（dp）。
    pub press_cursor: Point2D,
    /// 是否按住 `Ctrl`（复制语义；单例自动退化为移动）。
    pub duplicate_requested: bool,
    /// 该标签是否为不可复制的全局单例。
    pub is_singleton: bool,
    /// 供新建拆出窗口分配的起始窗口 ID（单调递增避免冲突）。
    pub next_window_id: u64,
}

/// 单步指针移动、提交或取消后产出给运行器/测试宿主执行的结构化动作。
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragAction {
    /// 本帧无结构性或坐标变更。
    None,
    /// 在标签栏内完成水平实时重排。
    ReorderedInTabStrip {
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        insert_index: usize,
    },
    /// 超过脱离阈值瞬间拆出为真实独立窗口（无需等待松手）。
    DetachedToNewLiveWindow {
        source_window: WindowId,
        new_window_id: WindowId,
        new_window_bounds: LayoutRect,
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        source_window_became_empty: bool,
        duplicated: bool,
        singleton_degraded: bool,
    },
    /// 拖动原单标签窗口进入实时整窗跟随态（不新建重复窗口）。
    StartedSingleTabWindowMove {
        window_id: WindowId,
        window_bounds: LayoutRect,
        slot_id: SlotId,
    },
    /// 独立真窗口实时跟随光标移动（附带可选的目标窗内边缘分屏 / `Alt` 嵌套指示）。
    MovedLiveWindow {
        window_id: WindowId,
        new_bounds: LayoutRect,
        indicator: Option<LiveDockIndicator>,
    },
    /// 拖动真窗进入目标窗口标签栏磁吸带瞬间无缝吸回，并立即销毁空出来的原窗口。
    ReattachedToTabStrip {
        destroyed_window_id: WindowId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        slot_id: SlotId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
    },
    /// 正常松手落定（窗口或标签已处于最终真实态）。
    CommittedInPlace {
        active_window_id: WindowId,
        slot_id: SlotId,
    },
    /// 在边缘分屏或 `Alt` 嵌套指示激活时松手：合并至目标窗格并销毁临时真窗。
    CommittedEdgeOrNestDock {
        destroyed_window_id: WindowId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        candidate: DockCandidate,
        slot_id: SlotId,
    },
    /// 取消或系统中断：原子回滚全部窗口拓扑至起拖前快照，并销毁全部临时拆出窗口。
    RolledBack {
        restored_window_ids: Vec<WindowId>,
        destroyed_temp_windows: Vec<WindowId>,
    },
}

/// 单步推进后的返回结果。
#[derive(Clone, Debug)]
pub struct LiveTabDragStep {
    /// 本步触发的动作。
    pub action: LiveTabDragAction,
    /// 本步后所处阶段（`commit` 或 `cancel` 后为 `None`）。
    pub phase: Option<LiveTabDragPhase>,
    /// 本步产生的工作区生命周期事件（供宿主零孤儿同步页面状态）。
    pub lifecycle_events: Vec<WorkspaceLifecycleEvent>,
}

/// 浏览器式实时 Tab 拖拽启动或执行错误。
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragError {
    WindowNotFound(WindowId),
    SlotNotFound(SlotId),
    Workspace(WorkspaceError),
}

impl fmt::Display for LiveTabDragError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowNotFound(id) => write!(f, "live tab drag window not found: {:?}", id),
            Self::SlotNotFound(id) => write!(f, "live tab drag slot not found: {:?}", id),
            Self::Workspace(err) => write!(f, "workspace error during live tab drag: {}", err),
        }
    }
}

impl std::error::Error for LiveTabDragError {}

impl From<WorkspaceError> for LiveTabDragError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

/// 独立真窗悬停单次快照探测的命中结果。
enum DetachedHoverHit {
    ReattachTabStrip {
        target_window_id: WindowId,
        target_group_id: NodeId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
        target_is_vertical: bool,
    },
    EdgeOrNest(LiveDockIndicator),
}

/// 起拖前保存的单窗快照，用于 `Esc`/右键/系统中断原子回滚。
#[derive(Clone, Debug)]
struct BaselineWindowState {
    entry: LiveWindowEntry,
}

/// 浏览器式实时 Tab 拆窗与即时吸回会话状态机。
///
/// 持有参与拖拽的全部窗口工作区与几何矩形（按 Z 序从顶到底排列），在单次按住鼠标期间
/// 支持无限次 `AttachedInTabStrip ↔ DetachedLiveWindow` 无缝往返，以及任意时刻原子回滚。
#[derive(Clone, Debug)]
pub struct LiveTabDragSession {
    policy: DragPolicy,
    /// 当前多窗列表（索引 0 为最顶层 Z 序）。
    windows: Vec<LiveWindowEntry>,
    /// 起拖瞬间的完整多窗快照（用于原子回滚）。
    baseline_windows: Vec<BaselineWindowState>,
    /// 本次会话期间动态创建过的临时拆出窗口 ID 集合。
    ephemeral_windows: Vec<WindowId>,
    /// 光标相对当前被拖标签卡片左上角的原始点击偏移（dp）。
    grab_offset_in_tab: Point2D,
    /// 光标相对拆出真窗口左上角的锚定偏移（dp）。
    grab_offset_in_window: Point2D,
    /// 起拖按下点（用于单标签窗口位移阈值判定）。
    press_cursor: Point2D,
    /// 当前所处阶段。
    phase: Option<LiveTabDragPhase>,
    /// 是否请求 `Ctrl` 复制。
    duplicate_requested: bool,
    /// 被拖标签是否为不可复制的全局单例。
    is_singleton: bool,
    /// 是否已经执行过 `Ctrl` 克隆（避免反复拆合多次克隆）。
    duplicate_performed: bool,
    /// 下一个可分配的新窗口 ID。
    next_window_id: u64,
    /// 下一个可分配的克隆内容/槽位 ID（若需纯逻辑克隆）。
    next_cloned_id: u64,
    /// 若本次拖拽的是整个标签色彩组标题头，记录当前窗口内对应的色彩组 ID。
    dragged_color_group: Option<ColorGroupId>,
}

impl LiveTabDragSession {
    /// 启动一次浏览器式实时 Tab 拖拽会话。
    ///
    /// `windows_top_to_bottom` 按真实 OS Z 序从顶到底传入。
    pub fn begin(
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        params: LiveTabDragStartParams,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_entry = windows_top_to_bottom
            .iter()
            .find(|w| w.window_id == params.source_window)
            .ok_or(LiveTabDragError::WindowNotFound(params.source_window))?;

        let source_group_id = source_entry
            .workspace
            .root()
            .find_slot_group(params.slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;

        let source_group = source_entry
            .workspace
            .root()
            .find_group(source_group_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;
        let insert_index = source_group
            .slot_index(params.slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;

        let snapshot = capture_window_snapshot(source_entry);
        let group_hit = snapshot
            .groups
            .iter()
            .find(|g| g.group_id == source_group_id)
            .cloned();

        let (tab_bar_rect, grab_offset_in_tab, is_vertical) = if let Some(gh) = group_hit {
            let tab_rect = gh
                .tab_cards
                .iter()
                .find(|c| c.slot_id == params.slot_id)
                .map(|c| c.rect)
                .unwrap_or(gh.tab_bar_rect);
            let offset_x = (params.press_cursor.x - tab_rect.x).clamp(0.0, tab_rect.width.max(1.0));
            let offset_y =
                (params.press_cursor.y - tab_rect.y).clamp(0.0, tab_rect.height.max(1.0));
            (
                gh.tab_bar_rect,
                Point2D::new(offset_x, offset_y),
                gh.is_vertical_strip,
            )
        } else {
            let fallback_bar = LayoutRect::new(
                source_entry.bounds.x,
                source_entry.bounds.y,
                source_entry.bounds.width,
                source_entry.metrics.tab_bar_height_dp,
            );
            (
                fallback_bar,
                Point2D::new(
                    (params.press_cursor.x - fallback_bar.x).clamp(0.0, 120.0),
                    (params.press_cursor.y - fallback_bar.y)
                        .clamp(0.0, source_entry.metrics.tab_bar_height_dp.max(1.0)),
                ),
                false,
            )
        };

        // 计算拆出后新窗口中的光标锚定偏移：
        // 新窗口首标签位于窗口左上角 (0, 0) 起始的标签栏中，因此光标在新窗口内的锚定偏移
        // 精确等于 `grab_offset_in_tab`（若单标签整窗拖动则直接保留在原窗中的相对偏移）。
        let grab_offset_in_window = if source_entry.is_single_tab_window() {
            Point2D::new(
                (params.press_cursor.x - source_entry.bounds.x)
                    .clamp(0.0, source_entry.normal_bounds.width.max(1.0)),
                (params.press_cursor.y - source_entry.bounds.y)
                    .clamp(0.0, source_entry.normal_bounds.height.max(1.0)),
            )
        } else {
            grab_offset_in_tab
        };

        let baseline_windows = windows_top_to_bottom
            .iter()
            .map(|entry| BaselineWindowState {
                entry: entry.clone(),
            })
            .collect();

        let max_existing_win = windows_top_to_bottom
            .iter()
            .map(|w| w.window_id.raw())
            .max()
            .unwrap_or(0);
        let next_window_id = params
            .next_window_id
            .max(max_existing_win.saturating_add(1));

        let phase = LiveTabDragPhase::AttachedInTabStrip {
            window_id: params.source_window,
            group_id: source_group_id,
            slot_id: params.slot_id,
            insert_index,
            tab_bar_rect,
            is_vertical,
        };

        Ok(Self {
            policy,
            windows: windows_top_to_bottom,
            baseline_windows,
            ephemeral_windows: Vec::new(),
            grab_offset_in_tab,
            grab_offset_in_window,
            press_cursor: params.press_cursor,
            phase: Some(phase),
            duplicate_requested: params.duplicate_requested,
            is_singleton: params.is_singleton,
            duplicate_performed: false,
            next_window_id,
            next_cloned_id: 900_000,
            dragged_color_group: None,
        })
    }

    /// 启动整组标签色彩组（`TabColorGroup`）实时重排、拆窗与跨窗/同窗停靠会话。
    pub fn begin_color_group(
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WindowId,
        color_group_id: ColorGroupId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_entry = windows_top_to_bottom
            .iter()
            .find(|w| w.window_id == source_window)
            .ok_or(LiveTabDragError::WindowNotFound(source_window))?;

        let (group_id, first_slot_id) = {
            let mut found = None;
            for gid in source_entry.workspace.root().collect_group_ids() {
                if let Some(g) = source_entry.workspace.root().find_group(gid) {
                    if g.find_color_group(color_group_id).is_some() {
                        if let Some(first) = g.color_group_slot_ids(color_group_id).first().copied()
                        {
                            found = Some((gid, first));
                            break;
                        }
                    }
                }
            }
            found.ok_or(LiveTabDragError::Workspace(
                WorkspaceError::ColorGroupNotFound(color_group_id),
            ))?
        };

        let _ = group_id;
        let mut session = Self::begin(
            windows_top_to_bottom,
            LiveTabDragStartParams {
                source_window,
                slot_id: first_slot_id,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id,
            },
            policy,
        )?;
        session.dragged_color_group = Some(color_group_id);
        Ok(session)
    }

    /// 返回当前拖拽阶段。
    #[must_use]
    pub fn phase(&self) -> Option<&LiveTabDragPhase> {
        self.phase.as_ref()
    }

    /// 返回当前全部活跃窗口（按 Z 序从顶到底）。
    #[must_use]
    pub fn windows(&self) -> &[LiveWindowEntry] {
        &self.windows
    }

    /// 按窗口标识查找当前窗口条目。
    #[must_use]
    pub fn window(&self, id: WindowId) -> Option<&LiveWindowEntry> {
        self.windows.iter().find(|w| w.window_id == id)
    }

    /// 返回当前生效策略。
    #[must_use]
    pub const fn policy(&self) -> &DragPolicy {
        &self.policy
    }

    /// 返回拆出真窗口的光标锚定偏移（dp）。
    #[must_use]
    pub const fn grab_offset_in_window(&self) -> Point2D {
        self.grab_offset_in_window
    }

    /// 返回当前贴附态标签栏内的 `2px` 插入线逻辑矩形（垂直栏返回水平 `2px` 插入线，水平栏返回垂直 `2px` 插入线）。
    #[must_use]
    pub fn insert_indicator_rect(&self) -> Option<LayoutRect> {
        let LiveTabDragPhase::AttachedInTabStrip {
            window_id,
            group_id,
            insert_index,
            tab_bar_rect,
            is_vertical,
            ..
        } = self.phase.as_ref()?
        else {
            return None;
        };
        let win = self.window(*window_id)?;
        let snapshot = capture_window_snapshot(win);
        let gh = snapshot.groups.iter().find(|g| g.group_id == *group_id)?;
        if *is_vertical {
            let y = if let Some(card) = gh.tab_cards.get(*insert_index) {
                card.rect.y
            } else if let Some(last) = gh.tab_cards.last() {
                last.rect.bottom()
            } else {
                tab_bar_rect.y + 36.0
            };
            Some(LayoutRect::new(
                tab_bar_rect.x + 6.0,
                y - 1.0,
                (tab_bar_rect.width - 12.0).max(1.0),
                2.0,
            ))
        } else {
            let x = if let Some(card) = gh.tab_cards.get(*insert_index) {
                card.rect.x
            } else if let Some(last) = gh.tab_cards.last() {
                last.rect.right()
            } else {
                tab_bar_rect.x
            };
            Some(LayoutRect::new(
                x - 1.0,
                tab_bar_rect.y + 4.0,
                2.0,
                (tab_bar_rect.height - 8.0).max(1.0),
            ))
        }
    }

    /// 实时更新指针位置与修饰键，驱动 `AttachedInTabStrip ↔ DetachedLiveWindow` 状态机。
    pub fn update(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        if ctrl_held {
            self.duplicate_requested = true;
        }
        let Some(current_phase) = self.phase.clone() else {
            return Ok(LiveTabDragStep {
                action: LiveTabDragAction::None,
                phase: None,
                lifecycle_events: Vec::new(),
            });
        };

        match current_phase {
            LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                insert_index,
                tab_bar_rect,
                is_vertical,
            } => self.update_attached(
                window_id,
                group_id,
                slot_id,
                insert_index,
                tab_bar_rect,
                is_vertical,
                cursor,
                alt_held,
            ),
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                is_ephemeral_window,
                ..
            } => self.update_detached(
                live_window_id,
                group_id,
                slot_id,
                is_ephemeral_window,
                cursor,
                alt_held,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_attached(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        current_insert_index: usize,
        tab_bar_rect: LayoutRect,
        is_vertical: bool,
        cursor: Point2D,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let is_single_tab_window =
            self.window(window_id)
                .map(|w| {
                    if let Some(cg_id) = self.dragged_color_group {
                        w.workspace.root().collect_top_level_group_ids().len() == 1
                            && w.workspace.root().find_group(group_id).is_some_and(|g| {
                                g.slots.len() == g.color_group_slot_ids(cg_id).len()
                            })
                    } else {
                        w.is_single_tab_window()
                    }
                })
                .unwrap_or(false);

        // 单标签窗口（非复制模式）：位移超过起拖阈值直接作为整窗进入 DetachedLiveWindow 跟随移动。
        if is_single_tab_window && !(self.duplicate_requested && !self.is_singleton) {
            let dist = ((cursor.x - self.press_cursor.x).powi(2)
                + (cursor.y - self.press_cursor.y).powi(2))
            .sqrt();
            if dist >= self.policy.drag_start_threshold {
                let Some(win) = self.windows.iter_mut().find(|w| w.window_id == window_id) else {
                    return Err(LiveTabDragError::WindowNotFound(window_id));
                };
                let new_bounds = LayoutRect::new(
                    cursor.x - self.grab_offset_in_window.x,
                    cursor.y - self.grab_offset_in_window.y,
                    win.normal_bounds.width,
                    win.normal_bounds.height,
                );
                win.bounds = new_bounds;
                self.promote_window_to_top(window_id);
                let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                    live_window_id: window_id,
                    group_id,
                    slot_id,
                    window_bounds: new_bounds,
                    is_ephemeral_window: false,
                    hover_indicator: None,
                };
                self.phase = Some(next_phase.clone());
                return Ok(LiveTabDragStep {
                    action: LiveTabDragAction::StartedSingleTabWindowMove {
                        window_id,
                        window_bounds: new_bounds,
                        slot_id,
                    },
                    phase: Some(next_phase),
                    lifecycle_events: Vec::new(),
                });
            }
            return Ok(LiveTabDragStep {
                action: LiveTabDragAction::None,
                phase: self.phase.clone(),
                lifecycle_events: Vec::new(),
            });
        }

        let Some(win_idx) = self.windows.iter().position(|w| w.window_id == window_id) else {
            return Err(LiveTabDragError::WindowNotFound(window_id));
        };
        let snapshot = capture_window_snapshot(&self.windows[win_idx]);

        // 优先检测同窗内其他 TabGroup 的标签栏（含 ±8dp 垂直磁吸带），命中后直接精确选位迁入目标组，
        // 无需先拖出 >36dp 拆窗或拖到面板中心。
        if !alt_held && !tab_bar_rect.contains(cursor) {
            let margin = self.policy.tab_reattach_margin.max(0.0);
            let mut other_groups: Vec<&GroupHitSnapshot> = snapshot
                .groups
                .iter()
                .filter(|g| g.group_id != group_id)
                .collect();
            other_groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));
            for gh in other_groups {
                let bar = gh.tab_bar_rect;
                let expanded_bar = if gh.is_vertical_strip {
                    LayoutRect::new(bar.x - margin, bar.y, bar.width + margin * 2.0, bar.height)
                } else {
                    LayoutRect::new(bar.x, bar.y - margin, bar.width, bar.height + margin * 2.0)
                };
                if self.dragged_color_group.is_none() && expanded_bar.contains(cursor) {
                    let target_group_id = gh.group_id;
                    let target_index = if gh.is_vertical_strip {
                        compute_vertical_insert_index(gh, cursor.y)
                    } else {
                        compute_horizontal_insert_index(gh, cursor.x)
                    };
                    if let Ok(events) = self.windows[win_idx].workspace.dock_tab_within_window(
                        slot_id,
                        target_group_id,
                        Some(target_index),
                    ) {
                        let actual_index = self.windows[win_idx]
                            .workspace
                            .root()
                            .find_group(target_group_id)
                            .and_then(|g| g.slot_index(slot_id))
                            .unwrap_or(target_index);
                        let updated_snap = capture_window_snapshot(&self.windows[win_idx])
                            .groups
                            .into_iter()
                            .find(|g| g.group_id == target_group_id);
                        let updated_bar =
                            updated_snap.as_ref().map(|g| g.tab_bar_rect).unwrap_or(bar);
                        let target_is_vertical = updated_snap
                            .as_ref()
                            .map(|g| g.is_vertical_strip)
                            .unwrap_or(gh.is_vertical_strip);
                        let next_phase = LiveTabDragPhase::AttachedInTabStrip {
                            window_id,
                            group_id: target_group_id,
                            slot_id,
                            insert_index: actual_index,
                            tab_bar_rect: updated_bar,
                            is_vertical: target_is_vertical,
                        };
                        self.phase = Some(next_phase.clone());
                        return Ok(LiveTabDragStep {
                            action: LiveTabDragAction::ReorderedInTabStrip {
                                window_id,
                                group_id: target_group_id,
                                slot_id,
                                insert_index: actual_index,
                            },
                            phase: Some(next_phase),
                            lifecycle_events: events,
                        });
                    }
                }
            }
        }

        // 主轴镜像计算脱离阈值：水平栏检测垂直偏离，垂直栏检测横向偏离（默认 36dp）。
        let should_tear_out = if is_vertical {
            let horizontal_dist = horizontal_distance_from_rect(cursor.x, tab_bar_rect);
            let vertical_out = cursor.y < tab_bar_rect.y - self.policy.tab_tear_out_threshold
                || cursor.y > tab_bar_rect.bottom() + self.policy.tab_tear_out_threshold;
            horizontal_dist > self.policy.tab_tear_out_threshold || vertical_out
        } else {
            let vertical_dist = vertical_distance_from_rect(cursor.y, tab_bar_rect);
            let horizontal_out = cursor.x < tab_bar_rect.x - self.policy.tab_tear_out_threshold
                || cursor.x > tab_bar_rect.right() + self.policy.tab_tear_out_threshold;
            vertical_dist > self.policy.tab_tear_out_threshold || horizontal_out
        };

        if should_tear_out {
            return self.detach_to_new_live_window(window_id, slot_id, cursor, alt_held);
        }

        // 仍在标签栏及滞回带内：按主轴方向计算重排目标索引。
        let target_index = snapshot
            .groups
            .iter()
            .find(|g| g.group_id == group_id)
            .map(|gh| {
                if is_vertical {
                    compute_vertical_insert_index(gh, cursor.y)
                } else {
                    compute_horizontal_insert_index(gh, cursor.x)
                }
            })
            .unwrap_or(current_insert_index);

        let group_len = self.windows[win_idx]
            .workspace
            .root()
            .find_group(group_id)
            .map(|g| g.slots.len())
            .unwrap_or(1);
        let clamped_index = target_index.min(group_len.saturating_sub(1));

        if clamped_index != current_insert_index {
            if let Some(cg_id) = self.dragged_color_group {
                self.windows[win_idx].workspace.reorder_color_group(
                    group_id,
                    cg_id,
                    clamped_index,
                )?;
            } else if is_vertical {
                self.windows[win_idx]
                    .workspace
                    .reorder_tab_with_color_group_follow(group_id, slot_id, clamped_index)?;
            } else {
                self.windows[win_idx]
                    .workspace
                    .reorder_tab(group_id, slot_id, clamped_index)?;
            }
            let updated_bar = capture_window_snapshot(&self.windows[win_idx])
                .groups
                .into_iter()
                .find(|g| g.group_id == group_id)
                .map(|g| g.tab_bar_rect)
                .unwrap_or(tab_bar_rect);
            let actual_index = self.windows[win_idx]
                .workspace
                .root()
                .find_group(group_id)
                .and_then(|g| g.slot_index(slot_id))
                .unwrap_or(clamped_index);
            let next_phase = LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                insert_index: actual_index,
                tab_bar_rect: updated_bar,
                is_vertical,
            };
            self.phase = Some(next_phase.clone());
            return Ok(LiveTabDragStep {
                action: LiveTabDragAction::ReorderedInTabStrip {
                    window_id,
                    group_id,
                    slot_id,
                    insert_index: clamped_index,
                },
                phase: Some(next_phase),
                lifecycle_events: Vec::new(),
            });
        }

        Ok(LiveTabDragStep {
            action: LiveTabDragAction::None,
            phase: self.phase.clone(),
            lifecycle_events: Vec::new(),
        })
    }

    fn detach_to_new_live_window(
        &mut self,
        source_window_id: WindowId,
        slot_id: SlotId,
        cursor: Point2D,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let Some(src_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == source_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(source_window_id));
        };

        let do_duplicate =
            self.duplicate_requested && !self.is_singleton && !self.duplicate_performed;
        let singleton_degraded = self.duplicate_requested && self.is_singleton;

        let source_normal = self.windows[src_idx].normal_bounds;
        let source_metrics = self.windows[src_idx].metrics;
        let source_policy = self.windows[src_idx].workspace.policy().clone();

        let (detached_slots, detached_cg, lifecycle_events, source_became_empty) =
            if let Some(cg_id) = self.dragged_color_group {
                let src_group_id = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_slot_group(slot_id)
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let (cg, slots, events, empty) = self.windows[src_idx]
                    .workspace
                    .detach_color_group_for_transfer(src_group_id, cg_id)?;
                (slots, Some(cg), events, empty)
            } else if do_duplicate {
                let src_group_id = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_slot_group(slot_id)
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let orig_slot = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_group(src_group_id)
                    .and_then(|g| g.find_slot(slot_id))
                    .cloned()
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let cloned_slot = self.clone_slot_for_detach(&orig_slot);
                self.duplicate_performed = true;
                (vec![cloned_slot], None, Vec::new(), false)
            } else {
                let (slot, events, empty) = self.windows[src_idx]
                    .workspace
                    .detach_tab_for_transfer(slot_id)?;
                (vec![slot], None, events, empty)
            };

        let new_slot_id = detached_slots
            .first()
            .map(|s| s.id)
            .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
        let mut content_ids = Vec::new();
        for s in &detached_slots {
            s.collect_content_ids(&mut content_ids);
        }

        let new_window_id = WindowId::new(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);
        self.ephemeral_windows.push(new_window_id);

        // 新窗口精确锚定到光标在被拖标签上的原始点击偏移处（尺寸继承源窗 normal_bounds）。
        let new_window_bounds = LayoutRect::new(
            cursor.x - self.grab_offset_in_tab.x,
            cursor.y - self.grab_offset_in_tab.y,
            source_normal.width,
            source_normal.height,
        );
        self.grab_offset_in_window = self.grab_offset_in_tab;

        let new_group_id = NodeId::new(1);
        let mut new_group_node = TabGroupNode::new(new_group_id, detached_slots);
        if let Some(mut cg) = detached_cg {
            let new_cg_id = ColorGroupId::new(1);
            cg.id = new_cg_id;
            for s in &mut new_group_node.slots {
                s.color_group_id = Some(new_cg_id);
            }
            new_group_node.color_groups.push(cg);
            self.dragged_color_group = Some(new_cg_id);
        }
        let new_root = LayoutNode::TabGroup(new_group_node);
        let new_workspace = Workspace::from_tree(new_window_id, false, new_root, source_policy)?;
        let new_entry = LiveWindowEntry::new(
            new_window_id,
            false,
            new_window_bounds,
            new_workspace,
            source_metrics,
        );

        if source_became_empty {
            self.windows.remove(src_idx);
        }
        // 新拆出的真窗口置于最顶层 Z 序。
        self.windows.insert(0, new_entry);

        let hover_indicator = self.detect_edge_or_nest_indicator(new_window_id, cursor, alt_held);
        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: new_window_id,
            group_id: new_group_id,
            slot_id: new_slot_id,
            window_bounds: new_window_bounds,
            is_ephemeral_window: true,
            hover_indicator,
        };
        self.phase = Some(next_phase.clone());

        Ok(LiveTabDragStep {
            action: LiveTabDragAction::DetachedToNewLiveWindow {
                source_window: source_window_id,
                new_window_id,
                new_window_bounds,
                slot_id: new_slot_id,
                content_ids,
                source_window_became_empty: source_became_empty,
                duplicated: do_duplicate,
                singleton_degraded,
            },
            phase: Some(next_phase),
            lifecycle_events,
        })
    }

    fn update_detached(
        &mut self,
        live_window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        is_ephemeral_window: bool,
        cursor: Point2D,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        // 1. 先更新被拖真窗口的锚定外框位置。
        let new_bounds = {
            let Some(live_win) = self
                .windows
                .iter_mut()
                .find(|w| w.window_id == live_window_id)
            else {
                return Err(LiveTabDragError::WindowNotFound(live_window_id));
            };
            let bounds = LayoutRect::new(
                cursor.x - self.grab_offset_in_window.x,
                cursor.y - self.grab_offset_in_window.y,
                live_win.bounds.width,
                live_win.bounds.height,
            );
            live_win.bounds = bounds;
            bounds
        };

        // 2. 单次 Z 序遍历复用同一份窗口快照，依次探测标签栏磁吸带与内容区边缘/嵌套指示（#588 快照去重）。
        let indicator = match self.probe_detached_hover_target(live_window_id, cursor, alt_held) {
            Some(DetachedHoverHit::ReattachTabStrip {
                target_window_id,
                target_group_id,
                insert_index,
                target_tab_bar_rect,
                target_is_vertical,
            }) => {
                return self.reattach_into_tab_strip(
                    live_window_id,
                    slot_id,
                    target_window_id,
                    target_group_id,
                    insert_index,
                    target_tab_bar_rect,
                    target_is_vertical,
                );
            }
            Some(DetachedHoverHit::EdgeOrNest(indicator)) => Some(indicator),
            None => None,
        };
        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id,
            group_id,
            slot_id,
            window_bounds: new_bounds,
            is_ephemeral_window,
            hover_indicator: indicator.clone(),
        };
        self.phase = Some(next_phase.clone());

        Ok(LiveTabDragStep {
            action: LiveTabDragAction::MovedLiveWindow {
                window_id: live_window_id,
                new_bounds,
                indicator,
            },
            phase: Some(next_phase),
            lifecycle_events: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn reattach_into_tab_strip(
        &mut self,
        live_window_id: WindowId,
        slot_id: SlotId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
        target_is_vertical: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let Some(live_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == live_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(live_window_id));
        };

        let (attached_slot_id, events) = if let Some(cg_id) = self.dragged_color_group {
            let live_group_id = self.windows[live_idx]
                .workspace
                .root()
                .find_slot_group(slot_id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let (cg, mut cg_slots, mut detach_events, _) = self.windows[live_idx]
                .workspace
                .detach_color_group_for_transfer(live_group_id, cg_id)?;
            self.windows.remove(live_idx);

            let Some(target_idx) = self
                .windows
                .iter()
                .position(|w| w.window_id == target_window_id)
            else {
                return Err(LiveTabDragError::WindowNotFound(target_window_id));
            };
            for s in &mut cg_slots {
                ensure_unique_slot_id(&self.windows[target_idx].workspace, s);
            }
            let first_sid = cg_slots
                .first()
                .map(|s| s.id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let attach_events = self.windows[target_idx]
                .workspace
                .attach_color_group_from_transfer(
                    cg,
                    cg_slots,
                    target_group_id,
                    Some(insert_index),
                )?;
            detach_events.extend(attach_events);
            let new_cg_id = self.windows[target_idx]
                .workspace
                .root()
                .find_group(target_group_id)
                .and_then(|g| g.find_slot(first_sid))
                .and_then(|s| s.color_group_id);
            self.dragged_color_group = new_cg_id;
            (first_sid, detach_events)
        } else {
            let (mut detached_slot, mut events, _became_empty) =
                self.windows[live_idx]
                    .workspace
                    .detach_tab_for_transfer(slot_id)?;

            // 立即销毁该临时/原单标签独立真窗。
            self.windows.remove(live_idx);

            let Some(target_idx) = self
                .windows
                .iter()
                .position(|w| w.window_id == target_window_id)
            else {
                return Err(LiveTabDragError::WindowNotFound(target_window_id));
            };

            let attached_slot_id =
                ensure_unique_slot_id(&self.windows[target_idx].workspace, &mut detached_slot);

            let attach_events = self.windows[target_idx]
                .workspace
                .attach_tab_from_transfer(detached_slot, target_group_id, Some(insert_index))?;
            events.extend(attach_events);
            (attached_slot_id, events)
        };

        let Some(target_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(target_window_id));
        };

        let actual_index = self.windows[target_idx]
            .workspace
            .root()
            .find_group(target_group_id)
            .and_then(|g| g.slot_index(attached_slot_id))
            .unwrap_or(insert_index);
        self.promote_window_to_top(target_window_id);

        let next_phase = LiveTabDragPhase::AttachedInTabStrip {
            window_id: target_window_id,
            group_id: target_group_id,
            slot_id: attached_slot_id,
            insert_index: actual_index,
            tab_bar_rect: target_tab_bar_rect,
            is_vertical: target_is_vertical,
        };
        self.phase = Some(next_phase.clone());

        Ok(LiveTabDragStep {
            action: LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id: live_window_id,
                target_window_id,
                target_group_id,
                slot_id: attached_slot_id,
                insert_index: actual_index,
                target_tab_bar_rect,
            },
            phase: Some(next_phase),
            lifecycle_events: events,
        })
    }

    /// 正常松手提交当前拖拽会话。
    pub fn commit(&mut self) -> Result<LiveTabDragStep, LiveTabDragError> {
        let Some(phase) = self.phase.take() else {
            return Ok(LiveTabDragStep {
                action: LiveTabDragAction::None,
                phase: None,
                lifecycle_events: Vec::new(),
            });
        };

        match phase {
            LiveTabDragPhase::AttachedInTabStrip {
                window_id, slot_id, ..
            } => Ok(LiveTabDragStep {
                action: LiveTabDragAction::CommittedInPlace {
                    active_window_id: window_id,
                    slot_id,
                },
                phase: None,
                lifecycle_events: Vec::new(),
            }),
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                hover_indicator: Some(indicator),
                ..
            } => {
                let Some(live_idx) = self
                    .windows
                    .iter()
                    .position(|w| w.window_id == live_window_id)
                else {
                    return Err(LiveTabDragError::WindowNotFound(live_window_id));
                };
                if let Some(cg_id) = self.dragged_color_group {
                    let live_group_id = self.windows[live_idx]
                        .workspace
                        .root()
                        .find_slot_group(slot_id)
                        .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                    let (cg, mut cg_slots, mut events, _) = self.windows[live_idx]
                        .workspace
                        .detach_color_group_for_transfer(live_group_id, cg_id)?;
                    self.windows.remove(live_idx);
                    let Some(target_idx) = self
                        .windows
                        .iter()
                        .position(|w| w.window_id == indicator.target_window_id)
                    else {
                        return Err(LiveTabDragError::WindowNotFound(indicator.target_window_id));
                    };
                    let target_ws = &mut self.windows[target_idx].workspace;
                    for s in &mut cg_slots {
                        ensure_unique_slot_id(target_ws, s);
                    }
                    let first_sid = cg_slots
                        .first()
                        .map(|s| s.id)
                        .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                    let (orientation, place_before) = match indicator.candidate {
                        DockCandidate::EdgeSplit { edge, .. } => match edge {
                            DockEdge::Left => (SplitOrientation::Horizontal, true),
                            DockEdge::Right => (SplitOrientation::Horizontal, false),
                            DockEdge::Top => (SplitOrientation::Vertical, true),
                            DockEdge::Bottom => (SplitOrientation::Vertical, false),
                        },
                        _ => (SplitOrientation::Horizontal, false),
                    };
                    let split_events = attach_color_group_as_split(
                        target_ws,
                        cg,
                        cg_slots,
                        indicator.target_group_id,
                        orientation,
                        place_before,
                    )?;
                    events.extend(split_events);
                    return Ok(LiveTabDragStep {
                        action: LiveTabDragAction::CommittedEdgeOrNestDock {
                            destroyed_window_id: live_window_id,
                            target_window_id: indicator.target_window_id,
                            target_group_id: indicator.target_group_id,
                            candidate: indicator.candidate,
                            slot_id: first_sid,
                        },
                        phase: None,
                        lifecycle_events: events,
                    });
                }

                let (mut detached_slot, mut events, _) = self.windows[live_idx]
                    .workspace
                    .detach_tab_for_transfer(slot_id)?;
                self.windows.remove(live_idx);

                let Some(target_idx) = self
                    .windows
                    .iter()
                    .position(|w| w.window_id == indicator.target_window_id)
                else {
                    return Err(LiveTabDragError::WindowNotFound(indicator.target_window_id));
                };

                let target_ws = &mut self.windows[target_idx].workspace;
                let slot_id = ensure_unique_slot_id(target_ws, &mut detached_slot);
                match indicator.candidate {
                    DockCandidate::EdgeSplit {
                        target_group_id: target_group,
                        edge,
                        ..
                    } => {
                        let (orientation, place_before) = match edge {
                            DockEdge::Left => (SplitOrientation::Horizontal, true),
                            DockEdge::Right => (SplitOrientation::Horizontal, false),
                            DockEdge::Top => (SplitOrientation::Vertical, true),
                            DockEdge::Bottom => (SplitOrientation::Vertical, false),
                        };
                        let split_events = attach_slot_as_split(
                            target_ws,
                            detached_slot,
                            target_group,
                            orientation,
                            place_before,
                        )?;
                        events.extend(split_events);
                    }
                    DockCandidate::Nest {
                        target_group_id: target_group,
                        ..
                    } => {
                        let nest_events = target_ws.attach_tab_from_transfer(
                            TabSlot::nested(
                                detached_slot.id,
                                LayoutNode::TabGroup(TabGroupNode::new(
                                    NodeId::new(1),
                                    vec![detached_slot],
                                )),
                                None,
                            ),
                            target_group,
                            None,
                        )?;
                        events.extend(nest_events);
                    }
                    _ => {
                        let attach_events = target_ws.attach_tab_from_transfer(
                            detached_slot,
                            indicator.target_group_id,
                            None,
                        )?;
                        events.extend(attach_events);
                    }
                }

                Ok(LiveTabDragStep {
                    action: LiveTabDragAction::CommittedEdgeOrNestDock {
                        destroyed_window_id: live_window_id,
                        target_window_id: indicator.target_window_id,
                        target_group_id: indicator.target_group_id,
                        candidate: indicator.candidate,
                        slot_id,
                    },
                    phase: None,
                    lifecycle_events: events,
                })
            }
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                hover_indicator: None,
                ..
            } => Ok(LiveTabDragStep {
                action: LiveTabDragAction::CommittedInPlace {
                    active_window_id: live_window_id,
                    slot_id,
                },
                phase: None,
                lifecycle_events: Vec::new(),
            }),
        }
    }

    /// 取消或异常中断（`Esc` / 右键 / `WM_CAPTURECHANGED` / 锁屏）：完整原子回滚至起拖前快照。
    pub fn cancel(&mut self) -> LiveTabDragStep {
        let _ = self.phase.take();
        let baseline_ids: HashMap<WindowId, ()> = self
            .baseline_windows
            .iter()
            .map(|b| (b.entry.window_id, ()))
            .collect();
        let destroyed_temp_windows: Vec<WindowId> = self
            .windows
            .iter()
            .map(|w| w.window_id)
            .filter(|id| !baseline_ids.contains_key(id))
            .collect();

        self.windows = self
            .baseline_windows
            .iter()
            .map(|b| b.entry.clone())
            .collect();
        let restored_window_ids = self.windows.iter().map(|w| w.window_id).collect();
        self.ephemeral_windows.clear();

        LiveTabDragStep {
            action: LiveTabDragAction::RolledBack {
                restored_window_ids,
                destroyed_temp_windows,
            },
            phase: None,
            lifecycle_events: Vec::new(),
        }
    }

    /// 跳过自身被拖窗口，单次按 Z 序从顶到底复用同一份窗口快照探测目标窗口的
    /// 标签栏磁吸带与内容区边缘分屏/`Alt` 嵌套指示，消除重复 `capture_window_snapshot` 开销。
    fn probe_detached_hover_target(
        &self,
        skip_window_id: WindowId,
        cursor: Point2D,
        alt_held: bool,
    ) -> Option<DetachedHoverHit> {
        let margin = self.policy.tab_reattach_margin.max(0.0);
        for win in &self.windows {
            if win.window_id == skip_window_id {
                continue;
            }
            let in_bounds = win.bounds.contains(cursor);
            let in_expanded_bounds = if !alt_held && margin > 0.0 {
                let expanded_win = LayoutRect::new(
                    win.bounds.x - margin,
                    win.bounds.y - margin,
                    win.bounds.width + margin * 2.0,
                    win.bounds.height + margin * 2.0,
                );
                expanded_win.contains(cursor)
            } else {
                in_bounds
            };
            if !in_expanded_bounds {
                continue;
            }

            let snapshot = capture_window_snapshot(win);
            let mut groups: Vec<&GroupHitSnapshot> = snapshot.groups.iter().collect();
            groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));

            if !alt_held {
                for gh in &groups {
                    let bar = gh.tab_bar_rect;
                    let expanded_bar = if gh.is_vertical_strip {
                        LayoutRect::new(bar.x - margin, bar.y, bar.width + margin * 2.0, bar.height)
                    } else {
                        LayoutRect::new(bar.x, bar.y - margin, bar.width, bar.height + margin * 2.0)
                    };
                    if expanded_bar.contains(cursor) {
                        let insert_index = if gh.is_vertical_strip {
                            compute_vertical_insert_index(gh, cursor.y)
                        } else {
                            compute_horizontal_insert_index(gh, cursor.x)
                        };
                        return Some(DetachedHoverHit::ReattachTabStrip {
                            target_window_id: win.window_id,
                            target_group_id: gh.group_id,
                            insert_index,
                            target_tab_bar_rect: bar,
                            target_is_vertical: gh.is_vertical_strip,
                        });
                    }
                }
            }

            if !in_bounds {
                continue;
            }

            for gh in &groups {
                if !gh.content_rect.contains(cursor) {
                    continue;
                }
                if alt_held {
                    let target_slot_id = gh
                        .tab_cards
                        .first()
                        .map(|c| c.slot_id)
                        .unwrap_or(SlotId::new(1));
                    return Some(DetachedHoverHit::EdgeOrNest(LiveDockIndicator {
                        target_window_id: win.window_id,
                        target_group_id: gh.group_id,
                        candidate: DockCandidate::Nest {
                            window_id: win.window_id,
                            target_group_id: gh.group_id,
                            target_slot_id,
                        },
                        indicator_rect: gh.content_rect,
                        is_nest: true,
                    }));
                }
                if let Some((edge, rect)) = hit_content_edge(gh.content_rect, cursor, &self.policy)
                {
                    return Some(DetachedHoverHit::EdgeOrNest(LiveDockIndicator {
                        target_window_id: win.window_id,
                        target_group_id: gh.group_id,
                        candidate: DockCandidate::EdgeSplit {
                            window_id: win.window_id,
                            target_group_id: gh.group_id,
                            edge,
                        },
                        indicator_rect: rect,
                        is_nest: false,
                    }));
                }
                return None;
            }
            return None;
        }
        None
    }

    /// 检测目标窗口内容区边缘分屏（左/右/上/下）或 `Alt` 嵌套落点指示（跳过自身被拖窗口）。
    fn detect_edge_or_nest_indicator(
        &self,
        skip_window_id: WindowId,
        cursor: Point2D,
        alt_held: bool,
    ) -> Option<LiveDockIndicator> {
        for win in &self.windows {
            if win.window_id == skip_window_id {
                continue;
            }
            if !win.bounds.contains(cursor) {
                continue;
            }
            let snapshot = capture_window_snapshot(win);
            let mut groups: Vec<&GroupHitSnapshot> = snapshot.groups.iter().collect();
            groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));
            for gh in groups {
                if !gh.content_rect.contains(cursor) {
                    continue;
                }
                if alt_held {
                    let target_slot_id = gh
                        .tab_cards
                        .first()
                        .map(|c| c.slot_id)
                        .unwrap_or(SlotId::new(1));
                    return Some(LiveDockIndicator {
                        target_window_id: win.window_id,
                        target_group_id: gh.group_id,
                        candidate: DockCandidate::Nest {
                            window_id: win.window_id,
                            target_group_id: gh.group_id,
                            target_slot_id,
                        },
                        indicator_rect: gh.content_rect,
                        is_nest: true,
                    });
                }
                if let Some((edge, rect)) = hit_content_edge(gh.content_rect, cursor, &self.policy)
                {
                    return Some(LiveDockIndicator {
                        target_window_id: win.window_id,
                        target_group_id: gh.group_id,
                        candidate: DockCandidate::EdgeSplit {
                            window_id: win.window_id,
                            target_group_id: gh.group_id,
                            edge,
                        },
                        indicator_rect: rect,
                        is_nest: false,
                    });
                }
                return None;
            }
            return None;
        }
        None
    }

    fn promote_window_to_top(&mut self, id: WindowId) {
        if let Some(idx) = self.windows.iter().position(|w| w.window_id == id) {
            if idx > 0 {
                let entry = self.windows.remove(idx);
                self.windows.insert(0, entry);
            }
        }
    }

    fn clone_slot_for_detach(&mut self, orig: &TabSlot) -> TabSlot {
        let new_slot_id = SlotId::new(self.next_cloned_id);
        self.next_cloned_id = self.next_cloned_id.saturating_add(1);
        let new_kind = match &orig.kind {
            TabSlotKind::Page(_) => {
                let new_content = ContentId::new(self.next_cloned_id);
                self.next_cloned_id = self.next_cloned_id.saturating_add(1);
                TabSlotKind::Page(new_content)
            }
            TabSlotKind::Nested(sub) => TabSlotKind::Nested(sub.clone()),
        };
        TabSlot {
            id: new_slot_id,
            kind: new_kind,
            pinned: orig.pinned,
            custom_title: orig.custom_title.clone(),
            color_group_id: None,
        }
    }
}

fn ensure_unique_slot_id(target_ws: &Workspace, slot: &mut TabSlot) -> SlotId {
    if !target_ws.root().contains_slot(slot.id) {
        return slot.id;
    }
    let mut candidate = slot.id.raw().saturating_add(1).max(1);
    while target_ws.root().contains_slot(SlotId::new(candidate)) {
        candidate = candidate.saturating_add(1);
    }
    slot.id = SlotId::new(candidate);
    slot.id
}

fn capture_window_snapshot(entry: &LiveWindowEntry) -> crate::docking::WindowHitSnapshot {
    let baseline =
        BaselineHitSnapshot::from_workspace(&entry.workspace, entry.bounds, entry.metrics);
    baseline
        .windows
        .into_iter()
        .next()
        .expect("single-window snapshot must produce one window")
}

fn vertical_distance_from_rect(y: f64, rect: LayoutRect) -> f64 {
    if y < rect.y {
        rect.y - y
    } else if y > rect.bottom() {
        y - rect.bottom()
    } else {
        0.0
    }
}

fn horizontal_distance_from_rect(x: f64, rect: LayoutRect) -> f64 {
    if x < rect.x {
        rect.x - x
    } else if x > rect.right() {
        x - rect.right()
    } else {
        0.0
    }
}

fn compute_horizontal_insert_index(group: &GroupHitSnapshot, cursor_x: f64) -> usize {
    for (idx, card) in group.tab_cards.iter().enumerate() {
        if cursor_x < card.rect.x + card.rect.width * 0.5 {
            return idx;
        }
    }
    group.tab_cards.len()
}

fn compute_vertical_insert_index(group: &GroupHitSnapshot, cursor_y: f64) -> usize {
    for (idx, card) in group.tab_cards.iter().enumerate() {
        if cursor_y < card.rect.y + card.rect.height * 0.5 {
            return idx;
        }
    }
    group.tab_cards.len()
}

fn attach_color_group_as_split(
    workspace: &mut Workspace,
    mut color_group: TabColorGroup,
    mut slots: Vec<TabSlot>,
    target_group_id: NodeId,
    orientation: SplitOrientation,
    place_before: bool,
) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
    let to_window = workspace.window_id();
    let mut tx = workspace.begin_transaction();
    let new_group_id = tx.ids_mut().next_node_id();
    let new_split_id = tx.ids_mut().next_node_id();
    let new_cg_id = tx.ids_mut().next_color_group_id();
    color_group.id = new_cg_id;
    let mut events = Vec::with_capacity(slots.len());
    for slot in &mut slots {
        slot.pinned = false;
        slot.color_group_id = Some(new_cg_id);
        if let TabSlotKind::Nested(sub) = &slot.kind {
            tx.ids_mut().sync_from_tree(sub);
        }
        let mut content_ids = Vec::new();
        slot.collect_content_ids(&mut content_ids);
        events.push(WorkspaceLifecycleEvent::AttachedFromTransfer {
            slot_id: slot.id,
            content_ids,
            to_window,
            to_group: new_group_id,
        });
    }
    let mut new_group_node = TabGroupNode::new(new_group_id, slots);
    new_group_node.color_groups.push(color_group);
    let new_leaf = LayoutNode::TabGroup(new_group_node);
    let replaced = replace_group_with_split(
        tx.draft_root_mut(),
        target_group_id,
        new_split_id,
        orientation,
        new_leaf,
        place_before,
    );
    if !replaced {
        return Err(WorkspaceError::GroupNotFound(target_group_id));
    }
    tx.mutate(|root, ids| ids.sync_from_tree(root));
    tx.set_focused_group(new_group_id);
    tx.mark_exit_zoom();
    for ev in &events {
        tx.push_event(ev.clone());
    }
    let commit = tx.commit()?;
    Ok(commit.events)
}

fn hit_content_edge(
    content: LayoutRect,
    cursor: Point2D,
    policy: &DragPolicy,
) -> Option<(DockEdge, LayoutRect)> {
    let edge_w = (content.width * policy.edge_zone_ratio)
        .clamp(policy.edge_zone_min_dp, policy.edge_zone_max_dp)
        .min(content.width * 0.45);
    let edge_h = (content.height * policy.edge_zone_ratio)
        .clamp(policy.edge_zone_min_dp, policy.edge_zone_max_dp)
        .min(content.height * 0.45);

    let d_left = cursor.x - content.x;
    let d_right = content.right() - cursor.x;
    let d_top = cursor.y - content.y;
    let d_bottom = content.bottom() - cursor.y;

    let mut best: Option<(f64, DockEdge, LayoutRect)> = None;
    let candidates = [
        (
            d_left <= edge_w,
            d_left,
            DockEdge::Left,
            LayoutRect::new(content.x, content.y, content.width * 0.5, content.height),
        ),
        (
            d_right <= edge_w,
            d_right,
            DockEdge::Right,
            LayoutRect::new(
                content.x + content.width * 0.5,
                content.y,
                content.width * 0.5,
                content.height,
            ),
        ),
        (
            d_top <= edge_h,
            d_top,
            DockEdge::Top,
            LayoutRect::new(content.x, content.y, content.width, content.height * 0.5),
        ),
        (
            d_bottom <= edge_h,
            d_bottom,
            DockEdge::Bottom,
            LayoutRect::new(
                content.x,
                content.y + content.height * 0.5,
                content.width,
                content.height * 0.5,
            ),
        ),
    ];

    for (in_zone, dist, edge, rect) in candidates {
        if in_zone && best.as_ref().is_none_or(|(b_dist, _, _)| dist < *b_dist) {
            best = Some((dist, edge, rect));
        }
    }
    best.map(|(_, edge, rect)| (edge, rect))
}

fn attach_slot_as_split(
    workspace: &mut Workspace,
    slot: TabSlot,
    target_group_id: NodeId,
    orientation: SplitOrientation,
    place_before: bool,
) -> Result<Vec<WorkspaceLifecycleEvent>, WorkspaceError> {
    let slot_id = slot.id;
    let mut content_ids = Vec::new();
    slot.collect_content_ids(&mut content_ids);
    let to_window = workspace.window_id();

    let mut tx = workspace.begin_transaction();
    let new_group_id = tx.ids_mut().next_node_id();
    let new_split_id = tx.ids_mut().next_node_id();
    if let TabSlotKind::Nested(sub) = &slot.kind {
        tx.ids_mut().sync_from_tree(sub);
    }
    let new_leaf = LayoutNode::TabGroup(TabGroupNode::new(new_group_id, vec![slot]));
    let replaced = replace_group_with_split(
        tx.draft_root_mut(),
        target_group_id,
        new_split_id,
        orientation,
        new_leaf,
        place_before,
    );
    if !replaced {
        return Err(WorkspaceError::GroupNotFound(target_group_id));
    }
    tx.mutate(|root, ids| ids.sync_from_tree(root));
    tx.set_focused_group(new_group_id);
    tx.mark_exit_zoom();
    tx.push_event(WorkspaceLifecycleEvent::AttachedFromTransfer {
        slot_id,
        content_ids,
        to_window,
        to_group: new_group_id,
    });
    let commit = tx.commit()?;
    Ok(commit.events)
}

fn replace_group_with_split(
    node: &mut LayoutNode,
    target_group_id: NodeId,
    new_split_id: NodeId,
    orientation: SplitOrientation,
    new_leaf: LayoutNode,
    place_before: bool,
) -> bool {
    match node {
        LayoutNode::TabGroup(g) if g.id == target_group_id => {
            let existing = std::mem::replace(
                node,
                LayoutNode::TabGroup(TabGroupNode::new(NodeId::new(0), Vec::new())),
            );
            let children = if place_before {
                vec![new_leaf, existing]
            } else {
                vec![existing, new_leaf]
            };
            *node = LayoutNode::Split(crate::tree::SplitNode::new_equal(
                new_split_id,
                orientation,
                children,
            ));
            true
        }
        LayoutNode::TabGroup(g) => {
            for slot in &mut g.slots {
                if let TabSlotKind::Nested(sub) = &mut slot.kind {
                    if replace_group_with_split(
                        sub,
                        target_group_id,
                        new_split_id,
                        orientation,
                        new_leaf.clone(),
                        place_before,
                    ) {
                        return true;
                    }
                }
            }
            false
        }
        LayoutNode::Split(s) => {
            for child in &mut s.children {
                if replace_group_with_split(
                    child,
                    target_group_id,
                    new_split_id,
                    orientation,
                    new_leaf.clone(),
                    place_before,
                ) {
                    return true;
                }
            }
            false
        }
    }
}

/// 标签撕出独立窗口时的默认相对源窗口缩放比例。
pub const DEFAULT_TEAR_OUT_SIZE_RATIO: f32 = 0.85;

/// 标签撕出独立窗口时的默认最小逻辑尺寸（宽 × 高，单位：dp）。
pub const DEFAULT_TEAR_OUT_MIN_SIZE: (f32, f32) = (480.0, 360.0);

/// 标签撕出独立窗口时的尺寸计算规格。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TearOutWindowSizeSpec {
    /// 相对源窗口尺寸的缩放比例（非有限或非正值时回退为 `1.0`）。
    pub ratio: f32,
    /// 撕出独立窗口允许的最小逻辑尺寸 `(width, height)`。
    pub min_size: (f32, f32),
}

impl Default for TearOutWindowSizeSpec {
    fn default() -> Self {
        Self {
            ratio: DEFAULT_TEAR_OUT_SIZE_RATIO,
            min_size: DEFAULT_TEAR_OUT_MIN_SIZE,
        }
    }
}

impl TearOutWindowSizeSpec {
    /// 构造撕出独立窗口尺寸计算规格。
    #[must_use]
    pub const fn new(ratio: f32, min_size: (f32, f32)) -> Self {
        Self { ratio, min_size }
    }

    /// 按当前规格、源窗口尺寸与目标显示器工作区计算撕出窗口的逻辑尺寸。
    #[must_use]
    pub fn compute(self, source_window_size: (f32, f32), work_area: WorkAreaRect) -> (f32, f32) {
        compute_tear_out_window_size(source_window_size, work_area, self.min_size, self.ratio)
    }
}

/// 按源窗口比例计算撕出独立窗口尺寸，并安全钳制到显示器工作区与最小尺寸范围内。
///
/// 边界处理规则：
/// - `ratio` 为 `NaN`、无穷大或非正值时回退为 `1.0`；
/// - `min_size` 分量为 `NaN`、无穷大或非正值时清洗为 `1.0`；
/// - `source_window_size` 分量为 `NaN`、无穷大或非正值时回退至对应最小尺寸；
/// - 当显示器工作区有效（宽或高 `> 0`）且工作区本身小于 `min_size`（极小工作区）时，
///   优先保证结果不超过工作区尺寸，避免窗口溢出屏幕或触发 `clamp` 异常。
#[must_use]
pub fn compute_tear_out_window_size(
    source_window_size: (f32, f32),
    work_area: WorkAreaRect,
    min_size: (f32, f32),
    ratio: f32,
) -> (f32, f32) {
    let effective_ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let max_w = (work_area.width > 0).then_some(work_area.width as f32);
    let max_h = (work_area.height > 0).then_some(work_area.height as f32);

    let width = clamp_tear_out_axis(source_window_size.0, min_size.0, max_w, effective_ratio);
    let height = clamp_tear_out_axis(source_window_size.1, min_size.1, max_h, effective_ratio);
    (width, height)
}

fn clamp_tear_out_axis(
    source_extent: f32,
    min_extent: f32,
    work_area_max: Option<f32>,
    ratio: f32,
) -> f32 {
    let safe_min = if min_extent.is_finite() && min_extent > 0.0 {
        min_extent
    } else {
        1.0
    };

    let scaled = if source_extent.is_finite() && source_extent > 0.0 {
        let product = source_extent * ratio;
        if product.is_finite() {
            product
        } else {
            work_area_max.unwrap_or(safe_min)
        }
    } else {
        safe_min
    };

    match work_area_max {
        Some(max_extent) if max_extent < safe_min => max_extent,
        Some(max_extent) => scaled.clamp(safe_min, max_extent),
        None => scaled.max(safe_min),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::WorkspacePolicy;

    fn make_window(
        win_id: u64,
        is_main: bool,
        bounds: LayoutRect,
        content_ids: &[u64],
    ) -> (LiveWindowEntry, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WindowId::new(win_id),
            is_main,
            ContentId::new(content_ids[0]),
            WorkspacePolicy::default(),
        );
        let group_id = ws.root().first_group_id().unwrap();
        let mut slots = vec![ws.root().find_group(group_id).unwrap().slots[0].id];
        for &cid in &content_ids[1..] {
            let sid = ws.add_tab(group_id, ContentId::new(cid), false).unwrap();
            slots.push(sid);
        }
        let entry = LiveWindowEntry::new(
            WindowId::new(win_id),
            is_main,
            bounds,
            ws,
            SnapshotLayoutMetrics::default(),
        );
        (entry, slots)
    }

    #[test]
    fn detach_hysteresis_and_seamless_multi_round_trip_reattach() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(100.0, 100.0, 900.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(1100.0, 100.0, 800.0, 600.0),
            &[30],
        );
        let tab2 = slots_a[1];

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab2,
                press_cursor: Point2D::new(600.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        // 1. 滞回带内（距标签栏底 136 仅 20dp <= 36dp）：保持 AttachedInTabStrip，绝不拆窗。
        let step_hyst = session
            .update(Point2D::new(600.0, 156.0), false, false)
            .unwrap();
        assert!(matches!(
            step_hyst.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip { .. })
        ));
        assert_eq!(session.windows().len(), 2);

        // 2. 垂直偏离超过 36dp（y = 180，距 136 为 44dp）：立刻拆出为真实独立窗口！
        let step_detach = session
            .update(Point2D::new(600.0, 180.0), false, false)
            .unwrap();
        let new_win_id = match step_detach.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                new_window_bounds,
                duplicated,
                ..
            } => {
                assert!(!duplicated);
                assert_eq!(new_window_bounds.width, 900.0);
                assert_eq!(new_window_bounds.height, 600.0);
                // 光标锚定：窗口 y = cursor.y - grab_offset_in_tab.y = 180 - 18 = 162
                assert!((new_window_bounds.y - 162.0).abs() < 0.01);
                new_window_id
            }
            other => panic!("expected DetachedToNewLiveWindow, got {:?}", other),
        };
        assert_eq!(session.windows().len(), 3);

        // 3. 拖到窗口 B 标签栏磁吸带（y = 115，在 [92, 144] 内）：立刻无缝吸回并销毁临时真窗！
        let step_reattach_b = session
            .update(Point2D::new(1250.0, 115.0), false, false)
            .unwrap();
        assert!(matches!(
            step_reattach_b.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == new_win_id && target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );

        // 4. 在滞回带内（y = 160，距标签栏底 136 为 24dp <= 36dp）：不抽搐拆窗。
        let step_stay = session
            .update(Point2D::new(1250.0, 160.0), false, false)
            .unwrap();
        assert!(matches!(
            step_stay.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip { window_id, .. }) if window_id == WindowId::new(2)
        ));

        // 5. 再次拉出超过 36dp -> 再次拆出真窗 -> 拖回原窗口 A 标签栏吸回 -> 松手提交！
        let step_detach2 = session
            .update(Point2D::new(1250.0, 190.0), false, false)
            .unwrap();
        assert!(matches!(
            step_detach2.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));
        assert_eq!(session.windows().len(), 3);

        let step_reattach_a = session
            .update(Point2D::new(300.0, 118.0), false, false)
            .unwrap();
        assert!(matches!(
            step_reattach_a.action,
            LiveTabDragAction::ReattachedToTabStrip { target_window_id, .. } if target_window_id == WindowId::new(1)
        ));
        assert_eq!(session.windows().len(), 2);

        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. } if active_window_id == WindowId::new(1)
        ));
    }

    #[test]
    fn single_tab_window_moves_directly_and_reattaches_into_other_window() {
        let (win_a, slots_a) =
            make_window(1, false, LayoutRect::new(100.0, 100.0, 800.0, 500.0), &[10]);
        let (win_b, _) = make_window(2, true, LayoutRect::new(1000.0, 100.0, 900.0, 600.0), &[20]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[0],
                press_cursor: Point2D::new(200.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        // 拖动单标签窗口直接移动原窗（绝不新建重复窗口）
        let move_step = session
            .update(Point2D::new(250.0, 200.0), false, false)
            .unwrap();
        assert!(matches!(
            move_step.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. } if window_id == WindowId::new(1)
        ));
        assert_eq!(session.windows().len(), 2);

        // 拖入窗口 B 标签栏：立刻吸回合并且原单标签窗口消失
        let reattach = session
            .update(Point2D::new(1150.0, 118.0), false, false)
            .unwrap();
        assert!(matches!(
            reattach.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 1);
    }

    #[test]
    fn cancel_atomically_rolls_back_after_detach_and_reattach() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(100.0, 100.0, 900.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(1100.0, 100.0, 800.0, 600.0),
            &[30],
        );
        let tab2 = slots_a[1];

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab2,
                press_cursor: Point2D::new(600.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let _ = session
            .update(Point2D::new(600.0, 220.0), false, false)
            .unwrap();
        assert_eq!(session.windows().len(), 3);

        let rolled = session.cancel();
        assert!(matches!(
            rolled.action,
            LiveTabDragAction::RolledBack { ref destroyed_temp_windows, .. } if destroyed_temp_windows.len() == 1
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(1))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );
    }

    #[test]
    fn edge_split_and_alt_nest_indicators_commit_cleanly() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        // 拆出真窗
        let _ = session
            .update(Point2D::new(500.0, 120.0), false, false)
            .unwrap();
        // 拖到窗口 B 内容区右边缘（x = 1660, y = 300）
        let edge_step = session
            .update(Point2D::new(1660.0, 300.0), false, false)
            .unwrap();
        assert!(matches!(
            edge_step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(LiveDockIndicator {
                    target_window_id,
                    is_nest: false,
                    candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                    ..
                }),
                ..
            } if target_window_id == WindowId::new(2)
        ));

        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { target_window_id, .. } if target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .collect_group_ids()
                .len(),
            2
        );
    }

    #[test]
    fn maximized_source_restores_normal_bounds_and_ctrl_duplicates() {
        let (mut win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 1920.0, 1040.0),
            &[10, 20],
        );
        win_a = win_a.with_normal_bounds(LayoutRect::new(120.0, 80.0, 1024.0, 720.0));

        let mut session = LiveTabDragSession::begin(
            vec![win_a],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(1200.0, 18.0),
                duplicate_requested: true,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let detached = session
            .update(Point2D::new(1200.0, 120.0), true, false)
            .unwrap();
        match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_bounds,
                duplicated,
                ..
            } => {
                assert!(duplicated);
                assert_eq!(new_window_bounds.width, 1024.0);
                assert_eq!(new_window_bounds.height, 720.0);
            }
            other => panic!("expected DetachedToNewLiveWindow, got {:?}", other),
        }
        // 源窗口保留 2 个原标签，新真窗持有克隆标签
        assert_eq!(
            session
                .window(WindowId::new(1))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );
        assert_eq!(session.windows().len(), 2);
    }

    #[test]
    fn same_window_cross_group_direct_tab_bar_merge_selects_insert_index() {
        let mut ws = Workspace::new(
            WindowId::new(1),
            true,
            ContentId::new(10),
            WorkspacePolicy::default(),
        );
        let left_group = ws.focused_group_id();
        let tab_a1 = ws.root().find_group(left_group).unwrap().slots[0].id;
        let _tab_a2 = ws.add_tab(left_group, ContentId::new(11), false).unwrap();
        let (right_group, _, _) = ws
            .split_group(left_group, crate::SplitDirection::Right, ContentId::new(20))
            .unwrap();
        let _tab_b2 = ws.add_tab(right_group, ContentId::new(21), false).unwrap();

        let win = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );

        let mut session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab_a1,
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        // Drag directly across to the right group's tab bar (x = 760 is near the second tab of right group [500..1000]).
        let step = session
            .update(Point2D::new(760.0, 18.0), false, false)
            .unwrap();
        match step.action {
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                target_group_id,
                insert_index,
                ..
            } => {
                assert_eq!(target_window_id, WindowId::new(1));
                assert_eq!(target_group_id, right_group);
                assert!(insert_index <= 2);
            }
            LiveTabDragAction::ReorderedInTabStrip {
                window_id,
                group_id,
                insert_index,
                ..
            } => {
                assert_eq!(window_id, WindowId::new(1));
                assert_eq!(group_id, right_group);
                assert!(insert_index <= 2);
            }
            other => panic!("expected direct cross-group tab bar merge, got {other:?}"),
        }

        // Still a single window with 3 tabs in the right group and 1 tab remaining in the left group.
        assert_eq!(session.windows().len(), 1);
        let ws_after = &session.window(WindowId::new(1)).unwrap().workspace;
        assert_eq!(
            ws_after.root().find_group(left_group).unwrap().slots.len(),
            1
        );
        assert_eq!(
            ws_after.root().find_group(right_group).unwrap().slots.len(),
            3
        );
    }

    #[test]
    fn cross_window_tab_bar_magnetic_snap_within_8dp_reattaches() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 100.0, 800.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(900.0, 100.0, 800.0, 600.0),
            &[30, 40],
        );

        let policy = DragPolicy {
            tab_reattach_margin: 8.0,
            ..DragPolicy::default()
        };

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(450.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            policy,
        )
        .unwrap();

        // Detach into an ephemeral live window first.
        let detached = session
            .update(Point2D::new(450.0, 240.0), false, false)
            .unwrap();
        assert!(matches!(
            detached.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));

        // Approach 6dp above Window B's tab bar (y = 100 - 6 = 94, within +-8dp magnetic snap band).
        let snapped = session
            .update(Point2D::new(1250.0, 94.0), false, false)
            .unwrap();
        assert!(matches!(
            snapped.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            3
        );
    }
    #[test]
    fn vertical_strip_main_axis_mirroring_reorders_tears_out_and_reattaches() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            vertical_strip_pinned: true,
            vertical_strip_width_dp: 240.0,
            ..WorkspacePolicy::default()
        };

        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s1 = ws.root().find_group(g).unwrap().slots[0].id;
        let s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();
        let s3 = ws.add_tab(g, ContentId::new(103), false).unwrap();
        let _ = s1;

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1280.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: s1,
                press_cursor: Point2D::new(100.0, 50.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
        )
        .unwrap();

        // 1. 垂直栏内纵向拖动（y = 120.0）完成重排，并显示水平 2px 插入线。
        let reordered = session
            .update(Point2D::new(100.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            reordered.action,
            LiveTabDragAction::ReorderedInTabStrip { .. }
        ));
        let line = session
            .insert_indicator_rect()
            .expect("vertical strip insert line");
        assert!((line.height - 2.0).abs() < 1e-6);
        assert!(line.width > 100.0);

        // 2. 横向偏离 20dp（<= 36dp）保持贴附态滞回带。
        let hyster = session
            .update(Point2D::new(260.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            hyster.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip {
                is_vertical: true,
                ..
            })
        ));
        let _ = hyster;

        // 3. 横向偏离超过 36dp（240 + 40 = 280）立即拆窗为独立真窗。
        let detached = session
            .update(Point2D::new(280.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            detached.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));

        // 4. 拖回垂直栏右缘 +6dp（246dp，在 ±8dp 磁吸带内）立即吸回。
        let reattached = session
            .update(Point2D::new(246.0, 80.0), false, false)
            .unwrap();
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip { .. }
        ));
        let _ = (s2, s3);
    }

    #[test]
    fn vertical_strip_same_window_edge_dock_creates_split_pane() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            ..WorkspacePolicy::default()
        };
        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s1 = ws.root().find_group(g).unwrap().slots[0].id;
        let _s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1200.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: s1,
                press_cursor: Point2D::new(100.0, 50.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let _ = session
            .update(Point2D::new(320.0, 100.0), false, false)
            .unwrap();
        // 拖向同窗右侧内容区边缘（x = 1170, y = 400）触发 EdgeSplit(Right)。
        let hovered = session
            .update(Point2D::new(1170.0, 400.0), false, false)
            .unwrap();
        assert!(matches!(
            hovered.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(LiveDockIndicator {
                    candidate: DockCandidate::EdgeSplit {
                        edge: DockEdge::Right,
                        ..
                    },
                    ..
                }),
                ..
            }
        ));
        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        assert!(matches!(
            session.window(WindowId::new(1)).unwrap().workspace.root(),
            crate::tree::LayoutNode::Split(_)
        ));
    }

    #[test]
    fn color_group_header_drag_reorders_detaches_and_docks_whole_group() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            ..WorkspacePolicy::default()
        };
        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();
        let s3 = ws.add_tab(g, ContentId::new(103), false).unwrap();
        let cg = ws
            .create_color_group(g, &[s2, s3], "Work", crate::tree::TabGroupColor::Blue)
            .unwrap();

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1200.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin_color_group(
            vec![entry],
            WindowId::new(1),
            cg,
            Point2D::new(100.0, 80.0),
            2,
            DragPolicy::default(),
        )
        .unwrap();

        // 横向拉出 > 36dp 整组拆窗为独立真窗（含 2 个标签与色彩组）。
        let detached = session
            .update(Point2D::new(300.0, 80.0), false, false)
            .unwrap();
        let new_win_id = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert_eq!(
            session
                .window(new_win_id)
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );

        // 拖向原窗右侧边缘停靠成独立分屏窗格。
        let _ = session
            .update(Point2D::new(1170.0, 400.0), false, false)
            .unwrap();
        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        let main_ws = &session.window(WindowId::new(1)).unwrap().workspace;
        assert!(matches!(main_ws.root(), crate::tree::LayoutNode::Split(_)));
        assert_eq!(main_ws.root().top_level_slot_count(), 3);
    }

    #[test]
    fn compute_tear_out_window_size_scales_and_clamps_normally() {
        let work_area = WorkAreaRect::new(0, 0, 1920, 1040);
        let size = compute_tear_out_window_size((1200.0, 800.0), work_area, (480.0, 360.0), 0.75);
        assert_eq!(size, (900.0, 600.0));

        // 缩放后低于最小尺寸时，抬升至 min_size。
        let small = compute_tear_out_window_size((500.0, 400.0), work_area, (480.0, 360.0), 0.5);
        assert_eq!(small, (480.0, 360.0));

        // 超过工作区时，钳制到工作区边界。
        let oversized =
            compute_tear_out_window_size((2400.0, 1500.0), work_area, (480.0, 360.0), 0.9);
        assert_eq!(oversized, (1920.0, 1040.0));

        let spec = TearOutWindowSizeSpec::default();
        assert_eq!(spec.compute((1000.0, 800.0), work_area), (850.0, 680.0));
    }

    #[test]
    fn compute_tear_out_window_size_handles_nan_negative_and_tiny_work_area() {
        // 极小工作区（小于 min_size）必须钳制到工作区大小而不触发 panic。
        let tiny_work_area = WorkAreaRect::new(0, 0, 320, 240);
        let tiny_size =
            compute_tear_out_window_size((1200.0, 800.0), tiny_work_area, (480.0, 360.0), 0.8);
        assert_eq!(tiny_size, (320.0, 240.0));

        // NaN、负值、无穷大输入均应安全清洗为有限正值。
        let normal_work_area = WorkAreaRect::new(-1920, 0, 1920, 1080);
        let sanitized = compute_tear_out_window_size(
            (f32::NAN, -200.0),
            normal_work_area,
            (-10.0, f32::INFINITY),
            f32::NAN,
        );
        assert_eq!(sanitized, (1.0, 1.0));

        // 负比例回退为 1.0，超大源窗口溢出时钳制到工作区。
        let overflowed = compute_tear_out_window_size(
            (f32::MAX, 600.0),
            normal_work_area,
            (480.0, 360.0),
            -0.5,
        );
        assert_eq!(overflowed, (1920.0, 600.0));

        // 无效工作区（非正宽高）时回落到 min_size 下限约束。
        let invalid_work_area = WorkAreaRect::new(0, 0, 0, -100);
        let fallback =
            compute_tear_out_window_size((1000.0, 200.0), invalid_work_area, (480.0, 360.0), 0.8);
        assert_eq!(fallback, (800.0, 360.0));
    }
}
