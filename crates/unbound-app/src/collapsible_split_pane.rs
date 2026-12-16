//! 声明式对称可折叠分栏与侧栏的几何计算与运行时托管状态（ADR-0037、ADR-0107、ADR-0110、ADR-0129）。
//!
//! - 几何层 [`compute_collapsible_split_geometry`] 对称支持 [`SplitSide::First`]（左/上）与
//!   [`SplitSide::Second`]（右/下，内层定宽且 `inner_axial_offset = 0.0` 贴紧分隔条裁切展开）以及
//!   `collapsed_extent: f32`（`0.0` 全收起延迟卸载或 `> 0.0` 紧凑图标条平滑插值）；
//! - 运行态 [`CollapsiblePaneRuntimeState`] 由 [`crate::WidgetStateStore`] 与 [`crate::AppRuntime`]
//!   自动托管：按 [`MotionPolicy`]（[`MotionCategory::Movement`]）每帧步进、遵循 ADR-0107 精确收敛帧停表、
//!   配合 [`crate::ScopedFreeze`] 在后台切页时自动吸附终态、并在指针拖拽分隔条时由运行时内聚抢占；
//! - 同步提供非分栏通用侧栏几何 [`compute_collapsible_side_pane_geometry`]（支持 `Push | Overlay`）与
//!   [`step_tree_view_animations_dirty`] 树形动画与加载门控统一驱动入口。

use std::fmt;
use std::sync::Arc;

use unbound_anim::{CollapsiblePaneAnimator, MotionCategory, MotionPolicy};
use unbound_math::Rect;
use unbound_widgets::{DrawerSide, SplitPaneDesc, SplitSide, TreeViewState};

use crate::DirtyFlags;

/// 分栏第一个面板（或过渡期外层裁切槽位）节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_FIRST_KEY_MASK: u64 = 0x5350_4C54_5F31u64;

/// 分栏分隔条占位节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_SPACER_KEY_MASK: u64 = 0x5350_4C54_5F47u64;

/// 分栏第二个面板节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_SECOND_KEY_MASK: u64 = 0x5350_4C54_5F32u64;

/// 可折叠分栏过渡期内层固定目标尺寸容器节点键掩码。
const SPLIT_INNER_KEY_MASK: u64 = 0x5350_4C54_5F49u64;

/// 可折叠侧栏外层裁切槽位节点键掩码。
const SIDE_PANE_SLOT_KEY_MASK: u64 = 0x5349_4445_5F53u64;

/// 可折叠侧栏内层固定目标尺寸容器节点键掩码。
const SIDE_PANE_INNER_KEY_MASK: u64 = 0x5349_4445_5F49u64;

/// 过渡期起始轻度不透明度下限（全收起模式 `collapsed_extent == 0.0` 下与展开态 `1.0` 平滑插值）。
const TRANSITION_MIN_OPACITY: f32 = 0.65;

/// 判定已到达展开/折叠静息终态的进度容差。
const SETTLED_EPSILON: f32 = 1e-5;

/// 派生可折叠分栏第一个面板（或过渡期外层裁切槽位）节点键。
#[must_use]
pub const fn collapsible_split_first_key(key: u64) -> u64 {
    key ^ SPLIT_FIRST_KEY_MASK
}

/// 派生可折叠分栏分隔条占位节点键。
#[must_use]
pub const fn collapsible_split_spacer_key(key: u64) -> u64 {
    key ^ SPLIT_SPACER_KEY_MASK
}

/// 派生可折叠分栏第二个面板（或过渡期外层裁切槽位）节点键。
#[must_use]
pub const fn collapsible_split_second_key(key: u64) -> u64 {
    key ^ SPLIT_SECOND_KEY_MASK
}

/// 派生可折叠分栏过渡期内层固定目标尺寸容器节点键。
#[must_use]
pub const fn collapsible_split_inner_key(key: u64) -> u64 {
    key ^ SPLIT_INNER_KEY_MASK
}

/// 派生可折叠侧栏外层裁切槽位节点键。
#[must_use]
pub const fn collapsible_side_pane_slot_key(key: u64) -> u64 {
    key ^ SIDE_PANE_SLOT_KEY_MASK
}

/// 派生可折叠侧栏内层固定目标尺寸容器节点键。
#[must_use]
pub const fn collapsible_side_pane_inner_key(key: u64) -> u64 {
    key ^ SIDE_PANE_INNER_KEY_MASK
}

