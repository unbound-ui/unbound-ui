//! 多层嵌套工作台约束、5 区精确停靠热区矩阵、滚轮/方向键层级切换与冻结基准树模拟器。
//!
//! 本模块保持零 GPU、零平台、零渲染依赖的纯逻辑形态，提供：
//! 1. 三条创建 `TabSlotKind::Nested` 的纯逻辑事务封装（`dock_nest`、`wrap_tree_as_nested`、`create_nested_workbench`）；
//! 2. 嵌套深度上限（`policy.max_nesting_depth`）、防循环自嵌套（`is_target_inside_nested_body`）、
//!    嵌套内部普通 `Page` 的 `RootEdge` 免疫以及后台未激活嵌套隔离；
//! 3. 基于冻结基准几何快照（`BaselineHitSnapshot`）的 5 区精确热区判定、滞回防振荡与 `simulate_drop` 预测布局树；
//! 4. 滚轮与四方向键层级切换（`LevelStep`）、层级面包屑（`LevelBreadcrumb`）及超距自动复位。

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ContentId, NodeId, SlotId, WindowId};
use crate::policy::{CloseActivationOrder, WorkspacePolicy};
use crate::tree::{
    LayoutNode, SplitDirection, SplitNode, TabGroupNode, TabSlot, TabSlotKind, normalize_tree,
};
use crate::undo::TopologyChangeKind;
use crate::workspace::Workspace;

/// 窗口外框极边触发 `RootEdge` 的距离阈值（单位：dp）。
pub const ROOT_EDGE_THRESHOLD_DP: f64 = 20.0;

/// 停靠热区边界默认滞回边距（单位：dp）。
pub const DEFAULT_HYSTERESIS_MARGIN_DP: f64 = 7.0;

/// 停靠热区边界允许配置的最小滞回边距（单位：dp）。
pub const MIN_HYSTERESIS_MARGIN_DP: f64 = 6.0;

/// 停靠热区边界允许配置的最大滞回边距（单位：dp）。
pub const MAX_HYSTERESIS_MARGIN_DP: f64 = 8.0;

/// 二维逻辑坐标点（单位：dp）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point2D {
    /// 横坐标（dp）。
    pub x: f64,
    /// 纵坐标（dp）。
    pub y: f64,
}

impl Point2D {
    /// 构造二维逻辑坐标点。
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// 计算与另一点之间的欧氏距离（单位：dp）。
    pub fn distance_to(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }
}

/// 纯几何逻辑矩形（单位：dp）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LayoutRect {
    /// 左上角 X 坐标（dp）。
    pub x: f64,
    /// 左上角 Y 坐标（dp）。
    pub y: f64,
    /// 矩形宽度（dp）。
    pub width: f64,
    /// 矩形高度（dp）。
    pub height: f64,
}

impl LayoutRect {
    /// 构造逻辑矩形。
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 返回矩形右边界 X 坐标。
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    /// 返回矩形下边界 Y 坐标。
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    /// 返回矩形几何中心点。
    pub fn center(self) -> Point2D {
        Point2D::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// 判断点是否落在矩形内（包含边界）。
    pub fn contains(self, point: Point2D) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    /// 判断点是否落在向外膨胀 `margin` 后的矩形包络内。
    pub fn contains_expanded(self, point: Point2D, margin: f64) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && point.x >= self.x - margin
            && point.x <= self.right() + margin
            && point.y >= self.y - margin
            && point.y <= self.bottom() + margin
    }

    /// 将矩形向内收缩指定边距（宽高下限钳制为 `0.0`）。
    pub fn inset(self, amount: f64) -> Self {
        let clamped = amount.max(0.0);
        let width = (self.width - clamped * 2.0).max(0.0);
        let height = (self.height - clamped * 2.0).max(0.0);
        Self {
            x: self.x + clamped,
            y: self.y + clamped,
            width,
            height,
        }
    }
}

const fn default_nested_tab_bar_height_dp() -> f32 {
    36.0
}

const fn default_tab_min_width_dp() -> f32 {
    100.0
}

const fn default_tab_max_width_dp() -> f32 {
    240.0
}

const fn default_tab_fixed_width_dp() -> f32 {
    140.0
}

const fn default_pinned_tab_width_dp() -> f32 {
    56.0
}

/// 快照布局度量使用的标签宽度分配模式（与设置中心 `TabWidthModePreference` 1:1 对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SnapshotTabWidthMode {
    /// 自适应模式：在 `[tab_min_width_dp, tab_max_width_dp]` 区间内伸缩，触底后启用横向滚动。
    #[default]
    Adaptive,
    /// 固定宽度模式：普通标签严格锁定 `tab_fixed_width_dp`（仅视口更窄时钳制为视口宽度）。
    Fixed,
}

/// 从 `Workspace` 推导确定性几何快照时使用的布局度量参数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotLayoutMetrics {
    /// 顶层标签组顶部标签条高度（单位：dp，默认 `36.0`）。
    pub tab_bar_height_dp: f64,
    /// 嵌套工作台相对父级内容区的内缩边距（单位：dp，默认 `0.0`）。
    pub nested_inset_dp: f64,
    /// 顶层工作区上方的窗口标题栏/Chrome 偏移高度（单位：dp，默认 `0.0`，非融合分屏态可传 `32.0`）。
    #[serde(default)]
    pub top_chrome_offset_dp: f32,
    /// 嵌套工作台内部标签条高度（单位：dp，默认 `36.0`）。
    #[serde(default = "default_nested_tab_bar_height_dp")]
    pub nested_tab_bar_height_dp: f32,
    /// 顶层标签条左侧保留宽度（如工作区切换药丸 + 标签列表按钮区，单位：dp，默认 `0.0`）。
    #[serde(default)]
    pub left_controls_reserve_dp: f32,
    /// 顶层标签条右侧窗口控制按钮/操作区预留宽度（单位：dp，默认 `0.0`）。
    #[serde(default)]
    pub right_controls_reserve_dp: f32,
    /// 标签宽度排布模式（默认 [`SnapshotTabWidthMode::Adaptive`]）。
    #[serde(default)]
    pub tab_width_mode: SnapshotTabWidthMode,
    /// 固定宽度模式下的目标单标签宽度（单位：dp，默认 `140.0`，合法区间 `100.0..=280.0`）。
    #[serde(default = "default_tab_fixed_width_dp")]
    pub tab_fixed_width_dp: f32,
    /// 单张标签卡片最小估算宽度（单位：dp，默认 `100.0`）。
    #[serde(default = "default_tab_min_width_dp")]
    pub tab_min_width_dp: f32,
    /// 单张标签卡片最大估算宽度（单位：dp，默认 `240.0`）。
    #[serde(default = "default_tab_max_width_dp")]
    pub tab_max_width_dp: f32,
    /// 固定标签（Pinned Tab）的紧凑宽度（单位：dp，默认 `56.0`，与 `WORKSPACE_PINNED_TAB_WIDTH` 对齐）。
    #[serde(default = "default_pinned_tab_width_dp")]
    pub pinned_tab_width_dp: f32,
    /// 是否为标签条末尾 `+` 新建按钮预留宽度（`28 + 4 = 32dp`）。
    #[serde(default)]
    pub allow_add_tab: bool,
    /// 水平标签条默认滚动偏移（单位：dp，默认 `0.0`），当 `group_tab_scroll_x_dp` 未登记目标组时作为回退值。
    #[serde(default)]
    pub tab_scroll_x_dp: f32,
    /// 按标签组 `NodeId` 独立记录的水平滚动偏移映射（单位：dp），避免分屏下单个聚焦组偏移广播污染未聚焦 Pane。
    #[serde(default)]
    pub group_tab_scroll_x_dp: std::collections::HashMap<NodeId, f32>,
    /// 垂直标签栏展开或折叠宽度（单位：dp，默认 `0.0` 表示自动从 `WorkspacePolicy` 推导）。
    #[serde(default)]
    pub vertical_strip_width_dp: f32,
}

impl Default for SnapshotLayoutMetrics {
    fn default() -> Self {
        Self {
            tab_bar_height_dp: 36.0,
            nested_inset_dp: 0.0,
            top_chrome_offset_dp: 0.0,
            nested_tab_bar_height_dp: default_nested_tab_bar_height_dp(),
            left_controls_reserve_dp: 0.0,
            right_controls_reserve_dp: 0.0,
            tab_width_mode: SnapshotTabWidthMode::Adaptive,
            tab_fixed_width_dp: default_tab_fixed_width_dp(),
            tab_min_width_dp: default_tab_min_width_dp(),
            tab_max_width_dp: default_tab_max_width_dp(),
            pinned_tab_width_dp: default_pinned_tab_width_dp(),
            allow_add_tab: false,
            tab_scroll_x_dp: 0.0,
            group_tab_scroll_x_dp: std::collections::HashMap::new(),
            vertical_strip_width_dp: 0.0,
        }
    }
}

impl SnapshotLayoutMetrics {
    /// 查询指定标签组 `group_id` 的水平滚动偏移（dp）：优先使用 `group_tab_scroll_x_dp`，未命中时回退至 `tab_scroll_x_dp`。
    #[must_use]
    pub fn tab_scroll_x_for_group(&self, group_id: NodeId) -> f32 {
        self.group_tab_scroll_x_dp
            .get(&group_id)
            .copied()
            .unwrap_or(self.tab_scroll_x_dp)
    }
}

/// 嵌套祖先层级链条目（按从外到内顺序排列）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NestingAncestor {
    /// 承载该嵌套槽位的外层标签组标识。
    pub group_id: NodeId,
    /// 外层标签组中对应的 `Nested` 槽位标识。
    pub nested_slot_id: SlotId,
    /// 该祖先层在面包屑中的英文展示标签。
    pub label: String,
    /// 外层标签组对应的冻结几何矩形。
    pub bounds: LayoutRect,
}

/// 冻结的单个 Tab 卡片几何快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabCardHitSnapshot {
    /// 标签槽位标识。
    pub slot_id: SlotId,
    /// 槽位在组内的索引。
    pub index: usize,
    /// 标签卡片矩形（dp）。
    pub rect: LayoutRect,
    /// 是否为固定标签。
    pub pinned: bool,
    /// 是否为嵌套工作台标签。
    pub is_nested: bool,
}

/// 冻结的可见 `TabGroup` 几何与拓扑快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupHitSnapshot {
    /// 所属窗口标识。
    pub window_id: WindowId,
    /// 标签组节点标识。
    pub group_id: NodeId,
    /// 整个标签组窗格矩形（含标签条与内容区）。
    pub bounds: LayoutRect,
    /// 顶部标签条矩形。
    pub tab_bar_rect: LayoutRect,
    /// 窗格内容区矩形。
    pub content_rect: LayoutRect,
    /// 组内每张 Tab 卡片的冻结矩形。
    pub tab_cards: Vec<TabCardHitSnapshot>,
    /// 组内当前激活槽位标识。
    pub active_slot_id: Option<SlotId>,
    /// 组内固定标签数量。
    pub pinned_count: usize,
    /// 组内总槽位数量。
    pub slot_count: usize,
    /// 该标签组所处的嵌套深度（顶层为 `0`）。
    pub nesting_depth: usize,
    /// 从外到内的嵌套祖先层级链。
    pub ancestor_chain: Vec<NestingAncestor>,
    /// 该标签组是否渲染在窗口级左侧垂直标签栏中。
    #[serde(default)]
    pub is_vertical_strip: bool,
}

/// 调用方每帧注入的外部 OS 顶层窗口 Z 序命中约束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OsTopmostWindowHint {
    /// 未注入外部 Z 序探测（回退按会话内窗口矩形列表顺序命中）。
    #[default]
    Unconstrained,
    /// 指针当前位于第三方进程窗口或桌面空白处，直接短路为窗外自由空间，绝不穿透自有窗口。
    OccludedOrExternal,
    /// OS 顶层命中锁定为指定的本应用自有窗口（仅允许在该窗口内执行热区命中）。
    AppWindow(WindowId),
}

/// 冻结的单窗口命中测试快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowHitSnapshot {
    /// 窗口唯一标识。
    pub window_id: WindowId,
    /// 可选原生平台窗口句柄（如 Win32 `HWND`），用于与外部 OS Z 序探测表关联。
    #[serde(default)]
    pub native_handle: Option<isize>,
    /// 窗口外框矩形（dp）。
    pub bounds: LayoutRect,
    /// 该窗口内所有沿激活链可见的 `TabGroup` 快照。
    pub groups: Vec<GroupHitSnapshot>,
}

impl WindowHitSnapshot {
    /// 为窗口命中快照绑定原生窗口句柄。
    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }
}

/// 起拖瞬间冻结的全局基准命中快照。
///
/// 仅包含沿每一层祖先 `active_slot` 均处于激活状态的可见子树，彻底隔离后台未激活嵌套工作台。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaselineHitSnapshot {
    /// 参与命中测试的窗口快照列表（按视觉层级顺序排列）。
    pub windows: Vec<WindowHitSnapshot>,
}

impl BaselineHitSnapshot {
    /// 从单个 `Workspace` 与窗口外框构造确定性冻结基准快照。
    ///
    /// 构建过程中沿祖先链逐层校验 `active_slot`，仅激活可见的嵌套子树会进入快照。
    pub fn from_workspace(
        workspace: &Workspace,
        window_bounds: LayoutRect,
        metrics: SnapshotLayoutMetrics,
    ) -> Self {
        let mut groups = Vec::new();
        let mut ancestors = Vec::new();
        let top_offset = clamp_non_negative(
            f64::from(metrics.top_chrome_offset_dp),
            window_bounds.height,
        );
        let vertical_tabs = workspace.policy().vertical_tabs;
        let v_strip_w = if vertical_tabs {
            let raw_w = if metrics.vertical_strip_width_dp > 0.0 {
                f64::from(metrics.vertical_strip_width_dp)
            } else {
                f64::from(workspace.policy().effective_vertical_strip_width_dp())
            };
            clamp_non_negative(raw_w, window_bounds.width)
        } else {
            0.0
        };
        let vertical_strip_rect = if vertical_tabs && v_strip_w > 0.0 {
            let strip_y = if top_offset > 0.0 && matches!(workspace.root(), LayoutNode::Split(_)) {
                window_bounds.y + top_offset
            } else {
                window_bounds.y
            };
            let strip_h = (window_bounds.bottom() - strip_y).max(0.0);
            Some(LayoutRect::new(
                window_bounds.x,
                strip_y,
                v_strip_w,
                strip_h,
            ))
        } else {
            None
        };
        let root_bounds = LayoutRect::new(
            window_bounds.x + v_strip_w,
            window_bounds.y + top_offset,
            (window_bounds.width - v_strip_w).max(0.0),
            (window_bounds.height - top_offset).max(0.0),
        );
        let ctx = SnapshotBuildCtx {
            window_id: workspace.window_id(),
            window_bounds,
            metrics,
            vertical_strip_group_id: if vertical_strip_rect.is_some() {
                Some(workspace.focused_group_id())
            } else {
                None
            },
            vertical_strip_rect,
        };
        collect_active_group_snapshots(
            &ctx,
            workspace.root(),
            root_bounds,
            0,
            &mut ancestors,
            &mut groups,
        );
        Self {
            windows: vec![WindowHitSnapshot {
                window_id: workspace.window_id(),
                native_handle: None,
                bounds: window_bounds,
                groups,
            }],
        }
    }

    /// 由多个窗口快照组合构建跨窗命中基准快照。
    pub fn from_windows(windows: Vec<WindowHitSnapshot>) -> Self {
        Self { windows }
    }

    /// 按窗口标识查找窗口快照。
    pub fn window(&self, window_id: WindowId) -> Option<&WindowHitSnapshot> {
        self.windows.iter().find(|w| w.window_id == window_id)
    }

