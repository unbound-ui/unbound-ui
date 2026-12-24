//! 浏览器式实时 Tab 拆窗拖出、标签栏 `0ms` 实时合入与内容区延迟预览状态机（ADR-0054 / ADR-0067）。
//!
//! 本模块零 GPU、零平台依赖，将工作区标签与整窗拖拽建模为混合停靠双态状态机：
//! - [`LiveTabDragPhase::AttachedInTabStrip`]：标签位于某个窗口的可见标签栏内，主轴拖动 `0ms` 实时重排；
//! - [`LiveTabDragPhase::DetachedLiveWindow`]：偏离超过脱离阈值（默认 `36dp`）瞬间拆出为
//!   独立真窗口（嵌套工作台自动经 `Workspace::from_detached_slot` 拆去外层壳）并锚定光标跟随；
//!   拖入任意嵌套层级可见标签栏 `±8dp` 磁吸带（深度优先）时拥有 `0ms` 绝对优先权，立即清除内容区预览并实时合入/重排；
//!   悬停目标窗内容区四象限或按住 `Alt` 嵌套时，经 `80ms` 防掠过迟滞与 `12dp` 退出滞回带仅更新
//!   `hover_indicator: Option<LiveDockIndicator>` 延迟预览态，不提前改写目标窗 `Workspace` 树、不隐藏被拖窗口，
//!   并透出半透明跟随信号（`PREVIEW_DRAGGED_WINDOW_ALPHA = 0.65`）；
//! - 仅在最终 `commit` 且目标窗 `accepts_dock_drop` 二次校验通过时才执行延迟原子分屏/嵌套并记 1 条撤销，
//!   `Esc` 取消或移出预览区时零改树、撤销栈洁净。

use std::collections::HashSet;
use std::fmt;

use crate::docking::{
    BaselineHitSnapshot, DockCandidate, DockEdge, GroupHitSnapshot, LayoutRect,
    OsTopmostWindowHint, Point2D, SnapshotLayoutMetrics, TabCardHitSnapshot,
    detect_content_quadrant_edge, is_within_content_quadrant_hysteresis,
};
use crate::drag::{
    SlowDragDropOutcome, SlowDragGroupIntent, SlowDragGroupStateMachine, SlowDragHoverTarget,
    TabStripMainAxis,
};
use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ColorGroupId, ContentId, IdGenerator, NodeId, SlotId, WindowId};
use crate::persistence::WorkAreaRect;
use crate::policy::DragPolicy;
use crate::tree::{
    LayoutNode, SplitDirection, TabColorGroup, TabGroupColor, TabGroupNode, TabSlot, TabSlotKind,
};
use crate::undo::TopologyChangeKind;
use crate::workspace::Workspace;

/// 默认标签栏即时吸回上下磁吸容差（单位：dp）。
pub const DEFAULT_TAB_REATTACH_MARGIN_DP: f64 = 8.0;

/// 实时试停期间内容区四象限分屏与 `Alt` 嵌套的默认退出滞回带宽度（单位：dp）。
pub const DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP: f64 = 12.0;

/// 内容区四象限分屏与 `Alt` 嵌套悬停预览的默认防掠过迟滞时长（单位：毫秒）。
pub const DEFAULT_LIVE_DOCK_DWELL_MS: u64 = 80;

/// 内容区悬停预览期间被拖拽窗口的推荐半透明跟随不透明度（`0.65`）。
pub const PREVIEW_DRAGGED_WINDOW_ALPHA: f32 = 0.65;

/// 参与浏览器式实时拆窗/吸回会话的单个窗口状态。
#[derive(Clone, Debug)]
pub struct LiveWindowEntry {
    /// 窗口唯一标识。
    pub window_id: WindowId,
    /// 可选原生平台窗口句柄（如 Win32 `HWND`），用于与外部 OS Z 序探测表关联。
    pub native_handle: Option<isize>,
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
    /// 当前窗口是否接受停靠落点（默认为 `true`；为 `false` 时作为实体拒收窗阻断穿透）。
    pub accepts_dock_drop: bool,
}

impl LiveWindowEntry {
    /// 构造常规窗口条目（默认 `normal_bounds == bounds`，`native_handle == None`，`accepts_dock_drop == true`）。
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
            native_handle: None,
            is_main_window,
            bounds,
            normal_bounds: bounds,
            workspace,
            metrics,
            accepts_dock_drop: true,
        }
    }

    /// 显式设置当前窗口是否接受停靠落点（`false` 时不触发实时试停靠且阻断后方窗穿透）。
    #[must_use]
    pub const fn with_accepts_dock_drop(mut self, accepts_dock_drop: bool) -> Self {
        self.accepts_dock_drop = accepts_dock_drop;
        self
    }

    /// 显式绑定原生平台窗口句柄（如 Win32 `HWND`）。
    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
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

/// 拆出真窗悬停至其他窗格内容区边缘、中心或按住 `Alt` 时的停靠落点描述。
#[derive(Clone, Debug, PartialEq)]
pub struct LiveDockIndicator {
    /// 目标窗口标识。
    pub target_window_id: WindowId,
    /// 命中的目标标签组标识。
    pub target_group_id: NodeId,
    /// 停靠候选（内容区四向分屏 `EdgeSplit`、标签栏插入 `TabBarInsert` 或 `Alt` 嵌套 `Nest`）。
    pub candidate: DockCandidate,
    /// 目标窗口内对应热区或预期落点矩形（统一逻辑坐标系 dp）。
    pub indicator_rect: LayoutRect,
    /// 是否为 `Alt` 嵌套指示。
    pub is_nest: bool,
}

/// 浏览器式实时 Tab 拖拽当前所处阶段。
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragPhase {
    /// 贴附在某个窗口的可见标签栏内，水平或垂直拖动实时重排。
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
        /// 当前所在标签栏是否为垂直标签栏（决定主轴镜像方向）。
        is_vertical: bool,
    },
    /// 已拆出为 100% 不透明独立真窗口（或正在拖动单标签整窗），锚定光标实时跟随或在目标窗实时试停。
    DetachedLiveWindow {
        /// 当前跟随光标移动的真窗口标识（试停期间可能处于隐藏态）。
        live_window_id: WindowId,
        /// 该真窗口内承载被拖标签的标签组标识。
        group_id: NodeId,
        /// 当前被拖动的标签槽位标识。
        slot_id: SlotId,
        /// 真窗口当前外框逻辑矩形（dp）。
        window_bounds: LayoutRect,
        /// 是否为临时拆出的新窗口（`false` 表示拖动原有的单标签窗口本身）。
        is_ephemeral_window: bool,
        /// 当前在目标窗口内容区激活的实时停靠落点描述（四象限分屏 / `Alt` 嵌套）。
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
    /// 在标签栏内完成水平或垂直实时重排。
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
    /// 独立真窗口实时跟随光标移动（或已在目标窗内进入无预览实时试停态）。
    MovedLiveWindow {
        window_id: WindowId,
        new_bounds: LayoutRect,
        indicator: Option<LiveDockIndicator>,
    },
    /// 拖动真窗进入目标窗口标签栏磁吸带瞬间无缝吸回，并在试停期隐藏原窗口待最终提交/取消收敛。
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
    /// 在内容区四象限分屏或 `Alt` 嵌套试停激活时松手：固化目标窗布局并统一销毁临时真窗。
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
    /// 本步进入试停隐藏保护态（隐藏而不销毁）的窗口标识列表。
    pub hidden_windows: Vec<WindowId>,
    /// 本步从试停隐藏态复显回自由空间的窗口标识列表。
    pub shown_windows: Vec<WindowId>,
    /// 本步提交后应由宿主权威销毁回收的隐藏窗口标识列表（默认为空）。
    pub destroyed_windows: Vec<WindowId>,
    /// 本步提交时由 `Ctrl` 复制产生的 `(占位 ContentId, 源 ContentId)` 映射表，供壳层经 `CloneProvider` 回填真实克隆 ID。
    pub cloned_content_origins: Vec<(ContentId, ContentId)>,
    /// 本步是否已处于或刚刚触发目标窗口真实 `Workspace` 实时试停改树（如整窗拖入标签栏）。
    pub live_dock_applied: bool,
    /// 本步是否处于内容区延迟停靠预览态，供宿主将被拖窗口设为半透明跟随（`alpha = 0.65`）；
    /// 离开预览区、合入标签栏、`commit` 或 `cancel` 时自动回落为 `false`（复原 `1.0`）。
    pub dim_dragged_window: bool,
}

impl LiveTabDragStep {
    fn new(
        action: LiveTabDragAction,
        phase: Option<LiveTabDragPhase>,
        lifecycle_events: Vec<WorkspaceLifecycleEvent>,
    ) -> Self {
        Self {
            action,
            phase,
            lifecycle_events,
            hidden_windows: Vec::new(),
            shown_windows: Vec::new(),
            destroyed_windows: Vec::new(),
            cloned_content_origins: Vec::new(),
            live_dock_applied: false,
            dim_dragged_window: false,
        }
    }

    /// 返回本步是否需要将当前被拖拽窗口设为半透明跟随（`alpha = 0.65`）。
    #[must_use]
    pub const fn should_dim_dragged_window(&self) -> bool {
        self.dim_dragged_window
    }
}

/// 浏览器式实时 Tab 拖拽启动或执行错误。
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragError {
    WindowNotFound(WindowId),
    SlotNotFound(SlotId),
    Workspace(WorkspaceError),
    UnsupportedDockCandidate(DockCandidate),
}

impl fmt::Display for LiveTabDragError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowNotFound(id) => write!(f, "live tab drag window not found: {:?}", id),
            Self::SlotNotFound(id) => write!(f, "live tab drag slot not found: {:?}", id),
            Self::Workspace(err) => write!(f, "workspace error during live tab drag: {}", err),
            Self::UnsupportedDockCandidate(candidate) => {
                write!(f, "unsupported live dock candidate: {:?}", candidate)
            }
        }
    }
}

impl std::error::Error for LiveTabDragError {}

impl From<WorkspaceError> for LiveTabDragError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

/// 冻结目标窗口快照后的单次热区探测结果。
/// 整窗拖入目标窗标签栏磁吸带时的内部合入参数包。
struct WholeWindowTabBarDockInput {
    live_window_id: WindowId,
    group_id: NodeId,
    slot_id: SlotId,
    new_bounds: LayoutRect,
    is_ephemeral_window: bool,
    target_window_id: WindowId,
    target_group_id: NodeId,
    insert_index: usize,
    target_tab_bar_rect: LayoutRect,
    hidden_windows: Vec<WindowId>,
    shown_windows: Vec<WindowId>,
}

enum FrozenHoverHit {
    ReattachTabStrip {
        target_window_id: WindowId,
        target_group_id: NodeId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
        target_is_vertical: bool,
    },
    ContentDock(LiveDockIndicator),
}

/// 起拖前保存的单窗快照，用于 `Esc`/右键/系统中断原子回滚与最终原子撤销压栈。
#[derive(Clone, Debug)]
struct BaselineWindowState {
    entry: LiveWindowEntry,
}

/// 进入目标窗口时冻结的热区基准快照与移入前目标工作区备份。
#[derive(Clone, Debug)]
struct FrozenTargetState {
    window_id: WindowId,
    window_bounds: LayoutRect,
    snapshot: BaselineHitSnapshot,
    pre_dock_workspace: Workspace,
}

/// 正在等待防掠过迟滞（默认 `80ms`）的停靠候选。
#[derive(Clone, Debug)]
struct PendingDwellState {
    indicator: LiveDockIndicator,
    entered_at_ms: u64,
}

/// 当前已实时写入目标窗口的停靠状态。
#[derive(Clone, Debug)]
struct ActiveLiveDockState {
    indicator: LiveDockIndicator,
    attached_slot_id: SlotId,
    live_window_id: WindowId,
    undo_kind: TopologyChangeKind,
}

/// 若拆出的独立窗由 `TabSlotKind::Nested` 拆包而来，保留外层元信息以便重新合入其他窗时完整打包。
#[derive(Clone, Debug)]
struct UnwrappedNestedMeta {
    original_slot_id: SlotId,
    custom_title: Option<String>,
}

/// 从活窗克隆出的待合入载荷（不破坏原活窗以便移出复显）。
enum DetachedDockPayload {
    SingleSlot(TabSlot),
    ColorGroup(TabColorGroup, Vec<TabSlot>),
    /// 单组多标签整窗载荷：拖入标签栏/中心按序展平，拖入边缘形成独立分屏组。
    TabGroup(TabGroupNode),
    /// 含分屏子树整窗载荷：拖入边缘保留完整分屏子树，拖入标签栏/中心包装为嵌套工作台。
    SplitSubtree(LayoutNode),
}

/// 慢拖成组/入组双标签预览快照（供 UI 层同时高亮框住被拖标签与目标标签）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupMergePreview {
    /// 当前窗口标识。
    pub window_id: WindowId,
    /// 当前标签组标识。
    pub group_id: NodeId,
    /// 被拖拽的标签槽位标识。
    pub dragged_slot_id: SlotId,
    /// 被悬停的目标标签槽位标识。
    pub target_slot_id: SlotId,
    /// 拖入已有组时为 `Some(已有组 ID)`；未分组互拖新建组时为 `None`。
    pub existing_color_group: Option<ColorGroupId>,
    /// 预览高亮使用的语义颜色（已有组取该组颜色，新建组取按现有组数循环的预设色）。
    pub preview_color: TabGroupColor,
}

/// 按当前标签组内既有色彩组数量生成下一个默认标题与循环预设色。
fn next_default_color_group_style(existing_count: usize) -> (String, TabGroupColor) {
    let presets = TabGroupColor::presets();
    (
        format!("Group {}", existing_count.saturating_add(1)),
        presets[existing_count % presets.len()],
    )
}

/// 进入同组标签栏拖拽时冻结的卡片几何基准，用于慢拖成组无阻塞协同判定。
#[derive(Clone, Debug)]
struct SlowDragStripBaseline {
    window_id: WindowId,
    group_id: NodeId,
    tab_cards: Vec<TabCardHitSnapshot>,
    is_vertical: bool,
}

/// 浏览器式实时 Tab 拆窗、即时吸回与无预览实时试停状态机。
///
/// 持有参与拖拽的全部窗口工作区与几何矩形（按 Z 序从顶到底排列），在单次按住鼠标期间
/// 支持无限次 `AttachedInTabStrip ↔ DetachedLiveWindow` 与跨窗内容区四象限分屏/`Alt` 嵌套试停往返，
/// 并在任意时刻支持原子无损回滚。
#[derive(Clone, Debug)]
pub struct LiveTabDragSession {
    policy: DragPolicy,
    /// 当前可见活跃窗口列表（索引 0 为最顶层 Z 序）。
    windows: Vec<LiveWindowEntry>,
    /// 起拖瞬间的完整多窗快照（用于原子回滚与最终原子撤销压栈）。
    baseline_windows: Vec<BaselineWindowState>,
    /// 本次会话期间动态创建过的临时拆出窗口 ID 集合。
    ephemeral_windows: Vec<WindowId>,
    /// 试停期处于隐藏保护态的窗口（临时拆出窗或单标签源窗，绝不在试停期销毁）。
    hidden_windows: Vec<LiveWindowEntry>,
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
    /// 本次会话 `Ctrl` 复制产生的 `(占位 ContentId, 源 ContentId)` 映射记录。
    cloned_content_origins: Vec<(ContentId, ContentId)>,
    /// 若本次拖拽的是整个标签色彩组标题头，记录当前窗口内对应的色彩组 ID。
    dragged_color_group: Option<ColorGroupId>,
    /// 若当前拆出的独立窗由 `TabSlotKind::Nested` 拆包而来，记录外层元信息。
    unwrapped_nested_meta: Option<UnwrappedNestedMeta>,
    /// 外部注入的当前帧 OS 顶层窗口 Z 序命中约束。
    os_topmost_hint: OsTopmostWindowHint,
    /// 内容区四象限分屏与 `Alt` 嵌套防掠过迟滞时长（毫秒，默认 `80`）。
    live_dock_dwell_ms: u64,
    /// 实时试停退出滞回带宽度（dp，默认 `12.0`）。
    live_dock_exit_hysteresis_dp: f64,
    /// 进入目标窗口时冻结的热区基准快照与移入前目标工作区备份。
    frozen_target: Option<FrozenTargetState>,
    /// 正在等待防掠过迟滞的停靠候选。
    pending_dwell: Option<PendingDwellState>,
    /// 当前已实时写入目标窗口的停靠状态（仅用于整窗拖拽命中标签栏的 `0ms` 实时试停）。
    active_live_dock: Option<ActiveLiveDockState>,
    /// 当前在目标窗口内容区激活的纯悬停延迟预览落点（不提前改树、不隐藏被拖窗口）。
    active_content_preview: Option<LiveDockIndicator>,
    /// 上一帧的 `alt_held` 状态，用于修饰键切换时立即解除旧候选滞回。
    last_alt_held: bool,
    /// 是否由整窗标题栏拖拽发起（ADR-0067，启用多形态整窗打包与标签栏实时试停回滚）。
    whole_window_drag: bool,
    /// 同组单标签拖拽期间协同运行的慢拖成组状态机（不阻塞 `0ms` 实时重排，停留满 `400ms` 触发成组）。
    slow_drag_group: Option<SlowDragGroupStateMachine>,
    /// 当前所在标签组的冻结卡片几何基准（避免 `0ms` 重排后目标卡片位移重置慢拖计时）。
    slow_drag_strip_baseline: Option<SlowDragStripBaseline>,
    /// 最近一次 `commit` 提交产生的慢拖状态机结算结果（供宿主消费而无需维护第二份状态机）。
    last_slow_drag_outcome: Option<SlowDragDropOutcome>,
    /// 最近一次 `commit` 通过 `FormNewColorGroup` 新建的色彩组标识（供宿主弹出编辑器）。
    last_created_color_group_id: Option<ColorGroupId>,
    /// 最近一次更新时的指针全局逻辑坐标（用于提交时判定是否在目标窗内取消未生效的 `Alt` 嵌套）。
    last_cursor: Point2D,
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

