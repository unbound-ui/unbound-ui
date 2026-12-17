//! 通用拖拽排序状态机、落点分区计算与滚动边缘自动滚动计算。
//!
//! 本模块保持零渲染与零持久化依赖，统一由 [`DragGuardSession`]（`DragGuardProfile::LayoutReorder`）
//! 驱动纯几何与防误触交互状态转换：
//! - `6.0dp` 起拖阈值 + `120ms` 意图武装 + `14.0dp` 原点取消；
//! - `25% / 50% / 25%` 落点分区（插前 / 拖入组内 / 插后）；
//! - `24dp` 滚动容器首尾热点区平滑边缘自动滚动速率计算；
//! - `Esc` 取消回滚并与进程级 [`DragSessionArbitrator`]（`ActiveDragKind::ItemReorder`）原子同步。

use unbound_math::{Rect, Vec2};
use unbound_workspace::{
    DEFAULT_GUARD_REORDER_DRAG_START_DP, DragGuardCancelReason, DragGuardConfig, DragGuardPhase,
    DragGuardProfile, DragGuardSession, DragGuardVisualState, DragSessionArbitrator, DropEffect,
    DropResponse, DropSafetyClass, DropTargetId,
};

/// 指针拖拽激活阈值（逻辑像素，dp），单一真相源对齐 `DragGuardProfile::LayoutReorder`。
pub const REORDER_DRAG_THRESHOLD_DP: f32 = DEFAULT_GUARD_REORDER_DRAG_START_DP as f32;

/// 悬停可折叠分组时顶部“插前”分区占比（`0.0..0.25`）。
pub const REORDER_DROP_BEFORE_RATIO: f32 = 0.25;

/// 悬停可折叠分组时底部“插后”分区起始占比（`0.75..=1.0`）。
pub const REORDER_DROP_AFTER_RATIO: f32 = 0.75;

/// 拖拽指针触发边缘自动滚动的首尾热点区宽度/高度（逻辑像素，dp）。
pub const REORDER_AUTO_SCROLL_EDGE_DP: f32 = 24.0;

/// 边缘自动滚动默认最大速率（逻辑像素/秒）。
pub const REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC: f32 = 360.0;

/// 拖拽 Preview 态插入指示线默认厚度（逻辑像素，dp）。
pub const REORDER_INSERTION_LINE_THICKNESS_DP: f32 = 2.0;

/// 排序容器主轴方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReorderAxis {
    /// 垂直列表/侧边栏（如 `NavigationView`、`Settings` 侧边栏、`ListBox`）。
    #[default]
    Vertical,
    /// 水平栏位（如 `Top` 模式导航栏、`ColumnHeaderBar`、`Toolbar`）。
    Horizontal,
}

/// 键盘无障碍重排移动方向（对应 `REORDER_MOVE_{UP,DOWN,TOP,BOTTOM}`）。
///
/// 水平控件将左/右/首/尾同步映射至 `Up` / `Down` / `Top` / `Bottom`。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReorderMoveDirection {
    /// 向主轴前一位移动（垂直向上 / 水平向左）。
    Up,
    /// 向主轴后一位移动（垂直向下 / 水平向右）。
    Down,
    /// 直接移动至当前容器首位。
    Top,
    /// 直接移动至当前容器末尾。
    Bottom,
}

/// 层级排序落点相对目标节点的位置分区。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DropPlacement {
    /// 插入到目标节点之前（前 `25%` 区域，或不可成组目标的前 `50%`）。
    Before,
    /// 拖入目标分组内部（可折叠分组中间 `50%` 区域）。
    IntoGroup,
    /// 插入到目标节点之后（后 `25%` 区域，或不可成组目标的后 `50%`）。
    After,
}

/// 一维排序落点位置（无分组概念）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinearDropPosition {
    /// 插入到目标节点之前。
    Before,
    /// 插入到目标节点之后。
    After,
}

/// 拖拽 Preview 态下解析出的当前投放目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderDropTarget {
    /// 目标节点稳定键。
    pub target_id: String,
    /// 相对目标节点的落点分区。
    pub placement: DropPlacement,
}

impl ReorderDropTarget {
    /// 构造指定目标节点与落点分区的投放描述。
    #[must_use]
    pub fn new(target_id: impl Into<String>, placement: DropPlacement) -> Self {
        Self {
            target_id: target_id.into(),
            placement,
        }
    }
}

