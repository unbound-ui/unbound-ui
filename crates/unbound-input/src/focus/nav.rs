use serde::{Deserialize, Serialize};

use super::spatial::{Spatial2D, SpatialNode};
use super::types::{
    FocusDirection, KeyCapturePolicy, RovingActivation, RovingOrientation, RovingPolicy,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VirtualCollectionKind {
    List,
    Grid { columns: usize },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavTopology {
    Linear {
        orientation: RovingOrientation,
        wrap: bool,
    },
    FixedGrid {
        columns: usize,
        wrap: bool,
    },
    VirtualCollection {
        kind: VirtualCollectionKind,
        wrap: bool,
    },
    Tree {
        wrap: bool,
    },
    ExclusiveView {
        capture: KeyCapturePolicy,
    },
    CustomGeometry,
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

pub const SCROLL_AXIS_SCALE: f32 = 1000.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScrollAxis {
    pub x_milli: i32,
    pub y_milli: i32,
}

impl ScrollAxis {
    pub const ZERO: Self = Self {
        x_milli: 0,
        y_milli: 0,
    };

    #[must_use]
    pub const fn new(x_milli: i32, y_milli: i32) -> Self {
        Self { x_milli, y_milli }
    }

    #[must_use]
    pub fn from_f32(x: f32, y: f32) -> Self {
        Self {
            x_milli: quantize_scroll_axis(x),
            y_milli: quantize_scroll_axis(y),
        }
    }

    #[must_use]
    pub fn vertical(y: f32) -> Self {
        Self::from_f32(0.0, y)
    }

    #[must_use]
    pub fn horizontal(x: f32) -> Self {
        Self::from_f32(x, 0.0)
    }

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

    #[must_use]
    pub fn x(self) -> f32 {
        self.x_milli as f32 / SCROLL_AXIS_SCALE
    }

    #[must_use]
    pub fn y(self) -> f32 {
        self.y_milli as f32 / SCROLL_AXIS_SCALE
    }

    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.x_milli == 0 && self.y_milli == 0
    }
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavAction {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Confirm,
    Cancel,
    TabPrev,
    TabNext,
    ScrollAxis(ScrollAxis),
    Expand,
    Collapse,
}

impl NavAction {
    #[must_use]
    pub const fn is_cancel(self) -> bool {
        matches!(self, Self::Cancel)
    }

    #[must_use]
    pub const fn is_tab_switch(self) -> bool {
        matches!(self, Self::TabPrev | Self::TabNext)
    }

    #[must_use]
    pub const fn scroll_axis(self) -> Option<ScrollAxis> {
        match self {
            Self::ScrollAxis(axis) => Some(axis),
            _ => None,
        }
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavState {
    pub focused_index: Option<usize>,
    pub selected_index: Option<usize>,
    pub count: usize,
    pub page_size: usize,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TreeNavContext {
    pub is_expanded: bool,
    pub has_children: bool,
    pub parent_index: Option<usize>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TreeNavOp {
    Expand,
    Collapse,
    FocusParent(usize),
    FocusFirstChild,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavOutcome {
    pub focused_index: Option<usize>,
    pub selected_index: Option<usize>,
    pub moved: bool,
    pub activated: bool,
    pub cancelled: bool,
    pub scroll_axis: Option<ScrollAxis>,
    pub scroll_to: Option<usize>,
    pub tree_op: Option<TreeNavOp>,
}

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

const fn step_prev(current: usize, count: usize, wrap: bool) -> usize {
    if current == 0 {
        if wrap { count - 1 } else { 0 }
    } else {
        current - 1
    }
}

const fn step_next(current: usize, count: usize, wrap: bool) -> usize {
    if current + 1 >= count {
        if wrap { 0 } else { count - 1 }
    } else {
        current + 1
    }
}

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