    /// 在指定窗口中查找标签组快照。
    pub fn find_group(&self, window_id: WindowId, group_id: NodeId) -> Option<&GroupHitSnapshot> {
        self.window(window_id)
            .and_then(|w| w.groups.iter().find(|g| g.group_id == group_id))
    }

    /// 判断快照中是否包含指定标签组（可用于验证后台未激活嵌套隔离）。
    pub fn contains_group(&self, group_id: NodeId) -> bool {
        self.windows
            .iter()
            .any(|w| w.groups.iter().any(|g| g.group_id == group_id))
    }
}

/// 停靠四边枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockEdge {
    /// 左边缘。
    Left,
    /// 右边缘。
    Right,
    /// 上边缘。
    Top,
    /// 下边缘。
    Bottom,
}

impl DockEdge {
    /// 转换为对应的 `SplitDirection`。
    pub const fn to_split_direction(self) -> SplitDirection {
        match self {
            Self::Left => SplitDirection::Left,
            Self::Right => SplitDirection::Right,
            Self::Top => SplitDirection::Up,
            Self::Bottom => SplitDirection::Down,
        }
    }

    /// 从 `SplitDirection` 转换为对应的 `DockEdge`。
    pub const fn from_split_direction(direction: SplitDirection) -> Self {
        match direction {
            SplitDirection::Left => Self::Left,
            SplitDirection::Right => Self::Right,
            SplitDirection::Up => Self::Top,
            SplitDirection::Down => Self::Bottom,
        }
    }
}

/// 拖拽过程中的修饰键状态。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DragModifiers {
    /// 是否按住 `Alt` 键（悬停普通 Tab 卡片或窗格中心时切换为 `Nest` 语义）。
    pub alt: bool,
}

/// 起拖时冻结的源标签元信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DragSource {
    /// 来源窗口标识。
    pub source_window_id: WindowId,
    /// 来源标签组标识。
    pub source_group_id: NodeId,
    /// 被拖拽的槽位标识。
    pub slot_id: SlotId,
    /// 源槽位是否为固定标签。
    pub is_pinned: bool,
    /// 源槽位是否为嵌套工作台。
    pub is_nested: bool,
    /// 源槽位携带的额外嵌套深度（普通 `Page` 为 `0`，`Nested(sub)` 为 `1 + sub.max_nesting_depth()`）。
    pub source_subtree_depth: usize,
    /// 起拖瞬间来源标签组的槽位总数（用于单标签自停靠 No-Op 保护）。
    pub source_group_slot_count: usize,
    /// 是否受嵌套内部普通 `Page` 的 `RootEdge` 空间闭环保护。
    pub root_edge_protected: bool,
}

impl DragSource {
    /// 从工作区中提取指定槽位的冻结拖拽源描述。
    pub fn from_workspace(workspace: &Workspace, slot_id: SlotId) -> Result<Self, WorkspaceError> {
        let source_group_id = workspace
            .root()
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let group = workspace
            .root()
            .find_group(source_group_id)
            .ok_or(WorkspaceError::GroupNotFound(source_group_id))?;
        let slot = group
            .find_slot(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
        let (is_nested, source_subtree_depth) = match &slot.kind {
            TabSlotKind::Page(_) => (false, 0),
            TabSlotKind::Nested(sub) => (true, 1 + sub.max_nesting_depth()),
        };
        let root_edge_protected = is_nested_inner_page(workspace.root(), slot_id);
        Ok(Self {
            source_window_id: workspace.window_id(),
            source_group_id,
            slot_id,
            is_pinned: slot.pinned,
            is_nested,
            source_subtree_depth,
            source_group_slot_count: group.slots.len(),
            root_edge_protected,
        })
    }
}

/// 5 区热区矩阵产出的停靠候选语义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockCandidate {
    /// 区域 1：插入或重排到目标标签条指定索引（遵守固定标签分区）。
    TabBarInsert {
        /// 目标窗口标识。
        window_id: WindowId,
        /// 目标标签组标识。
        target_group_id: NodeId,
        /// 目标插入索引。
        insert_index: usize,
    },
    /// 区域 1/3（按住 `Alt`）：与目标槽位合并为新嵌套工作台，或并入已有嵌套工作台。
    Nest {
        /// 目标窗口标识。
        window_id: WindowId,
        /// 目标标签组标识。
        target_group_id: NodeId,
        /// 目标锚点槽位标识。
        target_slot_id: SlotId,
    },
    /// 区域 2：沿目标窗格内容区四边分屏停靠。
    EdgeSplit {
        /// 目标窗口标识。
        window_id: WindowId,
        /// 目标标签组标识。
        target_group_id: NodeId,
        /// 目标分屏边缘。
        edge: DockEdge,
    },
    /// 区域 2（窗口极边 `<= 20.0dp`）：沿整个窗口根外缘分屏停靠。
    RootEdge {
        /// 目标窗口标识。
        window_id: WindowId,
        /// 目标窗口根边缘。
        edge: DockEdge,
    },
    /// 区域 4：单标签源组拖回自身内容区的自停靠保护空操作。
    NoOp,
    /// 区域 5：落在所有窗口之外的自由空间，撕出为独立窗口。
    TearOut,
    /// 区域 5（单顶层槽位撕出保护）：当前窗口仅剩唯一的顶层槽位（单普通 Tab 或唯一顶层嵌套工作台整壳）
    /// 且指针移出窗口边界，禁止创建重复副窗，自动升级为整窗移动。
    UpgradeToWindowMove {
        /// 被升级为整窗移动的源窗口标识。
        window_id: WindowId,
    },
}

/// 停靠候选被禁止的具体原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockForbidReason {
    /// 策略禁止创建或停靠嵌套工作台。
    NestedWorkbenchDisabled,
    /// 超出 `policy.max_nesting_depth` 限制。
    MaxNestingDepthExceeded {
        /// 策略允许的最大嵌套深度。
        max_depth: usize,
        /// 本次操作尝试达到的嵌套深度。
        attempted_depth: usize,
    },
    /// 检测到循环自嵌套（试图将 `Nested` 停靠进自身子树）。
    CyclicSelfNesting {
        /// 触发循环检测的槽位标识。
        slot_id: SlotId,
    },
    /// 嵌套内部普通 `Page` 受 `RootEdge` 空间闭环免疫保护。
    RootEdgeProtected,
    /// 违反固定标签分区隔离约束。
    PinnedPartitionViolation {
        /// 违例槽位标识。
        slot_id: SlotId,
        /// 目标索引。
        target_index: usize,
    },
}

/// 停靠候选的合法性判定结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockCandidateValidity {
    /// 合法可执行。
    Allowed,
    /// 非法被禁止，并附带结构化禁止原因。
    Forbidden(DockForbidReason),
}

impl DockCandidateValidity {
    /// 判断该候选是否合法。
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }

    /// 若被禁止则返回具体禁止原因。
    pub const fn forbid_reason(&self) -> Option<&DockForbidReason> {
        match self {
            Self::Allowed => None,
            Self::Forbidden(reason) => Some(reason),
        }
    }
}

/// 经过合法性评估后的停靠候选条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluatedDockCandidate {
    /// 候选停靠语义。
    pub candidate: DockCandidate,
    /// 合法性状态。
    pub validity: DockCandidateValidity,
    /// 该候选层在面包屑中的英文展示名。
    pub label: String,
    /// 候选所属的嵌套深度（顶层及根层为 `0`）。
    pub nesting_depth: usize,
}

/// 停靠事务与模拟器执行错误。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DockError {
    /// 底层工作区事务或拓扑校验错误。
    Workspace(WorkspaceError),
    /// 停靠规则显式禁止（如 `RootEdge` 免疫、超深度或循环自嵌套）。
    Forbidden(DockForbidReason),
}

impl fmt::Display for DockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Workspace(err) => write!(f, "{err}"),
            Self::Forbidden(reason) => match reason {
                DockForbidReason::NestedWorkbenchDisabled => {
                    write!(f, "nested workbench is disabled by policy")
                }
                DockForbidReason::MaxNestingDepthExceeded {
                    max_depth,
                    attempted_depth,
                } => write!(
                    f,
                    "nesting depth {attempted_depth} exceeds max_nesting_depth {max_depth}"
                ),
                DockForbidReason::CyclicSelfNesting { slot_id } => {
                    write!(f, "cyclic self-nesting forbidden for slot {slot_id}")
                }
                DockForbidReason::RootEdgeProtected => {
                    write!(f, "nested inner page is protected from root edge docking")
                }
                DockForbidReason::PinnedPartitionViolation {
                    slot_id,
                    target_index,
                } => write!(
                    f,
                    "pinned partition violation for slot {slot_id} at index {target_index}"
                ),
            },
        }
    }
}

impl std::error::Error for DockError {}

impl From<WorkspaceError> for DockError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

/// 滚轮与四方向键层级切换步进指令。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LevelStep {
    /// 鼠标滚轮向上：上浮外层（`level + 1`）。
    WheelUp,
    /// 鼠标滚轮向下：下钻内层（`level - 1`）。
    WheelDown,
    /// 方向键上：上浮外层（`level + 1`）。
    ArrowUp,
    /// 方向键下：下钻内层（`level - 1`）。
    ArrowDown,
    /// 方向键左：上浮外层（`level + 1`）。
    ArrowLeft,
    /// 方向键右：下钻内层（`level - 1`）。
    ArrowRight,
}

impl LevelStep {
    /// 判断该步进是否朝外层上浮（`level + 1`）。
    pub const fn moves_outward(self) -> bool {
        matches!(self, Self::WheelUp | Self::ArrowUp | Self::ArrowLeft)
    }
}

/// 层级切换面包屑状态（按从最深活跃层到最外层排列）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelBreadcrumb {
    /// 各候选层级的英文标签列表。
    pub segments: Vec<String>,
    /// 当前激活层级索引（`0` 表示默认最深活跃层）。
    pub active_index: usize,
    /// 当前命中栈的可切换总层数。
    pub total_levels: usize,
}

/// `DockSession` 单次指针更新或层级切换后的输出快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockSessionUpdate {
    /// 当前最终生效（含滞回稳定与层级选择）的候选条目。
    pub hit: EvaluatedDockCandidate,
    /// 有效候选是否相对上次发生实质变化。
    pub candidate_changed: bool,
    /// 仅当有效候选合法且产生布局变化时，由 `simulate_drop` 产出的预测布局树。
    pub predicted_layout: Option<LayoutNode>,
    /// 当前命中栈对应的层级面包屑。
    pub breadcrumb: LevelBreadcrumb,
}

/// 判断目标标签组 `target_group_id` 是否位于源槽位 `source_slot_id` 对应的嵌套工作台子树内部。
///
/// 命中层与事务层均调用此函数实现双层防循环自嵌套保护。
pub fn is_target_inside_nested_body(
    root: &LayoutNode,
    source_slot_id: SlotId,
    target_group_id: NodeId,
) -> bool {
    let Some(source_group_id) = root.find_slot_group(source_slot_id) else {
        return false;
    };
    let Some(source_slot) = root
        .find_group(source_group_id)
        .and_then(|g| g.find_slot(source_slot_id))
    else {
        return false;
    };
    match &source_slot.kind {
        TabSlotKind::Page(_) => false,
        TabSlotKind::Nested(sub) => sub.contains_node(target_group_id),
    }
}

/// 判断指定槽位是否属于嵌套工作台内部的普通 `Page`（深度 `>= 1` 且为 `TabSlotKind::Page`）。
///
/// 此类页面启用 `RootEdge` 免疫：严禁压入 `root` 候选层且事务层拒绝 `RootEdge` 停靠，
/// 但允许拖入外层可见标签条或撕出成独立窗口。
pub fn is_nested_inner_page(root: &LayoutNode, slot_id: SlotId) -> bool {
    let Some(group_id) = root.find_slot_group(slot_id) else {
        return false;
    };
    let Some(depth) = root.group_nesting_depth(group_id) else {
        return false;
    };
    if depth == 0 {
        return false;
    }
    let Some(slot) = root.find_group(group_id).and_then(|g| g.find_slot(slot_id)) else {
        return false;
    };
    matches!(slot.kind, TabSlotKind::Page(_))
}

/// 沿祖先链逐层校验每一级 `active_slot`，判断指定标签组当前是否处于激活可见子树中。
pub fn is_group_visible_in_active_chain(root: &LayoutNode, target_group_id: NodeId) -> bool {
    match root {
        LayoutNode::TabGroup(group) => {
            if group.id == target_group_id {
                return true;
            }
            let Some(active_id) = group.active_slot else {
                return false;
            };
            let Some(active_slot) = group.find_slot(active_id) else {
                return false;
            };
            match &active_slot.kind {
                TabSlotKind::Page(_) => false,
                TabSlotKind::Nested(sub) => is_group_visible_in_active_chain(sub, target_group_id),
            }
        }
        LayoutNode::Split(split) => split
            .children
            .iter()
            .any(|child| is_group_visible_in_active_chain(child, target_group_id)),
    }
}

/// 创建入口 2（副窗整窗回靠）：将副窗布局树按内容复杂度包装为 `TabSlot`。
///
/// - 多标签或含分屏的副窗树自动包装为 `TabSlotKind::Nested`（校验策略开关与深度上限）；
/// - 仅剩单个标签的副窗树直接拆包返回裸 `TabSlot`，避免产生无意义嵌套外壳。
pub fn wrap_tree_as_nested(
    tree: LayoutNode,
    nested_slot_id: SlotId,
    custom_title: Option<String>,
    policy: &WorkspacePolicy,
) -> Result<TabSlot, WorkspaceError> {
    let normalized = normalize_tree(tree, policy).ok_or(WorkspaceError::EmptyRoot)?;

    if let LayoutNode::TabGroup(mut group) = normalized {
        if group.slots.len() == 1 {
            // 单标签副窗回靠直接拆包返回裸 TabSlot。
            if let Some(only) = group.slots.pop() {
                return Ok(only);
            }
        }
        let tree_node = LayoutNode::TabGroup(group);
        return build_validated_nested_slot(tree_node, nested_slot_id, custom_title, policy);
    }

    build_validated_nested_slot(normalized, nested_slot_id, custom_title, policy)
}

/// 校验嵌套策略与深度上限并构造 `TabSlotKind::Nested`。
fn build_validated_nested_slot(
    normalized: LayoutNode,
    nested_slot_id: SlotId,
    custom_title: Option<String>,
    policy: &WorkspacePolicy,
) -> Result<TabSlot, WorkspaceError> {
    if !policy.allow_nested_workbench {
        return Err(WorkspaceError::NestedWorkbenchDisabled);
    }
    let attempted_depth = 1 + normalized.max_nesting_depth();
    if attempted_depth > policy.max_nesting_depth {
        return Err(WorkspaceError::MaxNestingDepthExceeded {
            max_depth: policy.max_nesting_depth,
            attempted_depth,
        });
    }
    Ok(TabSlot::nested(nested_slot_id, normalized, custom_title))
}