/// 指针拖拽状态机当前阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DragPhase {
    /// 空闲态，无候选或活跃拖拽。
    #[default]
    Idle,
    /// 已按下但位移尚未达到阈值，松手时应按普通点击处理。
    Pending,
    /// 位移已达阈值，处于 Preview 拖拽态（仅瞬态预览，未提交持久化）。
    Dragging,
}

/// 指针移动后状态机返回的推进结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DragUpdate {
    /// 当前无活跃会话。
    Idle,
    /// 仍处于阈值之内，未进入拖拽态。
    Pending,
    /// 本帧刚跨越阈值，首次切入拖拽 Preview 态。
    StartedDragging,
    /// 持续处于拖拽 Preview 态。
    Dragging,
}

/// 指针抬起时状态机返回的终态仲裁结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragFinish {
    /// 当前无活跃会话。
    None,
    /// 指针位移未达阈值，应按普通点击激活条目（避免误切页）。
    Click {
        /// 被点击的条目稳定键。
        item_id: String,
    },
    /// 指针已进入拖拽态并松手，若 `target` 为 `Some` 则提交排序并置脏标。
    Drop {
        /// 被拖拽的源节点稳定键。
        source_id: String,
        /// 最终投放目标（悬停空白或无效落点时为 `None`）。
        target: Option<ReorderDropTarget>,
    },
}

/// 跨控件共享的唯一瞬态拖拽重排会话状态机（Preview 与 Commit 严格隔离）。
///
/// 底层统一由 [`DragGuardSession`]（[`DragGuardProfile::LayoutReorder`]）驱动，
/// 提供 `6.0dp` 起拖消歧、`120ms` 意图武装、`14.0dp` 原点取消与 `Esc` 原子回滚。
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderDragSession {
    phase: DragPhase,
    source_id: Option<String>,
    press_origin: Vec2,
    current_pointer: Vec2,
    axis: ReorderAxis,
    drop_target: Option<ReorderDropTarget>,
    guard: DragGuardSession,
    last_cancel_reason: Option<DragGuardCancelReason>,
    drop_commit_revision: u64,
}

impl Default for ReorderDragSession {
    fn default() -> Self {
        Self::new(ReorderAxis::Vertical)
    }
}

impl ReorderDragSession {
    /// 使用默认 `LayoutReorder` 守卫配置（`6.0dp` 起拖）创建拖拽会话状态机。
    #[must_use]
    pub const fn new(axis: ReorderAxis) -> Self {
        Self {
            phase: DragPhase::Idle,
            source_id: None,
            press_origin: Vec2::new(0.0, 0.0),
            current_pointer: Vec2::new(0.0, 0.0),
            axis,
            drop_target: None,
            guard: DragGuardSession::new(),
            last_cancel_reason: None,
            drop_commit_revision: 0,
        }
    }

    /// 使用自定义拖拽阈值创建会话状态机（自动经 [`DragGuardConfig`] 安全下限钳制 `>= 5.0dp`）。
    #[must_use]
    pub fn with_threshold(axis: ReorderAxis, threshold_dp: f32) -> Self {
        let config = DragGuardConfig::default().with_reorder_drag_start_dp(f64::from(threshold_dp));
        Self::with_guard_config(axis, config)
    }

    /// 使用指定 [`DragGuardConfig`] 创建拖拽重排会话状态机。
    #[must_use]
    pub fn with_guard_config(axis: ReorderAxis, config: DragGuardConfig) -> Self {
        Self {
            guard: DragGuardSession::with_config(config.sanitized()),
            ..Self::new(axis)
        }
    }

    /// 返回底层 [`DragGuardSession`] 只读引用。
    #[must_use]
    pub const fn guard_session(&self) -> &DragGuardSession {
        &self.guard
    }

    /// 返回当前时刻投射给 HUD 的守卫视觉状态。
    #[must_use]
    pub fn guard_visual_state(&self, now_ms: u64) -> Option<DragGuardVisualState> {
        self.guard.visual_state(now_ms)
    }

    /// 返回最近一次被守卫拦截或取消的原因。
    #[must_use]
    pub const fn last_cancel_reason(&self) -> Option<DragGuardCancelReason> {
        self.last_cancel_reason
    }

    /// 返回当前排序主轴。
    #[must_use]
    pub const fn axis(&self) -> ReorderAxis {
        self.axis
    }

