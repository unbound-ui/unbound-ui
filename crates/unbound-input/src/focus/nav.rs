//! 统一焦点导航内核（纯值状态机）。
//!
//! 本模块将线性漫游、固定网格、虚拟集合、树形展开/折叠、独占视图与自定义几何回调
//! 收敛到单一纯值 [`NavTopology`] 与无副作用状态转移函数 [`step_nav`] /
//! [`step_nav_with_custom`]，并严格解耦 `focused_index`（焦点/ActiveDescendant）与
//! `selected_index`（选中态）。
//!
//! 全模块零控件、零渲染与零平台类型依赖，供 `FocusManager` 与全部复合/虚拟控件复用。

use serde::{Deserialize, Serialize};

use super::spatial::{Spatial2D, SpatialNode};
use super::types::{
    FocusDirection, KeyCapturePolicy, RovingActivation, RovingOrientation, RovingPolicy,
};

/// 虚拟化集合导航形态。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VirtualCollectionKind {
    /// 一维虚拟列表（`Up`/`Down` 移动）。
    List,
    /// 二维虚拟网格（固定列数 `columns`，最小按 1 处理）。
    Grid {
        /// 每行列数。
        columns: usize,
    },
}

/// 统一容器级导航拓扑描述。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavTopology {
    /// 一维线性导航（选项卡、工具栏、单选组、菜单）。
    Linear {
        /// 响应的方向键轴向。
        orientation: RovingOrientation,
        /// 越过首尾边界时是否循环回绕。
        wrap: bool,
    },
    /// 二维固定列网格导航（日历、色板、图标网格）。
    FixedGrid {
        /// 每行列数（最小按 1 处理）。
        columns: usize,
        /// 越界时是否循环回绕。
        wrap: bool,
    },
    /// 虚拟化集合导航（容器单 `FocusNode` + 逻辑索引）。
    VirtualCollection {
        /// 集合形态（列表或网格）。
        kind: VirtualCollectionKind,
        /// 越界时是否循环回绕。
        wrap: bool,
    },
    /// 层级树导航（`Up`/`Down` 线性步进，`Left`/`Right` 处理折叠/展开/跳父节点）。
    Tree {
        /// 垂直越过首尾边界时是否循环回绕。
        wrap: bool,
    },
    /// 独占视图（画布、代码编辑器、3D 视口等），由宿主按 [`KeyCapturePolicy`] 解释按键。
    ExclusiveView {
        /// 宿主声明的按键捕获策略。
        capture: KeyCapturePolicy,
    },
    /// 自定义几何导航（不规则变高网格、分组头等，通过 [`step_nav_with_custom`] 传入回调计算）。
    CustomGeometry,
    /// 2D 空间焦点寻路（基于布局矩形中心、方向角度锥与重叠边界评分，通过 [`step_nav_spatial_2d`] 或自定义回调执行）。
    Spatial2D,
}

impl From<RovingPolicy> for NavTopology {
    fn from(policy: RovingPolicy) -> Self {
        match policy {
            RovingPolicy::Linear {
                orientation, wrap, ..
            } => Self::Linear { orientation, wrap },
            RovingPolicy::Grid { columns, wrap, .. } => Self::FixedGrid { columns, wrap },
            RovingPolicy::Tree { wrap, .. } => Self::Tree { wrap },
        }
    }
}

/// 连续滚动轴定点数缩放因子（`1.0` 对应 `1000` 毫单位，保障跨平台确定性与可哈希）。
pub const SCROLL_AXIS_SCALE: f32 = 1000.0;

/// 二维 / 一维连续滚动轴纯语义载荷（毫单位定点存储，拒绝 `NaN`/`Inf`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScrollAxis {
    /// 水平滚动轴（毫单位；正值向右，负值向左）。
    pub x_milli: i32,
    /// 垂直滚动轴（毫单位；正值向下，负值向上）。
    pub y_milli: i32,
}

impl ScrollAxis {
    /// 零滚动轴常量。
    pub const ZERO: Self = Self {
        x_milli: 0,
        y_milli: 0,
    };