impl Workspace {
    /// 创建入口 1（`Alt` 停靠嵌套）：
    /// 将 `source_slot_id` 与 `target_group_id` 中的 `target_slot_id` 合并为新嵌套工作台，
    /// 若 `target_slot_id` 已是 `Nested` 则直接将源标签并入该嵌套工作台的顶层首组。
    ///
    /// 事务层严格校验策略开关、最大嵌套深度与防循环自嵌套。
    pub fn dock_nest(
        &mut self,
        source_slot_id: SlotId,
        target_group_id: NodeId,
        target_slot_id: SlotId,
        custom_title: Option<String>,
    ) -> Result<(SlotId, Vec<WorkspaceLifecycleEvent>), WorkspaceError> {
        if !self.policy.allow_nested_workbench {
            return Err(WorkspaceError::NestedWorkbenchDisabled);
        }
        let source_group_id = self
            .root
            .find_slot_group(source_slot_id)
            .ok_or(WorkspaceError::SlotNotFound(source_slot_id))?;
        let target_group = self
            .root
            .find_group(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let target_slot = target_group
            .find_slot(target_slot_id)
            .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;

        if source_slot_id == target_slot_id
            || is_target_inside_nested_body(&self.root, source_slot_id, target_group_id)
        {
            return Err(WorkspaceError::CyclicNesting {
                slot_id: source_slot_id,
            });
        }

        let source_slot = self
            .root
            .find_group(source_group_id)
            .and_then(|g| g.find_slot(source_slot_id))
            .ok_or(WorkspaceError::SlotNotFound(source_slot_id))?;
        let source_extra_depth = match &source_slot.kind {
            TabSlotKind::Page(_) => 0,
            TabSlotKind::Nested(sub) => 1 + sub.max_nesting_depth(),
        };

        let target_depth = self
            .root
            .group_nesting_depth(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let target_is_nested = matches!(target_slot.kind, TabSlotKind::Nested(_));

        // 无论合并为新嵌套工作台还是并入已有嵌套工作台，内部顶层组的深度均为 target_depth + 1。
        let attempted_depth = target_depth + 1 + source_extra_depth;
        if attempted_depth > self.policy.max_nesting_depth {
            return Err(WorkspaceError::MaxNestingDepthExceeded {
                max_depth: self.policy.max_nesting_depth,
                attempted_depth,
            });
        }

        let window_id = self.window_id;
        let close_order = self.policy.close_activation_order;
        let mut tx = self.begin_transaction();
        let mut removed_source = remove_slot_from_group_local(
            tx.draft_root_mut(),
            source_group_id,
            source_slot_id,
            close_order,
        )?;
        let mut content_ids = Vec::new();
        removed_source.collect_content_ids(&mut content_ids);
        let unpinned_by_drag = removed_source.pinned;
        if unpinned_by_drag {
            removed_source.pinned = false;
        }

        let (result_slot_id, dest_group_id) = if target_is_nested {
            let group = tx
                .draft_root_mut()
                .find_group_mut(target_group_id)
                .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
            let target_mut = group
                .find_slot_mut(target_slot_id)
                .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;
            let inner_dest_group_id = match &mut target_mut.kind {
                TabSlotKind::Nested(sub) => {
                    let first_gid = sub.first_group_id().ok_or(WorkspaceError::EmptyRoot)?;
                    let inner_group = sub
                        .find_group_mut(first_gid)
                        .ok_or(WorkspaceError::GroupNotFound(first_gid))?;
                    insert_slot_at_partition_end(inner_group, removed_source);
                    inner_group.active_slot = Some(source_slot_id);
                    first_gid
                }
                TabSlotKind::Page(_) => return Err(WorkspaceError::SlotNotFound(target_slot_id)),
            };
            group.active_slot = Some(target_slot_id);
            (target_slot_id, inner_dest_group_id)
        } else {
            let inner_group_id = tx.ids_mut().next_node_id();
            let nested_slot_id = tx.ids_mut().next_slot_id();
            let group = tx
                .draft_root_mut()
                .find_group_mut(target_group_id)
                .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
            let target_idx = group
                .slot_index(target_slot_id)
                .ok_or(WorkspaceError::SlotNotFound(target_slot_id))?;
            let outer_pinned = group.slots[target_idx].pinned;
            let original_target = group.slots.remove(target_idx);

            let mut inner_group =
                TabGroupNode::new(inner_group_id, vec![original_target, removed_source]);
            inner_group.active_slot = Some(source_slot_id);

            let nested_slot = TabSlot {
                id: nested_slot_id,
                pinned: outer_pinned,
                custom_title,
                color_group_id: None,
                kind: TabSlotKind::Nested(Box::new(LayoutNode::TabGroup(inner_group))),
            };
            group.slots.insert(target_idx, nested_slot);
            group.active_slot = Some(nested_slot_id);
            (nested_slot_id, inner_group_id)
        };

        tx.set_focused_group(dest_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id: source_slot_id,
                content_ids: content_ids.clone(),
                window_id,
                group_id: dest_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id: source_slot_id,
            content_ids,
            from_group: source_group_id,
            to_group: dest_group_id,
        });
        let commit = tx.commit()?;
        Ok((result_slot_id, commit.events))
    }

    /// 创建入口 3（显式命令）：在指定 `target_group_id` 中创建包含初始页面的嵌套工作台。
    ///
    /// 返回 `(nested_slot_id, inner_group_id)`；严格校验 `allow_nested_workbench` 与 `max_nesting_depth`。
    pub fn create_nested_workbench(
        &mut self,
        target_group_id: NodeId,
        initial_contents: Vec<ContentId>,
        custom_title: Option<String>,
    ) -> Result<(SlotId, NodeId), WorkspaceError> {
        if !self.policy.allow_nested_workbench {
            return Err(WorkspaceError::NestedWorkbenchDisabled);
        }
        if initial_contents.is_empty() {
            return Err(WorkspaceError::EmptyRoot);
        }
        let parent_depth = self
            .root
            .group_nesting_depth(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        let attempted_depth = parent_depth + 1;
        if attempted_depth > self.policy.max_nesting_depth {
            return Err(WorkspaceError::MaxNestingDepthExceeded {
                max_depth: self.policy.max_nesting_depth,
                attempted_depth,
            });
        }

        let mut tx = self.begin_transaction();
        let inner_group_id = tx.ids_mut().next_node_id();
        let mut inner_slots = Vec::with_capacity(initial_contents.len());
        for cid in initial_contents {
            let sid = tx.ids_mut().next_slot_id();
            inner_slots.push(TabSlot::page(sid, cid));
        }
        let inner_group = TabGroupNode::new(inner_group_id, inner_slots);
        let nested_slot_id = tx.ids_mut().next_slot_id();
        let nested_slot = TabSlot::nested(
            nested_slot_id,
            LayoutNode::TabGroup(inner_group),
            custom_title,
        );

        let group = tx
            .draft_root_mut()
            .find_group_mut(target_group_id)
            .ok_or(WorkspaceError::GroupNotFound(target_group_id))?;
        group.slots.push(nested_slot);
        group.active_slot = Some(nested_slot_id);
        tx.set_focused_group(inner_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        tx.commit()?;
        Ok((nested_slot_id, inner_group_id))
    }

    /// 窗口根边缘停靠事务：将 `slot_id` 迁出并沿窗口最外缘 `edge` 新建顶层分屏。
    ///
    /// 事务层强制校验嵌套内部普通 `Page` 的 `RootEdge` 免疫，违例直接拒绝返回 `DockError::Forbidden(DockForbidReason::RootEdgeProtected)`。
    pub fn dock_root_edge(
        &mut self,
        slot_id: SlotId,
        edge: DockEdge,
    ) -> Result<(NodeId, Vec<WorkspaceLifecycleEvent>), DockError> {
        if is_nested_inner_page(&self.root, slot_id) {
            return Err(DockError::Forbidden(DockForbidReason::RootEdgeProtected));
        }
        let source_group_id = self
            .root
            .find_slot_group(slot_id)
            .ok_or(WorkspaceError::SlotNotFound(slot_id))?;

        // 仅存在单一顶层标签组且只剩 1 张标签时，根边缘分屏会导致原树为空，直接拒绝。
        let top_groups = self.root.collect_top_level_group_ids();
        if top_groups.len() == 1 && top_groups[0] == source_group_id {
            if let Some(g) = self.root.find_group(source_group_id) {
                if g.slots.len() <= 1 {
                    return Err(DockError::Workspace(WorkspaceError::EmptyRoot));
                }
            }
        }

        let window_id = self.window_id;
        let close_order = self.policy.close_activation_order;
        let mut tx = self.begin_transaction();
        let mut slot = remove_slot_from_group_local(
            tx.draft_root_mut(),
            source_group_id,
            slot_id,
            close_order,
        )?;
        let mut content_ids = Vec::new();
        slot.collect_content_ids(&mut content_ids);
        let unpinned_by_drag = slot.pinned;
        if unpinned_by_drag {
            slot.pinned = false;
        }

        let new_group_id = tx.ids_mut().next_node_id();
        let new_split_id = tx.ids_mut().next_node_id();
        let new_group = LayoutNode::TabGroup(TabGroupNode::new(new_group_id, vec![slot]));
        let direction = edge.to_split_direction();

        let placeholder = LayoutNode::TabGroup(TabGroupNode {
            id: NodeId(0),
            slots: Vec::new(),
            active_slot: None,
            color_groups: Vec::new(),
        });
        let existing_root = std::mem::replace(tx.draft_root_mut(), placeholder);
        let children = if direction.inserts_before() {
            vec![new_group, existing_root]
        } else {
            vec![existing_root, new_group]
        };
        *tx.draft_root_mut() = LayoutNode::Split(SplitNode::new_equal(
            new_split_id,
            direction.orientation(),
            children,
        ));

        tx.set_focused_group(new_group_id);
        tx.mark_exit_zoom();
        tx.record_topology_undo(TopologyChangeKind::DockWithinWindow);
        if unpinned_by_drag {
            tx.push_event(WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id,
                content_ids: content_ids.clone(),
                window_id,
                group_id: new_group_id,
            });
        }
        tx.push_event(WorkspaceLifecycleEvent::MovedWithinWindow {
            slot_id,
            content_ids,
            from_group: source_group_id,
            to_group: new_group_id,
        });
        let commit = tx.commit()?;
        Ok((new_group_id, commit.events))
    }

    /// 按已判定的 `DockCandidate` 执行对应的同窗停靠事务。
    pub fn apply_dock_candidate(
        &mut self,
        source: &DragSource,
        candidate: &DockCandidate,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, DockError> {
        match candidate {
            DockCandidate::NoOp | DockCandidate::UpgradeToWindowMove { .. } => Ok(Vec::new()),
            DockCandidate::TearOut => {
                let (_, events, _) = self.detach_tab_for_transfer(source.slot_id)?;
                Ok(events)
            }
            DockCandidate::TabBarInsert {
                target_group_id,
                insert_index,
                ..
            } => {
                if source.source_group_id == *target_group_id {
                    let Some(group) = self.root.find_group(*target_group_id) else {
                        return Err(DockError::Workspace(WorkspaceError::GroupNotFound(
                            *target_group_id,
                        )));
                    };
                    let Some(current_idx) = group.slot_index(source.slot_id) else {
                        return Err(DockError::Workspace(WorkspaceError::SlotNotFound(
                            source.slot_id,
                        )));
                    };
                    let len = group.slots.len();
                    let pinned_count = group.pinned_count();
                    let raw_target = if *insert_index > current_idx {
                        insert_index.saturating_sub(1)
                    } else {
                        *insert_index
                    };
                    let clamped_target = if source.is_pinned {
                        raw_target.min(pinned_count.saturating_sub(1))
                    } else {
                        let max_idx = len.saturating_sub(1);
                        let min_idx = pinned_count.min(max_idx);
                        raw_target.clamp(min_idx, max_idx)
                    };
                    if clamped_target == current_idx {
                        return Ok(Vec::new());
                    }
                    self.reorder_tab(*target_group_id, source.slot_id, clamped_target)?;
                    Ok(Vec::new())
                } else {
                    let events = self.dock_tab_within_window(
                        source.slot_id,
                        *target_group_id,
                        Some(*insert_index),
                    )?;
                    Ok(events)
                }
            }
            DockCandidate::EdgeSplit {
                target_group_id,
                edge,
                ..
            } => {
                let (_, events) = self.dock_tab_as_split(
                    source.slot_id,
                    *target_group_id,
                    edge.to_split_direction(),
                )?;
                Ok(events)
            }
            DockCandidate::RootEdge { edge, .. } => {
                let (_, events) = self.dock_root_edge(source.slot_id, *edge)?;
                Ok(events)
            }
            DockCandidate::Nest {
                target_group_id,
                target_slot_id,
                ..
            } => {
                let (_, events) =
                    self.dock_nest(source.slot_id, *target_group_id, *target_slot_id, None)?;
                Ok(events)
            }
        }
    }
}

/// 在克隆工作区上运行原子归一化与校验，预测松手后的布局树（绝不修改原工作区）。
///
/// - `DockCandidate::NoOp` 返回 `Ok(None)`；
/// - `DockCandidate::TearOut` 若导致原窗口清空则返回 `Ok(None)`，否则返回剩余归一化树；
/// - 其余合法候选返回松手后归一化完成的 `Ok(Some(LayoutNode))`。
pub fn simulate_drop(
    baseline: &Workspace,
    source: &DragSource,
    candidate: &DockCandidate,
) -> Result<Option<LayoutNode>, DockError> {
    if matches!(
        candidate,
        DockCandidate::NoOp | DockCandidate::UpgradeToWindowMove { .. }
    ) {
        return Ok(None);
    }

    let mut cloned = baseline.clone();
    match candidate {
        DockCandidate::TearOut => {
            let (_, _, window_became_empty) = cloned.detach_tab_for_transfer(source.slot_id)?;
            if window_became_empty {
                Ok(None)
            } else {
                Ok(Some(cloned.root().clone()))
            }
        }
        other => {
            cloned.apply_dock_candidate(source, other)?;
            Ok(Some(cloned.root().clone()))
        }
    }
}

/// 冻结基准树驱动的停靠交互会话。
///
/// 持有起拖冻结的 `BaselineHitSnapshot`、基准 `Workspace` 克隆、上次命中候选、
/// 热区边界滞回边距（`6.0..=8.0dp`，默认 `7.0dp`）以及滚轮/方向键层级切换状态。
#[derive(Debug, Clone)]
pub struct DockSession {
    baseline_workspace: Workspace,
    snapshot: BaselineHitSnapshot,
    source: DragSource,
    hysteresis_margin_dp: f64,
    active_level: usize,
    level_anchor_cursor: Option<Point2D>,
    last_cursor: Option<Point2D>,
    last_modifiers: DragModifiers,
    last_stack: Vec<EvaluatedDockCandidate>,
    last_hit: Option<EvaluatedDockCandidate>,
    predicted_layout: Option<LayoutNode>,
    simulation_count: u64,
    os_topmost_hint: OsTopmostWindowHint,
}

impl DockSession {
    /// 基于显式冻结的基准工作区、几何快照与拖拽源创建停靠会话。
    pub fn new(
        baseline_workspace: &Workspace,
        snapshot: BaselineHitSnapshot,
        source: DragSource,
    ) -> Self {
        Self {
            baseline_workspace: baseline_workspace.clone(),
            snapshot,
            source,
            hysteresis_margin_dp: DEFAULT_HYSTERESIS_MARGIN_DP,
            active_level: 0,
            level_anchor_cursor: None,
            last_cursor: None,
            last_modifiers: DragModifiers::default(),
            last_stack: Vec::new(),
            last_hit: None,
            predicted_layout: None,
            simulation_count: 0,
            os_topmost_hint: OsTopmostWindowHint::Unconstrained,
        }
    }

    /// 直接从当前 `Workspace` 与窗口外框冻结基准快照并开启停靠会话。
    pub fn from_workspace(
        baseline_workspace: &Workspace,
        window_bounds: LayoutRect,
        metrics: SnapshotLayoutMetrics,
        slot_id: SlotId,
    ) -> Result<Self, WorkspaceError> {
        let source = DragSource::from_workspace(baseline_workspace, slot_id)?;
        let snapshot =
            BaselineHitSnapshot::from_workspace(baseline_workspace, window_bounds, metrics);
        Ok(Self::new(baseline_workspace, snapshot, source))
    }

    /// 配置滞回边距（自动钳制在 `6.0..=8.0dp` 区间内）。
    pub fn with_hysteresis_margin(mut self, margin_dp: f64) -> Self {
        let safe = if margin_dp.is_finite() {
            margin_dp.clamp(MIN_HYSTERESIS_MARGIN_DP, MAX_HYSTERESIS_MARGIN_DP)
        } else {
            DEFAULT_HYSTERESIS_MARGIN_DP
        };
        self.hysteresis_margin_dp = safe;
        self
    }

    /// 返回当前生效的滞回边距（单位：dp）。
    pub const fn hysteresis_margin_dp(&self) -> f64 {
        self.hysteresis_margin_dp
    }

    /// 返回当前选中的嵌套层级索引（`0` 为最深活跃层）。
    pub const fn active_level(&self) -> usize {
        self.active_level
    }

    /// 返回自会话开始以来 `simulate_drop` 的实际调用次数。
    pub const fn simulation_count(&self) -> u64 {
        self.simulation_count
    }

    /// 获取起拖冻结的基准工作区只读引用。
    pub const fn baseline_workspace(&self) -> &Workspace {
        &self.baseline_workspace
    }

    /// 获取起拖冻结的基准几何快照只读引用。
    pub const fn snapshot(&self) -> &BaselineHitSnapshot {
        &self.snapshot
    }

    /// 获取拖拽源元信息只读引用。
    pub const fn source(&self) -> &DragSource {
        &self.source
    }

    /// 获取最近一次命中评估结果。
    pub fn last_hit(&self) -> Option<&EvaluatedDockCandidate> {
        self.last_hit.as_ref()
    }

    /// 获取最近一次预测布局树（仅当有效候选合法且改变布局时存在）。
    pub fn predicted_layout(&self) -> Option<&LayoutNode> {
        self.predicted_layout.as_ref()
    }

    /// 获取当前光标下的完整候选层级栈（索引 `0` 为默认最深活跃层）。
    pub fn candidate_stack(&self) -> &[EvaluatedDockCandidate] {
        &self.last_stack
    }

    /// 构建当前候选层级栈对应的层级面包屑。
    pub fn level_breadcrumb(&self) -> LevelBreadcrumb {
        let total_levels = self.last_stack.len();
        let active_index = if total_levels == 0 {
            0
        } else {
            self.active_level.min(total_levels - 1)
        };
        let segments = self.last_stack.iter().map(|c| c.label.clone()).collect();
        LevelBreadcrumb {
            segments,
            active_index,
            total_levels,
        }
    }

    /// 设置外部 OS 顶层窗口 Z 序命中约束。
    pub fn set_os_topmost_hint(&mut self, hint: OsTopmostWindowHint) {
        self.os_topmost_hint = hint;
    }

    /// 返回当前生效的外部 OS 顶层窗口 Z 序命中约束。
    #[must_use]
    pub const fn os_topmost_hint(&self) -> OsTopmostWindowHint {
        self.os_topmost_hint
    }

    /// 更新光标位置与修饰键状态，并注入当前帧外部 OS 顶层窗口命中约束。
    pub fn update_pointer_with_os_topmost(
        &mut self,
        cursor: Point2D,
        modifiers: DragModifiers,
        os_topmost: OsTopmostWindowHint,
    ) -> DockSessionUpdate {
        self.os_topmost_hint = os_topmost;
        self.update_pointer(cursor, modifiers)
    }

    /// 更新光标位置与修饰键状态，执行 5 区命中判定、滞回防振荡与按需 `simulate_drop` 预测。
    pub fn update_pointer(
        &mut self,
        cursor: Point2D,
        modifiers: DragModifiers,
    ) -> DockSessionUpdate {
        // 若光标自上次切层级位置移动超过 level_reset_distance_dp，则自动复位回默认最深活跃层（level 0）。
        let reset_dist = self
            .baseline_workspace
            .policy()
            .drag
            .level_reset_distance_dp;
        if self.active_level > 0 {
            if let Some(anchor) = self.level_anchor_cursor {
                if cursor.distance_to(anchor) > reset_dist {
                    self.active_level = 0;
                    self.level_anchor_cursor = None;
                }
            }
        }

        let stack = build_candidate_stack(
            &self.baseline_workspace,
            &self.snapshot,
            &self.source,
            cursor,
            modifiers,
            self.os_topmost_hint,
        );
        self.last_stack = stack;

        let effective_level = if self.last_stack.is_empty() {
            0
        } else {
            self.active_level.min(self.last_stack.len() - 1)
        };
        let raw_hit = self
            .last_stack
            .get(effective_level)
            .cloned()
            .unwrap_or_else(|| free_space_candidate(&self.baseline_workspace, &self.source));

        // 当修饰键未变化、未被外部 OS 窗口遮挡短路且前次候选仍处于膨胀滞回包络内时，抑制边界抖动。
        let stabilized_hit = if modifiers == self.last_modifiers
            && self.os_topmost_hint != OsTopmostWindowHint::OccludedOrExternal
        {
            if let Some(prev) = &self.last_hit {
                if prev.candidate != raw_hit.candidate
                    && should_retain_with_hysteresis(
                        &self.snapshot,
                        prev,
                        &raw_hit,
                        cursor,
                        self.hysteresis_margin_dp,
                    )
                {
                    prev.clone()
                } else {
                    raw_hit
                }
            } else {
                raw_hit
            }
        } else {
            raw_hit
        };

        self.last_cursor = Some(cursor);
        self.last_modifiers = modifiers;
        self.commit_hit_and_simulate(stabilized_hit)
    }

    /// 通过滚轮或四方向键切换嵌套命中层级，并返回更新后的候选与面包屑。
    pub fn step_level(&mut self, step: LevelStep) -> Option<DockSessionUpdate> {
        if self.last_stack.is_empty() {
            return None;
        }
        let max_level = self.last_stack.len() - 1;
        let next_level = if step.moves_outward() {
            (self.active_level + 1).min(max_level)
        } else {
            self.active_level.saturating_sub(1)
        };
        self.active_level = next_level;
        self.level_anchor_cursor = self.last_cursor;

        let selected = self.last_stack[next_level].clone();
        Some(self.commit_hit_and_simulate(selected))
    }

    /// 仅当有效候选发生实质变化时触发 `simulate_drop`，更新会话状态并返回更新快照。
    fn commit_hit_and_simulate(&mut self, hit: EvaluatedDockCandidate) -> DockSessionUpdate {
        let candidate_changed = self
            .last_hit
            .as_ref()
            .is_none_or(|prev| prev.candidate != hit.candidate || prev.validity != hit.validity);

        if candidate_changed {
            if hit.validity.is_allowed()
                && !matches!(
                    hit.candidate,
                    DockCandidate::NoOp | DockCandidate::UpgradeToWindowMove { .. }
                )
            {
                self.simulation_count = self.simulation_count.saturating_add(1);
                self.predicted_layout =
                    simulate_drop(&self.baseline_workspace, &self.source, &hit.candidate)
                        .ok()
                        .flatten();
            } else {
                self.predicted_layout = None;
            }
        }

        self.last_hit = Some(hit.clone());
        DockSessionUpdate {
            hit,
            candidate_changed,
            predicted_layout: self.predicted_layout.clone(),
            breadcrumb: self.level_breadcrumb(),
        }
    }
}

/// 构造冻结基准快照时共享的上下文参数。
struct SnapshotBuildCtx {
    window_id: WindowId,
    window_bounds: LayoutRect,
    metrics: SnapshotLayoutMetrics,
    vertical_strip_group_id: Option<NodeId>,
    vertical_strip_rect: Option<LayoutRect>,
}

/// 递归采集沿激活可见链展开的 `GroupHitSnapshot`。
fn collect_active_group_snapshots(
    ctx: &SnapshotBuildCtx,
    node: &LayoutNode,
    bounds: LayoutRect,
    nesting_depth: usize,
    ancestors: &mut Vec<NestingAncestor>,
    out: &mut Vec<GroupHitSnapshot>,
) {
    match node {
        LayoutNode::TabGroup(group) => {
            let is_vertical_strip = nesting_depth == 0
                && ctx.vertical_strip_group_id == Some(group.id)
                && ctx.vertical_strip_rect.is_some();
            let slot_count = group.slots.len();

            let (tab_bar_rect, content_rect, tab_cards) = if is_vertical_strip {
                let v_rect = ctx.vertical_strip_rect.unwrap_or(bounds);
                let content_rect = bounds;
                let row_h = 34.0_f64;
                let header_h = 36.0_f64;
                let mut cards = Vec::with_capacity(slot_count);
                let mut cur_y = v_rect.y + header_h;
                for (index, slot) in group.slots.iter().enumerate() {
                    let rect = LayoutRect::new(v_rect.x, cur_y, v_rect.width, row_h);
                    cards.push(TabCardHitSnapshot {
                        slot_id: slot.id,
                        index,
                        rect,
                        pinned: slot.pinned,
                        is_nested: matches!(slot.kind, TabSlotKind::Nested(_)),
                    });
                    cur_y += row_h + 2.0;
                }
                (v_rect, content_rect, cards)
            } else {
                let raw_tab_bar_h = if nesting_depth == 0 {
                    ctx.metrics.tab_bar_height_dp
                } else {
                    f64::from(ctx.metrics.nested_tab_bar_height_dp)
                };
                let tab_bar_h = clamp_non_negative(raw_tab_bar_h, bounds.height);
                let left_reserve =
                    if nesting_depth == 0 && (bounds.x - ctx.window_bounds.x).abs() < 1.0 {
                        clamp_non_negative(
                            f64::from(ctx.metrics.left_controls_reserve_dp),
                            bounds.width,
                        )
                    } else {
                        0.0
                    };
                let reserve = if nesting_depth == 0
                    && (bounds.right() - ctx.window_bounds.right()).abs() < 1.0
                {
                    clamp_non_negative(
                        f64::from(ctx.metrics.right_controls_reserve_dp),
                        bounds.width,
                    )
                } else {
                    0.0
                };
                let usable_tab_bar_w = (bounds.width - left_reserve - reserve).max(0.0);
                let tab_bar_rect = LayoutRect::new(
                    bounds.x + left_reserve,
                    bounds.y,
                    usable_tab_bar_w,
                    tab_bar_h,
                );
                let content_rect = LayoutRect::new(
                    bounds.x,
                    bounds.y + tab_bar_h,
                    bounds.width,
                    (bounds.height - tab_bar_h).max(0.0),
                );

                // 与 `WorkspaceTabStripLayout::compute` 保持 1:1 几何对齐：
                // 统一遵守 `Adaptive` / `Fixed`、Pinned 紧凑宽度、溢出预留与水平滚动偏移。
                let pinned_count = group.slots.iter().filter(|slot| slot.pinned).count();
                let regular_count = slot_count.saturating_sub(pinned_count);
                let pinned_divider_after_index = group
                    .slots
                    .windows(2)
                    .rposition(|pair| pair[0].pinned && !pair[1].pinned);
                let min_w = if ctx.metrics.tab_min_width_dp.is_finite() {
                    f64::from(ctx.metrics.tab_min_width_dp).max(48.0)
                } else {
                    100.0
                };
                let max_w = if ctx.metrics.tab_max_width_dp.is_finite() {
                    f64::from(ctx.metrics.tab_max_width_dp).max(min_w)
                } else {
                    240.0_f64.max(min_w)
                };
                let fixed_w = if ctx.metrics.tab_fixed_width_dp.is_finite() {
                    f64::from(ctx.metrics.tab_fixed_width_dp).clamp(100.0, 280.0)
                } else {
                    140.0
                };
                let pinned_w = if ctx.metrics.pinned_tab_width_dp.is_finite() {
                    f64::from(ctx.metrics.pinned_tab_width_dp)
                        .max(24.0)
                        .min(min_w)
                } else {
                    56.0_f64.min(min_w)
                };
                let divider_w = if pinned_divider_after_index.is_some() {
                    9.0
                } else {
                    0.0
                };
                let add_reserve = if ctx.metrics.allow_add_tab { 32.0 } else { 0.0 };
                let avail_without_overflow = (usable_tab_bar_w - add_reserve).max(0.0);
                let required_regular_min_w = match ctx.metrics.tab_width_mode {
                    SnapshotTabWidthMode::Adaptive => min_w,
                    SnapshotTabWidthMode::Fixed => fixed_w,
                };
                let min_total = (pinned_count as f64) * pinned_w
                    + divider_w
                    + (regular_count as f64) * required_regular_min_w;
                let is_overflowing = slot_count > 0 && min_total > avail_without_overflow + 0.5;
                let overflow_reserve = if is_overflowing { 32.0 } else { 0.0 };
                let viewport_w = (usable_tab_bar_w - add_reserve - overflow_reserve).max(0.0);
                let effective_regular_w = if regular_count == 0 {
                    if pinned_count > 0 {
                        pinned_w
                    } else {
                        match ctx.metrics.tab_width_mode {
                            SnapshotTabWidthMode::Adaptive => max_w,
                            SnapshotTabWidthMode::Fixed => fixed_w,
                        }
                    }
                } else {
                    match ctx.metrics.tab_width_mode {
                        SnapshotTabWidthMode::Adaptive => {
                            let regular_avail =
                                (viewport_w - (pinned_count as f64) * pinned_w - divider_w)
                                    .max(0.0);
                            (regular_avail / (regular_count as f64)).clamp(min_w, max_w)
                        }
                        SnapshotTabWidthMode::Fixed => fixed_w.min(viewport_w),
                    }
                };
                let total_content_w = (pinned_count as f64) * pinned_w
                    + divider_w
                    + (regular_count as f64) * effective_regular_w;
                let max_scroll_x = (total_content_w - viewport_w).max(0.0);
                let group_scroll = ctx.metrics.tab_scroll_x_for_group(group.id);
                let raw_scroll = if group_scroll.is_finite() {
                    f64::from(group_scroll)
                } else {
                    0.0
                };
                let clamped_scroll_x = raw_scroll.clamp(0.0, max_scroll_x);

                let mut cards = Vec::with_capacity(slot_count);
                let mut x_cursor = tab_bar_rect.x - clamped_scroll_x;
                for (index, slot) in group.slots.iter().enumerate() {
                    let item_w = if slot.pinned {
                        pinned_w
                    } else {
                        effective_regular_w
                    };
                    let rect =
                        LayoutRect::new(x_cursor, tab_bar_rect.y, item_w, tab_bar_rect.height);
                    x_cursor += item_w;
                    if pinned_divider_after_index == Some(index) {
                        x_cursor += divider_w;
                    }
                    cards.push(TabCardHitSnapshot {
                        slot_id: slot.id,
                        index,
                        rect,
                        pinned: slot.pinned,
                        is_nested: matches!(slot.kind, TabSlotKind::Nested(_)),
                    });
                }
                (tab_bar_rect, content_rect, cards)
            };

            out.push(GroupHitSnapshot {
                window_id: ctx.window_id,
                group_id: group.id,
                bounds,
                tab_bar_rect,
                content_rect,
                tab_cards,
                active_slot_id: group.active_slot,
                pinned_count: group.pinned_count(),
                slot_count,
                nesting_depth,
                ancestor_chain: ancestors.clone(),
                is_vertical_strip,
            });

            // 后台未激活嵌套隔离：严格仅展开当前 active_slot 指向的嵌套子树。
            if let Some(active_id) = group.active_slot {
                if let Some(active_slot) = group.find_slot(active_id) {
                    if let TabSlotKind::Nested(sub) = &active_slot.kind {
                        let nested_bounds = content_rect.inset(ctx.metrics.nested_inset_dp);
                        let label = active_slot
                            .custom_title
                            .clone()
                            .unwrap_or_else(|| format!("Nested {}", active_slot.id));
                        ancestors.push(NestingAncestor {
                            group_id: group.id,
                            nested_slot_id: active_slot.id,
                            label,
                            bounds,
                        });
                        collect_active_group_snapshots(
                            ctx,
                            sub,
                            nested_bounds,
                            nesting_depth + 1,
                            ancestors,
                            out,
                        );
                        ancestors.pop();
                    }
                }
            }
        }
        LayoutNode::Split(split) => {
            let mut offset = 0.0;
            for (child, &weight) in split.children.iter().zip(split.weights.iter()) {
                let child_rect = match split.orientation {
                    crate::tree::SplitOrientation::Horizontal => LayoutRect::new(
                        bounds.x + bounds.width * offset,
                        bounds.y,
                        bounds.width * weight,
                        bounds.height,
                    ),
                    crate::tree::SplitOrientation::Vertical => LayoutRect::new(
                        bounds.x,
                        bounds.y + bounds.height * offset,
                        bounds.width,
                        bounds.height * weight,
                    ),
                };
                collect_active_group_snapshots(
                    ctx,
                    child,
                    child_rect,
                    nesting_depth,
                    ancestors,
                    out,
                );
                offset += weight;
            }
        }
    }
}

/// 判定光标离开窗口进入自由空间时的候选：
/// 若被拖槽位是当前窗口唯一的顶层槽位（单普通 Tab 或唯一的顶层嵌套工作台整壳），
/// 禁止返回 `TearOut`，自动升级为 `UpgradeToWindowMove`；
/// 若拖拽的是嵌套工作台内部的子 Tab，则允许正常 `TearOut` 到新副窗。
fn free_space_candidate(baseline: &Workspace, source: &DragSource) -> EvaluatedDockCandidate {
    let is_sole_top_level_slot = baseline.root().top_level_slot_count() <= 1
        && baseline.root().group_nesting_depth(source.source_group_id) == Some(0);
    if is_sole_top_level_slot {
        EvaluatedDockCandidate {
            candidate: DockCandidate::UpgradeToWindowMove {
                window_id: source.source_window_id,
            },
            validity: DockCandidateValidity::Allowed,
            label: "Move Window".to_string(),
            nesting_depth: 0,
        }
    } else {
        EvaluatedDockCandidate {
            candidate: DockCandidate::TearOut,
            validity: DockCandidateValidity::Allowed,
            label: "Free Space".to_string(),
            nesting_depth: 0,
        }
    }
}

/// 依据 5 区热区矩阵与多层嵌套层级链，为当前光标构建从最深到最浅排序的候选层级栈。
fn build_candidate_stack(
    baseline: &Workspace,
    snapshot: &BaselineHitSnapshot,
    source: &DragSource,
    cursor: Point2D,
    modifiers: DragModifiers,
    os_topmost: OsTopmostWindowHint,
) -> Vec<EvaluatedDockCandidate> {
    let win = match os_topmost {
        OsTopmostWindowHint::OccludedOrExternal => {
            return vec![free_space_candidate(baseline, source)];
        }
        OsTopmostWindowHint::AppWindow(target_wid) => snapshot
            .windows
            .iter()
            .find(|w| w.window_id == target_wid && w.bounds.contains(cursor)),
        OsTopmostWindowHint::Unconstrained => {
            snapshot.windows.iter().find(|w| w.bounds.contains(cursor))
        }
    };
    let Some(win) = win else {
        return vec![free_space_candidate(baseline, source)];
    };

    let mut matched_groups: Vec<&GroupHitSnapshot> = win
        .groups
        .iter()
        .filter(|g| g.bounds.contains(cursor))
        .collect();
    // 从最深嵌套层到最外层排列（index 0 为默认最深活跃层）。
    matched_groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));

    if matched_groups.is_empty() {
        return vec![free_space_candidate(baseline, source)];
    }

    let deepest_in_tab_bar = matched_groups[0].tab_bar_rect.contains(cursor);
    let root_edge_hit = if deepest_in_tab_bar {
        None
    } else {
        detect_root_edge(win.bounds, cursor)
    };

    // 单窗口且仅 1 个顶层组且该组仅剩 1 张标签时，根边停靠与自停靠等价，应归为 NoOp。
    let is_single_group_single_tab_window = win.window_id == source.source_window_id
        && win.groups.iter().filter(|g| g.nesting_depth == 0).count() == 1
        && source.source_group_slot_count <= 1
        && matched_groups
            .iter()
            .any(|g| g.nesting_depth == 0 && g.group_id == source.source_group_id);

    let mut stack = Vec::new();

    // 当光标位于窗口极边（<= 20.0dp）、非标签条区域且源不受 RootEdge 免疫保护时：
    // 若当前无多层嵌套则直接命中 RootEdge；若存在多层嵌套则将 RootEdge 置于最外层供上浮切换。
    let allow_root_edge_layer = root_edge_hit.is_some()
        && !source.root_edge_protected
        && !is_single_group_single_tab_window;

    if allow_root_edge_layer && matched_groups.len() == 1 {
        if let Some(edge) = root_edge_hit {
            let candidate = DockCandidate::RootEdge {
                window_id: win.window_id,
                edge,
            };
            let validity = evaluate_candidate_validity(baseline, source, &candidate);
            stack.push(EvaluatedDockCandidate {
                candidate,
                validity,
                label: "Window Root".to_string(),
                nesting_depth: 0,
            });
            return stack;
        }
    }

    for group in &matched_groups {
        let candidate = classify_group_hit(group, source, cursor, modifiers);
        let validity = evaluate_candidate_validity(baseline, source, &candidate);
        let label = format_group_level_label(group);
        stack.push(EvaluatedDockCandidate {
            candidate,
            validity,
            label,
            nesting_depth: group.nesting_depth,
        });
    }

    // 仅在非 RootEdge 免疫且满足极边条件时，向最外层压入 Window Root 候选层。
    if allow_root_edge_layer {
        if let Some(edge) = root_edge_hit {
            let candidate = DockCandidate::RootEdge {
                window_id: win.window_id,
                edge,
            };
            let validity = evaluate_candidate_validity(baseline, source, &candidate);
            stack.push(EvaluatedDockCandidate {
                candidate,
                validity,
                label: "Window Root".to_string(),
                nesting_depth: 0,
            });
        }
    }

    stack
}

/// 对单个命中窗格执行热区判定（标签条合入、内容区全域对角线四象限分屏、Alt 嵌套、单标签自停靠 NoOp）。
fn classify_group_hit(
    group: &GroupHitSnapshot,
    source: &DragSource,
    cursor: Point2D,
    modifiers: DragModifiers,
) -> DockCandidate {
    // 区域 1：标签条内。
    if group.tab_bar_rect.contains(cursor) {
        if modifiers.alt {
            if let Some(card) = group.tab_cards.iter().find(|c| c.rect.contains(cursor)) {
                if card.slot_id != source.slot_id {
                    return DockCandidate::Nest {
                        window_id: group.window_id,
                        target_group_id: group.group_id,
                        target_slot_id: card.slot_id,
                    };
                }
            }
        }
        let insert_index = compute_tab_bar_insert_index(group, source, cursor);
        return DockCandidate::TabBarInsert {
            window_id: group.window_id,
            target_group_id: group.group_id,
            insert_index,
        };
    }

    // 区域 4：单标签源组自停靠 No-Op 保护（拖回自身内容区任意位置均返回 NoOp）。
    if group.window_id == source.source_window_id
        && group.group_id == source.source_group_id
        && source.source_group_slot_count <= 1
    {
        return DockCandidate::NoOp;
    }

    // 区域 2（按住 Alt）：窗格内容区按住 Alt 切为 Nest（锚点为当前激活槽位）。
    if modifiers.alt {
        if let Some(target_slot_id) = group.active_slot_id {
            if target_slot_id != source.slot_id {
                return DockCandidate::Nest {
                    window_id: group.window_id,
                    target_group_id: group.group_id,
                    target_slot_id,
                };
            }
        }
    }

    // 区域 2：窗格内容区全域对角线四象限分屏。
    if let Some(edge) = detect_content_quadrant_edge(group.content_rect, cursor) {
        return DockCandidate::EdgeSplit {
            window_id: group.window_id,
            target_group_id: group.group_id,
            edge,
        };
    }

    DockCandidate::NoOp
}

/// 根据光标横坐标计算标签条插入索引，并严格遵守固定标签分区边界。
fn compute_tab_bar_insert_index(
    group: &GroupHitSnapshot,
    source: &DragSource,
    cursor: Point2D,
) -> usize {
    let mut raw_index = group.tab_cards.len();
    for card in &group.tab_cards {
        if cursor.x < card.rect.center().x {
            raw_index = card.index;
            break;
        }
    }
    if source.is_pinned
        && group.window_id == source.source_window_id
        && group.group_id == source.source_group_id
    {
        raw_index.min(group.pinned_count)
    } else {
        let min_idx = group.pinned_count.min(group.slot_count);
        raw_index.clamp(min_idx, group.slot_count)
    }
}

/// 将浮点值安全钳制到 `[0.0, max]`，若输入或上界为非有限值或负值则回退至 `0.0`，避免 `f64::clamp` 触发 panic。
#[inline]
fn clamp_non_negative(value: f64, max: f64) -> f64 {
    let safe_max = if max.is_finite() && max > 0.0 {
        max
    } else {
        0.0
    };
    if !value.is_finite() || value <= 0.0 {
        0.0
    } else {
        value.min(safe_max)
    }
}

/// 检测光标是否落在窗口外框极边（`<= ROOT_EDGE_THRESHOLD_DP`），返回距离最近的边缘。
fn detect_root_edge(window_bounds: LayoutRect, cursor: Point2D) -> Option<DockEdge> {
    let dist_left = cursor.x - window_bounds.x;
    let dist_right = window_bounds.right() - cursor.x;
    let dist_top = cursor.y - window_bounds.y;
    let dist_bottom = window_bounds.bottom() - cursor.y;

    let candidates = [
        (DockEdge::Left, dist_left),
        (DockEdge::Right, dist_right),
        (DockEdge::Top, dist_top),
        (DockEdge::Bottom, dist_bottom),
    ];

    candidates
        .into_iter()
        .filter(|(_, dist)| *dist >= 0.0 && *dist <= ROOT_EDGE_THRESHOLD_DP)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(edge, _)| edge)
}