    /// 返回当前拖拽阈值（dp）。
    #[must_use]
    pub const fn threshold_dp(&self) -> f32 {
        self.guard.config().reorder_drag_start_dp() as f32
    }

    /// 返回当前所处拖拽阶段。
    #[must_use]
    pub const fn phase(&self) -> DragPhase {
        self.phase
    }

    /// 是否处于拖拽 Preview 态。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        matches!(self.phase, DragPhase::Dragging)
    }

    /// 是否处于待激活点击/拖拽仲裁态。
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        matches!(self.phase, DragPhase::Pending)
    }

    /// 返回当前候选或正在拖拽的源节点 ID。
    #[must_use]
    pub fn source_id(&self) -> Option<&str> {
        self.source_id.as_deref()
    }

    /// 返回按下起点坐标。
    #[must_use]
    pub const fn press_origin(&self) -> Vec2 {
        self.press_origin
    }

    /// 返回最新指针坐标。
    #[must_use]
    pub const fn current_pointer(&self) -> Vec2 {
        self.current_pointer
    }

    /// 返回当前 Preview 投放目标。
    #[must_use]
    pub const fn drop_target(&self) -> Option<&ReorderDropTarget> {
        self.drop_target.as_ref()
    }

    /// 在 `pointer_down` 时登记候选拖拽起点并启动 `LayoutReorder` 守卫（`now_ms = 0` 兼容入口）。
    pub fn begin_press(&mut self, source_id: impl Into<String>, pointer: Vec2) {
        self.begin_press_at(source_id, pointer, 0);
    }

    /// 在 `pointer_down` 时以显式单调时间戳 `now_ms` 启动 `LayoutReorder` 守卫会话。
    pub fn begin_press_at(&mut self, source_id: impl Into<String>, pointer: Vec2, now_ms: u64) {
        self.phase = DragPhase::Pending;
        self.source_id = Some(source_id.into());
        self.press_origin = pointer;
        self.current_pointer = pointer;
        self.drop_target = None;
        self.last_cancel_reason = None;
        let _ = self.guard.begin_pointer_down(
            DragGuardProfile::LayoutReorder,
            [f64::from(pointer.x), f64::from(pointer.y)],
            now_ms,
            1,
            None,
            None,
        );
    }

    /// 在 `pointer_move` 时更新指针位置并检查是否跨越 `LayoutReorder` 起拖阈值（`now_ms = 0` 兼容入口）。
    pub fn update_pointer(&mut self, pointer: Vec2) -> DragUpdate {
        self.update_pointer_at(pointer, 0)
    }

    /// 在 `pointer_move` 时以显式单调时间戳 `now_ms` 推进守卫状态机。
    pub fn update_pointer_at(&mut self, pointer: Vec2, now_ms: u64) -> DragUpdate {
        if self.phase == DragPhase::Idle {
            return DragUpdate::Idle;
        }
        self.current_pointer = pointer;
        let guard_phase = self
            .guard
            .on_pointer_move([f64::from(pointer.x), f64::from(pointer.y)], now_ms);
        match self.phase {
            DragPhase::Idle => DragUpdate::Idle,
            DragPhase::Pending => {
                if matches!(guard_phase, DragGuardPhase::Arming | DragGuardPhase::Armed) {
                    self.phase = DragPhase::Dragging;
                    DragUpdate::StartedDragging
                } else {
                    DragUpdate::Pending
                }
            }
            DragPhase::Dragging => DragUpdate::Dragging,
        }
    }

    /// 更新拖拽 Preview 态下的当前投放目标（仅在 `Dragging` 态生效）。
    pub fn set_drop_target(&mut self, target: Option<ReorderDropTarget>) {
        if self.phase == DragPhase::Dragging {
            self.drop_target = target;
        }
    }

    /// 中止并回滚当前拖拽会话（如按下 `Esc` 或窗口失焦），返回是否实际取消了活跃会话。
    ///
    /// 调用方收到 `true` 时仅需清除 Preview 视觉，严禁置持久化脏标。
    pub fn cancel(&mut self) -> bool {
        let was_active = self.phase != DragPhase::Idle || self.guard.is_dragging();
        if was_active {
            self.last_cancel_reason = Some(self.guard.cancel());
        } else {
            let _ = self.guard.cancel();
        }
        self.phase = DragPhase::Idle;
        self.source_id = None;
        self.drop_target = None;
        was_active
    }

    /// 原子取消当前重排会话与进程级 [`DragSessionArbitrator`]（`ActiveDragKind::ItemReorder`）。
    pub fn cancel_with_arbitrator(&mut self, arbitrator: &mut DragSessionArbitrator) -> bool {
        let was_active = self.phase != DragPhase::Idle || self.guard.is_dragging();
        let _ = self.guard.cancel_with_arbitrator(arbitrator);
        if was_active {
            self.last_cancel_reason = Some(DragGuardCancelReason::ExplicitCancel);
        }
        self.phase = DragPhase::Idle;
        self.source_id = None;
        self.drop_target = None;
        was_active
    }

    /// 在 `pointer_up` 时结束会话并仲裁是普通点击还是拖拽投放（无时钟兼容入口，仍执行原点取消门控）。
    pub fn finish_pointer_up(&mut self) -> DragFinish {
        let min_intent_ms = self.guard.config().reorder_min_intent_ms();
        self.finish_pointer_up_at(min_intent_ms)
    }

    /// 在 `pointer_up` 时以显式单调时间戳 `now_ms` 经 `DragGuardSession::evaluate_release` 仲裁提交或取消。
    pub fn finish_pointer_up_at(&mut self, now_ms: u64) -> DragFinish {
        let phase = self.phase;
        let source_id = self.source_id.take();
        let drop_target = self.drop_target.take();
        self.phase = DragPhase::Idle;

        match (phase, source_id) {
            (DragPhase::Pending, Some(item_id)) => {
                let _ = self.guard.cancel();
                DragFinish::Click { item_id }
            }
            (DragPhase::Dragging, Some(source_id)) => {
                let Some(target) = drop_target else {
                    let _ = self.guard.cancel();
                    return DragFinish::Drop {
                        source_id,
                        target: None,
                    };
                };
                let target_id = DropTargetId::new(1);
                let response = DropResponse::Accept {
                    effect: DropEffect::Move,
                    target_label: target.target_id.clone(),
                    highlight_rect: None,
                    safety: DropSafetyClass::InteractiveMenu,
                };
                let verdict = self.guard.evaluate_release(
                    [
                        f64::from(self.current_pointer.x),
                        f64::from(self.current_pointer.y),
                    ],
                    Some(target_id),
                    &response,
                    now_ms,
                );
                if verdict.is_commit() {
                    self.last_cancel_reason = None;
                    self.drop_commit_revision = self.drop_commit_revision.saturating_add(1);
                    DragFinish::Drop {
                        source_id,
                        target: Some(target),
                    }
                } else {
                    self.last_cancel_reason = verdict.cancel_reason();
                    DragFinish::Drop {
                        source_id,
                        target: None,
                    }
                }
            }
            _ => {
                let _ = self.guard.cancel();
                DragFinish::None
            }
        }
    }

    /// 返回由有效 `DragFinish::Drop { target: Some(_) }` 触发的单调递增提交修订号。
    ///
    /// 用于与 FLIP 布局过渡自动绑定：落位提交同帧执行 `snap_baseline()` 0ms 瞬切。
    #[must_use]
    pub const fn drop_commit_revision(&self) -> u64 {
        self.drop_commit_revision
    }

    /// 导出供声明式 FLIP 布局过渡消费的手动拖拽抑制信号。
    #[must_use]
    pub const fn layout_transition_suppression(
        &self,
        persisted_revision: u64,
    ) -> crate::layout_transition::ReorderSuppressionSignal {
        crate::layout_transition::ReorderSuppressionSignal::from_drag_session(
            self,
            persisted_revision,
        )
    }
}