    /// 直接以毫单位构造二维滚动轴。
    #[must_use]
    pub const fn new(x_milli: i32, y_milli: i32) -> Self {
        Self { x_milli, y_milli }
    }

    /// 从浮点二维滚动分量构造（非有限值自动归零，并饱和截断至 `i32` 范围）。
    #[must_use]
    pub fn from_f32(x: f32, y: f32) -> Self {
        Self {
            x_milli: quantize_scroll_axis(x),
            y_milli: quantize_scroll_axis(y),
        }
    }

    /// 构造一维垂直滚动轴（`x = 0`）。
    #[must_use]
    pub fn vertical(y: f32) -> Self {
        Self::from_f32(0.0, y)
    }

    /// 构造一维水平滚动轴（`y = 0`）。
    #[must_use]
    pub fn horizontal(x: f32) -> Self {
        Self::from_f32(x, 0.0)
    }

    /// 从归一化摇杆输入 `[-1.0, 1.0]` 与死区阈值构造纯语义滚动轴（无硬件依赖）。
    #[must_use]
    pub fn from_normalized_stick(x: f32, y: f32, deadzone: f32) -> Self {
        let sx = if x.is_finite() {
            x.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let sy = if y.is_finite() {
            y.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let dz = if deadzone.is_finite() {
            deadzone.clamp(0.0, 0.99)
        } else {
            0.0
        };
        let mag = sx.hypot(sy);
        if mag <= dz || mag <= 1e-6 {
            return Self::ZERO;
        }
        let rescaled = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
        let scale = rescaled / mag;
        Self::from_f32(sx * scale, sy * scale)
    }

    /// 返回水平滚动浮点值。
    #[must_use]
    pub fn x(self) -> f32 {
        self.x_milli as f32 / SCROLL_AXIS_SCALE
    }

    /// 返回垂直滚动浮点值。
    #[must_use]
    pub fn y(self) -> f32 {
        self.y_milli as f32 / SCROLL_AXIS_SCALE
    }

    /// 判断两个轴分量是否均为零。
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.x_milli == 0 && self.y_milli == 0
    }
}

/// 将单轴浮点滚动值确定性量化为毫单位 `i32`。
#[inline]
fn quantize_scroll_axis(v: f32) -> i32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    let scaled = (v * SCROLL_AXIS_SCALE).round();
    if !scaled.is_finite() {
        return 0;
    }
    let clamped = scaled.clamp(-2_000_000_000.0, 2_000_000_000.0);
    clamped as i32
}

/// 统一导航输入动作（纯语义，覆盖键鼠与游戏手柄）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavAction {
    /// 向左移动。
    Left,
    /// 向右移动。
    Right,
    /// 向上移动。
    Up,
    /// 向下移动。
    Down,
    /// 跳转首项。
    Home,
    /// 跳转末项。
    End,
    /// 向上翻页。
    PageUp,
    /// 向下翻页。
    PageDown,
    /// 显式确认/激活当前焦点项（`Enter`/`Space`/手柄 A）。
    Confirm,
    /// 语义取消/返回上级（`Escape`/手柄 B）。
    Cancel,
    /// 语义切换至上一页签/分组（`Ctrl+Shift+Tab`/手柄 LB）。
    TabPrev,
    /// 语义切换至下一页签/分组（`Ctrl+Tab`/手柄 RB）。
    TabNext,
    /// 二维/一维连续滚动轴（手柄右摇杆/滚轮）。
    ScrollAxis(ScrollAxis),
    /// 展开当前节点（树形拓扑）。
    Expand,
    /// 折叠当前节点（树形拓扑）。
    Collapse,
}

impl NavAction {
    /// 判断是否为取消/返回语义动作。
    #[must_use]
    pub const fn is_cancel(self) -> bool {
        matches!(self, Self::Cancel)
    }

    /// 判断是否为页签切换语义动作（`TabPrev` / `TabNext`）。
    #[must_use]
    pub const fn is_tab_switch(self) -> bool {
        matches!(self, Self::TabPrev | Self::TabNext)
    }