        let (tab_bar_rect, grab_offset_in_tab, is_vertical, baseline_cards) = if let Some(gh) =
            group_hit
        {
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
                gh.tab_cards,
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
                Vec::new(),
            )
        };

        let dragged_slot_ref = source_group.find_slot(params.slot_id);
        let slow_drag_group = dragged_slot_ref.map(|slot| {
            SlowDragGroupStateMachine::new(
                params.slot_id,
                slot.pinned,
                slot.color_group_id,
                if is_vertical {
                    TabStripMainAxis::Vertical
                } else {
                    TabStripMainAxis::Horizontal
                },
            )
        });
        let slow_drag_strip_baseline = if baseline_cards.is_empty() {
            None
        } else {
            Some(SlowDragStripBaseline {
                window_id: params.source_window,
                group_id: source_group_id,
                tab_cards: baseline_cards,
                is_vertical,
            })
        };

        // 仅当拖动唯一顶层槽位时按单标签整窗移动路径相对窗口原点计算抓握偏移；
        // 若窗口顶层仅 1 个含多个叶子标签的嵌套工作台且拖动的是其内层子标签，
        // 需与 `update_attached` 判定语义对齐，沿用标签卡片局部抓握偏移。
        let is_dragging_unique_top_level_slot = matches!(
            source_entry.workspace.root(),
            LayoutNode::TabGroup(g) if g.id == source_group_id && g.slots.len() == 1
        );
        let grab_offset_in_window = if is_dragging_unique_top_level_slot {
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

        let live_dock_dwell_ms = policy.live_dock_dwell_ms;

        Ok(Self {
            policy,
            windows: windows_top_to_bottom,
            baseline_windows,
            ephemeral_windows: Vec::new(),
            hidden_windows: Vec::new(),
            grab_offset_in_tab,
            grab_offset_in_window,
            press_cursor: params.press_cursor,
            phase: Some(phase),
            duplicate_requested: params.duplicate_requested,
            is_singleton: params.is_singleton,
            duplicate_performed: false,
            next_window_id,
            next_cloned_id: 900_000,
            cloned_content_origins: Vec::new(),
            dragged_color_group: None,
            unwrapped_nested_meta: None,
            os_topmost_hint: OsTopmostWindowHint::Unconstrained,
            live_dock_dwell_ms,
            live_dock_exit_hysteresis_dp: DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP,
            frozen_target: None,
            pending_dwell: None,
            active_live_dock: None,
            active_content_preview: None,
            last_alt_held: false,
            whole_window_drag: false,
            slow_drag_group,
            slow_drag_strip_baseline,
            last_slow_drag_outcome: None,
            last_created_color_group_id: None,
            last_cursor: params.press_cursor,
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
        session.slow_drag_group = None;
        session.slow_drag_strip_baseline = None;
        Ok(session)
    }

    /// 启动整窗标题栏实时停靠会话（ADR-0067）。
    ///
    /// 直接进入 [`LiveTabDragPhase::DetachedLiveWindow`] 阶段（`is_ephemeral_window = false`），
    /// 复用冻结 `BaselineHitSnapshot`、`12dp` 退出滞回带、试停期隐藏复用与多形态整窗打包规则：
    /// - 单标签窗口：拆包为普通标签；
    /// - 单组多标签窗口：拖入标签栏或中心按序展平，拖入边缘成独立分屏组；
    /// - 含分屏子树窗口：拖入边缘保留完整分屏子树，拖入标签栏或中心包装为嵌套工作台。
    pub fn begin_whole_window(
        mut windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WindowId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_idx = windows_top_to_bottom
            .iter()
            .position(|w| w.window_id == source_window)
            .ok_or(LiveTabDragError::WindowNotFound(source_window))?;

        let source_entry = &windows_top_to_bottom[source_idx];
        let focused_gid = source_entry.workspace.focused_group_id();
        let focus_group_id = if source_entry
            .workspace
            .root()
            .find_group(focused_gid)
            .is_some()
        {
            focused_gid
        } else {
            source_entry
                .workspace
                .root()
                .first_group_id()
                .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?
        };
        let anchor_slot_id = source_entry
            .workspace
            .root()
            .find_group(focus_group_id)
            .and_then(|g| g.active_slot.or_else(|| g.slots.first().map(|s| s.id)))
            .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?;

        let baseline_windows: Vec<BaselineWindowState> = windows_top_to_bottom
            .iter()
            .map(|entry| BaselineWindowState {
                entry: entry.clone(),
            })
            .collect();

        // 若源窗处于最大化（宽于常规外框），按水平点击比例锚定至常规尺寸；否则保持精确局部偏移。
        let grab_offset_x = if source_entry.bounds.width > source_entry.normal_bounds.width + 1.0
            && source_entry.bounds.width > 0.0
        {
            let ratio = ((press_cursor.x - source_entry.bounds.x) / source_entry.bounds.width)
                .clamp(0.0, 1.0);
            ratio * source_entry.normal_bounds.width
        } else {
            (press_cursor.x - source_entry.bounds.x)
                .clamp(0.0, source_entry.normal_bounds.width.max(1.0))
        };
        let grab_offset_y = (press_cursor.y - source_entry.bounds.y)
            .clamp(0.0, source_entry.normal_bounds.height.max(1.0));
        let grab_offset_in_window = Point2D::new(grab_offset_x, grab_offset_y);

        let initial_bounds = LayoutRect::new(
            press_cursor.x - grab_offset_in_window.x,
            press_cursor.y - grab_offset_in_window.y,
            source_entry.normal_bounds.width,
            source_entry.normal_bounds.height,
        );
        windows_top_to_bottom[source_idx].bounds = initial_bounds;
        if source_idx > 0 {
            let entry = windows_top_to_bottom.remove(source_idx);
            windows_top_to_bottom.insert(0, entry);
        }

        let max_existing_win = windows_top_to_bottom
            .iter()
            .map(|w| w.window_id.raw())
            .max()
            .unwrap_or(0);
        let next_window_id = next_window_id.max(max_existing_win.saturating_add(1));
        let live_dock_dwell_ms = policy.live_dock_dwell_ms;

        let phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: source_window,
            group_id: focus_group_id,
            slot_id: anchor_slot_id,
            window_bounds: initial_bounds,
            is_ephemeral_window: false,
            hover_indicator: None,
        };

        Ok(Self {
            policy,
            windows: windows_top_to_bottom,
            baseline_windows,
            ephemeral_windows: Vec::new(),
            hidden_windows: Vec::new(),
            grab_offset_in_tab: grab_offset_in_window,
            grab_offset_in_window,
            press_cursor,
            phase: Some(phase),
            duplicate_requested: false,
            is_singleton: false,
            duplicate_performed: false,
            next_window_id,
            next_cloned_id: 900_000,
            dragged_color_group: None,
            unwrapped_nested_meta: None,
            os_topmost_hint: OsTopmostWindowHint::Unconstrained,
            live_dock_dwell_ms,
            live_dock_exit_hysteresis_dp: DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP,
            frozen_target: None,
            pending_dwell: None,
            active_live_dock: None,
            active_content_preview: None,
            last_alt_held: false,
            cloned_content_origins: Vec::new(),
            whole_window_drag: true,
            slow_drag_group: None,
            slow_drag_strip_baseline: None,
            last_slow_drag_outcome: None,
            last_created_color_group_id: None,
            last_cursor: press_cursor,
        })
    }

    /// 配置实时试停内容区四象限分屏与 `Alt` 嵌套的防掠过迟滞时长（毫秒）。
    #[must_use]
    pub const fn with_live_dock_dwell_ms(mut self, dwell_ms: u64) -> Self {
        self.live_dock_dwell_ms = dwell_ms;
        self
    }

    /// 配置实时试停退出滞回带宽度（dp，自动下限钳制为 `0.0`）。
    #[must_use]
    pub fn with_live_dock_exit_hysteresis_dp(mut self, margin_dp: f64) -> Self {
        self.live_dock_exit_hysteresis_dp = if margin_dp.is_finite() {
            margin_dp.max(0.0)
        } else {
            DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP
        };
        self
    }

    /// 设置外部 OS 顶层窗口 Z 序命中约束。
    pub fn set_os_topmost_hint(&mut self, hint: OsTopmostWindowHint) {
        self.os_topmost_hint = hint;
    }

    /// 返回当前外部 OS 顶层窗口 Z 序命中约束。
    #[must_use]
    pub const fn os_topmost_hint(&self) -> OsTopmostWindowHint {
        self.os_topmost_hint
    }

    /// 返回当前拖拽阶段。
    #[must_use]
    pub fn phase(&self) -> Option<&LiveTabDragPhase> {
        self.phase.as_ref()
    }

    /// 返回当前全部可见活跃窗口（按 Z 序从顶到底）。
    #[must_use]
    pub fn windows(&self) -> &[LiveWindowEntry] {
        &self.windows
    }

    /// 按窗口标识查找当前可见窗口条目。
    #[must_use]
    pub fn window(&self, id: WindowId) -> Option<&LiveWindowEntry> {
        self.windows.iter().find(|w| w.window_id == id)
    }

    /// 按窗口标识查找处于试停隐藏保护态的窗口条目（含其完整基线工作区快照）。
    #[must_use]
    pub fn hidden_window(&self, id: WindowId) -> Option<&LiveWindowEntry> {
        self.hidden_windows.iter().find(|h| h.window_id == id)
    }

    /// 返回当前处于试停隐藏保护态的所有窗口标识列表。
    #[must_use]
    pub fn hidden_window_ids(&self) -> Vec<WindowId> {
        self.hidden_windows.iter().map(|h| h.window_id).collect()
    }

    /// 判断指定窗口是否正处于试停隐藏保护态（未销毁）。
    #[must_use]
    pub fn is_window_hidden(&self, id: WindowId) -> bool {
        self.hidden_windows.iter().any(|h| h.window_id == id)
    }

    /// 判断指定窗口是否为本次拖拽会话动态创建的阶段 1 临时活窗。
    #[must_use]
    pub fn is_ephemeral_window(&self, id: WindowId) -> bool {
        self.ephemeral_windows.contains(&id)
    }

    /// 返回本次拖拽会话创建过的全部阶段 1 临时活窗 ID 列表。
    #[must_use]
    pub fn ephemeral_window_ids(&self) -> &[WindowId] {
        &self.ephemeral_windows
    }

    /// 查询会话内指定窗口（含可见窗与试停隐藏保护窗）当前绑定的平台原生句柄。
    #[must_use]
    pub fn window_native_handle(&self, id: WindowId) -> Option<isize> {
        self.windows
            .iter()
            .chain(self.hidden_windows.iter())
            .find(|w| w.window_id == id)
            .and_then(|w| w.native_handle)
    }

    /// 在活跃拖拽会话期间动态绑定或更新指定窗口（特别是阶段 1 临时活窗）的平台原生句柄。
    ///
    /// 同步更新可见窗口、试停隐藏保护窗口与基线快照中的句柄字段，避免实时 OS Z 序探测
    /// 命中未登记句柄的临时活窗自身而误触发 `OccludedOrExternal`。
    /// 当目标窗口存在于当前会话中时返回 `true`，否则返回 `false`。
    pub fn set_window_native_handle(
        &mut self,
        window_id: WindowId,
        native_handle: Option<isize>,
    ) -> bool {
        let mut found = false;
        for entry in &mut self.windows {
            if entry.window_id == window_id {
                entry.native_handle = native_handle;
                found = true;
            }
        }
        for entry in &mut self.hidden_windows {
            if entry.window_id == window_id {
                entry.native_handle = native_handle;
                found = true;
            }
        }
        for baseline in &mut self.baseline_windows {
            if baseline.entry.window_id == window_id {
                baseline.entry.native_handle = native_handle;
                found = true;
            }
        }
        found
    }

    /// 返回当前已实时写入目标窗口的试停落点描述（若存在）。
    #[must_use]
    pub fn active_live_dock_target(&self) -> Option<&LiveDockIndicator> {
        self.active_live_dock.as_ref().map(|a| &a.indicator)
    }

    /// 返回当前在目标窗口内容区激活的纯悬停延迟预览落点描述（若存在）。
    #[must_use]
    pub fn active_content_preview(&self) -> Option<&LiveDockIndicator> {
        self.active_content_preview.as_ref()
    }

    /// 返回当前活跃的停靠指示（优先返回内容区延迟预览，其次返回整窗标签栏实时试停指示）。
    #[must_use]
    pub fn hover_indicator(&self) -> Option<&LiveDockIndicator> {
        self.active_content_preview
            .as_ref()
            .or_else(|| self.active_live_dock.as_ref().map(|a| &a.indicator))
    }

    /// 返回当前是否处于内容区延迟停靠预览态，供宿主将被拖窗口设为半透明跟随（`alpha = 0.65`）。
    ///
    /// 离开预览区、合入标签栏、`commit` 或 `cancel` 后均返回 `false`，宿主应幂等复原 `alpha = 1.0`。
    #[must_use]
    pub const fn should_dim_dragged_window(&self) -> bool {
        self.active_content_preview.is_some()
    }

    /// 返回当前正在等待防掠过迟滞的候选落点描述（若存在）。
    #[must_use]
    pub fn pending_dwell_target(&self) -> Option<&LiveDockIndicator> {
        self.pending_dwell.as_ref().map(|p| &p.indicator)
    }

    /// 返回当前锁定目标窗口时冻结的热区基准快照（若存在）。
    #[must_use]
    pub fn frozen_target_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        self.frozen_target.as_ref().map(|f| &f.snapshot)
    }

    /// 返回当前生效策略。
    #[must_use]
    pub const fn policy(&self) -> &DragPolicy {
        &self.policy
    }

    /// 返回当前会话是否为整窗标题栏拖拽模式（由 [`Self::begin_whole_window`] 启动）。
    #[must_use]
    pub const fn is_whole_window_drag(&self) -> bool {
        self.whole_window_drag
    }

    /// 返回当前同组标签拖拽协同运行中的慢拖成组意图（若处于 `AttachedInTabStrip` 且已命中相邻标签）。
    #[must_use]
    pub fn slow_drag_group_intent(&self) -> Option<SlowDragGroupIntent> {
        self.slow_drag_group
            .as_ref()
            .and_then(SlowDragGroupStateMachine::current_intent)
    }

    /// 返回当前慢拖成组/入组双标签预览快照（拖入已有组取该组色，未分组新建组取按现有组数循环的预设色）。
    #[must_use]
    pub fn slow_drag_group_preview(&self) -> Option<GroupMergePreview> {
        let sm = self.slow_drag_group.as_ref()?;
        let Some(SlowDragGroupIntent::GroupPreview {
            target_slot_id,
            existing_color_group,
        }) = sm.current_intent()
        else {
            return None;
        };
        let Some(LiveTabDragPhase::AttachedInTabStrip {
            window_id,
            group_id,
            ..
        }) = self.phase.as_ref()
        else {
            return None;
        };
        let group = self
            .windows
            .iter()
            .find(|w| w.window_id == *window_id)
            .and_then(|w| w.workspace.root().find_group(*group_id));
        let preview_color = match existing_color_group {
            Some(cg_id) => group
                .and_then(|g| g.find_color_group(cg_id))
                .map(|cg| cg.color)
                .unwrap_or_else(|| {
                    let count = group.map_or(0, |g| g.color_groups.len());
                    next_default_color_group_style(count).1
                }),
            None => {
                let count = group.map_or(0, |g| g.color_groups.len());
                next_default_color_group_style(count).1
            }
        };
        Some(GroupMergePreview {
            window_id: *window_id,
            group_id: *group_id,
            dragged_slot_id: sm.dragged_slot_id(),
            target_slot_id,
            existing_color_group,
            preview_color,
        })
    }

    /// 返回当前距离未分组慢拖成组 `400ms` 阈值武装还剩余的毫秒数（未计时返回 `None`，已武装返回 `Some(0)`）。
    #[must_use]
    pub fn slow_drag_remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        self.slow_drag_group
            .as_ref()
            .and_then(|sm| sm.remaining_dwell_ms(now_ms))
    }

    /// 返回最近一次 [`Self::commit`] 提交时由慢拖状态机结算出的结果。
    #[must_use]
    pub const fn last_slow_drag_outcome(&self) -> Option<SlowDragDropOutcome> {
        self.last_slow_drag_outcome
    }

    /// 返回最近一次 [`Self::commit`] 提交通过新建色彩组产生的组标识（供宿主弹出组编辑器）。
    #[must_use]
    pub const fn last_created_color_group_id(&self) -> Option<ColorGroupId> {
        self.last_created_color_group_id
    }

    /// 返回拆出真窗口的光标锚定偏移（dp）。
    #[must_use]
    pub const fn grab_offset_in_window(&self) -> Point2D {
        self.grab_offset_in_window
    }

    /// 实时更新指针位置、修饰键、可注入单调毫秒时间戳与外部 OS 顶层窗口命中约束。
    ///
    /// - 标签栏重排与 `±8dp` 吸回保持 `0ms` 即时响应；
    /// - 内容区全域四向分屏与 `Alt` 嵌套严格遵守 `live_dock_dwell_ms`（默认 `80ms`）防掠过迟滞；
    /// - 命中 `OsTopmostWindowHint::OccludedOrExternal` 时立即短路退出试停，绝不穿透第三方窗口。
    pub fn update_with_context(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
        now_ms: u64,
        os_topmost: OsTopmostWindowHint,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        self.os_topmost_hint = os_topmost;
        self.update_internal(cursor, ctrl_held, alt_held, now_ms, false)
    }

    /// 实时更新指针位置与修饰键（兼容无外部时钟入参的即时调用，沿用当前 `os_topmost_hint`）。
    pub fn update(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        self.update_internal(cursor, ctrl_held, alt_held, 0, true)
    }

    fn update_internal(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
        now_ms: u64,
        immediate_dwell: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        if ctrl_held {
            self.duplicate_requested = true;
        }
        let Some(current_phase) = self.phase.clone() else {
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                None,
                Vec::new(),
            ));
        };

        let result = match current_phase {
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
                now_ms,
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
                now_ms,
                immediate_dwell,
            ),
        };
        self.last_alt_held = alt_held;
        self.last_cursor = cursor;
        result
    }

    #[expect(clippy::too_many_arguments)]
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
        now_ms: u64,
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
                        w.workspace.root().id() == group_id && w.is_single_tab_window()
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
                self.slow_drag_group = None;
                self.slow_drag_strip_baseline = None;
                self.phase = Some(next_phase.clone());
                return Ok(LiveTabDragStep::new(
                    LiveTabDragAction::StartedSingleTabWindowMove {
                        window_id,
                        window_bounds: new_bounds,
                        slot_id,
                    },
                    Some(next_phase),
                    Vec::new(),
                ));
            }
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                self.phase.clone(),
                Vec::new(),
            ));
        }

        let Some(win_idx) = self.windows.iter().position(|w| w.window_id == window_id) else {
            return Err(LiveTabDragError::WindowNotFound(window_id));
        };
        let snapshot = capture_window_snapshot(&self.windows[win_idx]);

        // 优先检测同窗内其他 TabGroup 的标签栏（含 ±8dp 磁吸带），0ms 直接迁入且不污染撤销栈。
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
                    if let Ok(events) = self.windows[win_idx]
                        .workspace
                        .dock_tab_within_window_no_undo(
                            slot_id,
                            target_group_id,
                            Some(target_index),
                        )
                    {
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
                        self.reset_slow_drag_for_group(window_id, target_group_id, slot_id);
                        self.phase = Some(next_phase.clone());
                        return Ok(LiveTabDragStep::new(
                            LiveTabDragAction::ReorderedInTabStrip {
                                window_id,
                                group_id: target_group_id,
                                slot_id,
                                insert_index: actual_index,
                            },
                            Some(next_phase),
                            events,
                        ));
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
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return self.detach_to_new_live_window(window_id, slot_id, cursor);
        }

        // 仍在标签栏及滞回带内：按主轴方向 0ms 实时重排目标索引。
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
            self.update_slow_drag_group_in_strip(window_id, group_id, updated_bar, cursor, now_ms);
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::ReorderedInTabStrip {
                    window_id,
                    group_id,
                    slot_id,
                    insert_index: clamped_index,
                },
                Some(next_phase),
                Vec::new(),
            ));
        }

        self.update_slow_drag_group_in_strip(window_id, group_id, tab_bar_rect, cursor, now_ms);
        Ok(LiveTabDragStep::new(
            LiveTabDragAction::None,
            self.phase.clone(),
            Vec::new(),
        ))
    }

    fn detach_to_new_live_window(
        &mut self,
        source_window_id: WindowId,
        slot_id: SlotId,
        cursor: Point2D,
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
        let source_metrics = self.windows[src_idx].metrics.clone();
        let source_policy = self.windows[src_idx].workspace.policy().clone();

        let (detached_slots, detached_cg, mut lifecycle_events, source_became_empty) =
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

        let mut content_ids = Vec::new();
        for s in &detached_slots {
            s.collect_content_ids(&mut content_ids);
        }

        // 若此前单标签非临时源窗因吸回目标窗标签栏而停泊在隐藏保护区，再次拖出时优先复显原窗
        // 以保持 OS 鼠标捕获（SetCapture）归属与视觉隐身幂等复原，绝不新建临时窗遗弃源窗。
        let restored_hidden = if !do_duplicate {
            self.hidden_windows
                .iter()
                .rposition(|h| !self.ephemeral_windows.contains(&h.window_id))
                .map(|idx| self.hidden_windows.remove(idx))
        } else {
            None
        };

        let is_ephemeral_window = restored_hidden.is_none();
        let new_window_id = if let Some(ref reused) = restored_hidden {
            reused.window_id
        } else {
            let id = WindowId::new(self.next_window_id);
            self.next_window_id = self.next_window_id.saturating_add(1);
            self.ephemeral_windows.push(id);
            id
        };

        let target_normal = restored_hidden
            .as_ref()
            .map_or(source_normal, |w| w.normal_bounds);
        let new_window_bounds = LayoutRect::new(
            cursor.x - self.grab_offset_in_tab.x,
            cursor.y - self.grab_offset_in_tab.y,
            target_normal.width,
            target_normal.height,
        );
        self.grab_offset_in_window = self.grab_offset_in_tab;

        let (new_workspace, new_group_id, new_slot_id) = if let Some(mut cg) = detached_cg {
            self.unwrapped_nested_meta = None;
            let mut ids = IdGenerator::new();
            for s in &detached_slots {
                ids.observe_slot_id(s.id);
                if let TabSlotKind::Nested(sub) = &s.kind {
                    ids.sync_from_tree(sub);
                }
            }
            let group_id = ids.next_node_id();
            let new_cg_id = ids.next_color_group_id();
            cg.id = new_cg_id;
            let mut new_group_node = TabGroupNode::new(group_id, detached_slots);
            for s in &mut new_group_node.slots {
                s.color_group_id = Some(new_cg_id);
            }
            let first_sid = new_group_node
                .slots
                .first()
                .map(|s| s.id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            new_group_node.color_groups.push(cg);
            self.dragged_color_group = Some(new_cg_id);
            let ws = Workspace::from_tree(
                new_window_id,
                false,
                LayoutNode::TabGroup(new_group_node),
                source_policy,
            )?;
            (ws, group_id, first_sid)
        } else {
            let only_slot = detached_slots
                .into_iter()
                .next()
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let orig_sid = only_slot.id;
            let was_pinned = only_slot.pinned;
            if matches!(only_slot.kind, TabSlotKind::Nested(_)) {
                self.unwrapped_nested_meta = Some(UnwrappedNestedMeta {
                    original_slot_id: orig_sid,
                    custom_title: only_slot.custom_title.clone(),
                });
            } else {
                self.unwrapped_nested_meta = None;
            }
            // 统一复用 Workspace::from_detached_slot：自动拆去外层 Nested 壳并校验树不变量，
            // 消除硬编码 NodeId(1) 碰撞；归一化失败显式返回 Err。
            let ws = Workspace::from_detached_slot(new_window_id, only_slot, source_policy)?;
            let focused_gid = ws.focused_group_id();
            let active_sid = ws
                .root()
                .find_group(focused_gid)
                .and_then(|g| g.active_slot)
                .unwrap_or(orig_sid);
            if was_pinned {
                lifecycle_events.push(WorkspaceLifecycleEvent::UnpinnedByDrag {
                    slot_id: orig_sid,
                    content_ids: content_ids.clone(),
                    window_id: new_window_id,
                    group_id: focused_gid,
                });
            }
            (ws, focused_gid, active_sid)
        };

        let mut shown_windows = Vec::new();
        let new_entry = if let Some(mut reused) = restored_hidden {
            reused.workspace = new_workspace;
            reused.bounds = new_window_bounds;
            shown_windows.push(reused.window_id);
            reused
        } else {
            LiveWindowEntry::new(
                new_window_id,
                false,
                new_window_bounds,
                new_workspace,
                source_metrics,
            )
        };

        let mut hidden_windows = Vec::new();
        if source_became_empty {
            // 单标签/单组源窗在试停期移入隐藏保护区（不销毁、不发不可逆 Closed 事件）。
            let src_entry = self.windows.remove(src_idx);
            self.hidden_windows.push(src_entry);
            hidden_windows.push(source_window_id);
        }
        self.windows.insert(0, new_entry);

        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: new_window_id,
            group_id: new_group_id,
            slot_id: new_slot_id,
            window_bounds: new_window_bounds,
            is_ephemeral_window,
            hover_indicator: None,
        };
        self.phase = Some(next_phase.clone());

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::DetachedToNewLiveWindow {
                source_window: source_window_id,
                new_window_id,
                new_window_bounds,
                slot_id: new_slot_id,
                content_ids,
                source_window_became_empty: source_became_empty,
                duplicated: do_duplicate,
                singleton_degraded,
            },
            Some(next_phase),
            lifecycle_events,
        );
        step.hidden_windows = hidden_windows;
        step.shown_windows = shown_windows;
        Ok(step)
    }

    #[expect(clippy::too_many_arguments)]
    fn update_detached(
        &mut self,
        live_window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        is_ephemeral_window: bool,
        cursor: Point2D,
        alt_held: bool,
        now_ms: u64,
        immediate_dwell: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        // 1. 更新当前被拖真窗口（可能在可见列表或在试停隐藏列表中）的锚定外框位置。
        let new_bounds = self.update_live_window_bounds(live_window_id, cursor)?;
        let mut hidden_windows = Vec::new();
        let mut shown_windows = Vec::new();

        // 2. OS 顶层窗口短路：命中第三方窗口或桌面空白时直接退回自由空间，绝不穿透自有窗口。
        if self.os_topmost_hint == OsTopmostWindowHint::OccludedOrExternal {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.frozen_target = None;
            self.pending_dwell = None;
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds: new_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Ok(step);
        }

        // 3. 若当前已激活目标窗实时试停（整窗标签栏）或内容区延迟预览，
        // 优先校验任意嵌套层级标签栏 0ms 绝对防抢占，其次校验 12dp 退出滞回带。
        if let Some(active) = self.active_live_dock.clone() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == active.indicator.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            let os_allows_active = target_accepts
                && match self.os_topmost_hint {
                    OsTopmostWindowHint::Unconstrained => true,
                    OsTopmostWindowHint::AppWindow(wid) => wid == active.indicator.target_window_id,
                    OsTopmostWindowHint::OccludedOrExternal => false,
                };
            if os_allows_active {
                // 任意嵌套层级标签栏磁吸带 0ms 绝对优先响应。
                if !alt_held
                    && let Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    }) =
                        self.probe_frozen_target_tab_bar(active.indicator.target_window_id, cursor)
                {
                    self.active_content_preview = None;
                    if self.whole_window_drag {
                        let tab_bar_indicator = LiveDockIndicator {
                            target_window_id,
                            target_group_id,
                            candidate: DockCandidate::TabBarInsert {
                                window_id: target_window_id,
                                target_group_id,
                                insert_index,
                            },
                            indicator_rect: target_tab_bar_rect,
                            is_nest: false,
                        };
                        self.pending_dwell = None;
                        if active.indicator.candidate == tab_bar_indicator.candidate {
                            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                                live_window_id,
                                group_id,
                                slot_id,
                                window_bounds: new_bounds,
                                is_ephemeral_window,
                                hover_indicator: Some(tab_bar_indicator.clone()),
                            };
                            self.phase = Some(next_phase.clone());
                            let mut step = LiveTabDragStep::new(
                                LiveTabDragAction::MovedLiveWindow {
                                    window_id: live_window_id,
                                    new_bounds,
                                    indicator: Some(tab_bar_indicator),
                                },
                                Some(next_phase),
                                Vec::new(),
                            );
                            step.live_dock_applied = true;
                            return Ok(step);
                        }
                        let lifecycle_events = self.apply_live_dock_on_frozen_target(
                            &tab_bar_indicator,
                            live_window_id,
                            slot_id,
                            &mut hidden_windows,
                            &mut shown_windows,
                        )?;
                        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                            live_window_id,
                            group_id,
                            slot_id,
                            window_bounds: new_bounds,
                            is_ephemeral_window,
                            hover_indicator: Some(tab_bar_indicator.clone()),
                        };
                        self.phase = Some(next_phase.clone());
                        let mut step = LiveTabDragStep::new(
                            LiveTabDragAction::MovedLiveWindow {
                                window_id: live_window_id,
                                new_bounds,
                                indicator: Some(tab_bar_indicator),
                            },
                            Some(next_phase),
                            lifecycle_events,
                        );
                        step.hidden_windows = hidden_windows;
                        step.shown_windows = shown_windows;
                        step.live_dock_applied = true;
                        return Ok(step);
                    }
                    self.revert_active_live_dock(&mut shown_windows);
                    self.frozen_target = None;
                    self.pending_dwell = None;
                    let mut step = self.reattach_into_tab_strip(
                        live_window_id,
                        slot_id,
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    )?;
                    step.shown_windows.extend(shown_windows);
                    return Ok(step);
                }

                // 修饰键未切换且仍在冻结热区的 12dp 退出滞回包络内：保持当前实时停靠零振荡。
                if alt_held == self.last_alt_held
                    && self.is_cursor_within_active_hysteresis(&active.indicator, cursor)
                {
                    self.pending_dwell = None;
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(active.indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(active.indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.live_dock_applied = true;
                    return Ok(step);
                }
            }
        } else if let Some(preview) = self.active_content_preview.clone() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == preview.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            let os_allows_preview = target_accepts
                && match self.os_topmost_hint {
                    OsTopmostWindowHint::Unconstrained => true,
                    OsTopmostWindowHint::AppWindow(wid) => wid == preview.target_window_id,
                    OsTopmostWindowHint::OccludedOrExternal => false,
                };
            if os_allows_preview {
                // 任意嵌套层级标签栏磁吸带（按深度优先）拥有 0ms 绝对优先权：
                // 指针滑入即刻清除内容区预览并切入实时合入/重排，不被外层分屏滞回抢占。
                if !alt_held
                    && let Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    }) = self.probe_frozen_target_tab_bar(preview.target_window_id, cursor)
                {
                    self.active_content_preview = None;
                    self.pending_dwell = None;
                    if self.whole_window_drag {
                        return self.apply_whole_window_tab_bar_live_dock(
                            WholeWindowTabBarDockInput {
                                live_window_id,
                                group_id,
                                slot_id,
                                new_bounds,
                                is_ephemeral_window,
                                target_window_id,
                                target_group_id,
                                insert_index,
                                target_tab_bar_rect,
                                hidden_windows,
                                shown_windows,
                            },
                        );
                    }
                    self.frozen_target = None;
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

                // 修饰键未切换且仍在冻结热区的 12dp 退出滞回包络内：保持纯悬停预览零振荡、不改树。
                if alt_held == self.last_alt_held
                    && self.is_cursor_within_active_hysteresis(&preview, cursor)
                {
                    self.pending_dwell = None;
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(preview.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(preview),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.dim_dragged_window = true;
                    return Ok(step);
                }
            }
        }

        // 4. 查找命中的目标窗口（遵守 os_topmost_hint 约束）。
        let Some(target_window_id) =
            self.find_hover_target_window(live_window_id, cursor, alt_held)
        else {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.frozen_target = None;
            self.pending_dwell = None;
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds: new_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Ok(step);
        };

        // 5. 若首次进入该目标窗或切换了目标窗，先无损恢复原目标窗并清空预览，再冻结新目标窗基准快照。
        if self
            .frozen_target
            .as_ref()
            .is_none_or(|f| f.window_id != target_window_id)
        {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.pending_dwell = None;
            self.freeze_target_window(target_window_id)?;
        }

        // 6. 基于冻结的 BaselineHitSnapshot 判定标签栏磁吸带（0ms 实时合入）或内容区延迟预览（80ms dwell）。
        match self.probe_frozen_target(cursor, alt_held) {
            Some(FrozenHoverHit::ReattachTabStrip {
                target_window_id,
                target_group_id,
                insert_index,
                target_tab_bar_rect,
                target_is_vertical,
            }) => {
                self.active_content_preview = None;
                self.pending_dwell = None;
                if self.whole_window_drag {
                    return self.apply_whole_window_tab_bar_live_dock(WholeWindowTabBarDockInput {
                        live_window_id,
                        group_id,
                        slot_id,
                        new_bounds,
                        is_ephemeral_window,
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        hidden_windows,
                        shown_windows,
                    });
                }
                self.revert_active_live_dock(&mut shown_windows);
                self.frozen_target = None;
                let mut step = self.reattach_into_tab_strip(
                    live_window_id,
                    slot_id,
                    target_window_id,
                    target_group_id,
                    insert_index,
                    target_tab_bar_rect,
                    target_is_vertical,
                )?;
                step.shown_windows.extend(shown_windows);
                Ok(step)
            }
            Some(FrozenHoverHit::ContentDock(raw_indicator)) => {
                // 若此前处于整窗标签栏实时试停态，滑入内容区后先无损恢复目标窗并复显被拖窗口。
                self.revert_active_live_dock(&mut shown_windows);

                if self
                    .active_content_preview
                    .as_ref()
                    .is_some_and(|p| p.candidate == raw_indicator.candidate)
                {
                    self.pending_dwell = None;
                    self.active_content_preview = Some(raw_indicator.clone());
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(raw_indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(raw_indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    step.dim_dragged_window = true;
                    return Ok(step);
                }

                // 判定 80ms 防掠过迟滞是否就绪。
                let dwell_satisfied = if immediate_dwell || self.live_dock_dwell_ms == 0 {
                    true
                } else if let Some(pending) = &self.pending_dwell {
                    if pending.indicator.candidate == raw_indicator.candidate {
                        now_ms.saturating_sub(pending.entered_at_ms) >= self.live_dock_dwell_ms
                    } else {
                        false
                    }
                } else {
                    false
                };

                if dwell_satisfied {
                    // 仅更新纯悬停预览态，严禁提前改写目标窗 Workspace 树或隐藏被拖窗口。
                    self.pending_dwell = None;
                    self.active_content_preview = Some(raw_indicator.clone());
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(raw_indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(raw_indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    step.dim_dragged_window = true;
                    Ok(step)
                } else {
                    // 未满 80ms：清空旧的内容区预览，记录新候选计时。
                    self.active_content_preview = None;
                    let should_reset_timer = self
                        .pending_dwell
                        .as_ref()
                        .is_none_or(|p| p.indicator.candidate != raw_indicator.candidate);
                    if should_reset_timer {
                        self.pending_dwell = Some(PendingDwellState {
                            indicator: raw_indicator,
                            entered_at_ms: now_ms,
                        });
                    }
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: None,
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: None,
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    Ok(step)
                }
            }
            None => {
                self.revert_active_live_dock(&mut shown_windows);
                self.active_content_preview = None;
                self.pending_dwell = None;
                let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                    live_window_id,
                    group_id,
                    slot_id,
                    window_bounds: new_bounds,
                    is_ephemeral_window,
                    hover_indicator: None,
                };
                self.phase = Some(next_phase.clone());
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::MovedLiveWindow {
                        window_id: live_window_id,
                        new_bounds,
                        indicator: None,
                    },
                    Some(next_phase),
                    Vec::new(),
                );
                step.shown_windows = shown_windows;
                Ok(step)
            }
        }
    }

    fn update_live_window_bounds(
        &mut self,
        live_window_id: WindowId,
        cursor: Point2D,
    ) -> Result<LayoutRect, LiveTabDragError> {
        if let Some(live_win) = self
            .windows
            .iter_mut()
            .find(|w| w.window_id == live_window_id)
        {
            let bounds = LayoutRect::new(
                cursor.x - self.grab_offset_in_window.x,
                cursor.y - self.grab_offset_in_window.y,
                live_win.bounds.width,
                live_win.bounds.height,
            );
            live_win.bounds = bounds;
            return Ok(bounds);
        }
        if let Some(hidden) = self
            .hidden_windows
            .iter_mut()
            .find(|h| h.window_id == live_window_id)
        {
            let bounds = LayoutRect::new(
                cursor.x - self.grab_offset_in_window.x,
                cursor.y - self.grab_offset_in_window.y,
                hidden.bounds.width,
                hidden.bounds.height,
            );
            hidden.bounds = bounds;
            return Ok(bounds);
        }
        Err(LiveTabDragError::WindowNotFound(live_window_id))
    }

    fn find_hover_target_window(
        &self,
        skip_window_id: WindowId,
        cursor: Point2D,
        alt_held: bool,
    ) -> Option<WindowId> {
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let matches_window = |win: &LiveWindowEntry| -> bool {
            if win.window_id == skip_window_id {
                return false;
            }
            if win.bounds.contains(cursor) {
                return true;
            }
            if !alt_held && margin > 0.0 {
                return win.bounds.contains_expanded(cursor, margin);
            }
            false
        };

        match self.os_topmost_hint {
            OsTopmostWindowHint::OccludedOrExternal => None,
            OsTopmostWindowHint::AppWindow(target_wid) => self
                .windows
                .iter()
                .find(|w| w.window_id == target_wid && w.accepts_dock_drop && matches_window(w))
                .map(|w| w.window_id),
            OsTopmostWindowHint::Unconstrained => {
                // 优先按顶到底序检查物理矩形覆盖光标的实体窗：若顶层实体窗拒收停靠，
                // 立即短路返回 None，绝不穿透命中其后方的正常窗口。
                if let Some(top_opaque) = self
                    .windows
                    .iter()
                    .find(|w| w.window_id != skip_window_id && w.bounds.contains(cursor))
                {
                    return top_opaque.accepts_dock_drop.then_some(top_opaque.window_id);
                }
                self.windows
                    .iter()
                    .find(|w| w.accepts_dock_drop && matches_window(w))
                    .map(|w| w.window_id)
            }
        }
    }

    fn freeze_target_window(&mut self, target_window_id: WindowId) -> Result<(), LiveTabDragError> {
        let Some(target) = self
            .windows
            .iter()
            .find(|w| w.window_id == target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(target_window_id));
        };
        let snapshot = BaselineHitSnapshot::from_workspace(
            &target.workspace,
            target.bounds,
            target.metrics.clone(),
        );
        self.frozen_target = Some(FrozenTargetState {
            window_id: target_window_id,
            window_bounds: target.bounds,
            snapshot,
            pre_dock_workspace: target.workspace.clone(),
        });
        Ok(())
    }

    fn probe_frozen_target_tab_bar(
        &self,
        target_window_id: WindowId,
        cursor: Point2D,
    ) -> Option<FrozenHoverHit> {
        let frozen = self.frozen_target.as_ref()?;
        if frozen.window_id != target_window_id {
            return None;
        }
        let win_snap = frozen.snapshot.windows.first()?;
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let mut groups: Vec<&GroupHitSnapshot> = win_snap.groups.iter().collect();
        groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));
        for gh in groups {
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
                return Some(FrozenHoverHit::ReattachTabStrip {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    insert_index,
                    target_tab_bar_rect: bar,
                    target_is_vertical: gh.is_vertical_strip,
                });
            }
        }
        None
    }

    fn probe_frozen_target(&self, cursor: Point2D, alt_held: bool) -> Option<FrozenHoverHit> {
        let frozen = self.frozen_target.as_ref()?;
        let win_snap = frozen.snapshot.windows.first()?;
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let mut groups: Vec<&GroupHitSnapshot> = win_snap.groups.iter().collect();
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
                    return Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        insert_index,
                        target_tab_bar_rect: bar,
                        target_is_vertical: gh.is_vertical_strip,
                    });
                }
            }
        }

        if !frozen.window_bounds.contains(cursor) {
            return None;
        }

        for gh in &groups {
            if !gh.content_rect.contains(cursor) {
                continue;
            }
            if alt_held {
                let target_slot_id = gh
                    .active_slot_id
                    .or_else(|| gh.tab_cards.first().map(|c| c.slot_id))
                    .unwrap_or(SlotId::new(1));
                return Some(FrozenHoverHit::ContentDock(LiveDockIndicator {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    candidate: DockCandidate::Nest {
                        window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        target_slot_id,
                    },
                    indicator_rect: gh.content_rect,
                    is_nest: true,
                }));
            }
            if let Some(edge) = detect_content_quadrant_edge(gh.content_rect, cursor) {
                let rect = edge_split_indicator_rect(gh.content_rect, edge);
                return Some(FrozenHoverHit::ContentDock(LiveDockIndicator {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    candidate: DockCandidate::EdgeSplit {
                        window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        edge,
                    },
                    indicator_rect: rect,
                    is_nest: false,
                }));
            }
        }
        None
    }

    fn is_cursor_within_active_hysteresis(
        &self,
        indicator: &LiveDockIndicator,
        cursor: Point2D,
    ) -> bool {
        let Some(frozen) = self.frozen_target.as_ref() else {
            return false;
        };
        if frozen.window_id != indicator.target_window_id {
            return false;
        }
        let Some(win_snap) = frozen.snapshot.windows.first() else {
            return false;
        };
        let Some(gh) = win_snap
            .groups
            .iter()
            .find(|g| g.group_id == indicator.target_group_id)
        else {
            return false;
        };
        let hysteresis = self.live_dock_exit_hysteresis_dp.max(0.0);
        if !frozen.window_bounds.contains_expanded(cursor, hysteresis) {
            return false;
        }
        match indicator.candidate {
            DockCandidate::EdgeSplit { edge, .. } => {
                is_within_content_quadrant_hysteresis(gh.content_rect, cursor, edge, hysteresis)
            }
            DockCandidate::TabBarInsert { .. } => {
                gh.tab_bar_rect.contains_expanded(cursor, hysteresis)
            }
            DockCandidate::Nest { .. } => gh.content_rect.contains_expanded(cursor, hysteresis),
            DockCandidate::RootEdge { .. }
            | DockCandidate::NoOp
            | DockCandidate::TearOut
            | DockCandidate::UpgradeToWindowMove { .. } => false,
        }
    }

    fn extract_payload_from_live_window(
        &self,
        live_window_id: WindowId,
        slot_id: SlotId,
    ) -> Result<DetachedDockPayload, LiveTabDragError> {
        let live_entry = self
            .windows
            .iter()
            .find(|w| w.window_id == live_window_id)
            .or_else(|| {
                self.hidden_windows
                    .iter()
                    .find(|h| h.window_id == live_window_id)
            })
            .ok_or(LiveTabDragError::WindowNotFound(live_window_id))?;

        if let Some(cg_id) = self.dragged_color_group {
            let mut ws_clone = live_entry.workspace.clone();
            let live_group_id = ws_clone
                .root()
                .find_slot_group(slot_id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let (cg, slots, _, _) =
                ws_clone.detach_color_group_for_transfer(live_group_id, cg_id)?;
            return Ok(DetachedDockPayload::ColorGroup(cg, slots));
        }

        if self.whole_window_drag {
            return match live_entry.workspace.root() {
                LayoutNode::Split(_) => Ok(DetachedDockPayload::SplitSubtree(
                    live_entry.workspace.root().clone(),
                )),
                LayoutNode::TabGroup(group) if group.slots.len() > 1 => {
                    Ok(DetachedDockPayload::TabGroup(group.clone()))
                }
                LayoutNode::TabGroup(group) => {
                    let only_slot = group
                        .slots
                        .first()
                        .cloned()
                        .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?;
                    Ok(DetachedDockPayload::SingleSlot(only_slot))
                }
            };
        }

        if let Some(meta) = &self.unwrapped_nested_meta {
            let slot = TabSlot::nested(
                meta.original_slot_id,
                live_entry.workspace.root().clone(),
                meta.custom_title.clone(),
            );
            return Ok(DetachedDockPayload::SingleSlot(slot));
        }

        if matches!(live_entry.workspace.root(), LayoutNode::Split(_))
            || live_entry.workspace.root().top_level_slot_count() > 1
        {
            let slot = TabSlot::nested(slot_id, live_entry.workspace.root().clone(), None);
            return Ok(DetachedDockPayload::SingleSlot(slot));
        }

        let src_group_id = live_entry
            .workspace
            .root()
            .find_slot_group(slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
        let slot = live_entry
            .workspace
            .root()
            .find_group(src_group_id)
            .and_then(|g| g.find_slot(slot_id))
            .cloned()
            .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
        Ok(DetachedDockPayload::SingleSlot(slot))
    }

    /// 整窗拖入目标窗标签栏磁吸带时，立即执行 `0ms` 实时合入并返回更新后的拖拽步进结果。
    fn apply_whole_window_tab_bar_live_dock(
        &mut self,
        mut input: WholeWindowTabBarDockInput,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let tab_bar_indicator = LiveDockIndicator {
            target_window_id: input.target_window_id,
            target_group_id: input.target_group_id,
            candidate: DockCandidate::TabBarInsert {
                window_id: input.target_window_id,
                target_group_id: input.target_group_id,
                insert_index: input.insert_index,
            },
            indicator_rect: input.target_tab_bar_rect,
            is_nest: false,
        };
        let lifecycle_events = self.apply_live_dock_on_frozen_target(
            &tab_bar_indicator,
            input.live_window_id,
            input.slot_id,
            &mut input.hidden_windows,
            &mut input.shown_windows,
        )?;
        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: input.live_window_id,
            group_id: input.group_id,
            slot_id: input.slot_id,
            window_bounds: input.new_bounds,
            is_ephemeral_window: input.is_ephemeral_window,
            hover_indicator: Some(tab_bar_indicator.clone()),
        };
        self.phase = Some(next_phase.clone());
        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::MovedLiveWindow {
                window_id: input.live_window_id,
                new_bounds: input.new_bounds,
                indicator: Some(tab_bar_indicator),
            },
            Some(next_phase),
            lifecycle_events,
        );
        step.hidden_windows = input.hidden_windows;
        step.shown_windows = input.shown_windows;
        step.live_dock_applied = true;
        Ok(step)
    }

    fn apply_live_dock_on_frozen_target(
        &mut self,
        indicator: &LiveDockIndicator,
        live_window_id: WindowId,
        slot_id: SlotId,
        hidden_windows: &mut Vec<WindowId>,
        shown_windows: &mut Vec<WindowId>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, LiveTabDragError> {
        let payload = self.extract_payload_from_live_window(live_window_id, slot_id)?;

        // 先恢复目标窗到冻结移入前快照，保证多次切换停靠边时目标窗状态完全干净无残留。
        if let Some(frozen) = &self.frozen_target
            && frozen.window_id == indicator.target_window_id
            && let Some(target_win) = self
                .windows
                .iter_mut()
                .find(|w| w.window_id == indicator.target_window_id)
        {
            target_win.workspace = frozen.pre_dock_workspace.clone();
        }

        let Some(target_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == indicator.target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(indicator.target_window_id));
        };

        let target_ws = &mut self.windows[target_idx].workspace;
        let (attached_slot_id, undo_kind, events) = match (payload, &indicator.candidate) {
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, first_sid, evs) = target_ws.attach_color_group_as_split(
                    cg,
                    cg_slots,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (first_sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let evs = target_ws.attach_color_group_from_transfer(
                    cg,
                    cg_slots,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::Nest {
                    target_group_id, ..
                },
            ) => {
                let evs = target_ws.attach_color_group_from_transfer(
                    cg,
                    cg_slots,
                    *target_group_id,
                    None,
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_slot_as_split(
                    slot,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let (nested_sid, evs) =
                    target_ws.attach_slot_as_nested(slot, *target_group_id, *target_slot_id)?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let evs = target_ws.attach_tab_from_transfer(
                    slot,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let (sid, evs) = target_ws.attach_tab_group_flattened_from_transfer(
                    source_group,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_subtree_as_split(
                    LayoutNode::TabGroup(source_group),
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let nested_slot =
                    TabSlot::nested(slot_id, LayoutNode::TabGroup(source_group), None);
                let (nested_sid, evs) = target_ws.attach_slot_as_nested(
                    nested_slot,
                    *target_group_id,
                    *target_slot_id,
                )?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_subtree_as_split(
                    subtree,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let evs = target_ws.attach_tab_from_transfer(
                    nested_slot,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let (nested_sid, evs) = target_ws.attach_slot_as_nested(
                    nested_slot,
                    *target_group_id,
                    *target_slot_id,
                )?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                _,
                DockCandidate::RootEdge { .. }
                | DockCandidate::NoOp
                | DockCandidate::TearOut
                | DockCandidate::UpgradeToWindowMove { .. },
            ) => {
                return Err(LiveTabDragError::UnsupportedDockCandidate(
                    indicator.candidate.clone(),
                ));
            }
        };

        // 实时试停期间隐藏临时窗或单标签源窗（绝不销毁），移出时可瞬时复显。
        if let Some(live_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == live_window_id)
        {
            let entry = self.windows.remove(live_idx);
            self.hidden_windows.push(entry);
            hidden_windows.push(live_window_id);
            shown_windows.retain(|&id| id != live_window_id);
        }

        self.active_live_dock = Some(ActiveLiveDockState {
            indicator: indicator.clone(),
            attached_slot_id,
            live_window_id,
            undo_kind,
        });
        Ok(events)
    }

    fn revert_active_live_dock(&mut self, shown_windows: &mut Vec<WindowId>) {
        let Some(active) = self.active_live_dock.take() else {
            return;
        };
        if let Some(frozen) = &self.frozen_target
            && frozen.window_id == active.indicator.target_window_id
            && let Some(target_win) = self
                .windows
                .iter_mut()
                .find(|w| w.window_id == active.indicator.target_window_id)
        {
            target_win.workspace = frozen.pre_dock_workspace.clone();
        }
        if let Some(pos) = self
            .hidden_windows
            .iter()
            .position(|h| h.window_id == active.live_window_id)
        {
            let restored = self.hidden_windows.remove(pos);
            self.windows.insert(0, restored);
            if !shown_windows.contains(&active.live_window_id) {
                shown_windows.push(active.live_window_id);
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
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
        let payload = self.extract_payload_from_live_window(live_window_id, slot_id)?;

        // 将活窗移入隐藏保护区（单标签源窗与临时窗均不发不可逆 Closed 事件），待 commit/cancel 统一收敛。
        let mut hidden_windows = Vec::new();
        if let Some(live_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == live_window_id)
        {
            let live_entry = self.windows.remove(live_idx);
            self.hidden_windows.push(live_entry);
            hidden_windows.push(live_window_id);
        }

        let Some(target_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(target_window_id));
        };

        let (attached_slot_id, events) = match payload {
            DetachedDockPayload::ColorGroup(cg, cg_slots) => {
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_color_group_from_transfer(
                        cg,
                        cg_slots,
                        target_group_id,
                        Some(insert_index),
                    )?;
                let first_sid = attach_events
                    .iter()
                    .find_map(|ev| match ev {
                        WorkspaceLifecycleEvent::AttachedFromTransfer { slot_id, .. } => {
                            Some(*slot_id)
                        }
                        _ => None,
                    })
                    .unwrap_or(slot_id);
                let new_cg_id = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.find_slot(first_sid))
                    .and_then(|s| s.color_group_id);
                self.dragged_color_group = new_cg_id;
                (first_sid, attach_events)
            }
            DetachedDockPayload::SingleSlot(detached_slot) => {
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_tab_from_transfer(detached_slot, target_group_id, Some(insert_index))?;
                let attached_sid = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
            DetachedDockPayload::TabGroup(source_group) => {
                let (attached_sid, attach_events) = self.windows[target_idx]
                    .workspace
                    .attach_tab_group_flattened_from_transfer(
                        source_group,
                        target_group_id,
                        Some(insert_index),
                    )?;
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
            DetachedDockPayload::SplitSubtree(subtree) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_tab_from_transfer(nested_slot, target_group_id, Some(insert_index))?;
                let attached_sid = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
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
        if self.dragged_color_group.is_none() {
            self.reset_slow_drag_for_group(target_window_id, target_group_id, attached_slot_id);
        }
        self.phase = Some(next_phase.clone());

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id: live_window_id,
                target_window_id,
                target_group_id,
                slot_id: attached_slot_id,
                insert_index: actual_index,
                target_tab_bar_rect,
            },
            Some(next_phase),
            events,
        );
        step.hidden_windows = hidden_windows;
        Ok(step)
    }

    /// 正常松手提交当前拖拽会话。
    ///
    /// 试停期间不压入撤销栈；仅在此处对产生拓扑变化的目标窗口压入恰好 1 条原子撤销记录，
    /// 并在清空内部隐藏集合前将所有仍处于隐藏态且非最终激活窗的窗口权威导出至
    /// [`LiveTabDragStep::destroyed_windows`]。
    /// 动态更新会话中指定窗口的停靠准入状态；若当前正处于该窗口的实时试停态或悬停态
    /// 且准入翻转为 `false`，立即回退试停拓扑、清除悬停指示并复显拆出活窗，避免指针静止期间残留误停靠。
    pub fn set_window_accepts_dock_drop(
        &mut self,
        window_id: WindowId,
        accepts_dock_drop: bool,
    ) -> Option<LiveTabDragStep> {
        for entry in &mut self.windows {
            if entry.window_id == window_id {
                entry.accepts_dock_drop = accepts_dock_drop;
            }
        }
        for entry in &mut self.hidden_windows {
            if entry.window_id == window_id {
                entry.accepts_dock_drop = accepts_dock_drop;
            }
        }
        if accepts_dock_drop {
            return None;
        }
        let active_matches = self
            .active_live_dock
            .as_ref()
            .is_some_and(|a| a.indicator.target_window_id == window_id);
        let preview_matches = self
            .active_content_preview
            .as_ref()
            .is_some_and(|p| p.target_window_id == window_id);
        let hover_matches = matches!(
            self.phase.as_ref(),
            Some(LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator: Some(ind),
                ..
            }) if ind.target_window_id == window_id
        );
        if !active_matches && !preview_matches && !hover_matches {
            if self
                .frozen_target
                .as_ref()
                .is_some_and(|f| f.window_id == window_id)
            {
                self.frozen_target = None;
                self.pending_dwell = None;
            }
            return None;
        }
        let mut shown_windows = Vec::new();
        if active_matches {
            self.revert_active_live_dock(&mut shown_windows);
        }
        if preview_matches {
            self.active_content_preview = None;
        }
        self.frozen_target = None;
        self.pending_dwell = None;
        if let Some(LiveTabDragPhase::DetachedLiveWindow {
            live_window_id,
            group_id,
            slot_id,
            window_bounds,
            is_ephemeral_window,
            ..
        }) = self.phase.clone()
        {
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds: window_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Some(step);
        }
        None
    }

    /// 正常松手提交当前拖拽会话。
    ///
    /// - 存在活跃内容区延迟预览（`EdgeSplit` / `Nest`）时，先二次校验目标窗 `accepts_dock_drop`，
    ///   通过后在此处原子写入目标窗布局树并回收被吞并窗口；若失效则安全降级为 `CommittedInPlace`；
    /// - 仅对产生拓扑变化的目标窗口压入恰好 1 条原子撤销记录。
    pub fn commit(&mut self) -> Result<LiveTabDragStep, LiveTabDragError> {
        // 提交前二次校验：若当前活跃实时试停的目标窗已切入禁入态，强制回退试停并复显拆出活窗，
        // 降级为独立窗口提交，绝不误合并进拒收窗口。
        let mut reverted_shown_windows = Vec::new();
        if let Some(active) = self.active_live_dock.as_ref() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == active.indicator.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            if !target_accepts {
                self.revert_active_live_dock(&mut reverted_shown_windows);
                if let Some(LiveTabDragPhase::DetachedLiveWindow {
                    hover_indicator, ..
                }) = self.phase.as_mut()
                {
                    *hover_indicator = None;
                }
            }
        }

        // 若存在活跃内容区延迟预览，先二次校验目标窗 `accepts_dock_drop`，再延迟执行原子分屏/嵌套写入。
        let mut commit_lifecycle_events = Vec::new();
        if let Some(preview) = self.active_content_preview.take() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == preview.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            if !target_accepts {
                if let Some(LiveTabDragPhase::DetachedLiveWindow {
                    hover_indicator, ..
                }) = self.phase.as_mut()
                {
                    *hover_indicator = None;
                }
            } else if let Some(LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                ..
            }) = self.phase.as_ref()
            {
                let (live_window_id, slot_id) = (*live_window_id, *slot_id);
                let mut commit_hidden = Vec::new();
                let mut commit_shown = Vec::new();
                commit_lifecycle_events = self.apply_live_dock_on_frozen_target(
                    &preview,
                    live_window_id,
                    slot_id,
                    &mut commit_hidden,
                    &mut commit_shown,
                )?;
            }
        }

        let Some(phase) = self.phase.take() else {
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                None,
                Vec::new(),
            ));
        };

        self.frozen_target = None;
        self.pending_dwell = None;
        self.active_content_preview = None;
        let hidden_windows = std::mem::take(&mut self.hidden_windows);
        let cloned_content_origins = std::mem::take(&mut self.cloned_content_origins);
        self.unwrapped_nested_meta = None;
        let slow_drag_outcome = self.slow_drag_group.take().and_then(|sm| sm.resolve_drop());
        self.slow_drag_strip_baseline = None;
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;

        let collect_destroyed = |active_window_id: WindowId| -> Vec<WindowId> {
            let mut destroyed = Vec::new();
            for hidden in &hidden_windows {
                if hidden.window_id != active_window_id && !destroyed.contains(&hidden.window_id) {
                    destroyed.push(hidden.window_id);
                }
            }
            destroyed
        };

        if let Some(active) = self.active_live_dock.take() {
            self.record_commit_topology_undo(active.indicator.target_window_id, active.undo_kind);
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::CommittedEdgeOrNestDock {
                    destroyed_window_id: active.live_window_id,
                    target_window_id: active.indicator.target_window_id,
                    target_group_id: active.indicator.target_group_id,
                    candidate: active.indicator.candidate,
                    slot_id: active.attached_slot_id,
                },
                None,
                commit_lifecycle_events,
            );
            step.destroyed_windows = collect_destroyed(active.indicator.target_window_id);
            step.cloned_content_origins = cloned_content_origins;
            return Ok(step);
        }

        match &phase {
            LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                ..
            } => {
                let (window_id, slot_id) = (*window_id, *slot_id);
                self.last_slow_drag_outcome = slow_drag_outcome;
                if let Some(
                    outcome @ (SlowDragDropOutcome::FormNewColorGroup { .. }
                    | SlowDragDropOutcome::JoinColorGroup { .. }
                    | SlowDragDropOutcome::LeaveColorGroup { .. }),
                ) = slow_drag_outcome
                    && let Some(win) = self.windows.iter_mut().find(|w| w.window_id == window_id)
                {
                    let (default_title, default_color) =
                        win.workspace.root().find_group(*group_id).map_or_else(
                            || next_default_color_group_style(0),
                            |g| next_default_color_group_style(g.color_groups.len()),
                        );
                    let committed_cg = win.workspace.apply_slow_drag_drop_outcome(
                        *group_id,
                        outcome,
                        default_title,
                        default_color,
                    )?;
                    if matches!(outcome, SlowDragDropOutcome::FormNewColorGroup { .. }) {
                        self.last_created_color_group_id = committed_cg;
                    }
                }
                self.record_commit_topology_undo(window_id, TopologyChangeKind::DockWithinWindow);
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::CommittedInPlace {
                        active_window_id: window_id,
                        slot_id,
                    },
                    None,
                    Vec::new(),
                );
                step.destroyed_windows = collect_destroyed(window_id);
                step.cloned_content_origins = cloned_content_origins;
                Ok(step)
            }
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                is_ephemeral_window,
                ..
            } => {
                let (live_window_id, slot_id, is_ephemeral_window) =
                    (*live_window_id, *slot_id, *is_ephemeral_window);
                if self.last_alt_held
                    && is_ephemeral_window
                    && self
                        .find_hover_target_window(live_window_id, self.last_cursor, true)
                        .is_some()
                {
                    self.hidden_windows = hidden_windows;
                    self.phase = Some(phase);
                    return Ok(self.cancel());
                }
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::CommittedInPlace {
                        active_window_id: live_window_id,
                        slot_id,
                    },
                    None,
                    Vec::new(),
                );
                step.shown_windows = reverted_shown_windows;
                step.destroyed_windows = collect_destroyed(live_window_id);
                step.cloned_content_origins = cloned_content_origins;
                Ok(step)
            }
        }
    }

    /// 若目标窗口的布局树与起拖前基线相比发生了拓扑变化，压入恰好 1 条原子撤销快照。
    fn record_commit_topology_undo(
        &mut self,
        target_window_id: WindowId,
        kind: TopologyChangeKind,
    ) {
        let Some(baseline) = self
            .baseline_windows
            .iter()
            .find(|b| b.entry.window_id == target_window_id)
        else {
            return;
        };
        let Some(current) = self
            .windows
            .iter_mut()
            .find(|w| w.window_id == target_window_id)
        else {
            return;
        };
        if current.workspace.root() != baseline.entry.workspace.root() {
            current.workspace.record_external_topology_undo(
                baseline.entry.workspace.root().clone(),
                baseline.entry.workspace.focused_group_id(),
                kind,
            );
        }
    }

    /// 取消或异常中断（`Esc` / 右键 / `WM_CAPTURECHANGED` / 锁屏）：完整原子回滚至起拖前快照。
    pub fn cancel(&mut self) -> LiveTabDragStep {
        let _ = self.phase.take();
        self.frozen_target = None;
        self.pending_dwell = None;
        self.active_live_dock = None;
        self.active_content_preview = None;
        self.unwrapped_nested_meta = None;
        self.slow_drag_group = None;
        self.slow_drag_strip_baseline = None;
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;

        let baseline_ids: HashSet<WindowId> = self
            .baseline_windows
            .iter()
            .map(|b| b.entry.window_id)
            .collect();
        let mut seen_temp: HashSet<WindowId> = HashSet::new();
        let mut destroyed_temp_windows = Vec::new();
        for id in self
            .windows
            .iter()
            .map(|w| w.window_id)
            .chain(self.hidden_windows.iter().map(|h| h.window_id))
        {
            if !baseline_ids.contains(&id) && seen_temp.insert(id) {
                destroyed_temp_windows.push(id);
            }
        }

        let mut shown_windows = Vec::new();
        for hidden in &self.hidden_windows {
            if baseline_ids.contains(&hidden.window_id)
                && !shown_windows.contains(&hidden.window_id)
            {
                shown_windows.push(hidden.window_id);
            }
        }

        self.windows = self
            .baseline_windows
            .iter()
            .map(|b| b.entry.clone())
            .collect();
        let restored_window_ids = self.windows.iter().map(|w| w.window_id).collect();
        self.ephemeral_windows.clear();
        self.hidden_windows.clear();

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::RolledBack {
                restored_window_ids,
                destroyed_temp_windows,
            },
            None,
            Vec::new(),
        );
        step.shown_windows = shown_windows;
        step
    }

    fn promote_window_to_top(&mut self, id: WindowId) {
        if let Some(idx) = self.windows.iter().position(|w| w.window_id == id) {
            if idx > 0 {
                let entry = self.windows.remove(idx);
                self.windows.insert(0, entry);
            }
        }
    }

    /// 为指定标签组重建慢拖成组状态机与冻结卡片几何基准。
    fn reset_slow_drag_for_group(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
    ) {
        if self.whole_window_drag || self.dragged_color_group.is_some() {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        }
        let Some(win) = self.window(window_id) else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        let Some(slot) = win
            .workspace
            .root()
            .find_group(group_id)
            .and_then(|g| g.find_slot(slot_id))
        else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        let snapshot = capture_window_snapshot(win);
        let Some(gh) = snapshot.groups.into_iter().find(|g| g.group_id == group_id) else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        self.slow_drag_group = Some(SlowDragGroupStateMachine::new(
            slot_id,
            slot.pinned,
            slot.color_group_id,
            if gh.is_vertical_strip {
                TabStripMainAxis::Vertical
            } else {
                TabStripMainAxis::Horizontal
            },
        ));
        self.slow_drag_strip_baseline = Some(SlowDragStripBaseline {
            window_id,
            group_id,
            tab_cards: gh.tab_cards,
            is_vertical: gh.is_vertical_strip,
        });
    }

    /// 在同组 `0ms` 实时重排后无阻塞推进慢拖成组状态机：仅当光标持续停留在相邻非固定标签中心满 `400ms` 时武装。
    fn update_slow_drag_group_in_strip(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        tab_bar_rect: LayoutRect,
        cursor: Point2D,
        now_ms: u64,
    ) {
        if self.whole_window_drag || self.dragged_color_group.is_some() {
            return;
        }
        if !tab_bar_rect.contains(cursor) {
            if let Some(sm) = &mut self.slow_drag_group {
                sm.reset();
            }
            return;
        }
        let Some(baseline) = self.slow_drag_strip_baseline.as_ref() else {
            return;
        };
        if baseline.window_id != window_id || baseline.group_id != group_id {
            return;
        }
        let Some(win) = self.windows.iter().find(|w| w.window_id == window_id) else {
            return;
        };
        let Some(group) = win.workspace.root().find_group(group_id) else {
            return;
        };
        let is_vertical = baseline.is_vertical;
        let hovered = baseline.tab_cards.iter().find_map(|card| {
            let in_main = if is_vertical {
                cursor.y >= card.rect.y && cursor.y <= card.rect.bottom()
            } else {
                cursor.x >= card.rect.x && cursor.x <= card.rect.right()
            };
            if !in_main {
                return None;
            }
            let target_slot = group.find_slot(card.slot_id)?;
            let slot_index = group.slot_index(card.slot_id)?;
            let (main_axis_start, main_axis_extent) = if is_vertical {
                (card.rect.y as f32, card.rect.height as f32)
            } else {
                (card.rect.x as f32, card.rect.width as f32)
            };
            Some(SlowDragHoverTarget {
                slot_id: card.slot_id,
                pinned: target_slot.pinned,
                color_group_id: target_slot.color_group_id,
                main_axis_start,
                main_axis_extent,
                slot_index,
            })
        });
        if let Some(sm) = &mut self.slow_drag_group {
            let _ = sm.update(cursor.x as f32, cursor.y as f32, hovered, now_ms);
        }
    }

    fn clone_slot_for_detach(&mut self, orig: &TabSlot) -> TabSlot {
        let new_slot_id = SlotId::new(self.next_cloned_id);
        self.next_cloned_id = self.next_cloned_id.saturating_add(1);
        let new_kind = match &orig.kind {
            TabSlotKind::Page(orig_cid) => {
                let new_content = ContentId::new(self.next_cloned_id);
                self.next_cloned_id = self.next_cloned_id.saturating_add(1);
                self.cloned_content_origins.push((new_content, *orig_cid));
                TabSlotKind::Page(new_content)
            }
            TabSlotKind::Nested(sub) => {
                let mut cloned_sub = sub.clone();
                for orig_cid in sub.collect_content_ids() {
                    let new_content = ContentId::new(self.next_cloned_id);
                    self.next_cloned_id = self.next_cloned_id.saturating_add(1);
                    if cloned_sub.replace_content_id(orig_cid, new_content) {
                        self.cloned_content_origins.push((new_content, orig_cid));
                    }
                }
                TabSlotKind::Nested(cloned_sub)
            }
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

fn dock_edge_to_split_direction(edge: DockEdge) -> SplitDirection {
    match edge {
        DockEdge::Left => SplitDirection::Left,
        DockEdge::Right => SplitDirection::Right,
        DockEdge::Top => SplitDirection::Up,
        DockEdge::Bottom => SplitDirection::Down,
    }
}

fn capture_window_snapshot(entry: &LiveWindowEntry) -> crate::docking::WindowHitSnapshot {
    let baseline =
        BaselineHitSnapshot::from_workspace(&entry.workspace, entry.bounds, entry.metrics.clone());
    baseline
        .windows
        .into_iter()
        .next()
        .unwrap_or_else(|| crate::docking::WindowHitSnapshot {
            window_id: entry.window_id,
            native_handle: entry.native_handle,
            bounds: entry.bounds,
            groups: Vec::new(),
        })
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

fn edge_split_indicator_rect(content: LayoutRect, edge: DockEdge) -> LayoutRect {
    match edge {
        DockEdge::Left => {
            LayoutRect::new(content.x, content.y, content.width * 0.5, content.height)
        }
        DockEdge::Right => LayoutRect::new(
            content.x + content.width * 0.5,
            content.y,
            content.width * 0.5,
            content.height,
        ),
        DockEdge::Top => LayoutRect::new(content.x, content.y, content.width, content.height * 0.5),
        DockEdge::Bottom => LayoutRect::new(
            content.x,
            content.y + content.height * 0.5,
            content.width,
            content.height * 0.5,
        ),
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
            work_area_max.filter(|v| v.is_finite()).unwrap_or(safe_min)
        }
    } else {
        safe_min
    };

    match work_area_max {
        Some(max_extent) if !max_extent.is_finite() => scaled.max(safe_min),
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
        assert!(!edge_step.live_dock_applied);
        assert!(edge_step.dim_dragged_window);
        assert!(session.should_dim_dragged_window());
        assert!(edge_step.hidden_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .collect_group_ids()
                .len(),
            1
        );

        let committed = session.commit().unwrap();
        assert!(!committed.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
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

        // 1. 垂直栏内纵向拖动（y = 120.0）直接通过真实标签顺序重排反馈位置（无 2px 插入线）。
        let reordered = session
            .update(Point2D::new(100.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            reordered.action,
            LiveTabDragAction::ReorderedInTabStrip { .. }
        ));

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
        let overflowed =
            compute_tear_out_window_size((f32::MAX, 600.0), normal_work_area, (480.0, 360.0), -0.5);
        assert_eq!(overflowed, (1920.0, 600.0));

        // 无效工作区（非正宽高）时回落到 min_size 下限约束。
        let invalid_work_area = WorkAreaRect::new(0, 0, 0, -100);
        let fallback =
            compute_tear_out_window_size((1000.0, 200.0), invalid_work_area, (480.0, 360.0), 0.8);
        assert_eq!(fallback, (800.0, 360.0));
    }

    #[test]
    fn detach_nested_split_with_node_id_1_unwraps_cleanly_and_cross_window_docks_without_collision()
    {
        // 源窗口内放一个常规标签 + 一个内部含 NodeId(1)/SlotId(1) 的分屏嵌套工作台。
        let mut ws_a = Workspace::new(
            WindowId::new(1),
            true,
            ContentId::new(10),
            WorkspacePolicy::default(),
        );
        let ga = ws_a.focused_group_id();
        let nested_body = LayoutNode::Split(crate::tree::SplitNode::new_equal(
            NodeId::new(1),
            crate::tree::SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId::new(2),
                    vec![TabSlot::page(SlotId::new(1), ContentId::new(21))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId::new(3),
                    vec![TabSlot::page(SlotId::new(2), ContentId::new(22))],
                )),
            ],
        ));
        let nested_slot_id = SlotId::new(50);
        ws_a.attach_tab_from_transfer(
            TabSlot::nested(nested_slot_id, nested_body, Some("SplitDesk".to_string())),
            ga,
            None,
        )
        .expect("attach nested desk into source window");
        // 故意构造一个内部也显式包含 NodeId(1)/SlotId(1) 的嵌套槽位，验证拆窗解包零碰撞。
        let mut raw_tree = ws_a.root().clone();
        if let LayoutNode::TabGroup(g) = &mut raw_tree {
            g.slots.push(TabSlot::nested(
                SlotId::new(99),
                LayoutNode::Split(crate::tree::SplitNode::new_equal(
                    NodeId::new(91),
                    crate::tree::SplitOrientation::Horizontal,
                    vec![
                        LayoutNode::TabGroup(TabGroupNode::new(
                            NodeId::new(92),
                            vec![TabSlot::page(SlotId::new(93), ContentId::new(31))],
                        )),
                        LayoutNode::TabGroup(TabGroupNode::new(
                            NodeId::new(94),
                            vec![TabSlot::page(SlotId::new(95), ContentId::new(32))],
                        )),
                    ],
                )),
                Some("Desk2".to_string()),
            ));
        }
        let ws_a =
            Workspace::from_tree(WindowId::new(1), true, raw_tree, WorkspacePolicy::default())
                .expect("valid ws_a");

        // 目标窗口 B 也包含初始 NodeId(1)/SlotId(1)。
        let (win_b, _) = make_window(2, false, LayoutRect::new(1000.0, 0.0, 800.0, 600.0), &[100]);
        let win_a = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 900.0, 600.0),
            ws_a,
            SnapshotLayoutMetrics::default(),
        );

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: SlotId::new(99),
                press_cursor: Point2D::new(700.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin nested detach session");

        // 拖出超过 36dp -> 自动调用 from_detached_slot 拆去外层 Nested 壳，新窗根为 Split。
        let detached = session
            .update_with_context(
                Point2D::new(700.0, 140.0),
                false,
                false,
                10,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach nested split");
        let new_win_id = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                ref content_ids,
                ..
            } => {
                assert_eq!(content_ids, &vec![ContentId::new(31), ContentId::new(32)]);
                new_window_id
            }
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let new_ws = &session
            .window(new_win_id)
            .expect("new detached window")
            .workspace;
        assert!(matches!(new_ws.root(), LayoutNode::Split(_)));
        assert_eq!(new_ws.root().max_nesting_depth(), 0);
        assert_eq!(new_ws.total_leaf_tab_count(), 2);

        // 再拖入窗口 B 的标签栏（0ms 即时吸回）：跨窗自动重映射所有内部 ID，零冲突保留全部 ContentId。
        let reattached = session
            .update_with_context(
                Point2D::new(1200.0, 18.0),
                false,
                false,
                10,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach unwrapped split into window B");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        crate::tree::validate_tree(ws_b.root(), ws_b.policy()).expect("win B valid tree");
        let cids = ws_b.root().collect_content_ids();
        assert!(cids.contains(&ContentId::new(100)));
        assert!(cids.contains(&ContentId::new(31)));
        assert!(cids.contains(&ContentId::new(32)));
    }

    #[test]
    fn live_edge_split_hysteresis_12dp_zero_oscillation_across_20_round_trips() {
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
        .expect("begin session");

        // 拆出独立真窗。
        let _ = session
            .update_with_context(
                Point2D::new(500.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");

        let orig_b_root = session
            .window(WindowId::new(2))
            .expect("win B")
            .workspace
            .root()
            .clone();

        // 窗口 B 内容区 x in [900, 1700], y in [36, 600]（800x564，u_threshold = 12/564 ≈ 0.02128）。
        // 在右侧象限 (1620, 318) 驻留 80ms 仅激活右分屏纯悬停预览，目标窗树保持不变且不隐身。
        let _ = session
            .update_with_context(
                Point2D::new(1620.0, 318.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right quadrant");
        let docked = session
            .update_with_context(
                Point2D::new(1620.0, 318.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate right split preview");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        // 在 Right/Top 对角线（u_right == u_top，取 y = 177 => u_top = 0.25，对应 x = 1500）
        // 附近往返跨斜边抖动（x = 1492 => u_right = 0.26, u_cur - u_min = 0.01 <= 0.02128）：零振荡！
        for round in 0..20u64 {
            let x = if round % 2 == 0 { 1492.0 } else { 1508.0 };
            let step = session
                .update_with_context(
                    Point2D::new(x, 177.0),
                    false,
                    false,
                    200 + round * 16,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("jitter inside 12dp diagonal hysteresis");
            assert!(!step.live_dock_applied);
            assert!(step.dim_dragged_window);
            assert!(matches!(
                session.active_content_preview(),
                Some(LiveDockIndicator {
                    candidate: DockCandidate::EdgeSplit {
                        edge: DockEdge::Right,
                        ..
                    },
                    ..
                })
            ));
            assert_eq!(
                session
                    .window(WindowId::new(2))
                    .expect("win B")
                    .workspace
                    .root(),
                &orig_b_root
            );
        }

        // 越过 12dp 斜边滞回带进入 Top 象限（x = 1460 => u_right = 0.30, u_top = 0.25, 差 0.05 > 0.02128）
        // 后立即退出原右分屏预览并进入 Top 象限 80ms 防掠过等待，随后切换为上分屏预览。
        let exited = session
            .update_with_context(
                Point2D::new(1460.0, 177.0),
                false,
                false,
                600,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("exit 12dp diagonal hysteresis");
        assert!(!exited.live_dock_applied);
        assert!(!exited.dim_dragged_window);
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        let top_docked = session
            .update_with_context(
                Point2D::new(1460.0, 177.0),
                false,
                false,
                680,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate top split preview");
        assert!(!top_docked.live_dock_applied);
        assert!(top_docked.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Top,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        // 从 Top 分屏向上拖入窗口 B 标签栏 ±8dp 磁吸带（y = 42 <= 36 + 8）：
        // 标签栏磁吸带严格优先于内容区斜边滞回，0ms 立即吸回标签栏！
        let reattached = session
            .update_with_context(
                Point2D::new(1300.0, 42.0),
                false,
                false,
                700,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach tab bar overrides content hysteresis");
        assert!(matches!(
            reattached.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                ..
            }) if window_id == WindowId::new(2)
        ));
    }

    #[test]
    fn live_dock_80ms_anti_skim_dwell_vs_0ms_tab_bar_response() {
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
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(500.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        // 1. 掠过窗口 B 左边缘（t=100, 140, 179ms 均 < 80ms）：目标窗树纹丝不动，临时窗可见。
        for &ts in &[100u64, 140, 179] {
            let step = session
                .update_with_context(
                    Point2D::new(940.0, 300.0),
                    false,
                    false,
                    ts,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("skim before 80ms");
            assert!(!step.live_dock_applied);
            assert!(session.pending_dwell_target().is_some());
            assert!(matches!(
                session
                    .window(WindowId::new(2))
                    .expect("win B")
                    .workspace
                    .root(),
                LayoutNode::TabGroup(_)
            ));
            assert!(!session.is_window_hidden(temp_wid));
        }

        // 2. t=180ms（满 80ms）：仅激活左分屏纯悬停预览并置位半透明信号，不改树、不隐藏临时窗。
        let live_step = session
            .update_with_context(
                Point2D::new(940.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview at 80ms");
        assert!(!live_step.live_dock_applied);
        assert!(live_step.dim_dragged_window);
        assert!(session.should_dim_dragged_window());
        assert!(live_step.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(temp_wid));
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Left,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        // 3. 同一时间戳移至窗口 B 标签栏：0ms 即时清除预览并吸回标签栏，复原半透明信号。
        let tab_reattach = session
            .update_with_context(
                Point2D::new(1100.0, 18.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("0ms tab bar reattach");
        assert!(!tab_reattach.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());
        assert!(matches!(
            tab_reattach.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        assert!(matches!(ws_b.root(), LayoutNode::TabGroup(_)));
        assert_eq!(ws_b.root().top_level_slot_count(), 2);
    }

    #[test]
    fn cross_window_live_dock_exit_switch_alt_nest_and_esc_rollback_with_zero_undo_pollution() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 700.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(800.0, 0.0, 700.0, 600.0), &[30]);
        let (win_c, _) = make_window(3, false, LayoutRect::new(1600.0, 0.0, 700.0, 600.0), &[40]);
        let orig_b_root = win_b.workspace.root().clone();
        let orig_c_root = win_c.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![win_a.clone(), win_b.clone(), win_c.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        // 1. 移入窗口 B 上边缘 80ms：仅产生上分屏纯悬停预览，目标窗树零改动、临时窗不隐藏。
        let _ = session
            .update_with_context(
                Point2D::new(1150.0, 60.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter B top");
        let dock_b = session
            .update_with_context(
                Point2D::new(1150.0, 60.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview B top");
        assert!(!dock_b.live_dock_applied);
        assert!(dock_b.dim_dragged_window);
        assert!(dock_b.hidden_windows.is_empty());
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Top, .. },
                ..
            }) if *target_window_id == WindowId::new(2)
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        // 2. 移出窗口 B 回自由空间：清空预览与半透明信号，临时窗全程可见且窗口 B 零改动。
        let free_step = session
            .update_with_context(
                Point2D::new(750.0, 300.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("leave B");
        assert!(!free_step.dim_dragged_window);
        assert!(free_step.shown_windows.is_empty());
        assert!(session.active_content_preview().is_none());
        assert!(session.window(temp_wid).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        // 3. 移入窗口 C 内容区中心（80ms）：产生四向分屏预览而非中心合入，不提前改树。
        let _ = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                false,
                300,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter C center");
        let dock_c_center = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                false,
                380,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview C center split");
        assert!(!dock_c_center.live_dock_applied);
        assert!(dock_c_center.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                is_nest: false,
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );

        // 4. 在窗口 C 内按住 Alt 切换为嵌套预览（80ms），仍不提前改树。
        let _ = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                true,
                400,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter C alt nest");
        let dock_c_nest = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                true,
                480,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview C alt nest");
        assert!(!dock_c_nest.live_dock_applied);
        assert!(dock_c_nest.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                is_nest: true,
                candidate: DockCandidate::Nest { .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );
        // 试停全程撤销栈零污染。
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win A")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        // 5. Esc 取消：A/B/C 全部像素级拓扑复原，临时窗被列入 destroyed_temp_windows。
        let cancelled = session.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows == &vec![temp_wid]
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );

        // 6. 另起会话实时分屏后最终 commit：仅记 1 条原子撤销，一步可撤销。
        let mut session2 = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
        )
        .expect("begin session2");
        let _ = session2
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach2");
        let _ = session2
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter B right");
        let _ = session2
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("dock B right");
        assert_eq!(
            session2
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        let committed = session2.commit().expect("commit");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let mut final_b = session2
            .window(WindowId::new(2))
            .expect("win B")
            .workspace
            .clone();
        assert_eq!(final_b.undo_stack().undo_len(), 1);
        final_b.undo_topology().expect("single atomic undo");
        assert_eq!(final_b.root(), &orig_b_root);
    }

    #[test]
    fn single_tab_main_window_hidden_during_live_dock_no_closed_event_and_restores_on_cancel() {
        let (main_win, main_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (sec_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let main_orig_root = main_win.workspace.root().clone();
        let sec_orig_root = sec_win.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![main_win, sec_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: main_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab main drag");

        // 位移超过起拖阈值进入单标签整窗移动态。
        let started = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move");
        assert!(matches!(
            started.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. }
                if window_id == WindowId::new(1)
        ));

        // 拖入副窗右边缘满 80ms：仅产生内容区预览并置位半透明跟随，不隐身主窗、不改副窗树、不发 Closed 事件。
        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter sec right");
        let docked = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview main into sec");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(WindowId::new(1)));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("visible main snapshot")
                .workspace
                .root(),
            &main_orig_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("sec unchanged")
                .workspace
                .root(),
            &sec_orig_root
        );
        assert!(
            !docked
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );

        // 移出副窗：清空预览与半透明信号，主窗保持可见，副窗零改动。
        let exited = session
            .update_with_context(
                Point2D::new(500.0, 300.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("exit sec");
        assert!(!exited.dim_dragged_window);
        assert!(exited.shown_windows.is_empty());
        assert!(session.active_content_preview().is_none());
        assert!(session.window(WindowId::new(1)).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("sec")
                .workspace
                .root(),
            &sec_orig_root
        );

        // 取消拖拽：主窗与副窗全部完整恢复。
        let cancelled = session.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows.is_empty()
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("main")
                .workspace
                .root(),
            &main_orig_root
        );
    }

    #[test]
    fn os_topmost_external_window_short_circuits_live_dock_and_locks_topmost_app_window() {
        let (win_src, slots_src) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 600.0, 600.0), &[10, 20]);
        // 窗口 A(2) 与窗口 B(3) 完全重叠，且 A 在列表更靠前。
        let (win_a, _) = make_window(2, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[30]);
        let (win_b, _) = make_window(3, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[40]);
        let orig_b_root = win_b.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![
                win_src.with_native_handle(Some(1)),
                win_a.with_native_handle(Some(2)),
                win_b.with_native_handle(Some(3)),
            ],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        // OS Z 序锁定窗口 B(3)：尽管 A(2) 在列表前面，内容区预览精准锁定 B(3) 且两窗均不提前改树。
        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter B");
        let docked_b = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview B");
        assert!(!docked_b.live_dock_applied);
        assert!(docked_b.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("win A")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        assert!(matches!(
            session
                .window(WindowId::new(3))
                .expect("win B")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        assert!(session.window(temp_wid).is_some());

        // 第三方外部窗口遮挡：立即短路清空预览与半透明信号，绝不穿透到 A(2) 或 B(3)。
        let occluded = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                200,
                OsTopmostWindowHint::OccludedOrExternal,
            )
            .expect("occluded short circuit");
        assert!(!occluded.live_dock_applied);
        assert!(!occluded.dim_dragged_window);
        assert!(session.active_live_dock_target().is_none());
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
    }

    #[test]
    fn drag_policy_live_dock_dwell_ms_defaults_to_80_and_supports_zero_latency_content_dock() {
        assert_eq!(DragPolicy::default().live_dock_dwell_ms, 80);

        // 1. 默认 80ms：内容区未满 80ms 不改树，满 80ms 才实时改树；标签栏始终 0ms 即时改树。
        let (win_src_default, slots_src_default) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 600.0, 600.0), &[10, 20]);
        let (win_dst_default, _) = make_window(
            2,
            false,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[30, 40],
        );
        let mut default_session = LiveTabDragSession::begin(
            vec![win_src_default, win_dst_default],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src_default[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin default dwell");

        // 拖出拆窗。
        let _ = default_session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");

        // 进入目标窗右边缘内容区：0ms 与 79ms 尚未触发分屏，满 80ms 立即改树。
        let s0 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter edge t=100");
        assert!(!s0.live_dock_applied);
        let s79 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                179,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge t=179");
        assert!(!s79.live_dock_applied);
        let s80 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge t=180");
        assert!(!s80.live_dock_applied);
        assert!(s80.dim_dragged_window);
        assert!(default_session.active_content_preview().is_some());
        assert!(matches!(
            default_session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        // 移入目标窗标签栏 ±8dp 磁吸带：无论 live_dock_dwell_ms=80，0ms 立即吸回改树。
        let reattached = default_session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar 0ms reattach");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));

        // 2. 配置 live_dock_dwell_ms = 0：内容区四边分屏在 0ms 首帧即刻实时改树。
        let (win_src_zero, slots_src_zero) = make_window(
            11,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 600.0),
            &[110, 120],
        );
        let (win_dst_zero, _) =
            make_window(12, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[130]);
        let zero_policy = DragPolicy {
            live_dock_dwell_ms: 0,
            ..DragPolicy::default()
        };
        let mut zero_session = LiveTabDragSession::begin(
            vec![win_src_zero, win_dst_zero],
            LiveTabDragStartParams {
                source_window: WindowId::new(11),
                slot_id: slots_src_zero[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            zero_policy,
        )
        .expect("begin zero dwell");

        let _ = zero_session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach zero");
        let immediate = zero_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                10,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("immediate content preview");
        assert!(!immediate.live_dock_applied);
        assert!(immediate.dim_dragged_window);
        assert!(zero_session.active_content_preview().is_some());
        assert!(matches!(
            zero_session
                .window(WindowId::new(12))
                .expect("dst zero")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        let committed_zero = zero_session.commit().expect("commit zero dwell preview");
        assert!(matches!(
            committed_zero.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        assert!(matches!(
            zero_session
                .window(WindowId::new(12))
                .expect("dst zero committed")
                .workspace
                .root(),
            LayoutNode::Split(_)
        ));
    }

    #[test]
    fn begin_whole_window_single_tab_docks_in_tab_bar_and_rolls_back_past_12dp_hysteresis() {
        let (win_src, _) = make_window(1, false, LayoutRect::new(0.0, 0.0, 600.0, 500.0), &[501]);
        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[601, 602],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole single tab");
        assert!(session.is_whole_window_drag());
        assert!(matches!(
            session.phase(),
            Some(LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                is_ephemeral_window: false,
                ..
            }) if *live_window_id == WindowId::new(1)
        ));

        // 拖入目标窗标签栏：0ms 即时拆包为普通标签，源窗隐藏复用，撤销栈零污染。
        let docked = session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dock into tab bar");
        assert!(docked.live_dock_applied);
        assert_eq!(docked.hidden_windows, vec![WindowId::new(1)]);
        assert!(session.is_window_hidden(WindowId::new(1)));
        assert!(
            !docked
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(dst_ws.root().top_level_slot_count(), 3);
        assert_eq!(
            dst_ws.root().collect_content_ids(),
            vec![
                ContentId::new(501),
                ContentId::new(601),
                ContentId::new(602),
            ]
        );
        assert_eq!(dst_ws.undo_stack().undo_len(), 0);

        // 停留在标签栏外 10dp（12dp 退出滞回带内，y = -10.0）：保持试停不闪烁。
        let within_hysteresis = session
            .update_with_context(
                Point2D::new(760.0, -10.0),
                false,
                false,
                20,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("within 12dp");
        assert!(within_hysteresis.live_dock_applied);
        assert!(session.is_window_hidden(WindowId::new(1)));

        // 移出超过 12dp（y = -15.0）：目标窗无损还原，源窗瞬时复显。
        let exited = session
            .update_with_context(
                Point2D::new(760.0, -15.0),
                false,
                false,
                40,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("exit past 12dp");
        assert!(!exited.live_dock_applied);
        assert_eq!(exited.shown_windows, vec![WindowId::new(1)]);
        assert!(session.window(WindowId::new(1)).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 重新拖入标签栏并松手提交：目标窗恰记 1 条原子撤销。
        let _ = session
            .update_with_context(
                Point2D::new(1400.0, 18.0),
                false,
                false,
                60,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("re-dock tab bar");
        let committed = session.commit().expect("commit");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                candidate: DockCandidate::TabBarInsert { .. },
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );
    }

    #[test]
    fn single_tab_reattach_commit_exports_destroyed_window_and_cancel_restores() {
        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let src_orig_root = src_win.workspace.root().clone();
        let dst_orig_root = dst_win.workspace.root().clone();

        // 场景 A：单标签基线源窗整窗拖入目标窗标签条触发 ReattachedToTabStrip 后 commit。
        let mut session = LiveTabDragSession::begin(
            vec![src_win.clone(), dst_win.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab baseline drag");

        let started = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move");
        assert!(started.destroyed_windows.is_empty());
        assert!(matches!(
            started.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. }
                if window_id == WindowId::new(1)
        ));

        let reattached = session
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach into target tab strip");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(reattached.hidden_windows, vec![WindowId::new(1)]);
        assert!(reattached.destroyed_windows.is_empty());
        assert!(session.is_window_hidden(WindowId::new(1)));
        assert!(
            !reattached
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst during trial")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let committed = session.commit().expect("commit reattached single tab");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![WindowId::new(1)]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert!(
            !committed
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );

        // 场景 B：同一场景下执行 cancel，原基线源窗完整复显、拓扑无损回滚且 destroyed_windows 为空。
        let mut session_cancel = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab baseline drag for cancel");
        let _ = session_cancel
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move for cancel");
        let reattached_cancel = session_cancel
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach into target tab strip for cancel");
        assert!(reattached_cancel.destroyed_windows.is_empty());

        let cancelled = session_cancel.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows.is_empty()
        ));
        assert_eq!(cancelled.shown_windows, vec![WindowId::new(1)]);
        assert!(cancelled.destroyed_windows.is_empty());
        assert!(
            !cancelled
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .root(),
            &src_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .root(),
            &dst_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn ephemeral_reattach_commit_exports_destroyed_window_and_keeps_histories_clean() {
        use crate::history::{
            ClosedTabCapturePolicy, ClosedTabHistory, ClosedTabPayload, RestoreAnchor,
        };

        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 11]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let src_orig_root = src_win.workspace.root().clone();
        let dst_orig_root = dst_win.workspace.root().clone();

        let record_closed_events =
            |events: &[WorkspaceLifecycleEvent], history: &mut ClosedTabHistory| {
                for ev in events {
                    if let WorkspaceLifecycleEvent::Closed {
                        content_ids,
                        from_group,
                        tab_index,
                        ..
                    } = ev
                    {
                        let cid = content_ids.first().copied().unwrap_or(ContentId::new(0));
                        history.push_single_tab(
                            ClosedTabPayload {
                                content_id: cid,
                                title: "tab".to_string(),
                                icon_key: None,
                                pinned: false,
                                opaque_state: None,
                                persistable: true,
                            },
                            RestoreAnchor {
                                window_id: WindowId::new(1),
                                group_id: *from_group,
                                tab_index: *tab_index,
                            },
                            ClosedTabCapturePolicy::default(),
                            0,
                        );
                    }
                }
            };

        // 场景 A：临时拆出窗经复吸到目标窗标签条再提交，destroyed_windows 权威导出该临时窗。
        let mut closed_history = ClosedTabHistory::default();
        let mut session = LiveTabDragSession::begin(
            vec![src_win.clone(), dst_win.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin ephemeral detach");

        let detached = session
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach to ephemeral window");
        record_closed_events(&detached.lifecycle_events, &mut closed_history);
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(detached.destroyed_windows.is_empty());
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src after detach")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let reattached = session
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach ephemeral into dst tab strip");
        record_closed_events(&reattached.lifecycle_events, &mut closed_history);
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == temp_wid && target_window_id == WindowId::new(2)
        ));
        assert_eq!(reattached.hidden_windows, vec![temp_wid]);
        assert!(reattached.destroyed_windows.is_empty());
        assert!(session.is_window_hidden(temp_wid));
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst during trial")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let committed = session.commit().expect("commit ephemeral reattach");
        record_closed_events(&committed.lifecycle_events, &mut closed_history);
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![temp_wid]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );

        // 场景 B：临时拆出窗经复吸后取消，拓扑无损回滚且 TopologyUndoStack 与 ClosedTabHistory 零污染。
        let mut cancel_history = ClosedTabHistory::default();
        let mut session_cancel = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
        )
        .expect("begin ephemeral cancel");
        let detached_cancel = session_cancel
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach for cancel");
        record_closed_events(&detached_cancel.lifecycle_events, &mut cancel_history);
        let temp_cancel_wid = match detached_cancel.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let reattached_cancel = session_cancel
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach for cancel");
        record_closed_events(&reattached_cancel.lifecycle_events, &mut cancel_history);
        assert!(reattached_cancel.destroyed_windows.is_empty());

        let cancelled = session_cancel.cancel();
        record_closed_events(&cancelled.lifecycle_events, &mut cancel_history);
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows == &vec![temp_cancel_wid]
        ));
        assert!(cancelled.destroyed_windows.is_empty());
        assert!(cancel_history.is_empty());
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .root(),
            &src_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .root(),
            &dst_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn single_tab_baseline_live_edge_dock_commit_exports_destroyed_window() {
        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);

        let mut session = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab edge dock");

        let _ = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start move");
        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right edge");
        let docked = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate right edge preview");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert!(docked.destroyed_windows.is_empty());
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("dst before edge commit")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        let committed = session.commit().expect("commit edge dock");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![WindowId::new(1)]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after edge commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );
    }

    #[test]
    fn begin_whole_window_multi_tab_group_flattens_into_tab_bar_and_splits_in_content_area() {
        let (mut win_src, src_slots) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[101, 102, 103],
        );
        let src_gid = win_src.workspace.focused_group_id();
        let _ = win_src
            .workspace
            .create_color_group(
                src_gid,
                &[src_slots[0], src_slots[1]],
                "Alpha",
                TabGroupColor::Green,
            )
            .expect("create color group");
        let orig_src_root = win_src.workspace.root().clone();

        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[201, 202],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(250.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole multi-tab");

        // 1. 拖入目标窗标签栏前端（0ms）：3 个标签按序展平合入，保留色彩组，源窗隐藏复用。
        let bar_dock = session
            .update_with_context(
                Point2D::new(720.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar flatten");
        assert!(bar_dock.live_dock_applied);
        assert_eq!(bar_dock.hidden_windows, vec![WindowId::new(1)]);
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(
            dst_ws.root().collect_content_ids(),
            vec![
                ContentId::new(101),
                ContentId::new(102),
                ContentId::new(103),
                ContentId::new(201),
                ContentId::new(202),
            ]
        );
        let dst_gid = dst_ws.focused_group_id();
        assert_eq!(
            dst_ws
                .root()
                .find_group(dst_gid)
                .expect("dst group")
                .color_groups
                .len(),
            1
        );
        assert_eq!(dst_ws.undo_stack().undo_len(), 0);

        // 2. 移入内容区中心（越过标签栏 12dp 滞回带并满 80ms）：先无损回退标签栏试停并复显源窗，再仅产四向分屏预览。
        let enter_center = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter center");
        assert_eq!(enter_center.shown_windows, vec![WindowId::new(1)]);
        assert!(!enter_center.live_dock_applied);
        let center_dock = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("center split preview");
        assert!(!center_dock.live_dock_applied);
        assert!(center_dock.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 3. 移入内容区右边缘（满 80ms）：仅更新右分屏预览，目标窗仍未改树。
        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                200,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter right edge");
        let edge_dock = session
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                280,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge preview");
        assert!(!edge_dock.live_dock_applied);
        assert!(edge_dock.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Right,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 4. 取消回滚：预览期源窗未隐身，目标窗与源窗 100% 原子复原，撤销栈零污染。
        let cancelled = session.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(cancelled.shown_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src")
                .workspace
                .root(),
            &orig_src_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn begin_whole_window_split_subtree_preserves_split_in_content_and_wraps_nested_on_tab_bar_or_alt()
     {
        let (mut win_src, _) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[301, 302],
        );
        let src_gid = win_src.workspace.focused_group_id();
        let _ = win_src
            .workspace
            .split_group(src_gid, SplitDirection::Right, ContentId::new(303))
            .expect("split src window");
        assert!(matches!(win_src.workspace.root(), LayoutNode::Split(_)));
        let orig_src_root = win_src.workspace.root().clone();

        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[401, 402],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(250.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole split window");

        // 1. 拖入目标窗右边缘（满 80ms）：仅产右分屏预览，不改目标窗树、不隐身源窗。
        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter edge");
        let edge_dock = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge split subtree preview");
        assert!(!edge_dock.live_dock_applied);
        assert!(edge_dock.dim_dragged_window);
        assert!(edge_dock.hidden_windows.is_empty());
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Right,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 2. 第三方应用窗口遮挡：立即短路清空预览与半透明信号，目标窗零改动。
        let occluded = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                200,
                OsTopmostWindowHint::OccludedOrExternal,
            )
            .expect("occluded");
        assert!(!occluded.live_dock_applied);
        assert!(!occluded.dim_dragged_window);
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 3. 拖入目标窗标签栏（0ms）：含分屏整窗包装为 1 个嵌套工作台槽位插入。
        let bar_nested = session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar wrap nested");
        assert!(bar_nested.live_dock_applied);
        let dst_after_bar = session
            .window(WindowId::new(2))
            .expect("dst")
            .workspace
            .root();
        assert_eq!(dst_after_bar.top_level_slot_count(), 3);
        let dst_group = dst_after_bar
            .find_group(
                session
                    .window(WindowId::new(2))
                    .expect("dst")
                    .workspace
                    .focused_group_id(),
            )
            .expect("dst group");
        assert!(
            dst_group
                .slots
                .iter()
                .any(|s| matches!(s.kind, TabSlotKind::Nested(ref sub) if matches!(sub.as_ref(), LayoutNode::Split(_))))
        );

        // 4. 拖入目标窗内容区中心（未按 Alt，满 80ms）：回退标签栏试停并复显源窗，仅产四象限分屏预览。
        let enter_center = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                250,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter center");
        assert_eq!(enter_center.shown_windows, vec![WindowId::new(1)]);
        let center_split = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                330,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("center split subtree preview");
        assert!(!center_split.live_dock_applied);
        assert!(center_split.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                is_nest: false,
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 4b. 在内容区中心按住 Alt（满 80ms）：仅产嵌套预览，不提前改树。
        let _ = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                true,
                350,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter alt nest");
        let alt_nested = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                true,
                430,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("alt wrap nested preview");
        assert!(!alt_nested.live_dock_applied);
        assert!(alt_nested.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                is_nest: true,
                candidate: DockCandidate::Nest { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        // 5. 取消回滚：全多窗拓扑与可见性 100% 原子复原，撤销栈零污染。
        let cancelled = session.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(cancelled.shown_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src")
                .workspace
                .root(),
            &orig_src_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn slow_drag_group_coexists_with_zero_ms_same_group_reorder_and_groups_only_after_400ms_dwell()
    {
        let (win, slots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let orig_root = win.workspace.root().clone();
        let gid = win.workspace.focused_group_id();

        let mut session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin same group drag");

        // 3 个标签均匀平分 600dp：slots[0] 占 [0,200]，slots[1] 占 [200,400]（中间 50% 为 [250,350]），slots[2] 占 [400,600]。
        // 1. t=0ms 拖至 slots[1] 中间 50% 热区 (x=260)：0ms 立即完成重排到索引 1，绝不被慢拖状态机阻塞！
        let step1 = session
            .update_with_context(
                Point2D::new(260.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("reorder past slot 1");
        assert!(matches!(
            step1.action,
            LiveTabDragAction::ReorderedInTabStrip {
                insert_index: 1,
                ..
            }
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .collect_content_ids(),
            vec![ContentId::new(20), ContentId::new(10), ContentId::new(30)]
        );
        assert!(matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::Reorder { .. })
        ));

        // 2. t=100ms 继续快速拖至 slots[2] 中心 (x=510)：0ms 立即重排到末尾，未触发成组。
        let step2 = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("reorder past slot 2");
        assert!(matches!(
            step2.action,
            LiveTabDragAction::ReorderedInTabStrip {
                insert_index: 2,
                ..
            }
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .collect_content_ids(),
            vec![ContentId::new(20), ContentId::new(30), ContentId::new(10)]
        );
        assert!(matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::Reorder { .. })
        ));

        // 3. 在 slots[2] 中心停留至 t=499ms（399ms）：仍未满 400ms，不触发成组预览。
        let _ = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                499,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 399ms");
        assert_eq!(session.slow_drag_remaining_dwell_ms(499), Some(1));
        assert!(!matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview { .. })
        ));
        assert_eq!(session.slow_drag_group_preview(), None);

        // 4. 在 slots[2] 中心停留至 t=500ms（满 400ms）：触发 GroupPreview。
        let _ = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                500,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert_eq!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: slots[2],
                existing_color_group: None,
            })
        );
        assert_eq!(session.slow_drag_remaining_dwell_ms(500), Some(0));
        assert_eq!(
            session.slow_drag_group_preview(),
            Some(GroupMergePreview {
                window_id: WindowId::new(1),
                group_id: gid,
                dragged_slot_id: slots[0],
                target_slot_id: slots[2],
                existing_color_group: None,
                preview_color: TabGroupColor::presets()[0],
            })
        );

        // 5. 松手提交：自动形成色彩组包含 slots[0] 与 slots[2]，且撤销栈恰记 1 条原子撤销。
        let _ = session.commit().expect("commit slow drag group");
        let ws = &session.window(WindowId::new(1)).expect("win").workspace;
        let group = ws.root().find_group(gid).expect("group");
        assert_eq!(group.color_groups.len(), 1);
        let cg_id = group.color_groups[0].id;
        assert_eq!(group.color_groups[0].title, "Group 1");
        assert_eq!(group.color_groups[0].color, TabGroupColor::presets()[0]);
        assert_eq!(session.last_created_color_group_id(), Some(cg_id));
        assert_eq!(
            session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: slots[0],
                target_slot_id: slots[2],
            })
        );
        assert_eq!(
            group.find_slot(slots[0]).expect("s0").color_group_id,
            Some(cg_id)
        );
        assert_eq!(
            group.find_slot(slots[2]).expect("s2").color_group_id,
            Some(cg_id)
        );
        assert_eq!(group.find_slot(slots[1]).expect("s1").color_group_id, None);
        assert_eq!(ws.undo_stack().undo_len(), 1);

        // 6. 验证取消路径：停留满 400ms 后 cancel，完整回滚无色彩组且撤销栈为 0。
        let (win2, slots2) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let mut cancel_session = LiveTabDragSession::begin(
            vec![win2],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots2[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin cancel slow drag");
        let _ = cancel_session
            .update_with_context(
                Point2D::new(310.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter s1");
        let _ = cancel_session
            .update_with_context(
                Point2D::new(310.0, 18.0),
                false,
                false,
                400,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert!(matches!(
            cancel_session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview { .. })
        ));
        let _ = cancel_session.cancel();
        let ws2 = &cancel_session
            .window(WindowId::new(1))
            .expect("win")
            .workspace;
        assert_eq!(ws2.root(), &orig_root);
        assert_eq!(ws2.undo_stack().undo_len(), 0);
        assert_eq!(cancel_session.last_slow_drag_outcome(), None);
        assert_eq!(cancel_session.last_created_color_group_id(), None);
    }

    #[test]
    fn slow_drag_join_and_leave_existing_color_group_bypass_dwell_and_cycle_new_group_style() {
        // 1. 拖入已有 Green 组：0ms 免 dwell 即时产生该组色双 Tab 预览，松手入组且不误报新建组 ID。
        let (mut win, slots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let gid = win.workspace.focused_group_id();
        let existing_cg = win
            .workspace
            .create_color_group(gid, &[slots[1], slots[2]], "Work", TabGroupColor::Green)
            .expect("create green color group");

        let mut join_session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin join drag");
        let _ = join_session
            .update_with_context(
                Point2D::new(260.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("hover grouped slot at 0ms");
        assert_eq!(join_session.slow_drag_remaining_dwell_ms(0), None);
        assert_eq!(
            join_session.slow_drag_group_preview(),
            Some(GroupMergePreview {
                window_id: WindowId::new(1),
                group_id: gid,
                dragged_slot_id: slots[0],
                target_slot_id: slots[1],
                existing_color_group: Some(existing_cg),
                preview_color: TabGroupColor::Green,
            })
        );
        let _ = join_session.commit().expect("commit join group");
        assert_eq!(join_session.last_created_color_group_id(), None);
        assert!(matches!(
            join_session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id,
                color_group_id,
                ..
            }) if dragged_slot_id == slots[0] && color_group_id == existing_cg
        ));
        let joined_win = join_session.window(WindowId::new(1)).expect("win");
        assert_eq!(
            joined_win
                .workspace
                .root()
                .find_group(gid)
                .expect("group")
                .find_slot(slots[0])
                .expect("slot0")
                .color_group_id,
            Some(existing_cg)
        );

        // 2. 拖出已有组：0ms 免 dwell 立即产生 LeaveGroup，松手脱离原组。
        let (mut win_leave, lslots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let lgid = win_leave.workspace.focused_group_id();
        let leave_cg = win_leave
            .workspace
            .create_color_group(lgid, &[lslots[0], lslots[1]], "Docs", TabGroupColor::Purple)
            .expect("create purple group");

        let mut leave_session = LiveTabDragSession::begin(
            vec![win_leave],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: lslots[1],
                press_cursor: Point2D::new(250.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin leave drag");
        let _ = leave_session
            .update_with_context(
                Point2D::new(500.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("hover ungrouped slot at 0ms");
        assert!(matches!(
            leave_session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group,
                ..
            }) if previous_color_group == leave_cg
        ));
        assert_eq!(leave_session.slow_drag_group_preview(), None);
        let _ = leave_session.commit().expect("commit leave group");
        assert_eq!(leave_session.last_created_color_group_id(), None);
        assert!(matches!(
            leave_session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id,
                previous_color_group,
                ..
            }) if dragged_slot_id == lslots[1] && previous_color_group == leave_cg
        ));
        assert_eq!(
            leave_session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .find_group(lgid)
                .expect("group")
                .find_slot(lslots[1])
                .expect("slot1")
                .color_group_id,
            None
        );

        // 3. 已有 1 个色彩组时，未分组互拖满 400ms 新建组应自动分配 presets()[1] 与 "Group 2"。
        let (mut win_cycle, cslots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 800.0, 400.0),
            &[10, 20, 30, 40],
        );
        let cgid = win_cycle.workspace.focused_group_id();
        let _ = win_cycle
            .workspace
            .create_color_group(cgid, &[cslots[0]], "Existing", TabGroupColor::Blue)
            .expect("create existing group");

        let mut cycle_session = LiveTabDragSession::begin(
            vec![win_cycle],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: cslots[2],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin cycle drag");
        let _ = cycle_session
            .update_with_context(
                Point2D::new(700.0, 18.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter cslots[3] center");
        let _ = cycle_session
            .update_with_context(
                Point2D::new(700.0, 18.0),
                false,
                false,
                500,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert_eq!(
            cycle_session
                .slow_drag_group_preview()
                .expect("preview")
                .preview_color,
            TabGroupColor::presets()[1]
        );
        let _ = cycle_session.commit().expect("commit second group");
        let new_cg_id = cycle_session
            .last_created_color_group_id()
            .expect("created second group id");
        let created_cg = cycle_session
            .window(WindowId::new(1))
            .expect("win")
            .workspace
            .root()
            .find_group(cgid)
            .expect("group")
            .find_color_group(new_cg_id)
            .expect("new color group");
        assert_eq!(created_cg.title, "Group 2");
        assert_eq!(created_cg.color, TabGroupColor::presets()[1]);
    }

    fn make_unique_top_level_nested_workspace_window() -> (LiveWindowEntry, SlotId, SlotId, SlotId)
    {
        let top_slot = SlotId::new(10);
        let inner_slot_a = SlotId::new(21);
        let inner_slot_b = SlotId::new(22);
        let inner_group = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(2),
            vec![
                TabSlot::page(inner_slot_a, ContentId::new(101)),
                TabSlot::page(inner_slot_b, ContentId::new(102)),
            ],
        ));
        let root = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(1),
            vec![TabSlot::nested(
                top_slot,
                inner_group,
                Some("NestedDesk".to_string()),
            )],
        ));
        let ws = Workspace::from_tree(WindowId::new(1), true, root, WorkspacePolicy::default())
            .expect("valid unique top-level nested workspace");
        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(100.0, 200.0, 800.0, 600.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        assert!(entry.is_single_tab_window());
        (entry, top_slot, inner_slot_a, inner_slot_b)
    }

    #[test]
    fn unique_top_level_nested_workspace_dragging_inner_sub_tab_uses_tab_grab_offset() {
        let (entry, _top_slot, _inner_slot_a, inner_slot_b) =
            make_unique_top_level_nested_workspace_window();
        let snapshot = capture_window_snapshot(&entry);
        let inner_card = snapshot
            .groups
            .iter()
            .flat_map(|g| g.tab_cards.iter())
            .find(|c| c.slot_id == inner_slot_b)
            .expect("inner sub-tab card rect")
            .rect;

        // 按在内层第二个子标签卡片内部 (12, 8) 处，确保与窗口原点偏移明显不同。
        let press_cursor = Point2D::new(inner_card.x + 12.0, inner_card.y + 8.0);
        assert!((press_cursor.x - entry.bounds.x - 12.0).abs() > 20.0);
        assert!((press_cursor.y - entry.bounds.y - 8.0).abs() > 10.0);

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: inner_slot_b,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin dragging inner sub-tab");

        assert!((session.grab_offset_in_window().x - 12.0).abs() < 1e-6);
        assert!((session.grab_offset_in_window().y - 8.0).abs() < 1e-6);

        // 拖出内层标签栏后应拆出新临时窗，而非按单标签整窗移动。
        let step = session
            .update(
                Point2D::new(inner_card.x + 12.0, inner_card.bottom() + 120.0),
                false,
                false,
            )
            .expect("detach inner sub-tab");
        assert!(matches!(
            step.action,
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                slot_id,
                ..
            } if new_window_id == WindowId::new(100) && slot_id == inner_slot_b
        ));
    }

    #[test]
    fn unique_top_level_nested_workspace_dragging_top_level_slot_uses_window_grab_offset() {
        let (entry, top_slot, _inner_slot_a, _inner_slot_b) =
            make_unique_top_level_nested_workspace_window();
        let press_cursor = Point2D::new(entry.bounds.x + 150.0, entry.bounds.y + 18.0);

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: top_slot,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin dragging unique top-level slot");

        assert!((session.grab_offset_in_window().x - 150.0).abs() < 1e-6);
        assert!((session.grab_offset_in_window().y - 18.0).abs() < 1e-6);

        // 拖动唯一顶层槽位超过起拖阈值后仍应走单标签整窗移动路径。
        let step = session
            .update(
                Point2D::new(press_cursor.x + 40.0, press_cursor.y + 30.0),
                false,
                false,
            )
            .expect("start single-tab window move for unique top-level slot");
        assert!(matches!(
            step.action,
            LiveTabDragAction::StartedSingleTabWindowMove {
                window_id,
                slot_id,
                ..
            } if window_id == WindowId::new(1) && slot_id == top_slot
        ));
    }

    #[test]
    fn ephemeral_window_native_handle_binds_updates_and_survives_hide_state() {
        let (entry, slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 900.0, 600.0), &[10, 20]);
        let entry = entry.with_native_handle(Some(0x1001));

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin live tab drag");

        assert_eq!(session.window_native_handle(WindowId::new(1)), Some(0x1001));
        assert!(!session.is_ephemeral_window(WindowId::new(1)));

        // 拖出阈值拆出阶段 1 临时活窗，初始原生句柄为空。
        let detach_step = session
            .update(Point2D::new(80.0, 180.0), false, false)
            .expect("detach to ephemeral window");
        let temp_id = match detach_step.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(session.is_ephemeral_window(temp_id));
        assert_eq!(session.ephemeral_window_ids(), &[temp_id]);
        assert_eq!(session.window_native_handle(temp_id), None);

        // 动态绑定临时活窗原生句柄。
        assert!(session.set_window_native_handle(temp_id, Some(0x9001)));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9001));
        assert_eq!(
            session.window(temp_id).and_then(|w| w.native_handle),
            Some(0x9001)
        );

        // 吸回源窗标签栏后临时窗进入隐藏保护区，已绑定句柄仍保持可查询与可更新。
        let reattach_step = session
            .update(Point2D::new(120.0, 18.0), false, false)
            .expect("reattach into source tab strip");
        assert!(matches!(
            reattach_step.action,
            LiveTabDragAction::ReattachedToTabStrip { .. }
        ));
        assert!(session.is_window_hidden(temp_id));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9001));
        assert_eq!(
            session.hidden_window(temp_id).and_then(|w| w.native_handle),
            Some(0x9001)
        );

        assert!(session.set_window_native_handle(temp_id, Some(0x9002)));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9002));
        assert!(session.set_window_native_handle(temp_id, None));
        assert_eq!(session.window_native_handle(temp_id), None);
        assert!(!session.set_window_native_handle(WindowId::new(999), Some(0x9999)));
    }

    #[test]
    fn nested_tab_bar_0ms_overrides_outer_content_preview_and_reattaches_without_preemption() {
        // 构造目标窗：左侧普通外层窗格 + 右侧含激活 Nested 标签组的窗格（嵌套深度 1）。
        let inner_group_id = NodeId::new(20);
        let inner_slot_1 = SlotId::new(21);
        let inner_slot_2 = SlotId::new(22);
        let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
            inner_group_id,
            vec![
                TabSlot::page(inner_slot_1, ContentId::new(201)),
                TabSlot::page(inner_slot_2, ContentId::new(202)),
            ],
        ));
        let outer_left_id = NodeId::new(10);
        let outer_right_id = NodeId::new(11);
        let target_root = LayoutNode::Split(crate::tree::SplitNode::new_equal(
            NodeId::new(1),
            crate::tree::SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    outer_left_id,
                    vec![TabSlot::page(SlotId::new(12), ContentId::new(101))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    outer_right_id,
                    vec![TabSlot::nested(
                        SlotId::new(13),
                        inner_tree,
                        Some("InnerGroup".to_string()),
                    )],
                )),
            ],
        ));
        let target_ws = Workspace::from_tree(
            WindowId::new(2),
            false,
            target_root,
            WorkspacePolicy::default(),
        )
        .expect("valid split+nested target workspace");
        let orig_target_root = target_ws.root().clone();

        let target_metrics = SnapshotLayoutMetrics {
            nested_inset_dp: 16.0,
            ..SnapshotLayoutMetrics::default()
        };
        let win_dst = LiveWindowEntry::new(
            WindowId::new(2),
            false,
            LayoutRect::new(900.0, 0.0, 800.0, 600.0),
            target_ws,
            target_metrics,
        );
        let dst_snap = capture_window_snapshot(&win_dst);
        let inner_tab_bar = dst_snap
            .groups
            .iter()
            .find(|g| g.group_id == inner_group_id)
            .expect("inner nested group snapshot")
            .tab_bar_rect;

        let (win_src, slots_src) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);

        let mut session = LiveTabDragSession::begin(
            vec![win_src, win_dst],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src[1],
                press_cursor: Point2D::new(450.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin session");

        // 1. 拖出拆窗。
        let detached = session
            .update_with_context(
                Point2D::new(450.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach tab");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        // 2. 在外层左侧 pane 内容区右缘悬停满 80ms：仅产生预览，不提前改树、不隐身。
        let _ = session
            .update_with_context(
                Point2D::new(1280.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter outer left content");
        let preview_step = session
            .update_with_context(
                Point2D::new(1280.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate outer left preview");
        assert!(!preview_step.live_dock_applied);
        assert!(preview_step.dim_dragged_window);
        assert!(preview_step.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(temp_wid));
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_group_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                ..
            }) if *target_group_id == outer_left_id
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst unchanged")
                .workspace
                .root(),
            &orig_target_root
        );

        // 3. 同一时间戳（0ms）滑入右侧内部嵌套标签组的 tab_bar_rect ±8dp：
        // 立即清除外层预览与半透明信号，0ms 实时合入内部嵌套标签组，绝不被外层分屏抢占！
        let inner_bar_cursor = Point2D::new(
            inner_tab_bar.x + inner_tab_bar.width * 0.5,
            inner_tab_bar.y + inner_tab_bar.height * 0.5,
        );
        let reattached = session
            .update_with_context(
                inner_bar_cursor,
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("0ms reattach into nested tab bar");
        assert!(!reattached.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                target_group_id,
                ..
            } if target_window_id == WindowId::new(2) && target_group_id == inner_group_id
        ));
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(
            dst_ws
                .root()
                .find_group(inner_group_id)
                .expect("inner group")
                .slots
                .len(),
            3
        );
    }

    #[test]
    fn deferred_content_preview_commit_handles_all_four_edges_and_alt_nest_for_tab_and_whole_window()
     {
        assert!((PREVIEW_DRAGGED_WINDOW_ALPHA - 0.65).abs() < f32::EPSILON);

        // A. 单标签拆窗覆盖四向 EdgeSplit（Left/Right/Top/Bottom）+ Alt Nest，预览期零改树、commit 原子写入。
        let cases = [
            (Point2D::new(940.0, 318.0), false, Some(DockEdge::Left)),
            (Point2D::new(1660.0, 318.0), false, Some(DockEdge::Right)),
            (Point2D::new(1300.0, 60.0), false, Some(DockEdge::Top)),
            (Point2D::new(1300.0, 580.0), false, Some(DockEdge::Bottom)),
            (Point2D::new(1300.0, 318.0), true, None),
        ];

        for (cursor, alt_held, expected_edge) in cases {
            let (win_a, slots_a) =
                make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
            let (win_b, _) =
                make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);
            let orig_b_root = win_b.workspace.root().clone();

            let mut session = LiveTabDragSession::begin(
                vec![win_a, win_b],
                LiveTabDragStartParams {
                    source_window: WindowId::new(1),
                    slot_id: slots_a[1],
                    press_cursor: Point2D::new(450.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
            )
            .expect("begin tab drag");

            let detached = session
                .update_with_context(
                    Point2D::new(450.0, 140.0),
                    false,
                    false,
                    0,
                    OsTopmostWindowHint::Unconstrained,
                )
                .expect("detach");
            let temp_wid = match detached.action {
                LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
                other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
            };

            let _ = session
                .update_with_context(
                    cursor,
                    false,
                    alt_held,
                    100,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("enter content");
            let preview = session
                .update_with_context(
                    cursor,
                    false,
                    alt_held,
                    180,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("activate preview");
            assert!(!preview.live_dock_applied);
            assert!(preview.dim_dragged_window);
            assert!(preview.hidden_windows.is_empty());
            assert_eq!(
                session
                    .window(WindowId::new(2))
                    .expect("win B during preview")
                    .workspace
                    .root(),
                &orig_b_root
            );

            let committed = session.commit().expect("commit preview");
            assert!(!committed.dim_dragged_window);
            assert_eq!(committed.destroyed_windows, vec![temp_wid]);
            let ws_b = &session
                .window(WindowId::new(2))
                .expect("win B committed")
                .workspace;
            assert_eq!(ws_b.undo_stack().undo_len(), 1);
            if let Some(edge) = expected_edge {
                assert!(matches!(
                    committed.action,
                    LiveTabDragAction::CommittedEdgeOrNestDock {
                        target_window_id,
                        candidate: DockCandidate::EdgeSplit { edge: e, .. },
                        ..
                    } if target_window_id == WindowId::new(2) && e == edge
                ));
                assert!(matches!(ws_b.root(), LayoutNode::Split(_)));
            } else {
                assert!(matches!(
                    committed.action,
                    LiveTabDragAction::CommittedEdgeOrNestDock {
                        target_window_id,
                        candidate: DockCandidate::Nest { .. },
                        ..
                    } if target_window_id == WindowId::new(2)
                ));
                assert_eq!(ws_b.root().max_nesting_depth(), 1);
            }
        }

        // B. 整窗多标签组拖拽：内容区右分屏预览后 commit 形成独立分屏组并回收源窗。
        let (mut win_multi, multi_slots) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[101, 102, 103],
        );
        let multi_gid = win_multi.workspace.focused_group_id();
        let _ = win_multi
            .workspace
            .create_color_group(
                multi_gid,
                &[multi_slots[0], multi_slots[1]],
                "Team",
                TabGroupColor::Green,
            )
            .expect("color group");
        let (win_dst_m, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[201, 202],
        );
        let orig_dst_m = win_dst_m.workspace.root().clone();
        let mut session_m = LiveTabDragSession::begin_whole_window(
            vec![win_dst_m, win_multi],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole multi");
        let _ = session_m
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right");
        let p_m = session_m
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview right");
        assert!(p_m.dim_dragged_window);
        assert_eq!(
            session_m
                .window(WindowId::new(2))
                .expect("dst m")
                .workspace
                .root(),
            &orig_dst_m
        );
        let c_m = session_m.commit().expect("commit whole multi");
        assert_eq!(c_m.destroyed_windows, vec![WindowId::new(1)]);
        let dst_m_ws = &session_m.window(WindowId::new(2)).expect("dst m").workspace;
        assert!(matches!(dst_m_ws.root(), LayoutNode::Split(_)));
        assert_eq!(dst_m_ws.root().collect_top_level_group_ids().len(), 2);
        assert_eq!(dst_m_ws.undo_stack().undo_len(), 1);

        // C. 整窗分屏子树拖拽：右分屏 commit 保留 3 个顶层组，Alt Nest commit 包装为嵌套工作台。
        for alt_held in [false, true] {
            let (mut win_split, _) = make_window(
                1,
                false,
                LayoutRect::new(0.0, 0.0, 600.0, 500.0),
                &[301, 302],
            );
            let sg = win_split.workspace.focused_group_id();
            let _ = win_split
                .workspace
                .split_group(sg, SplitDirection::Right, ContentId::new(303))
                .expect("split src");
            let (win_dst_s, _) = make_window(
                2,
                true,
                LayoutRect::new(700.0, 0.0, 800.0, 600.0),
                &[401, 402],
            );
            let mut session_s = LiveTabDragSession::begin_whole_window(
                vec![win_dst_s, win_split],
                WindowId::new(1),
                Point2D::new(200.0, 16.0),
                100,
                DragPolicy::default(),
            )
            .expect("begin whole split");
            let _ = session_s
                .update_with_context(
                    Point2D::new(1460.0, 320.0),
                    false,
                    alt_held,
                    100,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("enter");
            let p_s = session_s
                .update_with_context(
                    Point2D::new(1460.0, 320.0),
                    false,
                    alt_held,
                    180,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("preview");
            assert!(p_s.dim_dragged_window);
            let c_s = session_s.commit().expect("commit whole split");
            assert_eq!(c_s.destroyed_windows, vec![WindowId::new(1)]);
            let dst_s_ws = &session_s.window(WindowId::new(2)).expect("dst s").workspace;
            assert_eq!(dst_s_ws.undo_stack().undo_len(), 1);
            if alt_held {
                assert!(dst_s_ws.root().max_nesting_depth() >= 1);
            } else {
                assert!(matches!(dst_s_ws.root(), LayoutNode::Split(_)));
                assert_eq!(dst_s_ws.root().collect_top_level_group_ids().len(), 3);
            }
        }
    }

    #[test]
    fn content_preview_accepts_dock_drop_flip_and_leave_cancel_keep_tree_and_undo_clean() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);
        let orig_b_root = win_b.workspace.root().clone();

        // 1. 预览激活后目标窗 accepts_dock_drop 翻转为 false -> 立即清空预览，commit 安全降级 CommittedInPlace。
        let mut session = LiveTabDragSession::begin(
            vec![win_a.clone(), win_b.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(450.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");
        let detached = session
            .update_with_context(
                Point2D::new(450.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter");
        let preview = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview");
        assert!(preview.dim_dragged_window);
        assert!(session.should_dim_dragged_window());

        let flipped = session
            .set_window_accepts_dock_drop(WindowId::new(2), false)
            .expect("flip clears active preview");
        assert!(!flipped.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());

        let committed = session.commit().expect("commit degraded in place");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == temp_wid
        ));
        assert!(committed.destroyed_windows.is_empty());
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        assert_eq!(ws_b.root(), &orig_b_root);
        assert_eq!(ws_b.undo_stack().undo_len(), 0);

        // 2. 整窗预览后 Esc cancel：零改树、零脏撤销、复原半透明信号。
        let mut session_cancel = LiveTabDragSession::begin_whole_window(
            vec![win_b, win_a],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            200,
            DragPolicy::default(),
        )
        .expect("begin whole cancel");
        let _ = session_cancel
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter");
        let p2 = session_cancel
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview");
        assert!(p2.dim_dragged_window);
        let cancelled = session_cancel.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(!session_cancel.should_dim_dragged_window());
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }
}