/// 可折叠面板动画收敛回调：当面板从活跃过渡抵达终态的精确收敛帧触发一次，参数为终态 `open`。
pub type CollapsiblePaneSettledCallback = Arc<dyn Fn(bool) + Send + Sync>;

/// 声明式可折叠面板（分栏/侧栏）配置选项。
#[derive(Clone, Default)]
pub struct CollapsiblePaneOptions {
    /// 首次挂载且初始 `open == true` 时是否播放 `Appear`（220 ms `Decelerate`）入场动画。
    ///
    /// 默认 `false`：直接处于静息态，确保会话恢复或切换标签页时零帧就位不误播入场。
    pub appear_on_mount: bool,
    /// 完全折叠时的保留主轴尺寸（逻辑像素）。
    ///
    /// - `0.0`（默认）：完全收起，收敛后延迟卸载面板子树；
    /// - `> 0.0`：折叠为紧凑图标条，始终保持挂载并在 `[collapsed_extent, target_extent]` 之间平滑插值。
    pub collapsed_extent: f32,
    /// 可选单次收敛回调：仅在面板从活跃过渡抵达终态的精确收敛帧触发一次。
    pub on_settled: Option<CollapsiblePaneSettledCallback>,
}

impl fmt::Debug for CollapsiblePaneOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollapsiblePaneOptions")
            .field("appear_on_mount", &self.appear_on_mount)
            .field("collapsed_extent", &self.collapsed_extent)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl CollapsiblePaneOptions {
    /// 创建默认选项（`appear_on_mount = false`、`collapsed_extent = 0.0`、无回调）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置首次挂载展开时是否播放 `Appear` 入场动画。
    #[must_use]
    pub const fn with_appear_on_mount(mut self, appear_on_mount: bool) -> Self {
        self.appear_on_mount = appear_on_mount;
        self
    }

    /// 设置完全折叠时的保留主轴尺寸（逻辑像素；非有限值或负值归零）。
    #[must_use]
    pub fn with_collapsed_extent(mut self, collapsed_extent: f32) -> Self {
        self.collapsed_extent = sanitize_non_negative(collapsed_extent);
        self
    }

    /// 注册动画收敛事件回调（仅在活跃过渡抵达终态的精确收敛帧触发一次）。
    #[must_use]
    pub fn with_on_settled(mut self, callback: impl Fn(bool) + Send + Sync + 'static) -> Self {
        self.on_settled = Some(Arc::new(callback));
        self
    }
}

/// 非分栏可折叠侧栏（[`crate::ViewBuilder::collapsible_side_pane`]）的布局模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CollapsiblePaneMode {
    /// 推挤模式：作为常规流式子节点占据外层裁切槽位尺寸，平滑推挤同级主内容区。
    #[default]
    Push,
    /// 覆盖模式：绝对定位贴边裁切槽位覆盖在主内容区上方，不触发主内容区推挤重排。
    Overlay,
}

/// 可折叠分栏几何计算配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSplitConfig {
    /// 可折叠一侧（[`SplitSide::First`] = 左/上，[`SplitSide::Second`] = 右/下）。
    pub side: SplitSide,
    /// 完全折叠时的保留主轴尺寸（逻辑像素，`0.0` 表示全收起卸载，`> 0.0` 表示紧凑图标条）。
    pub collapsed_extent: f32,
}

impl Default for CollapsibleSplitConfig {
    fn default() -> Self {
        Self {
            side: SplitSide::First,
            collapsed_extent: 0.0,
        }
    }
}

impl CollapsibleSplitConfig {
    /// 构造指定折叠侧的默认配置（`collapsed_extent = 0.0`）。
    #[must_use]
    pub const fn new(side: SplitSide) -> Self {
        Self {
            side,
            collapsed_extent: 0.0,
        }
    }

    /// 设置完全折叠时的保留主轴尺寸（逻辑像素）。
    #[must_use]
    pub fn with_collapsed_extent(mut self, collapsed_extent: f32) -> Self {
        self.collapsed_extent = sanitize_non_negative(collapsed_extent);
        self
    }
}