/// 计算光标到内容区四边的归一化距离（`u_left`, `u_right`, `u_top`, `u_bottom`）。
///
/// 当内容区宽高非正时返回 `None`。
fn normalized_content_edge_distances(
    content_rect: LayoutRect,
    cursor: Point2D,
) -> Option<[(DockEdge, f64); 4]> {
    if content_rect.width <= 0.0 || content_rect.height <= 0.0 {
        return None;
    }
    let u_left = (cursor.x - content_rect.x) / content_rect.width;
    let u_right = (content_rect.right() - cursor.x) / content_rect.width;
    let u_top = (cursor.y - content_rect.y) / content_rect.height;
    let u_bottom = (content_rect.bottom() - cursor.y) / content_rect.height;
    Some([
        (DockEdge::Left, u_left),
        (DockEdge::Right, u_right),
        (DockEdge::Top, u_top),
        (DockEdge::Bottom, u_bottom),
    ])
}

/// 按对角线四象限归一化距离判定窗格内容区的四向分屏边缘。
///
/// 对 `content_rect` 内任意点计算四边归一化距离 `u_left/u_right/u_top/u_bottom`，
/// 最小边胜出（几何上等价于两条对角线划分的 4 个等面积三角形象限）；
/// 严格等距时按固定序 `Left < Right < Top < Bottom` 决胜。
#[must_use]
pub fn detect_content_quadrant_edge(content_rect: LayoutRect, cursor: Point2D) -> Option<DockEdge> {
    if !content_rect.contains(cursor) {
        return None;
    }
    let distances = normalized_content_edge_distances(content_rect, cursor)?;
    let mut best_edge = distances[0].0;
    let mut best_u = distances[0].1;
    for &(edge, u) in &distances[1..] {
        if u < best_u {
            best_u = u;
            best_edge = edge;
        }
    }
    Some(best_edge)
}