/// 根据指针沿主轴坐标与目标区间计算落点分区。
///
/// - 当 `allow_into_group == true` 时：前 `25%` 为 [`DropPlacement::Before`]，中间 `50%` 为
///   [`DropPlacement::IntoGroup`]，后 `25%` 为 [`DropPlacement::After`]；
/// - 当 `allow_into_group == false` 时：前 `50%` 为 [`DropPlacement::Before`]，后 `50%` 为
///   [`DropPlacement::After`]。
#[must_use]
pub fn compute_drop_placement(
    pointer_axis_pos: f32,
    target_start: f32,
    target_extent: f32,
    allow_into_group: bool,
) -> DropPlacement {
    if !pointer_axis_pos.is_finite()
        || !target_start.is_finite()
        || !target_extent.is_finite()
        || target_extent <= 0.0
    {
        return DropPlacement::After;
    }

    let ratio = ((pointer_axis_pos - target_start) / target_extent).clamp(0.0, 1.0);
    if allow_into_group {
        if ratio < REORDER_DROP_BEFORE_RATIO {
            DropPlacement::Before
        } else if ratio <= REORDER_DROP_AFTER_RATIO {
            DropPlacement::IntoGroup
        } else {
            DropPlacement::After
        }
    } else if ratio < 0.5 {
        DropPlacement::Before
    } else {
        DropPlacement::After
    }
}