/// 可折叠分栏在当前动画进度下的对称几何与视觉参数快照（逻辑像素）。
///
/// 同时供声明式 [`crate::ViewBuilder::collapsible_split_pane`] 与自绘宿主消费，
/// 确保 `SplitSide::First` 与 `SplitSide::Second` 在过渡态与展开静息态 `SplitPane` 几何
/// 1:1 衔接、零像素跳变。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSplitGeometry {
    /// 本分栏执行折叠的一侧。
    pub side: SplitSide,
    /// 可折叠一侧面板是否应挂载内容（仅在 `collapsed_extent == 0.0` 且收敛至 `0.0` 时为 `false`）。
    pub mount_collapsible: bool,
    /// 第一个面板是否应挂载内容。
    pub mount_first: bool,
    /// 第二个面板是否应挂载内容。
    pub mount_second: bool,
    /// 当前是否处于过渡动画态（需要走外层裁切槽位 + 内层定宽路径）。
    pub transitioning: bool,
    /// 当前归一化展开进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 可折叠面板在完全展开态（`progress == 1.0`）下的目标主轴尺寸（像素）。
    pub target_extent: f32,
    /// 完全折叠态保留的主轴尺寸（已钳制至 `[0.0, target_extent]`，像素）。
    pub collapsed_extent: f32,
    /// 外层裁切槽位当前主轴尺寸（`lerp(collapsed_extent, target_extent, progress)`，像素）。
    pub slot_extent: f32,
    /// 内层固定目标尺寸容器沿主轴的 GPU 位移（像素）。
    ///
    /// - `SplitSide::First` 且 `collapsed_extent == 0.0`：`-target_extent * (1.0 - progress)`，
    ///   使面板右/下缘紧贴分隔条滑入/滑出；
    /// - `SplitSide::Second` 或 `collapsed_extent > 0.0`：恒为 `0.0`，使内层紧贴分隔条或前缘零回流裁切展开。
    pub inner_axial_offset: f32,
    /// 过渡期内层面板轻度不透明度（全收起过渡期 `[0.65, 1.0]`；紧凑模式或静息态为 `1.0`）。
    pub pane_opacity: f32,
    /// 第一个面板矩形（`side == First` 时为外层裁切槽位，`side == Second` 时为 Push 主内容区）。
    pub first_slot_rect: Rect,
    /// 紧贴外层槽位边缘的分隔条矩形（展开静息态精确等于 `SplitLayout::gutter`）。
    pub gutter_rect: Rect,
    /// 第二个面板矩形（`side == First` 时为 Push 主内容区，`side == Second` 时为外层裁切槽位）。
    pub second_rect: Rect,
}

impl CollapsibleSplitGeometry {
    /// 返回可折叠一侧的槽位矩形。
    #[must_use]
    pub const fn collapsible_slot_rect(&self) -> Rect {
        match self.side {
            SplitSide::First => self.first_slot_rect,
            SplitSide::Second => self.second_rect,
        }
    }

    /// 返回被 Push 推挤的主内容区矩形。
    #[must_use]
    pub const fn main_rect(&self) -> Rect {
        match self.side {
            SplitSide::First => self.second_rect,
            SplitSide::Second => self.first_slot_rect,
        }
    }
}