    /// 提取连续滚动轴载荷（若当前动作是 [`Self::ScrollAxis`]）。
    #[must_use]
    pub const fn scroll_axis(self) -> Option<ScrollAxis> {
        match self {
            Self::ScrollAxis(axis) => Some(axis),
            _ => None,
        }
    }

    /// 将四向移动动作映射为 [`FocusDirection`]。
    #[must_use]
    pub const fn as_focus_direction(self) -> Option<FocusDirection> {
        match self {
            Self::Up => Some(FocusDirection::Up),
            Self::Down => Some(FocusDirection::Down),
            Self::Left => Some(FocusDirection::Left),
            Self::Right => Some(FocusDirection::Right),
            _ => None,
        }
    }
}

/// 导航前容器状态快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavState {
    /// 当前焦点索引（逻辑 `ActiveDescendant`）。
    pub focused_index: Option<usize>,
    /// 当前选中索引（仅在 `FollowFocus` 移焦或显式 `Confirm` 时更新）。
    pub selected_index: Option<usize>,
    /// 可导航条目总数。
    pub count: usize,
    /// 翻页步长（最小按 1 处理）。
    pub page_size: usize,
}

/// 树形导航中当前焦点节点的纯值上下文。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TreeNavContext {
    /// 当前节点是否已展开。
    pub is_expanded: bool,
    /// 当前节点是否拥有子节点。
    pub has_children: bool,
    /// 当前节点的父节点逻辑索引（若存在）。
    pub parent_index: Option<usize>,
}

/// 树形导航附加操作指令。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TreeNavOp {
    /// 请求展开当前焦点节点。
    Expand,
    /// 请求折叠当前焦点节点。
    Collapse,
    /// 请求焦点跳转至父节点索引。
    FocusParent(usize),
    /// 请求焦点跳转至首个子节点。
    FocusFirstChild,
}

/// 无副作用导航状态转移结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavOutcome {
    /// 转移后的焦点索引。
    pub focused_index: Option<usize>,
    /// 转移后的选中索引。
    pub selected_index: Option<usize>,
    /// 焦点索引是否发生实际移动。
    pub moved: bool,
    /// 是否触发显式激活（仅 `NavAction::Confirm` 且焦点有效时为 `true`）。
    pub activated: bool,
    /// 是否触发语义取消/返回（仅 `NavAction::Cancel` 时为 `true`）。
    pub cancelled: bool,
    /// 连续滚动轴输出（仅非零 `NavAction::ScrollAxis` 时为 `Some`）。
    pub scroll_axis: Option<ScrollAxis>,
    /// 建议容器滚入视口的目标索引。
    pub scroll_to: Option<usize>,
    /// 树形拓扑产生的附加结构操作。
    pub tree_op: Option<TreeNavOp>,
}

/// 使用默认拓扑规则执行一次无副作用焦点导航转移。
#[must_use]
pub fn step_nav(
    topology: NavTopology,
    state: NavState,
    action: NavAction,
    activation: RovingActivation,
    tree_ctx: Option<TreeNavContext>,
) -> NavOutcome {
    step_nav_with_custom(topology, state, action, activation, tree_ctx, |_, _| None)
}

