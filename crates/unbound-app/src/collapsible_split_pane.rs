//! 通用可折叠分栏过渡容器辅助原语与帧步进保活协议。
//!
//! 遵循 Spec #1421、ADR-0037 与 ADR-0107：
//! - 过渡期（`0.0 < progress < 1.0`）绕过 `SplitPane` 的 `min_first` / `min_ratio` 双重钳制，
//!   采用“外层裁切槽位（`target_extent * progress` + `NodeFlags::CLIP`）+ 内层固定目标尺寸
//!   （`Dim::px(target_extent)`）+ GPU 轴向位移 `-target_extent * (1.0 - progress)` + 轻度透明度过渡”，
//!   主内容区采用 Push 推挤模式且分隔条紧贴外层槽位边缘移动；
//! - 收敛至 `1.0` 与静态可拖拽 `SplitPane` 几何 1:1 衔接零像素跳变；
//! - 收敛至 `0.0` 时 `mount_first == false`，允许调用方延迟卸载面板内容；
//! - 提供 `step_collapsible_pane_dirty`、`step_tree_view_chevron_dirty` 与
//!   `preempt_collapsible_pane_on_pointer_down`，保障 ADR-0107 精确收敛帧与静息 0 唤醒。

use unbound_anim::{CollapsiblePaneAnimator, MotionPolicy};
use unbound_input::PointerButton;
use unbound_math::Rect;
use unbound_widgets::{SplitPaneDesc, TreeViewState};

use crate::{AppEvent, DirtyFlags};

/// 分栏第一个面板（或过渡期外层裁切槽位）节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_FIRST_KEY_MASK: u64 = 0x5350_4C54_5F31u64;

/// 分栏分隔条占位节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_SPACER_KEY_MASK: u64 = 0x5350_4C54_5F47u64;

/// 分栏第二个面板（主内容区）节点键掩码（与 `ViewBuilder::split_pane_with` 保持一致）。
const SPLIT_SECOND_KEY_MASK: u64 = 0x5350_4C54_5F32u64;

/// 可折叠分栏过渡期内层固定目标尺寸容器节点键掩码。
const SPLIT_INNER_KEY_MASK: u64 = 0x5350_4C54_5F49u64;

/// 过渡期起始轻度不透明度下限（与展开态 `1.0` 平滑插值，避免彻底消失或突兀闪烁）。
const TRANSITION_MIN_OPACITY: f32 = 0.65;

/// 判定已到达展开静息态的进度容差。
const EXPANDED_EPSILON: f32 = 1e-5;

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

/// 派生可折叠分栏第二个面板（主内容区）节点键。
#[must_use]
pub const fn collapsible_split_second_key(key: u64) -> u64 {
    key ^ SPLIT_SECOND_KEY_MASK
}

/// 派生可折叠分栏过渡期内层固定目标尺寸容器节点键。
#[must_use]
pub const fn collapsible_split_inner_key(key: u64) -> u64 {
    key ^ SPLIT_INNER_KEY_MASK
}

/// 可折叠分栏在当前动画进度下的几何与视觉参数快照（逻辑像素）。
///
/// 同时供声明式 [`crate::ViewBuilder::collapsible_split_pane_with`] 与自绘宿主消费，
/// 确保过渡态与展开静息态 `SplitPane` 几何 1:1 衔接、零像素跳变。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapsibleSplitGeometry {
    /// 宿主是否应挂载第一个面板子树（仅在收敛至 `0.0` 折叠态时为 `false`）。
    pub mount_first: bool,
    /// 当前是否处于过渡动画态（需要走裁切槽位 + 内层定宽 + GPU 轴向位移路径）。
    pub transitioning: bool,
    /// 当前归一化展开进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 第一个面板在完全展开态（`progress == 1.0`）下的目标主轴尺寸（像素）。
    pub target_extent: f32,
    /// 外层裁切槽位当前主轴尺寸（`target_extent * progress`，像素）。
    pub slot_extent: f32,
    /// 内层固定目标尺寸容器沿主轴的 GPU 位移（`-target_extent * (1.0 - progress)`，像素）。
    pub inner_axial_offset: f32,
    /// 过渡期内层面板轻度不透明度（`[0.65, 1.0]`，静息展开态为 `1.0`）。
    pub pane_opacity: f32,
    /// 外层裁切槽位矩形（展开静息态精确等于 `SplitLayout::first`）。
    pub first_slot_rect: Rect,
    /// 紧贴外层槽位边缘的分隔条矩形（展开静息态精确等于 `SplitLayout::gutter`）。
    pub gutter_rect: Rect,
    /// Push 模式推挤后的主内容区矩形（折叠静息态占满 `desc.rect`）。
    pub second_rect: Rect,
}