/// 根据分栏描述符、当前有效展开比例、[`CollapsiblePaneAnimator`] 与 [`CollapsibleSplitConfig`]
/// 计算对称可折叠分栏几何快照。
///
/// - **全收起卸载（`collapsed_extent == 0.0 && !animator.should_mount_content()`）**：
///   `mount_collapsible = false`，主内容区占满整个 `desc.rect`，分隔条与折叠槽位归零；
/// - **展开静息态（`!animator.is_animating() && progress >= 1.0 - 1e-5`）**：
///   `transitioning = false`，`first_slot_rect`、`gutter_rect`、`second_rect` 与静态 `SplitPaneState::layout`
///   逐像素一致（无论 `First` 还是 `Second`）；
/// - **过渡期与紧凑折叠态**：
///   外层槽位主轴尺寸为 `collapsed_extent + (target_extent - collapsed_extent) * progress`，
///   内层保持 `target_extent` 定长避免内部文本/列表回流，`SplitSide::Second` 恒置 `inner_axial_offset = 0.0`
///   使内容左/上缘紧贴分隔条裁切展开。
#[must_use]
pub fn compute_collapsible_split_geometry(
    desc: &SplitPaneDesc,
    effective_ratio: f32,
    animator: &CollapsiblePaneAnimator,
    config: CollapsibleSplitConfig,
) -> CollapsibleSplitGeometry {
    let rect = desc.rect;
    let is_horizontal = desc.is_horizontal();
    let total_extent = if is_horizontal {
        rect.width().max(0.0)
    } else {
        rect.height().max(0.0)
    };
    let handle_size = if total_extent <= 0.0 {
        0.0
    } else {
        desc.handle_size.clamp(0.0, total_extent)
    };
    let available = (total_extent - handle_size).max(0.0);
    let ratio = desc.clamp_ratio(effective_ratio);
    let target_extent = match config.side {
        SplitSide::First => (available * ratio).max(0.0),
        SplitSide::Second => (available * (1.0 - ratio)).max(0.0),
    };
    let collapsed_extent = sanitize_non_negative(config.collapsed_extent).min(target_extent);
    let has_compact_collapsed = collapsed_extent > 0.0;
    let progress = animator.progress().clamp(0.0, 1.0);
    let mount_collapsible = has_compact_collapsed || animator.should_mount_content();

    if !mount_collapsible {
        let (first_slot_rect, gutter_rect, second_rect) = match config.side {
            SplitSide::First => {
                let zero = if is_horizontal {
                    Rect::new(rect.origin.x, rect.origin.y, 0.0, rect.height())
                } else {
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), 0.0)
                };
                (zero, zero, rect)
            }
            SplitSide::Second => {
                let zero = if is_horizontal {
                    Rect::new(rect.max().x, rect.origin.y, 0.0, rect.height())
                } else {
                    Rect::new(rect.origin.x, rect.max().y, rect.width(), 0.0)
                };
                (rect, zero, zero)
            }
        };
        let inner_axial_offset = match config.side {
            SplitSide::First => -target_extent,
            SplitSide::Second => 0.0,
        };
        return CollapsibleSplitGeometry {
            side: config.side,
            mount_collapsible: false,
            mount_first: config.side == SplitSide::Second,
            mount_second: config.side == SplitSide::First,
            transitioning: false,
            progress: 0.0,
            target_extent,
            collapsed_extent: 0.0,
            slot_extent: 0.0,
            inner_axial_offset,
            pane_opacity: TRANSITION_MIN_OPACITY,
            first_slot_rect,
            gutter_rect,
            second_rect,
        };
    }

    let settled_expanded = !animator.is_animating() && progress >= 1.0 - SETTLED_EPSILON;
    let settled_compact =
        has_compact_collapsed && !animator.is_animating() && progress <= SETTLED_EPSILON;
    let eff_progress = if settled_expanded {
        1.0
    } else if settled_compact {
        0.0
    } else {
        progress
    };
    let slot_extent = (collapsed_extent + (target_extent - collapsed_extent) * eff_progress)
        .clamp(collapsed_extent, target_extent);

    let inner_axial_offset = if settled_expanded || has_compact_collapsed {
        0.0
    } else {
        match config.side {
            SplitSide::First => -(target_extent - slot_extent),
            SplitSide::Second => 0.0,
        }
    };
    let pane_opacity = if settled_expanded || has_compact_collapsed {
        1.0
    } else {
        (TRANSITION_MIN_OPACITY + (1.0 - TRANSITION_MIN_OPACITY) * eff_progress).clamp(0.0, 1.0)
    };

    let main_extent = (total_extent - slot_extent - handle_size).max(0.0);
    let (first_slot_rect, gutter_rect, second_rect) = match config.side {
        SplitSide::First => {
            if is_horizontal {
                (
                    Rect::new(rect.origin.x, rect.origin.y, slot_extent, rect.height()),
                    Rect::new(
                        rect.origin.x + slot_extent,
                        rect.origin.y,
                        handle_size,
                        rect.height(),
                    ),
                    Rect::new(
                        rect.origin.x + slot_extent + handle_size,
                        rect.origin.y,
                        main_extent,
                        rect.height(),
                    ),
                )
            } else {
                (
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), slot_extent),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + slot_extent,
                        rect.width(),
                        handle_size,
                    ),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + slot_extent + handle_size,
                        rect.width(),
                        main_extent,
                    ),
                )
            }
        }
        SplitSide::Second => {
            if is_horizontal {
                (
                    Rect::new(rect.origin.x, rect.origin.y, main_extent, rect.height()),
                    Rect::new(
                        rect.origin.x + main_extent,
                        rect.origin.y,
                        handle_size,
                        rect.height(),
                    ),
                    Rect::new(
                        rect.origin.x + main_extent + handle_size,
                        rect.origin.y,
                        slot_extent,
                        rect.height(),
                    ),
                )
            } else {
                (
                    Rect::new(rect.origin.x, rect.origin.y, rect.width(), main_extent),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + main_extent,
                        rect.width(),
                        handle_size,
                    ),
                    Rect::new(
                        rect.origin.x,
                        rect.origin.y + main_extent + handle_size,
                        rect.width(),
                        slot_extent,
                    ),
                )
            }
        }
    };

    CollapsibleSplitGeometry {
        side: config.side,
        mount_collapsible: true,
        mount_first: true,
        mount_second: true,
        transitioning: !settled_expanded && !settled_compact,
        progress: eff_progress,
        target_extent,
        collapsed_extent,
        slot_extent,
        inner_axial_offset,
        pane_opacity,
        first_slot_rect,
        gutter_rect,
        second_rect,
    }
}