/// 执行一次无副作用焦点导航转移，支持为 [`NavTopology::CustomGeometry`] 注入外部候选计算回调。
#[must_use]
pub fn step_nav_with_custom<F>(
    topology: NavTopology,
    state: NavState,
    action: NavAction,
    activation: RovingActivation,
    tree_ctx: Option<TreeNavContext>,
    custom_resolver: F,
) -> NavOutcome
where
    F: FnOnce(NavState, NavAction) -> Option<usize>,
{
    // 语义取消与连续滚动轴不依赖条目数量，即使空集合也透传语义结果。
    if action == NavAction::Cancel {
        return NavOutcome {
            focused_index: if state.count == 0 {
                None
            } else {
                state.focused_index.map(|i| i.min(state.count - 1))
            },
            selected_index: state.selected_index,
            moved: false,
            activated: false,
            cancelled: true,
            scroll_axis: None,
            scroll_to: None,
            tree_op: None,
        };
    }
    if let NavAction::ScrollAxis(axis) = action {
        return NavOutcome {
            focused_index: if state.count == 0 {
                None
            } else {
                state.focused_index.map(|i| i.min(state.count - 1))
            },
            selected_index: state.selected_index,
            moved: false,
            activated: false,
            cancelled: false,
            scroll_axis: (!axis.is_zero()).then_some(axis),
            scroll_to: None,
            tree_op: None,
        };
    }

    if state.count == 0 {
        return NavOutcome {
            focused_index: None,
            selected_index: state.selected_index,
            moved: false,
            activated: false,
            cancelled: false,
            scroll_axis: None,
            scroll_to: None,
            tree_op: None,
        };
    }

    let clamped_focus = state.focused_index.map(|i| i.min(state.count - 1));

    // 显式确认仅提交当前有效焦点为选中态并置 activated。
    if action == NavAction::Confirm {
        if let Some(idx) = clamped_focus {
            return NavOutcome {
                focused_index: Some(idx),
                selected_index: Some(idx),
                moved: false,
                activated: true,
                cancelled: false,
                scroll_axis: None,
                scroll_to: Some(idx),
                tree_op: None,
            };
        }
        return unchanged_outcome(state);
    }

    let mut next_focus = clamped_focus;
    let mut tree_op = None;
    let page_step = state.page_size.max(1);

    match topology {
        NavTopology::Linear { orientation, wrap } => {
            next_focus = step_linear(
                clamped_focus,
                state.count,
                page_step,
                orientation,
                wrap,
                action,
            );
        }
        NavTopology::FixedGrid { columns, wrap } => {
            next_focus = step_grid(clamped_focus, state.count, page_step, columns, wrap, action);
        }
        NavTopology::VirtualCollection { kind, wrap } => match kind {
            VirtualCollectionKind::List => {
                next_focus = step_linear(
                    clamped_focus,
                    state.count,
                    page_step,
                    RovingOrientation::Vertical,
                    wrap,
                    action,
                );
            }
            VirtualCollectionKind::Grid { columns } => {
                next_focus =
                    step_grid(clamped_focus, state.count, page_step, columns, wrap, action);
            }
        },
        NavTopology::Tree { wrap } => {
            let (target, op) = step_tree(
                clamped_focus,
                state.count,
                page_step,
                wrap,
                action,
                tree_ctx,
            );
            next_focus = target;
            tree_op = op;
        }
        NavTopology::ExclusiveView { .. } => {
            return unchanged_outcome(state);
        }
        NavTopology::CustomGeometry | NavTopology::Spatial2D => {
            let clamped_state = NavState {
                focused_index: clamped_focus,
                ..state
            };
            if let Some(candidate) = custom_resolver(clamped_state, action) {
                next_focus = Some(candidate.min(state.count - 1));
            }
        }
    }

    let moved = next_focus != clamped_focus;
    let selected_index = if activation == RovingActivation::FollowFocus && moved {
        next_focus
    } else {
        state.selected_index
    };
    let scroll_to = if moved { next_focus } else { None };

    NavOutcome {
        focused_index: next_focus,
        selected_index,
        moved,
        activated: false,
        cancelled: false,
        scroll_axis: None,
        scroll_to,
        tree_op,
    }
}

/// 基于 [`Spatial2D`] 对有序节点切片执行一次无副作用 2D 空间导航转移。
///
/// 适用于使用 [`NavTopology::Spatial2D`] 的非网格菜单/HUD 容器，直接按切片索引驱动
/// [`NavState`] / [`NavOutcome`] 状态转移。
#[must_use]
pub fn step_nav_spatial_2d(
    state: NavState,
    action: NavAction,
    activation: RovingActivation,
    nodes: &[SpatialNode],
    spatial: Spatial2D,
) -> NavOutcome {
    let effective_state = NavState {
        count: state.count.min(nodes.len()),
        ..state
    };
    let active_nodes = &nodes[..effective_state.count];
    step_nav_with_custom(
        NavTopology::Spatial2D,
        effective_state,
        action,
        activation,
        None,
        |clamped, act| match act {
            NavAction::Home => Some(0),
            NavAction::End => Some(active_nodes.len().saturating_sub(1)),
            NavAction::TabPrev => clamped
                .focused_index
                .map(|i| step_prev(i, active_nodes.len(), true))
                .or(Some(active_nodes.len().saturating_sub(1))),
            NavAction::TabNext => clamped
                .focused_index
                .map(|i| step_next(i, active_nodes.len(), true))
                .or(Some(0)),
            _ => {
                let dir = act.as_focus_direction()?;
                let Some(cur_idx) = clamped.focused_index else {
                    return Some(initial_index_for_action(active_nodes.len(), act));
                };
                let origin = active_nodes.get(cur_idx)?;
                let target_id = spatial.find_next(origin, dir, active_nodes)?;
                active_nodes.iter().position(|n| n.id == target_id)
            }
        },
    )
}