/// 判断光标是否仍处于当前内容区四象限分屏边的斜边滞回包络内。
///
/// 当光标落在 `content_rect` 向外膨胀 `margin_dp` 的范围内，且当前边的归一化距离
/// 与最近边归一化距离之差不超过 `margin_dp / min(w, h)` 时，保持原分屏边不振荡。
#[must_use]
pub fn is_within_content_quadrant_hysteresis(
    content_rect: LayoutRect,
    cursor: Point2D,
    active_edge: DockEdge,
    margin_dp: f64,
) -> bool {
    let margin = margin_dp.max(0.0);
    if !content_rect.contains_expanded(cursor, margin) {
        return false;
    }
    let Some(distances) = normalized_content_edge_distances(content_rect, cursor) else {
        return false;
    };
    let min_extent = content_rect.width.min(content_rect.height);
    if min_extent <= 0.0 {
        return false;
    }
    let u_cur = distances
        .iter()
        .find(|(edge, _)| *edge == active_edge)
        .map_or(f64::INFINITY, |(_, u)| *u);
    let u_min = distances
        .iter()
        .map(|(_, u)| *u)
        .fold(f64::INFINITY, f64::min);
    let u_threshold = margin / min_extent;
    (u_cur - u_min) <= u_threshold
}

/// 评估候选停靠语义的合法性（深度上限、防循环自嵌套、策略开关与 `RootEdge` 免疫）。
fn evaluate_candidate_validity(
    baseline: &Workspace,
    source: &DragSource,
    candidate: &DockCandidate,
) -> DockCandidateValidity {
    let policy = baseline.policy();
    let root = baseline.root();

    match candidate {
        DockCandidate::NoOp
        | DockCandidate::TearOut
        | DockCandidate::UpgradeToWindowMove { .. } => DockCandidateValidity::Allowed,
        DockCandidate::RootEdge { .. } => {
            if source.root_edge_protected || is_nested_inner_page(root, source.slot_id) {
                DockCandidateValidity::Forbidden(DockForbidReason::RootEdgeProtected)
            } else {
                DockCandidateValidity::Allowed
            }
        }
        DockCandidate::TabBarInsert {
            window_id,
            target_group_id,
            insert_index,
        } => {
            if is_target_inside_nested_body(root, source.slot_id, *target_group_id) {
                return DockCandidateValidity::Forbidden(DockForbidReason::CyclicSelfNesting {
                    slot_id: source.slot_id,
                });
            }
            if let Some(group) = root.find_group(*target_group_id) {
                let pinned_count = group.pinned_count();
                let same_group = *window_id == source.source_window_id
                    && *target_group_id == source.source_group_id;
                if source.is_pinned && same_group && *insert_index > pinned_count {
                    return DockCandidateValidity::Forbidden(
                        DockForbidReason::PinnedPartitionViolation {
                            slot_id: source.slot_id,
                            target_index: *insert_index,
                        },
                    );
                }
                if (!source.is_pinned || !same_group) && *insert_index < pinned_count {
                    return DockCandidateValidity::Forbidden(
                        DockForbidReason::PinnedPartitionViolation {
                            slot_id: source.slot_id,
                            target_index: *insert_index,
                        },
                    );
                }
            }
            check_target_group_depth(root, policy, source, *target_group_id, 0)
        }
        DockCandidate::EdgeSplit {
            target_group_id, ..
        } => {
            if is_target_inside_nested_body(root, source.slot_id, *target_group_id) {
                return DockCandidateValidity::Forbidden(DockForbidReason::CyclicSelfNesting {
                    slot_id: source.slot_id,
                });
            }
            check_target_group_depth(root, policy, source, *target_group_id, 0)
        }
        DockCandidate::Nest {
            target_group_id,
            target_slot_id,
            ..
        } => {
            if !policy.allow_nested_workbench {
                return DockCandidateValidity::Forbidden(DockForbidReason::NestedWorkbenchDisabled);
            }
            if source.slot_id == *target_slot_id
                || is_target_inside_nested_body(root, source.slot_id, *target_group_id)
            {
                return DockCandidateValidity::Forbidden(DockForbidReason::CyclicSelfNesting {
                    slot_id: source.slot_id,
                });
            }
            check_target_group_depth(root, policy, source, *target_group_id, 1)
        }
    }
}