/// 非分栏可折叠侧栏在当前动画进度下的几何参数快照（逻辑像素）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSidePaneGeometry {
    /// 侧栏贴靠边缘。
    pub side: DrawerSide,
    /// 是否应挂载侧栏内容。
    pub mount_content: bool,
    /// 是否处于活跃过渡态。
    pub transitioning: bool,
    /// 归一化展开进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 完全展开时的目标主轴尺寸（像素）。
    pub target_extent: f32,
    /// 折叠态保留主轴尺寸（像素）。
    pub collapsed_extent: f32,
    /// 外层裁切槽位当前主轴尺寸（像素）。
    pub slot_extent: f32,
    /// 内层固定目标尺寸容器沿主轴的 GPU 位移（像素）。
    pub inner_axial_offset: f32,
    /// 面板不透明度（`[0.65, 1.0]`）。
    pub pane_opacity: f32,
}

/// 计算非分栏通用可折叠侧栏的当前帧几何参数。
#[must_use]
pub fn compute_collapsible_side_pane_geometry(
    side: DrawerSide,
    target_extent: f32,
    collapsed_extent: f32,
    animator: &CollapsiblePaneAnimator,
) -> CollapsibleSidePaneGeometry {
    let target_extent = sanitize_non_negative(target_extent);
    let collapsed_extent = sanitize_non_negative(collapsed_extent).min(target_extent);
    let has_compact_collapsed = collapsed_extent > 0.0;
    let progress = animator.progress().clamp(0.0, 1.0);
    let mount_content = has_compact_collapsed || animator.should_mount_content();

    if !mount_content {
        let inner_axial_offset = match side {
            DrawerSide::Left | DrawerSide::Top => -target_extent,
            DrawerSide::Right | DrawerSide::Bottom => 0.0,
        };
        return CollapsibleSidePaneGeometry {
            side,
            mount_content: false,
            transitioning: false,
            progress: 0.0,
            target_extent,
            collapsed_extent: 0.0,
            slot_extent: 0.0,
            inner_axial_offset,
            pane_opacity: TRANSITION_MIN_OPACITY,
        };
    }

    let settled_expanded = !animator.is_animating() && progress >= 1.0 - SETTLED_EPSILON;
    let settled_compact =
        has_compact_collapsed && !animator.is_animating() && progress <= SETTLED_EPSILON;
    let eff_progress = if settled_expanded {
        1.0
    } else if settled_compact {
        0.0
    } else {
        progress
    };
    let slot_extent = (collapsed_extent + (target_extent - collapsed_extent) * eff_progress)
        .clamp(collapsed_extent, target_extent);
    let inner_axial_offset = if settled_expanded || has_compact_collapsed {
        0.0
    } else {
        match side {
            DrawerSide::Left | DrawerSide::Top => -(target_extent - slot_extent),
            DrawerSide::Right | DrawerSide::Bottom => 0.0,
        }
    };
    let pane_opacity = if settled_expanded || has_compact_collapsed {
        1.0
    } else {
        (TRANSITION_MIN_OPACITY + (1.0 - TRANSITION_MIN_OPACITY) * eff_progress).clamp(0.0, 1.0)
    };

    CollapsibleSidePaneGeometry {
        side,
        mount_content: true,
        transitioning: !settled_expanded && !settled_compact,
        progress: eff_progress,
        target_extent,
        collapsed_extent,
        slot_extent,
        inner_axial_offset,
        pane_opacity,
    }
}