/// 构造未发生转移的默认结果。
const fn unchanged_outcome(state: NavState) -> NavOutcome {
    NavOutcome {
        focused_index: state.focused_index,
        selected_index: state.selected_index,
        moved: false,
        activated: false,
        cancelled: false,
        scroll_axis: None,
        scroll_to: None,
        tree_op: None,
    }
}

/// 线性前移一步（调用方保证 `count > 0`）。
const fn step_prev(current: usize, count: usize, wrap: bool) -> usize {
    if current == 0 {
        if wrap { count - 1 } else { 0 }
    } else {
        current - 1
    }
}

/// 线性后移一步（调用方保证 `count > 0`）。
const fn step_next(current: usize, count: usize, wrap: bool) -> usize {
    if current + 1 >= count {
        if wrap { 0 } else { count - 1 }
    } else {
        current + 1
    }
}

/// 无当前焦点时根据移动方向确定初始落点。
const fn initial_index_for_action(count: usize, action: NavAction) -> usize {
    match action {
        NavAction::End
        | NavAction::Up
        | NavAction::Left
        | NavAction::PageUp
        | NavAction::TabPrev => count - 1,
        NavAction::Home
        | NavAction::Down
        | NavAction::Right
        | NavAction::PageDown
        | NavAction::Confirm
        | NavAction::Cancel
        | NavAction::TabNext
        | NavAction::ScrollAxis(_)
        | NavAction::Expand
        | NavAction::Collapse => 0,
    }
}

/// 一维线性拓扑步进计算。
fn step_linear(
    current: Option<usize>,
    count: usize,
    page_step: usize,
    orientation: RovingOrientation,
    wrap: bool,
    action: NavAction,
) -> Option<usize> {
    let forward = match (orientation, action) {
        (RovingOrientation::Horizontal, NavAction::Right)
        | (RovingOrientation::Vertical, NavAction::Down)
        | (RovingOrientation::Both, NavAction::Right | NavAction::Down)
        | (_, NavAction::TabNext) => Some(true),
        (RovingOrientation::Horizontal, NavAction::Left)
        | (RovingOrientation::Vertical, NavAction::Up)
        | (RovingOrientation::Both, NavAction::Left | NavAction::Up)
        | (_, NavAction::TabPrev) => Some(false),
        _ => None,
    };

    if let Some(is_next) = forward {
        return Some(match current {
            Some(idx) if is_next => step_next(idx, count, wrap),
            Some(idx) => step_prev(idx, count, wrap),
            None => initial_index_for_action(count, action),
        });
    }

    match action {
        NavAction::Home => Some(0),
        NavAction::End => Some(count - 1),
        NavAction::PageUp => Some(current.unwrap_or(count - 1).saturating_sub(page_step)),
        NavAction::PageDown => Some(
            current
                .unwrap_or(0)
                .saturating_add(page_step)
                .min(count - 1),
        ),
        _ => current,
    }
}