/// 校验将 `source` 放入 `target_group_id`（并附加 `extra_level` 嵌套层级）后是否超出 `max_nesting_depth`。
fn check_target_group_depth(
    root: &LayoutNode,
    policy: &WorkspacePolicy,
    source: &DragSource,
    target_group_id: NodeId,
    extra_level: usize,
) -> DockCandidateValidity {
    let Some(target_depth) = root.group_nesting_depth(target_group_id) else {
        return DockCandidateValidity::Allowed;
    };
    let attempted_depth = target_depth + extra_level + source.source_subtree_depth;
    if attempted_depth > policy.max_nesting_depth {
        return DockCandidateValidity::Forbidden(DockForbidReason::MaxNestingDepthExceeded {
            max_depth: policy.max_nesting_depth,
            attempted_depth,
        });
    }
    DockCandidateValidity::Allowed
}

/// 判断新光标是否仍落在前次候选热区的膨胀滞回包络内，从而抑制边界抖动。
fn should_retain_with_hysteresis(
    snapshot: &BaselineHitSnapshot,
    prev: &EvaluatedDockCandidate,
    raw: &EvaluatedDockCandidate,
    cursor: Point2D,
    margin_dp: f64,
) -> bool {
    // 离开窗口触发 TearOut / UpgradeToWindowMove 或切换嵌套深度时不阻止切换。
    if matches!(
        raw.candidate,
        DockCandidate::TearOut | DockCandidate::UpgradeToWindowMove { .. }
    ) || prev.nesting_depth != raw.nesting_depth
    {
        return false;
    }

    match &prev.candidate {
        DockCandidate::EdgeSplit {
            window_id,
            target_group_id,
            edge,
        } => {
            // 仅在同窗格内容区四向分屏之间切换时应用斜边裕度滞回；
            // 拖入标签栏（TabBarInsert）或窗口极边（RootEdge）时立即切换不被阻挡。
            if !matches!(
                raw.candidate,
                DockCandidate::EdgeSplit {
                    window_id: raw_wid,
                    target_group_id: raw_gid,
                    ..
                } if raw_wid == *window_id && raw_gid == *target_group_id
            ) {
                return false;
            }
            let Some(group) = snapshot.find_group(*window_id, *target_group_id) else {
                return false;
            };
            if !group.content_rect.contains(cursor) {
                return false;
            }
            is_within_content_quadrant_hysteresis(group.content_rect, cursor, *edge, margin_dp)
        }
        DockCandidate::RootEdge { window_id, edge } => {
            let Some(win) = snapshot.window(*window_id) else {
                return false;
            };
            if !win.bounds.contains(cursor) {
                return false;
            }
            let dist = distance_to_rect_edge(win.bounds, cursor, *edge);
            dist >= 0.0 && dist <= ROOT_EDGE_THRESHOLD_DP + margin_dp
        }
        DockCandidate::TabBarInsert {
            window_id,
            target_group_id,
            insert_index,
        } => {
            let Some(group) = snapshot.find_group(*window_id, *target_group_id) else {
                return false;
            };
            if !group.tab_bar_rect.contains_expanded(cursor, margin_dp) {
                return false;
            }
            // 若光标仍在原插入索引对应分界线的滞回带内，则保持原索引。
            if let DockCandidate::TabBarInsert {
                target_group_id: raw_gid,
                ..
            } = &raw.candidate
            {
                if raw_gid == target_group_id {
                    let prev_divider_x = if *insert_index == 0 {
                        group.tab_bar_rect.x
                    } else if let Some(card) = group.tab_cards.get(*insert_index - 1) {
                        card.rect.right()
                    } else {
                        group.tab_bar_rect.right()
                    };
                    return (cursor.x - prev_divider_x).abs() <= margin_dp;
                }
            }
            false
        }
        DockCandidate::Nest { .. }
        | DockCandidate::NoOp
        | DockCandidate::TearOut
        | DockCandidate::UpgradeToWindowMove { .. } => false,
    }
}

/// 计算点到矩形指定边缘的距离（dp）。
fn distance_to_rect_edge(rect: LayoutRect, point: Point2D, edge: DockEdge) -> f64 {
    match edge {
        DockEdge::Left => point.x - rect.x,
        DockEdge::Right => rect.right() - point.x,
        DockEdge::Top => point.y - rect.y,
        DockEdge::Bottom => rect.bottom() - point.y,
    }
}

/// 生成标签组在面包屑中的英文层级标签。
fn format_group_level_label(group: &GroupHitSnapshot) -> String {
    if let Some(parent) = group.ancestor_chain.last() {
        format!("{} / Group {}", parent.label, group.group_id)
    } else {
        format!("Group {}", group.group_id)
    }
}

/// 从指定标签组移除槽位并按 `CloseActivationOrder` 更新剩余激活槽位。
fn remove_slot_from_group_local(
    root: &mut LayoutNode,
    group_id: NodeId,
    slot_id: SlotId,
    order: CloseActivationOrder,
) -> Result<TabSlot, WorkspaceError> {
    let group = root
        .find_group_mut(group_id)
        .ok_or(WorkspaceError::GroupNotFound(group_id))?;
    let idx = group
        .slot_index(slot_id)
        .ok_or(WorkspaceError::SlotNotFound(slot_id))?;
    let was_active = group.active_slot == Some(slot_id);
    let removed = group.slots.remove(idx);

    if group.slots.is_empty() {
        group.active_slot = None;
    } else if was_active {
        let next_idx = match order {
            CloseActivationOrder::PreviousSibling => idx.saturating_sub(1),
            CloseActivationOrder::NextSibling => idx.min(group.slots.len() - 1),
        };
        group.active_slot = Some(group.slots[next_idx].id);
    }
    Ok(removed)
}