/// 单帧步进 [`CollapsiblePaneRuntimeState`] 的结果快照。
pub struct CollapsiblePaneStepOutcome {
    /// 本帧是否产生可见几何变化（含精确收敛帧）。
    pub changed: bool,
    /// 收敛后是否仍需后续帧继续步进。
    pub still_animating: bool,
    /// 若本帧为精确收敛帧，携带终态 `open` 与待触发的收敛回调。
    pub settled: Option<(bool, Option<CollapsiblePaneSettledCallback>)>,
}

/// 由 [`crate::WidgetStateStore`] 与 [`crate::AppRuntime`] 全自动托管的可折叠面板运行态。
///
/// 零持久化纯内存瞬态（遵循 ADR-0048 / ADR-0107 / ADR-0110）：
/// - 首次挂载按 `options.appear_on_mount` 决定是否触发 220 ms `Appear`，否则静息直达；
/// - 声明态 `open: bool` 翻转时自动触发 180 ms `Expand` 或 160 ms `Collapse`（支持中途反相等比缩放）；
/// - `AppRuntime` 自动按 [`MotionPolicy`]（[`MotionCategory::Movement`]）步进、在 `ScopedFreeze` 切离后台时
///   自动吸附终态、并在指针拖拽分隔条时即时抢占。
#[derive(Default)]
pub struct CollapsiblePaneRuntimeState {
    animator: CollapsiblePaneAnimator,
    last_open: Option<bool>,
    collapsed_extent: f32,
    on_settled: Option<CollapsiblePaneSettledCallback>,
    just_settled: bool,
}

impl fmt::Debug for CollapsiblePaneRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CollapsiblePaneRuntimeState")
            .field("animator", &self.animator)
            .field("last_open", &self.last_open)
            .field("collapsed_extent", &self.collapsed_extent)
            .field("just_settled", &self.just_settled)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl CollapsiblePaneRuntimeState {
    /// 根据声明式 `open` 与 [`CollapsiblePaneOptions`] 同步运行态。
    ///
    /// 若 `MotionPolicy` 要求 0ms 瞬切且本次同步触发了状态切换，则返回需立即触发的收敛回调与终态 `open`。
    pub fn sync_declarative(
        &mut self,
        open: bool,
        options: &CollapsiblePaneOptions,
        policy: MotionPolicy,
    ) -> Option<(bool, CollapsiblePaneSettledCallback)> {
        self.collapsed_extent = sanitize_non_negative(options.collapsed_extent);
        self.on_settled = options.on_settled.clone();
        self.just_settled = false;

        let should_snap = policy.should_snap_for(MotionCategory::Movement, false);

        match self.last_open {
            None => {
                self.last_open = Some(open);
                if open && options.appear_on_mount {
                    if should_snap {
                        self.animator = CollapsiblePaneAnimator::settled(1.0);
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (true, cb));
                    }
                    self.animator = CollapsiblePaneAnimator::settled(0.0);
                    self.animator.appear();
                } else {
                    self.animator = CollapsiblePaneAnimator::settled(if open { 1.0 } else { 0.0 });
                }
                None
            }
            Some(prev_open) if prev_open != open => {
                self.last_open = Some(open);
                if should_snap {
                    self.animator.snap_to(if open { 1.0 } else { 0.0 });
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (open, cb));
                }
                self.animator.set_expanded(open);
                None
            }
            Some(_) => {
                if self.animator.is_animating() && should_snap {
                    let target_open = self.animator.is_expanded_target();
                    self.animator.snap_to(if target_open { 1.0 } else { 0.0 });
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (target_open, cb));
                }
                None
            }
        }
    }

    /// 在 `AppRuntime` 帧循环中推进 `dt` 秒。
    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> CollapsiblePaneStepOutcome {
        let was_animating = self.animator.is_animating();
        if !was_animating {
            self.just_settled = false;
            return CollapsiblePaneStepOutcome {
                changed: false,
                still_animating: false,
                settled: None,
            };
        }

        let changed = self.animator.step(dt, policy);
        let still_animating = self.animator.is_animating();
        let settled = if changed && !still_animating {
            self.just_settled = true;
            let target_open = self.animator.is_expanded_target();
            Some((target_open, self.on_settled.clone()))
        } else {
            self.just_settled = false;
            None
        };

        CollapsiblePaneStepOutcome {
            changed,
            still_animating,
            settled,
        }
    }

    /// 供 `ScopedFreeze` 后台切页调用：立即吸附至当前目标终态，防止后台页空转。
    pub fn snap_to_target(&mut self) -> bool {
        if !self.animator.is_animating() {
            return false;
        }
        let target = self.animator.target();
        self.animator.snap_to(target);
        self.just_settled = false;
        true
    }

    /// 供运行时分隔条拖拽抢占调用：若当前处于过渡态，立即吸附至 `1.0` 展开终态并返回 `true`。
    pub fn preempt_to_expanded(&mut self) -> bool {
        let progress = self.animator.progress();
        let in_transition = self.animator.is_animating()
            || (progress > SETTLED_EPSILON && progress < 1.0 - SETTLED_EPSILON);
        if !in_transition {
            return false;
        }
        self.animator.snap_to(1.0);
        self.last_open = Some(true);
        self.just_settled = false;
        true
    }

    /// 只读访问底层纯值动画状态机。
    #[must_use]
    pub const fn animator(&self) -> &CollapsiblePaneAnimator {
        &self.animator
    }

    /// 当前是否处于活跃展开/折叠/入场过渡中。
    #[must_use]
    pub const fn is_transitioning(&self) -> bool {
        self.animator.is_animating()
    }

    /// 返回当前归一化展开进度（`0.0..=1.0`）。
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.animator.progress()
    }

    /// 最近一次同步或步进是否刚好抵达终态。
    #[must_use]
    pub const fn just_settled(&self) -> bool {
        self.just_settled
    }
}