/// 二维固定列网格拓扑步进计算。
fn step_grid(
    current: Option<usize>,
    count: usize,
    page_step: usize,
    columns: usize,
    wrap: bool,
    action: NavAction,
) -> Option<usize> {
    let cols = columns.max(1);
    let idx = match current {
        Some(i) => i,
        None => {
            return match action {
                NavAction::Left
                | NavAction::Right
                | NavAction::Up
                | NavAction::Down
                | NavAction::Home
                | NavAction::End
                | NavAction::PageUp
                | NavAction::PageDown
                | NavAction::TabPrev
                | NavAction::TabNext => Some(initial_index_for_action(count, action)),
                _ => None,
            };
        }
    };

    match action {
        NavAction::Left | NavAction::TabPrev => Some(step_prev(idx, count, wrap)),
        NavAction::Right | NavAction::TabNext => Some(step_next(idx, count, wrap)),
        NavAction::Up => {
            if idx >= cols {
                Some(idx - cols)
            } else if wrap {
                let col = idx % cols;
                let last_row_base = ((count - 1) / cols) * cols;
                let candidate = last_row_base + col;
                if candidate < count {
                    Some(candidate)
                } else {
                    Some(candidate.saturating_sub(cols))
                }
            } else {
                Some(idx)
            }
        }
        NavAction::Down => {
            if let Some(next) = idx.checked_add(cols).filter(|&n| n < count) {
                Some(next)
            } else if wrap {
                Some(idx % cols)
            } else {
                Some(idx)
            }
        }
        NavAction::Home => Some(0),
        NavAction::End => Some(count - 1),
        NavAction::PageUp => Some(idx.saturating_sub(page_step)),
        NavAction::PageDown => Some(idx.saturating_add(page_step).min(count - 1)),
        _ => Some(idx),
    }
}

/// 层级树拓扑步进与展开/折叠/跳父节点语义计算。
fn step_tree(
    current: Option<usize>,
    count: usize,
    page_step: usize,
    wrap: bool,
    action: NavAction,
    tree_ctx: Option<TreeNavContext>,
) -> (Option<usize>, Option<TreeNavOp>) {
    match action {
        NavAction::Up
        | NavAction::Down
        | NavAction::Home
        | NavAction::End
        | NavAction::PageUp
        | NavAction::PageDown => {
            let next = step_linear(
                current,
                count,
                page_step,
                RovingOrientation::Vertical,
                wrap,
                action,
            );
            (next, None)
        }
        NavAction::Right => {
            let Some(idx) = current else {
                return (None, None);
            };
            match tree_ctx {
                Some(ctx) if ctx.has_children && !ctx.is_expanded => {
                    (Some(idx), Some(TreeNavOp::Expand))
                }
                Some(ctx) if ctx.has_children && ctx.is_expanded && idx + 1 < count => {
                    (Some(idx + 1), Some(TreeNavOp::FocusFirstChild))
                }
                _ => (Some(idx), None),
            }
        }
        NavAction::Expand => {
            let Some(idx) = current else {
                return (None, None);
            };
            match tree_ctx {
                Some(ctx) if ctx.has_children && !ctx.is_expanded => {
                    (Some(idx), Some(TreeNavOp::Expand))
                }
                None => (Some(idx), Some(TreeNavOp::Expand)),
                _ => (Some(idx), None),
            }
        }
        NavAction::Left => {
            let Some(idx) = current else {
                return (None, None);
            };
            match tree_ctx {
                Some(ctx) if ctx.has_children && ctx.is_expanded => {
                    (Some(idx), Some(TreeNavOp::Collapse))
                }
                Some(ctx) => {
                    if let Some(parent) = ctx.parent_index.filter(|&p| p < count) {
                        (Some(parent), Some(TreeNavOp::FocusParent(parent)))
                    } else {
                        (Some(idx), None)
                    }
                }
                None => (Some(idx), None),
            }
        }
        NavAction::Collapse => {
            let Some(idx) = current else {
                return (None, None);
            };
            match tree_ctx {
                Some(ctx) if ctx.has_children && ctx.is_expanded => {
                    (Some(idx), Some(TreeNavOp::Collapse))
                }
                None => (Some(idx), Some(TreeNavOp::Collapse)),
                _ => (Some(idx), None),
            }
        }
        NavAction::Confirm
        | NavAction::Cancel
        | NavAction::TabPrev
        | NavAction::TabNext
        | NavAction::ScrollAxis(_) => (current, None),
    }
}