/// 基于二维矩形与排序主轴计算落点分区。
#[must_use]
pub fn compute_drop_placement_in_rect(
    pointer: Vec2,
    target_rect: Rect,
    axis: ReorderAxis,
    allow_into_group: bool,
) -> DropPlacement {
    match axis {
        ReorderAxis::Vertical => compute_drop_placement(
            pointer.y,
            target_rect.origin.y,
            target_rect.size.y,
            allow_into_group,
        ),
        ReorderAxis::Horizontal => compute_drop_placement(
            pointer.x,
            target_rect.origin.x,
            target_rect.size.x,
            allow_into_group,
        ),
    }
}

/// 滚动容器首尾热点区边缘自动滚动参数。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ReorderAutoScrollConfig {
    /// 首尾热点区厚度（默认 `24dp`）。
    pub edge_zone_dp: f32,
    /// 指针贴近容器边缘时的最大滚动速率（dp/s）。
    pub max_speed_dp_per_sec: f32,
}

impl Default for ReorderAutoScrollConfig {
    fn default() -> Self {
        Self {
            edge_zone_dp: REORDER_AUTO_SCROLL_EDGE_DP,
            max_speed_dp_per_sec: REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC,
        }
    }
}

/// 计算拖拽指针位于滚动视口首尾 `24dp` 热点区时的有符号自动滚动速率（dp/s）。
///
/// - 指针位于首部热点区 `[viewport_start, viewport_start + edge)` 时返回负值（向首部滚动）；
/// - 指针位于尾部热点区 `(viewport_end - edge, viewport_end]` 时返回正值（向尾部滚动）；
/// - 指针位于中间安全区、视口外或输入非有限时返回 `0.0`；
/// - 当视口尺寸小于两倍热点区时，自动按半视口钳制热点区以防首尾重叠。
#[must_use]
pub fn compute_edge_auto_scroll_velocity(
    pointer_axis_pos: f32,
    viewport_start: f32,
    viewport_extent: f32,
    config: ReorderAutoScrollConfig,
) -> f32 {
    if !pointer_axis_pos.is_finite()
        || !viewport_start.is_finite()
        || !viewport_extent.is_finite()
        || !config.edge_zone_dp.is_finite()
        || !config.max_speed_dp_per_sec.is_finite()
        || viewport_extent <= 0.0
        || config.edge_zone_dp <= 0.0
        || config.max_speed_dp_per_sec <= 0.0
    {
        return 0.0;
    }

    let viewport_end = viewport_start + viewport_extent;
    if pointer_axis_pos < viewport_start || pointer_axis_pos > viewport_end {
        return 0.0;
    }

    let effective_edge = config.edge_zone_dp.min(viewport_extent * 0.5);
    if effective_edge <= 0.0 {
        return 0.0;
    }

    let dist_from_start = pointer_axis_pos - viewport_start;
    if dist_from_start < effective_edge {
        let factor = ((effective_edge - dist_from_start) / effective_edge).clamp(0.0, 1.0);
        return -factor * config.max_speed_dp_per_sec;
    }

    let dist_from_end = viewport_end - pointer_axis_pos;
    if dist_from_end < effective_edge {
        let factor = ((effective_edge - dist_from_end) / effective_edge).clamp(0.0, 1.0);
        return factor * config.max_speed_dp_per_sec;
    }

    0.0
}

/// 根据帧间隔 `dt_secs` 计算当前帧应施加的边缘自动滚动偏移增量（dp）。
#[must_use]
pub fn compute_edge_auto_scroll_delta(
    pointer_axis_pos: f32,
    viewport_start: f32,
    viewport_extent: f32,
    dt_secs: f32,
    config: ReorderAutoScrollConfig,
) -> f32 {
    if !dt_secs.is_finite() || dt_secs <= 0.0 {
        return 0.0;
    }
    compute_edge_auto_scroll_velocity(pointer_axis_pos, viewport_start, viewport_extent, config)
        * dt_secs
}