/// 在 `AppEvent::FrameTick` 中统一推进 [`TreeViewState`] 的箭头旋转、子树展开/折叠过渡与节点级加载门控，
/// 并按 ADR-0107 / ADR-0115 返回精确脏标。
///
/// - 活跃期及精确收敛帧仅返回 `DirtyFlags::PAINT`（绝不触发布局重算）；
/// - `PendingDelay` 静默等待期与收敛帧之后的静息帧严格返回 `DirtyFlags::NONE`，
///   离散唤醒时间由 [`TreeViewState::next_discrete_wake_ms`] 暴露，保障 0-FPS 零空转。
#[must_use]
pub fn step_tree_view_animations_dirty(
    state: &mut TreeViewState,
    dt: f32,
    policy: MotionPolicy,
) -> DirtyFlags {
    if state.step_animations(dt, policy) {
        DirtyFlags::PAINT
    } else {
        DirtyFlags::NONE
    }
}

#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horiz_desc() -> SplitPaneDesc {
        SplitPaneDesc::horizontal(Rect::new(0.0, 0.0, 1000.0, 600.0))
            .with_handle(6.0)
            .with_ratio_bounds(0.15, 0.85)
    }

    fn vert_desc() -> SplitPaneDesc {
        SplitPaneDesc::vertical(Rect::new(0.0, 0.0, 800.0, 600.0))
            .with_handle(6.0)
            .with_ratio_bounds(0.15, 0.85)
    }

    #[test]
    fn symmetric_second_side_horizontal_hugs_divider_with_zero_offset_and_zero_jump() {
        let desc = horiz_desc();
        let ratio = 0.70; // First = 70% (695.8), Second = 30% (298.2)
        let available = 1000.0 - 6.0;
        let expected_second = available * (1.0 - ratio);
        let cfg = CollapsibleSplitConfig::new(SplitSide::Second);

        // 1. 折叠终态：Second 未挂载，First 占满 1000px。
        let collapsed = CollapsiblePaneAnimator::settled(0.0);
        let g0 = compute_collapsible_split_geometry(&desc, ratio, &collapsed, cfg);
        assert!(!g0.mount_collapsible);
        assert!(g0.mount_first);
        assert!(!g0.mount_second);
        assert!(!g0.transitioning);
        assert!((g0.first_slot_rect.width() - 1000.0).abs() < 1e-3);
        assert!((g0.second_rect.width() - 0.0).abs() < 1e-3);

        // 2. 过渡中途：Second 内层定宽、inner_axial_offset 恒为 0.0，分隔条紧贴 Second 左缘。
        let mut mid = CollapsiblePaneAnimator::settled(0.0);
        mid.expand();
        let _ = mid.step(0.09, MotionPolicy::default());
        let gm = compute_collapsible_split_geometry(&desc, ratio, &mid, cfg);
        assert!(gm.mount_collapsible && gm.mount_first && gm.mount_second);
        assert!(gm.transitioning);
        assert_eq!(gm.inner_axial_offset, 0.0);
        assert!((gm.target_extent - expected_second).abs() < 1e-3);
        assert!((gm.slot_extent - expected_second * gm.progress).abs() < 1e-3);
        assert!((gm.second_rect.width() - gm.slot_extent).abs() < 1e-3);
        assert!((gm.gutter_rect.max().x - gm.second_rect.origin.x).abs() < 1e-3);
        assert!((gm.first_slot_rect.max().x - gm.gutter_rect.origin.x).abs() < 1e-3);
        assert!(
            (gm.first_slot_rect.width() + gm.gutter_rect.width() + gm.second_rect.width() - 1000.0)
                .abs()
                < 1e-3
        );

        // 3. 展开终态：与静态 SplitPane 1:1 零像素跳变。
        let expanded = CollapsiblePaneAnimator::settled(1.0);
        let g1 = compute_collapsible_split_geometry(&desc, ratio, &expanded, cfg);
        assert!(!g1.transitioning);
        assert_eq!(g1.inner_axial_offset, 0.0);
        assert_eq!(g1.pane_opacity, 1.0);
        assert!((g1.first_slot_rect.width() - available * ratio).abs() < 1e-3);
        assert!((g1.gutter_rect.origin.x - available * ratio).abs() < 1e-3);
        assert!((g1.second_rect.width() - expected_second).abs() < 1e-3);
    }

    #[test]
    fn symmetric_vertical_first_and_second_and_compact_collapsed_extent() {
        let desc = vert_desc();
        let ratio = 0.75; // Bottom = 25% of 594 = 148.5
        let cfg = CollapsibleSplitConfig::new(SplitSide::Second).with_collapsed_extent(48.0);

        let collapsed = CollapsiblePaneAnimator::settled(0.0);
        let g0 = compute_collapsible_split_geometry(&desc, ratio, &collapsed, cfg);
        assert!(g0.mount_collapsible);
        assert!(g0.mount_second);
        assert!(!g0.transitioning);
        assert_eq!(g0.inner_axial_offset, 0.0);
        assert_eq!(g0.pane_opacity, 1.0);
        assert!((g0.slot_extent - 48.0).abs() < 1e-3);
        assert!((g0.second_rect.height() - 48.0).abs() < 1e-3);
        assert!((g0.first_slot_rect.height() - (600.0 - 6.0 - 48.0)).abs() < 1e-3);

        // First 侧紧凑模式同样保持 inner_axial_offset == 0.0 与 pane_opacity == 1.0
        let first_cfg = CollapsibleSplitConfig::new(SplitSide::First).with_collapsed_extent(48.0);
        let mut anim = CollapsiblePaneAnimator::settled(0.0);
        anim.expand();
        let _ = anim.step(0.09, MotionPolicy::default());
        let gm = compute_collapsible_split_geometry(&desc, 0.35, &anim, first_cfg);
        assert!(gm.transitioning);
        assert!(gm.slot_extent > 48.0 && gm.slot_extent < gm.target_extent);
        assert_eq!(gm.inner_axial_offset, 0.0);
        assert_eq!(gm.pane_opacity, 1.0);
    }

    #[test]
    fn runtime_state_handles_appear_toggle_snap_and_preempt() {
        let mut rt_state = CollapsiblePaneRuntimeState::default();
        let policy = MotionPolicy::default();

        // 首次挂载 appear_on_mount = true 触发 Appear。
        let opts = CollapsiblePaneOptions::new().with_appear_on_mount(true);
        assert!(rt_state.sync_declarative(true, &opts, policy).is_none());
        assert!(rt_state.is_transitioning());

        // 后台切页 ScopedFreeze 吸附至终态 1.0。
        assert!(rt_state.snap_to_target());
        assert!(!rt_state.is_transitioning());
        assert!((rt_state.progress() - 1.0).abs() < 1e-6);

        // 切换折叠再拖拽抢占至 1.0。
        assert!(rt_state.sync_declarative(false, &opts, policy).is_none());
        assert!(rt_state.is_transitioning());
        let step1 = rt_state.step(0.06, policy);
        assert!(step1.changed && step1.still_animating);
        assert!(rt_state.preempt_to_expanded());
        assert!(!rt_state.is_transitioning());
        assert!((rt_state.progress() - 1.0).abs() < 1e-6);
    }
}