/// 根据分栏描述符、当前有效展开比例与 [`CollapsiblePaneAnimator`] 计算可折叠分栏几何快照。
///
/// - 收敛至 `0.0`（`!animator.should_mount_content()`）：`mount_first = false`，`second_rect = desc.rect`；
/// - 收敛至 `1.0`（`!animator.is_animating() && progress >= 1.0 - 1e-5`）：`transitioning = false`，
///   `first_slot_rect`、`gutter_rect`、`second_rect` 与静态 `SplitPaneState::layout` 逐像素一致；
/// - 过渡期间：外层槽位宽/高为 `target_extent * progress`，内层保持 `target_extent` 定长并施加
///   `-target_extent * (1.0 - progress)` 轴向位移与轻度透明度，主内容区按 Push 模式紧随分隔条推挤。
#[must_use]
pub fn compute_collapsible_split_geometry(
    desc: &SplitPaneDesc,
    effective_ratio: f32,
    animator: &CollapsiblePaneAnimator,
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
    let target_extent = (available * ratio).max(0.0);
    let progress = animator.progress().clamp(0.0, 1.0);
    let mount_first = animator.should_mount_content();

    if !mount_first {
        let zero_rect = if is_horizontal {
            Rect::new(rect.origin.x, rect.origin.y, 0.0, rect.height())
        } else {
            Rect::new(rect.origin.x, rect.origin.y, rect.width(), 0.0)
        };
        return CollapsibleSplitGeometry {
            mount_first: false,
            transitioning: false,
            progress: 0.0,
            target_extent,
            slot_extent: 0.0,
            inner_axial_offset: -target_extent,
            pane_opacity: TRANSITION_MIN_OPACITY,
            first_slot_rect: zero_rect,
            gutter_rect: zero_rect,
            second_rect: rect,
        };
    }

    let settled_expanded = !animator.is_animating() && progress >= 1.0 - EXPANDED_EPSILON;
    let eff_progress = if settled_expanded { 1.0 } else { progress };
    let slot_extent = (target_extent * eff_progress).clamp(0.0, target_extent);
    let inner_axial_offset = if settled_expanded {
        0.0
    } else {
        -target_extent * (1.0 - eff_progress)
    };
    let pane_opacity = if settled_expanded {
        1.0
    } else {
        (TRANSITION_MIN_OPACITY + (1.0 - TRANSITION_MIN_OPACITY) * eff_progress).clamp(0.0, 1.0)
    };
    let second_extent = (total_extent - slot_extent - handle_size).max(0.0);

    let (first_slot_rect, gutter_rect, second_rect) = if is_horizontal {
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
                second_extent,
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
                second_extent,
            ),
        )
    };

    CollapsibleSplitGeometry {
        mount_first: true,
        transitioning: !settled_expanded,
        progress: eff_progress,
        target_extent,
        slot_extent,
        inner_axial_offset,
        pane_opacity,
        first_slot_rect,
        gutter_rect,
        second_rect,
    }
}

/// 在 `AppEvent::FrameTick` 中推进 [`CollapsiblePaneAnimator`] 并按 ADR-0107 返回精确脏标。
///
/// - 过渡活跃期及精确收敛帧（含 `reduced_motion` 瞬切帧）返回 `DirtyFlags::PAINT | DirtyFlags::LAYOUT`；
/// - 收敛帧之后的静息帧严格返回 `DirtyFlags::NONE`，保障零空转。
#[must_use]
pub fn step_collapsible_pane_dirty(
    animator: &mut CollapsiblePaneAnimator,
    dt: f32,
    policy: MotionPolicy,
) -> DirtyFlags {
    if animator.step(dt, policy) {
        DirtyFlags::PAINT | DirtyFlags::LAYOUT
    } else {
        DirtyFlags::NONE
    }
}

/// 在 `AppEvent::FrameTick` 中推进 [`TreeViewState`] 的箭头旋转过渡并按 ADR-0107 返回精确脏标。
///
/// - 箭头旋转为纯视觉原语变换，活跃期及精确收敛帧仅返回 `DirtyFlags::PAINT`（绝不触发布局重算）；
/// - 收敛帧之后的静息帧严格返回 `DirtyFlags::NONE`，保障零唤醒。
#[must_use]
pub fn step_tree_view_chevron_dirty(
    state: &mut TreeViewState,
    dt: f32,
    policy: MotionPolicy,
) -> DirtyFlags {
    if state.step_chevron_animations(dt, policy) {
        DirtyFlags::PAINT
    } else {
        DirtyFlags::NONE
    }
}

/// 在 `Application::reduce` 中处理分栏过渡期的分隔条拖拽抢占。
///
/// 当用户在面板过渡期间（`animator.is_animating()` 或 `0.0 < progress < 1.0`）左键按下分栏自身或
/// 分隔条节点时，立即调用 `animator.snap_to(1.0)` 吸附至展开终态，并返回
/// `DirtyFlags::PAINT | DirtyFlags::LAYOUT` 以便与 `SplitPaneState` 拖拽无缝衔接；其余事件返回
/// `DirtyFlags::NONE`。
///
/// # 嵌套 `key_scope` 注意事项
///
/// 本函数直接将 `event.target` 与传入的 `split_key` 及 `collapsible_split_spacer_key(split_key)`
/// 比对。若分栏构建于非根 `key_scope` 下，`ViewBuilder::collapsible_split_pane_with` 会将节点键
/// 作用域化为 `effective_key`，调用方需传入作用域化后的 scoped key；在嵌套 `key_scope` 场景下，
/// 更推荐优先使用 `SplitPane::on_drag_start` 回调直接触发 `animator.snap_to(1.0)`。
#[must_use]
pub fn preempt_collapsible_pane_on_pointer_down(
    split_key: u64,
    event: &AppEvent,
    animator: &mut CollapsiblePaneAnimator,
) -> DirtyFlags {
    let progress = animator.progress();
    let in_transition =
        animator.is_animating() || (progress > 0.0 && progress < 1.0 - EXPANDED_EPSILON);
    if !in_transition {
        return DirtyFlags::NONE;
    }
    let spacer_key = collapsible_split_spacer_key(split_key);
    if let AppEvent::PointerDown {
        target: Some(target),
        button: PointerButton::Left,
        ..
    } = event
        && (*target == split_key || *target == spacer_key)
    {
        animator.snap_to(1.0);
        return DirtyFlags::PAINT | DirtyFlags::LAYOUT;
    }
    DirtyFlags::NONE
}