/// 按固定标签分区边界将槽位追加至目标组对应分区末尾。
fn insert_slot_at_partition_end(group: &mut TabGroupNode, slot: TabSlot) {
    if slot.pinned {
        let idx = group.pinned_count();
        group.slots.insert(idx, slot);
    } else {
        group.slots.push(slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::SplitOrientation;

    fn make_workspace_with_tabs(contents: &[u64]) -> (Workspace, NodeId, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WindowId(1),
            true,
            ContentId(contents[0]),
            WorkspacePolicy::default(),
        );
        let root_group = ws.focused_group_id();
        let first_slot = ws.root().find_group(root_group).expect("root group").slots[0].id;
        let mut slots = vec![first_slot];
        for &cid in &contents[1..] {
            let sid = ws
                .add_tab(root_group, ContentId(cid), false)
                .expect("add tab");
            slots.push(sid);
        }
        (ws, root_group, slots)
    }

    #[test]
    fn entry_dock_nest_merges_pages_and_appends_to_existing_nested() {
        let (mut ws, group_id, slots) = make_workspace_with_tabs(&[1, 2, 3]);

        // 入口 1a：Alt 停靠将普通页 slots[1] 与 slots[0] 合并为新嵌套工作台。
        let (nested_slot_id, events) = ws
            .dock_nest(slots[1], group_id, slots[0], Some("Merged".to_string()))
            .expect("dock_nest should merge two pages");
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            WorkspaceLifecycleEvent::MovedWithinWindow { slot_id, .. } if slot_id == slots[1]
        ));

        let group = ws.root().find_group(group_id).expect("root group");
        assert_eq!(group.slots.len(), 2);
        let nested_slot = group.find_slot(nested_slot_id).expect("nested slot");
        match &nested_slot.kind {
            TabSlotKind::Nested(sub) => {
                let inner_gid = sub.first_group_id().expect("inner group");
                let inner = sub.find_group(inner_gid).expect("inner group node");
                assert_eq!(inner.slots.len(), 2);
                assert_eq!(inner.active_slot, Some(slots[1]));
            }
            TabSlotKind::Page(_) => panic!("expected nested slot"),
        }

        // 入口 1b：将第 3 张普通页 slots[2] 并入已有嵌套工作台。
        let (reused_nested_id, _) = ws
            .dock_nest(slots[2], group_id, nested_slot_id, None)
            .expect("dock_nest should append into existing nested");
        assert_eq!(reused_nested_id, nested_slot_id);
        let group_after = ws.root().find_group(group_id).expect("root group");
        assert_eq!(group_after.slots.len(), 1);
        match &group_after.slots[0].kind {
            TabSlotKind::Nested(sub) => {
                let inner_gid = sub.first_group_id().expect("inner group");
                let inner = sub.find_group(inner_gid).expect("inner group node");
                assert_eq!(inner.slots.len(), 3);
                assert_eq!(inner.active_slot, Some(slots[2]));
            }
            TabSlotKind::Page(_) => panic!("expected nested slot"),
        }
    }

    #[test]
    fn entry_wrap_tree_as_nested_unwraps_single_tab_and_wraps_multi_or_split() {
        let policy = WorkspacePolicy::default();

        // 单标签副窗回靠：直接拆包返回裸 TabSlot。
        let single_tree = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(10),
            vec![TabSlot::page(SlotId(100), ContentId(500))],
        ));
        let unwrapped = wrap_tree_as_nested(single_tree, SlotId(999), None, &policy)
            .expect("single tab tree should unwrap");
        assert_eq!(unwrapped.id, SlotId(100));
        assert!(matches!(unwrapped.kind, TabSlotKind::Page(ContentId(500))));

        // 多标签副窗回靠：自动包装为 Nested。
        let multi_tree = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(11),
            vec![
                TabSlot::page(SlotId(101), ContentId(501)),
                TabSlot::page(SlotId(102), ContentId(502)),
            ],
        ));
        let wrapped_multi =
            wrap_tree_as_nested(multi_tree, SlotId(1000), Some("Sub".to_string()), &policy)
                .expect("multi tab tree should wrap");
        assert_eq!(wrapped_multi.id, SlotId(1000));
        assert!(matches!(wrapped_multi.kind, TabSlotKind::Nested(_)));

        // 分屏副窗回靠：自动包装为 Nested。
        let split_tree = LayoutNode::Split(SplitNode::new_equal(
            NodeId(12),
            SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(13),
                    vec![TabSlot::page(SlotId(103), ContentId(503))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId(14),
                    vec![TabSlot::page(SlotId(104), ContentId(504))],
                )),
            ],
        ));
        let wrapped_split = wrap_tree_as_nested(split_tree, SlotId(1001), None, &policy)
            .expect("split tree should wrap");
        assert_eq!(wrapped_split.id, SlotId(1001));
        assert!(matches!(wrapped_split.kind, TabSlotKind::Nested(_)));
    }

    #[test]
    fn entry_create_nested_workbench_respects_policy_and_depth() {
        let (mut ws, root_group, _) = make_workspace_with_tabs(&[1]);
        let (nested_slot, inner_group) = ws
            .create_nested_workbench(
                root_group,
                vec![ContentId(2), ContentId(3)],
                Some("Workbench A".to_string()),
            )
            .expect("create nested workbench");
        assert_eq!(ws.root().group_nesting_depth(inner_group), Some(1));
        assert!(
            ws.root()
                .find_group(root_group)
                .and_then(|g| g.find_slot(nested_slot))
                .is_some()
        );

        // 策略关闭 allow_nested_workbench 时拒绝创建。
        ws.policy_mut().allow_nested_workbench = false;
        let err = ws
            .create_nested_workbench(root_group, vec![ContentId(4), ContentId(5)], None)
            .expect_err("disabled policy must reject");
        assert_eq!(err, WorkspaceError::NestedWorkbenchDisabled);
    }

    #[test]
    fn max_nesting_depth_3_enforced_in_candidate_and_transaction() {
        let (mut ws, g0, _) = make_workspace_with_tabs(&[1]);
        // 构造深度 1 -> 2 -> 3（满足默认 max_nesting_depth == 3）。
        let (_, g1) = ws
            .create_nested_workbench(g0, vec![ContentId(10), ContentId(11)], Some("L1".into()))
            .expect("depth 1");
        let (_, g2) = ws
            .create_nested_workbench(g1, vec![ContentId(20), ContentId(21)], Some("L2".into()))
            .expect("depth 2");
        let (_, g3) = ws
            .create_nested_workbench(g2, vec![ContentId(30), ContentId(31)], Some("L3".into()))
            .expect("depth 3");
        assert_eq!(ws.root().group_nesting_depth(g3), Some(3));

        // 事务层在深度 3 中再创建第 4 层嵌套必须被拒绝。
        let err = ws
            .create_nested_workbench(g3, vec![ContentId(40), ContentId(41)], Some("L4".into()))
            .expect_err("depth 4 must fail");
        assert_eq!(
            err,
            WorkspaceError::MaxNestingDepthExceeded {
                max_depth: 3,
                attempted_depth: 4,
            }
        );

        // 深度 3 内两张普通页执行 dock_nest（试图产生深度 4）在事务层与候选层同步禁止。
        let g3_slots: Vec<SlotId> = ws
            .root()
            .find_group(g3)
            .expect("g3")
            .slots
            .iter()
            .map(|s| s.id)
            .collect();
        let nest_err = ws
            .dock_nest(g3_slots[1], g3, g3_slots[0], None)
            .expect_err("dock_nest at depth 3 must fail");
        assert_eq!(
            nest_err,
            WorkspaceError::MaxNestingDepthExceeded {
                max_depth: 3,
                attempted_depth: 4,
            }
        );

        let bounds = LayoutRect::new(0.0, 0.0, 1000.0, 800.0);
        let mut session =
            DockSession::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default(), g3_slots[1])
                .expect("session");
        let g3_snap = session
            .snapshot()
            .find_group(WindowId(1), g3)
            .expect("g3 snapshot");
        let target_card_center = g3_snap.tab_cards[0].rect.center();
        let update = session.update_pointer(target_card_center, DragModifiers { alt: true });
        assert_eq!(
            update.hit.validity,
            DockCandidateValidity::Forbidden(DockForbidReason::MaxNestingDepthExceeded {
                max_depth: 3,
                attempted_depth: 4,
            })
        );
        assert!(update.predicted_layout.is_none());
    }

    #[test]
    fn cyclic_self_nesting_blocked_in_hit_and_transaction() {
        let (mut ws, g0, _) = make_workspace_with_tabs(&[1]);
        let (nested_slot, inner_group) = ws
            .create_nested_workbench(
                g0,
                vec![ContentId(2), ContentId(3)],
                Some("Inner".to_string()),
            )
            .expect("create nested");

        assert!(is_target_inside_nested_body(
            ws.root(),
            nested_slot,
            inner_group
        ));

        // 事务层禁止将 nested_slot 嵌套进自身内部组。
        let inner_slot = ws.root().find_group(inner_group).expect("inner").slots[0].id;
        let err = ws
            .dock_nest(nested_slot, inner_group, inner_slot, None)
            .expect_err("cyclic nest must fail");
        assert_eq!(
            err,
            WorkspaceError::CyclicNesting {
                slot_id: nested_slot,
            }
        );

        // 命中层将 nested_slot 拖向自身内部组中心时，候选必须标记 CyclicSelfNesting。
        let bounds = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
        let mut session =
            DockSession::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default(), nested_slot)
                .expect("session");
        let inner_snap = session
            .snapshot()
            .find_group(WindowId(1), inner_group)
            .expect("inner snap");
        let update =
            session.update_pointer(inner_snap.content_rect.center(), DragModifiers::default());
        assert_eq!(
            update.hit.validity,
            DockCandidateValidity::Forbidden(DockForbidReason::CyclicSelfNesting {
                slot_id: nested_slot,
            })
        );
    }

    #[test]
    fn inactive_nested_subtree_isolated_from_hit_snapshot() {
        let (mut ws, g0, slots) = make_workspace_with_tabs(&[1]);
        let (nested_slot, inner_group) = ws
            .create_nested_workbench(
                g0,
                vec![ContentId(2), ContentId(3)],
                Some("Background".to_string()),
            )
            .expect("create nested");

        // 当前 nested_slot 处于激活态，内部组可见。
        assert!(is_group_visible_in_active_chain(ws.root(), inner_group));
        let bounds = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
        let snap_active =
            BaselineHitSnapshot::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default());
        assert!(snap_active.contains_group(inner_group));

        // 切换回普通标签 slots[0]，嵌套进入后台未激活态，内部组彻底从快照中隔离。
        ws.activate_tab(g0, slots[0]).expect("activate page");
        assert!(!is_group_visible_in_active_chain(ws.root(), inner_group));
        let snap_inactive =
            BaselineHitSnapshot::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default());
        assert!(!snap_inactive.contains_group(inner_group));

        // 重新激活 nested_slot 后，内部组恢复可见。
        ws.activate_tab(g0, nested_slot).expect("reactivate nested");
        let snap_reactivated =
            BaselineHitSnapshot::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default());
        assert!(snap_reactivated.contains_group(inner_group));
    }

    #[test]
    fn nested_inner_page_root_edge_immunity_and_outer_tab_bar_or_tear_out_allowed() {
        let (mut ws, g0, _) = make_workspace_with_tabs(&[1]);
        let (_, inner_group) = ws
            .create_nested_workbench(
                g0,
                vec![ContentId(2), ContentId(3)],
                Some("Nested".to_string()),
            )
            .expect("create nested");
        let inner_page_slot = ws.root().find_group(inner_group).expect("inner").slots[0].id;

        assert!(is_nested_inner_page(ws.root(), inner_page_slot));

        // 事务层直接拒绝嵌套内部普通页的 RootEdge 停靠。
        let err = ws
            .dock_root_edge(inner_page_slot, DockEdge::Left)
            .expect_err("inner page must be protected from RootEdge");
        assert_eq!(
            err,
            DockError::Forbidden(DockForbidReason::RootEdgeProtected)
        );

        let bounds = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
        let mut session = DockSession::from_workspace(
            &ws,
            bounds,
            SnapshotLayoutMetrics::default(),
            inner_page_slot,
        )
        .expect("session");

        // 光标落在窗口极边（x = 8.0 <= 20.0dp）：严禁压入 RootEdge 候选层，命中内层窗格 EdgeSplit。
        let edge_update =
            session.update_pointer(Point2D::new(8.0, 300.0), DragModifiers::default());
        assert!(matches!(
            edge_update.hit.candidate,
            DockCandidate::EdgeSplit {
                target_group_id,
                edge: DockEdge::Left,
                ..
            } if target_group_id == inner_group
        ));
        assert!(
            session
                .candidate_stack()
                .iter()
                .all(|c| !matches!(c.candidate, DockCandidate::RootEdge { .. }))
        );

        // 允许拖入外层可见标签条（y = 18.0 落在 g0 的 tab_bar_rect 内）。
        let outer_tab_bar_update =
            session.update_pointer(Point2D::new(200.0, 18.0), DragModifiers::default());
        assert!(matches!(
            outer_tab_bar_update.hit.candidate,
            DockCandidate::TabBarInsert {
                target_group_id,
                ..
            } if target_group_id == g0
        ));
        assert!(outer_tab_bar_update.hit.validity.is_allowed());

        // 允许撕出到所有窗口之外的自由空间。
        let tear_out_update =
            session.update_pointer(Point2D::new(1500.0, 300.0), DragModifiers::default());
        assert_eq!(tear_out_update.hit.candidate, DockCandidate::TearOut);
        assert!(tear_out_update.hit.validity.is_allowed());
    }

    #[test]
    fn five_zone_matrix_tab_bar_edge_clamp_root_edge_center_and_tear_out() {
        let (mut ws, g0, slots) = make_workspace_with_tabs(&[1, 2, 3]);
        // 将 slots[0] 设为固定标签，验证标签条插入遵守固定分区。
        ws.set_tab_pinned(g0, slots[0], true).expect("pin slot 0");

        // 1. 中等宽度窗格（1000x600）：内容区宽 1000，0.25*1000=250 -> 钳制到 120dp。
        let wide_bounds = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
        let mut session = DockSession::from_workspace(
            &ws,
            wide_bounds,
            SnapshotLayoutMetrics::default(),
            slots[2],
        )
        .expect("session");

        // 区域 1a：非固定标签拖到固定标签最左侧（x = 5.0），插入索引被钳制到 pinned_count (1)。
        let bar_insert = session.update_pointer(Point2D::new(5.0, 18.0), DragModifiers::default());
        assert_eq!(
            bar_insert.hit.candidate,
            DockCandidate::TabBarInsert {
                window_id: WindowId(1),
                target_group_id: g0,
                insert_index: 1,
            }
        );

        // 区域 1b：按住 Alt 悬停普通卡片 slots[1] 切为 Nest。
        let g0_snap = session.snapshot().find_group(WindowId(1), g0).expect("g0");
        let card1_center = g0_snap.tab_cards[1].rect.center();
        let bar_nest = session.update_pointer(card1_center, DragModifiers { alt: true });
        assert_eq!(
            bar_nest.hit.candidate,
            DockCandidate::Nest {
                window_id: WindowId(1),
                target_group_id: g0,
                target_slot_id: slots[1],
            }
        );

        // 区域 2a：窗口极边 <= 20.0dp -> RootEdge(Left)。
        let root_edge = session.update_pointer(Point2D::new(15.0, 300.0), DragModifiers::default());
        assert_eq!(
            root_edge.hit.candidate,
            DockCandidate::RootEdge {
                window_id: WindowId(1),
                edge: DockEdge::Left,
            }
        );

        // 区域 2b：宽窗格内容区全域按对角线四象限分屏（中心偏左仍为 Left，正中心按 Left < Right < Top < Bottom 决胜为 Left）。
        let edge_left =
            session.update_pointer(Point2D::new(115.0, 300.0), DragModifiers::default());
        assert_eq!(
            edge_left.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Left,
            }
        );
        let center_hit =
            session.update_pointer(Point2D::new(500.0, 318.0), DragModifiers::default());
        assert_eq!(
            center_hit.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Left,
            }
        );
        let right_quad =
            session.update_pointer(Point2D::new(850.0, 318.0), DragModifiers::default());
        assert_eq!(
            right_quad.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Right,
            }
        );

        // 区域 3（Alt）：窗格内容区中心按住 Alt 切为 Nest（锚点为当前激活槽位）。
        ws.activate_tab(g0, slots[1]).expect("activate slot 1");
        let mut alt_center_session = DockSession::from_workspace(
            &ws,
            wide_bounds,
            SnapshotLayoutMetrics::default(),
            slots[2],
        )
        .expect("alt session");
        let center_nest = alt_center_session
            .update_pointer(Point2D::new(500.0, 300.0), DragModifiers { alt: true });
        assert_eq!(
            center_nest.hit.candidate,
            DockCandidate::Nest {
                window_id: WindowId(1),
                target_group_id: g0,
                target_slot_id: slots[1],
            }
        );

        // 区域 5：窗口之外 -> TearOut。
        let tear_out = session.update_pointer(Point2D::new(-10.0, 300.0), DragModifiers::default());
        assert_eq!(tear_out.hit.candidate, DockCandidate::TearOut);

        // 2. 窄窗格（160x300，内容区 y in [36, 300]）：四象限分屏同样全域生效，无中心合入。
        let narrow_bounds = LayoutRect::new(0.0, 0.0, 160.0, 300.0);
        let mut narrow_session = DockSession::from_workspace(
            &ws,
            narrow_bounds,
            SnapshotLayoutMetrics::default(),
            slots[2],
        )
        .expect("narrow session");
        let narrow_left =
            narrow_session.update_pointer(Point2D::new(45.0, 168.0), DragModifiers::default());
        assert_eq!(
            narrow_left.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Left,
            }
        );
        let narrow_top =
            narrow_session.update_pointer(Point2D::new(80.0, 80.0), DragModifiers::default());
        assert_eq!(
            narrow_top.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Top,
            }
        );
        let narrow_bottom =
            narrow_session.update_pointer(Point2D::new(80.0, 260.0), DragModifiers::default());
        assert_eq!(
            narrow_bottom.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Bottom,
            }
        );
    }

    #[test]
    fn single_tab_source_group_self_dock_returns_noop() {
        let (ws, _g0, slots) = make_workspace_with_tabs(&[1]);
        let bounds = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
        let mut session =
            DockSession::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default(), slots[0])
                .expect("session");

        // 拖回自身左边缘、窗口极边与中心均触发 NoOp 保护。
        for pt in [
            Point2D::new(10.0, 300.0),
            Point2D::new(60.0, 300.0),
            Point2D::new(400.0, 300.0),
            Point2D::new(760.0, 300.0),
        ] {
            let update = session.update_pointer(pt, DragModifiers::default());
            assert_eq!(update.hit.candidate, DockCandidate::NoOp);
            assert!(update.predicted_layout.is_none());
        }
    }

    #[test]
    fn hysteresis_margin_prevents_boundary_oscillation() {
        let (ws, g0, slots) = make_workspace_with_tabs(&[1, 2]);
        // 内容区为 x in [0, 400], y in [36, 436]（400x400 正方形），默认滞回边距 7.0dp（u_threshold = 7/400 = 0.0175）。
        let bounds = LayoutRect::new(0.0, 0.0, 400.0, 436.0);
        let mut session =
            DockSession::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default(), slots[1])
                .expect("session");
        assert!((session.hysteresis_margin_dp() - DEFAULT_HYSTERESIS_MARGIN_DP).abs() < 1e-6);

        // 先落入左侧象限（u_left = 96/400 = 0.24 < u_top = 100/400 = 0.25）。
        let u1 = session.update_pointer(Point2D::new(96.0, 136.0), DragModifiers::default());
        assert_eq!(
            u1.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Left,
            }
        );
        assert_eq!(session.simulation_count(), 1);

        // 越过 Left/Top 对角线 4.0dp（u_left = 104/400 = 0.26, u_top = 0.25, 差 0.01 <= 0.0175）：
        // 斜边滞回保持 Left，不重复调用 simulate_drop。
        let u2 = session.update_pointer(Point2D::new(104.0, 136.0), DragModifiers::default());
        assert_eq!(u2.hit.candidate, u1.hit.candidate);
        assert!(!u2.candidate_changed);
        assert_eq!(session.simulation_count(), 1);

        // 继续移动越过斜边滞回带（u_left = 112/400 = 0.28, u_top = 0.25, 差 0.03 > 0.0175）：
        // 切换为 Top 并触发一次新的预测。
        let u3 = session.update_pointer(Point2D::new(112.0, 136.0), DragModifiers::default());
        assert_eq!(
            u3.hit.candidate,
            DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Top,
            }
        );
        assert!(u3.candidate_changed);
        assert_eq!(session.simulation_count(), 2);

        // 从 Top 拖入标签栏时立即切换为 TabBarInsert，不被内容区斜边滞回阻挡。
        let u4 = session.update_pointer(Point2D::new(112.0, 20.0), DragModifiers::default());
        assert!(matches!(
            u4.hit.candidate,
            DockCandidate::TabBarInsert {
                window_id: WindowId(1),
                target_group_id,
                ..
            } if target_group_id == g0
        ));
    }

    #[test]
    fn content_quadrant_edge_covers_all_four_quadrants_and_tie_breaks_deterministically() {
        let rect = LayoutRect::new(100.0, 50.0, 800.0, 400.0);

        // 宽屏四象限正常归属。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(200.0, 250.0)),
            Some(DockEdge::Left)
        );
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(800.0, 250.0)),
            Some(DockEdge::Right)
        );
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(500.0, 100.0)),
            Some(DockEdge::Top)
        );
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(500.0, 400.0)),
            Some(DockEdge::Bottom)
        );

        // 严格等距 tie-break：Left < Right < Top < Bottom。
        // 正中心：四边均为 0.5 -> Left。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(500.0, 250.0)),
            Some(DockEdge::Left)
        );
        // 左上对角线（u_left = u_top = 0.25）-> Left。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(300.0, 150.0)),
            Some(DockEdge::Left)
        );
        // 右上对角线（u_right = u_top = 0.25）-> Right。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(700.0, 150.0)),
            Some(DockEdge::Right)
        );
        // 左下对角线（u_left = u_bottom = 0.25）-> Left。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(300.0, 350.0)),
            Some(DockEdge::Left)
        );
        // 右下对角线（u_right = u_bottom = 0.25）-> Right。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(700.0, 350.0)),
            Some(DockEdge::Right)
        );
        // 内容区外部返回 None。
        assert_eq!(
            detect_content_quadrant_edge(rect, Point2D::new(99.0, 250.0)),
            None
        );
    }

    #[test]
    fn simulate_drop_predicts_normalized_tree_without_mutating_baseline() {
        let (ws, g0, slots) = make_workspace_with_tabs(&[1, 2]);
        let original_root = ws.root().clone();
        let source = DragSource::from_workspace(&ws, slots[1]).expect("source");

        let predicted = simulate_drop(
            &ws,
            &source,
            &DockCandidate::EdgeSplit {
                window_id: WindowId(1),
                target_group_id: g0,
                edge: DockEdge::Right,
            },
        )
        .expect("simulate_drop should succeed")
        .expect("predicted tree should exist");

        // 预测树应为左右二路分屏，且原工作区保持完全未变。
        assert!(matches!(predicted, LayoutNode::Split(_)));
        assert_eq!(ws.root(), &original_root);
    }

    #[test]
    fn level_switching_wheel_arrows_breadcrumb_and_72dp_auto_reset() {
        let (mut ws, g0, _) = make_workspace_with_tabs(&[1]);
        let (_, g1) = ws
            .create_nested_workbench(g0, vec![ContentId(10), ContentId(11)], Some("Outer".into()))
            .expect("depth 1");
        let (_, g2) = ws
            .create_nested_workbench(g1, vec![ContentId(20), ContentId(21)], Some("Inner".into()))
            .expect("depth 2");
        let drag_slot = ws.root().find_group(g2).expect("g2").slots[1].id;

        let bounds = LayoutRect::new(0.0, 0.0, 1000.0, 700.0);
        let mut session =
            DockSession::from_workspace(&ws, bounds, SnapshotLayoutMetrics::default(), drag_slot)
                .expect("session");

        // 初始落入最深层 g2 的内容区中心（3 层候选栈：g2 -> g1 -> g0）。
        let anchor = Point2D::new(500.0, 400.0);
        let u0 = session.update_pointer(anchor, DragModifiers::default());
        assert_eq!(u0.breadcrumb.total_levels, 3);
        assert_eq!(u0.breadcrumb.active_index, 0);
        assert!(matches!(
            u0.hit.candidate,
            DockCandidate::EdgeSplit { target_group_id, .. } if target_group_id == g2
        ));

        // WheelUp 上浮到 g1（level 1）。
        let u1 = session.step_level(LevelStep::WheelUp).expect("wheel up");
        assert_eq!(session.active_level(), 1);
        assert_eq!(u1.breadcrumb.active_index, 1);
        assert!(matches!(
            u1.hit.candidate,
            DockCandidate::EdgeSplit { target_group_id, .. } if target_group_id == g1
        ));

        // ArrowUp / ArrowLeft 上浮到最外层 g0（level 2）。
        let u2 = session.step_level(LevelStep::ArrowUp).expect("arrow up");
        assert_eq!(session.active_level(), 2);
        assert_eq!(u2.breadcrumb.active_index, 2);
        assert!(matches!(
            u2.hit.candidate,
            DockCandidate::EdgeSplit { target_group_id, .. } if target_group_id == g0
        ));

        // ArrowDown 下钻回 g1（level 1），ArrowRight 再下钻回 g2（level 0），ArrowLeft 再上浮回 g1。
        let u3 = session
            .step_level(LevelStep::ArrowDown)
            .expect("arrow down");
        assert_eq!(u3.breadcrumb.active_index, 1);
        let u4 = session
            .step_level(LevelStep::ArrowRight)
            .expect("arrow right");
        assert_eq!(u4.breadcrumb.active_index, 0);
        let u5 = session
            .step_level(LevelStep::ArrowLeft)
            .expect("arrow left");
        assert_eq!(u5.breadcrumb.active_index, 1);
        let u6 = session
            .step_level(LevelStep::WheelDown)
            .expect("wheel down");
        assert_eq!(u6.breadcrumb.active_index, 0);

        // 切回 level 1 后，微移 50dp（<= 72.0dp）仍保持 level 1。
        let _ = session
            .step_level(LevelStep::WheelUp)
            .expect("back to level 1");
        let stay = session.update_pointer(Point2D::new(550.0, 400.0), DragModifiers::default());
        assert_eq!(session.active_level(), 1);
        assert_eq!(stay.breadcrumb.active_index, 1);

        // 继续移动至距锚点 80dp（> 72.0dp）：自动复位到默认最深活跃层 level 0。
        let reset = session.update_pointer(Point2D::new(580.0, 400.0), DragModifiers::default());
        assert_eq!(session.active_level(), 0);
        assert_eq!(reset.breadcrumb.active_index, 0);
        assert!(matches!(
            reset.hit.candidate,
            DockCandidate::EdgeSplit { target_group_id, .. } if target_group_id == g2
        ));
    }

    #[test]
    fn single_top_level_slot_tear_out_upgrades_to_window_move_while_inner_tab_allows_tear_out() {
        let bounds = LayoutRect::new(0.0, 0.0, 800.0, 600.0);

        // 1. 仅 1 个普通 Tab 的窗口拖出窗外 -> UpgradeToWindowMove。
        let (ws_single, _g0, slots) = make_workspace_with_tabs(&[1]);
        let mut session = DockSession::from_workspace(
            &ws_single,
            bounds,
            SnapshotLayoutMetrics::default(),
            slots[0],
        )
        .expect("single tab session");
        let outside = session.update_pointer(Point2D::new(950.0, 300.0), DragModifiers::default());
        assert_eq!(
            outside.hit.candidate,
            DockCandidate::UpgradeToWindowMove {
                window_id: WindowId(1),
            }
        );
        assert!(outside.hit.validity.is_allowed());
        assert!(outside.predicted_layout.is_none());

        // 2. 顶层仅 1 个 Nested 工作台（内部含 2 个叶子 Tab）：
        //    - 拖外层 Nested 整壳出窗外 -> UpgradeToWindowMove；
        //    - 拖内部某个叶子 Tab 出窗外 -> 正常 TearOut。
        let inner_group = TabGroupNode::new(
            NodeId(20),
            vec![
                TabSlot::page(SlotId(21), ContentId(201)),
                TabSlot::page(SlotId(22), ContentId(202)),
            ],
        );
        let nested_slot_id = SlotId(10);
        let root = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(1),
            vec![TabSlot::nested(
                nested_slot_id,
                LayoutNode::TabGroup(inner_group),
                Some("Workbench".to_string()),
            )],
        ));
        let ws_nested = Workspace::from_tree(WindowId(7), false, root, WorkspacePolicy::default())
            .expect("nested workspace");

        let mut outer_session = DockSession::from_workspace(
            &ws_nested,
            bounds,
            SnapshotLayoutMetrics::default(),
            nested_slot_id,
        )
        .expect("outer nested session");
        let outer_out =
            outer_session.update_pointer(Point2D::new(-50.0, 300.0), DragModifiers::default());
        assert_eq!(
            outer_out.hit.candidate,
            DockCandidate::UpgradeToWindowMove {
                window_id: WindowId(7),
            }
        );
        assert!(outer_out.hit.validity.is_allowed());

        let mut inner_session = DockSession::from_workspace(
            &ws_nested,
            bounds,
            SnapshotLayoutMetrics::default(),
            SlotId(21),
        )
        .expect("inner tab session");
        let inner_out =
            inner_session.update_pointer(Point2D::new(-50.0, 300.0), DragModifiers::default());
        assert_eq!(inner_out.hit.candidate, DockCandidate::TearOut);
        assert!(inner_out.hit.validity.is_allowed());
    }

    #[test]
    fn snapshot_layout_metrics_calibrates_top_chrome_nested_bar_reserve_and_card_width() {
        let (mut ws, g0, _) = make_workspace_with_tabs(&[1]);
        let (_, inner_group) = ws
            .create_nested_workbench(
                g0,
                vec![ContentId(2), ContentId(3)],
                Some("Nested".to_string()),
            )
            .expect("create nested");

        let bounds = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
        let metrics = SnapshotLayoutMetrics {
            tab_bar_height_dp: 40.0,
            nested_inset_dp: 0.0,
            top_chrome_offset_dp: 32.0,
            nested_tab_bar_height_dp: 36.0,
            right_controls_reserve_dp: 140.0,
            tab_min_width_dp: 100.0,
            tab_max_width_dp: 240.0,
            vertical_strip_width_dp: 0.0,
            ..SnapshotLayoutMetrics::default()
        };
        let snap = BaselineHitSnapshot::from_workspace(&ws, bounds, metrics);

        let g0_snap = snap.find_group(WindowId(1), g0).expect("g0 snap");
        assert!((g0_snap.bounds.y - 32.0).abs() < 1e-6);
        assert!((g0_snap.bounds.height - 768.0).abs() < 1e-6);
        assert!((g0_snap.tab_bar_rect.height - 40.0).abs() < 1e-6);
        assert!((g0_snap.tab_bar_rect.width - 1060.0).abs() < 1e-6);
        // 2 个标签在 1060dp 内均分 530dp，应钳制至 tab_max_width_dp (240.0)。
        assert!((g0_snap.tab_cards[0].rect.width - 240.0).abs() < 1e-6);

        let inner_snap = snap
            .find_group(WindowId(1), inner_group)
            .expect("inner snap");
        assert!((inner_snap.bounds.y - 72.0).abs() < 1e-6);
        assert!((inner_snap.tab_bar_rect.height - 36.0).abs() < 1e-6);
        // 嵌套层不扣除顶层窗口右侧按钮区。
        assert!((inner_snap.tab_bar_rect.width - 1200.0).abs() < 1e-6);
    }

    #[test]
    fn snapshot_layout_metrics_fixed_mode_narrow_pane_and_scroll_align_hit_rects() {
        let (mut ws, g0, slots) = make_workspace_with_tabs(&[1, 2, 3, 4]);
        ws.set_tab_pinned(g0, slots[0], true)
            .expect("pin first tab");

        let bounds = LayoutRect::new(0.0, 0.0, 320.0, 480.0);
        let metrics = SnapshotLayoutMetrics {
            tab_width_mode: SnapshotTabWidthMode::Fixed,
            tab_fixed_width_dp: 140.0,
            pinned_tab_width_dp: 56.0,
            allow_add_tab: true,
            tab_scroll_x_dp: 60.0,
            ..SnapshotLayoutMetrics::default()
        };
        let snap = BaselineHitSnapshot::from_workspace(&ws, bounds, metrics.clone());
        let g0_snap = snap.find_group(WindowId(1), g0).expect("g0 snap");

        // 视口宽度 = 320 - 32(+) - 32(overflow) = 256 >= 140，普通标签锁定 140dp，Pinned 保持 56dp。
        assert!((g0_snap.tab_cards[0].rect.width - 56.0).abs() < 1e-6);
        assert!((g0_snap.tab_cards[1].rect.width - 140.0).abs() < 1e-6);
        assert!((g0_snap.tab_cards[2].rect.width - 140.0).abs() < 1e-6);
        // 含 60dp 水平滚动偏移与 9dp Pinned 分隔线槽宽。
        assert!((g0_snap.tab_cards[0].rect.x - (-60.0)).abs() < 1e-6);
        assert!((g0_snap.tab_cards[1].rect.x - (-60.0 + 56.0 + 9.0)).abs() < 1e-6);
        assert!((g0_snap.tab_cards[2].rect.x - (-60.0 + 56.0 + 9.0 + 140.0)).abs() < 1e-6);

        // 超窄视口（< fixed_width）下普通标签安全钳制为 viewport_w，绝不超宽溢出单卡。
        let ultra_narrow = LayoutRect::new(0.0, 0.0, 150.0, 480.0);
        let narrow_snap = BaselineHitSnapshot::from_workspace(&ws, ultra_narrow, metrics);
        let narrow_g0 = narrow_snap.find_group(WindowId(1), g0).expect("narrow g0");
        // 超窄视口可用宽度 viewport_w = 150 - 32 - 32 = 86 < 140，普通标签安全钳制至 86dp。
        assert!((narrow_g0.tab_cards[0].rect.width - 56.0).abs() < 1e-6);
        assert!((narrow_g0.tab_cards[1].rect.width - 86.0).abs() < 1e-6);
    }

    #[test]
    fn snapshot_layout_metrics_adaptive_mode_respects_min_width_and_pinned_tab_width() {
        let (mut ws, g0, slots) = make_workspace_with_tabs(&[1, 2, 3, 4, 5]);
        ws.set_tab_pinned(g0, slots[0], true)
            .expect("pin first tab");

        // 窄分屏 280dp 下 1 个 Pinned + 4 个普通标签：普通标签硬守 min_width = 100dp 绝不压扁。
        let bounds = LayoutRect::new(0.0, 0.0, 280.0, 480.0);
        let metrics = SnapshotLayoutMetrics {
            tab_width_mode: SnapshotTabWidthMode::Adaptive,
            tab_min_width_dp: 100.0,
            tab_max_width_dp: 240.0,
            pinned_tab_width_dp: 56.0,
            allow_add_tab: true,
            ..SnapshotLayoutMetrics::default()
        };
        let snap = BaselineHitSnapshot::from_workspace(&ws, bounds, metrics);
        let g0_snap = snap.find_group(WindowId(1), g0).expect("g0 snap");
        assert!((g0_snap.tab_cards[0].rect.width - 56.0).abs() < 1e-6);
        for card in &g0_snap.tab_cards[1..] {
            assert!((card.rect.width - 100.0).abs() < 1e-6);
        }
    }

    #[test]
    fn snapshot_layout_metrics_isolates_scroll_x_per_split_pane() {
        let (mut ws, left_group, _left_slots) = make_workspace_with_tabs(&[1, 2, 3, 4]);
        let (right_group, _, _) = ws
            .split_group(left_group, SplitDirection::Right, ContentId(901))
            .expect("split right pane");
        ws.add_tab(right_group, ContentId(902), false)
            .expect("add right tab 2");
        ws.add_tab(right_group, ContentId(903), false)
            .expect("add right tab 3");
        ws.add_tab(right_group, ContentId(904), false)
            .expect("add right tab 4");

        // 左右分屏各 320dp：左 Pane 滚动 80dp，右 Pane 保持 0dp；两 Pane 命中矩形必须严格隔离。
        let bounds = LayoutRect::new(0.0, 0.0, 640.0, 480.0);
        let mut group_scroll = std::collections::HashMap::new();
        group_scroll.insert(left_group, 80.0);
        group_scroll.insert(right_group, 0.0);
        let metrics = SnapshotLayoutMetrics {
            tab_width_mode: SnapshotTabWidthMode::Fixed,
            tab_fixed_width_dp: 140.0,
            allow_add_tab: true,
            tab_scroll_x_dp: 0.0,
            group_tab_scroll_x_dp: group_scroll,
            ..SnapshotLayoutMetrics::default()
        };
        let snap = BaselineHitSnapshot::from_workspace(&ws, bounds, metrics);
        let left_snap = snap
            .find_group(WindowId(1), left_group)
            .expect("left pane snap");
        let right_snap = snap
            .find_group(WindowId(1), right_group)
            .expect("right pane snap");

        assert!(
            (left_snap.tab_cards[0].rect.x - (left_snap.tab_bar_rect.x - 80.0)).abs() < 1e-6,
            "left pane must apply its own 80dp scroll_x"
        );
        assert!(
            (right_snap.tab_cards[0].rect.x - right_snap.tab_bar_rect.x).abs() < 1e-6,
            "right pane must stay at 0dp scroll_x without inheriting left pane scroll"
        );
    }

    #[test]
    fn wave40_negative_and_nan_bounds_and_stale_all_pinned_drag_do_not_panic() {
        let (mut ws, g0, slots) = make_workspace_with_tabs(&[1, 2]);
        ws.set_tab_pinned(g0, slots[0], true).expect("pin slot 0");
        ws.set_tab_pinned(g0, slots[1], true).expect("pin slot 1");

        // 1. 负宽高与 NaN 窗口外框下构建基准命中快照不得触发 f64::clamp panic。
        let neg_bounds = LayoutRect::new(0.0, 0.0, -100.0, -50.0);
        let _ =
            BaselineHitSnapshot::from_workspace(&ws, neg_bounds, SnapshotLayoutMetrics::default());
        let nan_bounds = LayoutRect::new(0.0, 0.0, f64::NAN, f64::NAN);
        let _ =
            BaselineHitSnapshot::from_workspace(&ws, nan_bounds, SnapshotLayoutMetrics::default());

        // 2. 过期 DragSource（is_pinned = false）落入全 pinned 标签组重排不得触发 usize::clamp panic。
        let stale_source = DragSource {
            source_window_id: WindowId(1),
            source_group_id: g0,
            slot_id: slots[0],
            is_pinned: false,
            is_nested: false,
            source_group_slot_count: 2,
            source_subtree_depth: 0,
            root_edge_protected: false,
        };
        let candidate = DockCandidate::TabBarInsert {
            window_id: WindowId(1),
            target_group_id: g0,
            insert_index: 1,
        };
        let _ = ws.apply_dock_candidate(&stale_source, &candidate);
    }

    #[test]
    fn wave40_deep_layout_tree_traversal_is_depth_bounded() {
        use crate::id::IdGenerator;
        use crate::tree::{LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabGroupNode, TabSlot};

        let mut node = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId(1),
            vec![TabSlot::page(SlotId(1), ContentId(1))],
        ));
        for i in 2..=(MAX_LAYOUT_TREE_DEPTH as u64 + 20) {
            node = LayoutNode::TabGroup(TabGroupNode::new(
                NodeId(i),
                vec![TabSlot::nested(SlotId(i), node, None)],
            ));
        }

        // 深层嵌套树上的全部遍历与 ID 水位线同步必须受 MAX_LAYOUT_TREE_DEPTH 限制且不栈溢出。
        let _ = node.find_group(NodeId(1));
        let _ = node.contains_slot(SlotId(1));
        let _ = node.collect_content_ids();
        let _ = node.max_nesting_depth();
        let mut ids = IdGenerator::new();
        ids.sync_from_tree(&node);
    }
}
