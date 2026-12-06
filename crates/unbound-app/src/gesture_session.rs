//! 有状态手势会话状态机：统一驱动 L2/L3 与控制面的分阶段连续交互。
//!
//! 所有手势动作均穿透 [`AppRuntime`] 真实的 `pointer_move` / `pointer_down` /
//! `pointer_up` / `key` / `wheel` / `tick` / `frame` 命中路由，严禁绕过命中伪造内部事件。

use core::fmt;

use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};

use crate::clock::TestClock;
use crate::gesture::{
    DEFAULT_GESTURE_LEASE_TIMEOUT_MS, DragDiagnosticsSnapshot, DragModifiersSnapshot,
    DragWindowSummary, GestureCancelReason, GestureLeaseState, GestureLeaseVerdict,
    GesturePointerButton, SemanticAnchorTarget, StagedGestureAction, parse_gesture_key,
    resolve_anchor_point, resolve_outside_window_point,
};
use crate::{AppKey, AppRuntime, Application, DirtyFlags, Modifiers};

/// 手势会话生命周期阶段。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GesturePhase {
    /// 手势正在进行中（指针保持按下或捕获状态）。
    Active,
    /// 手势已正常释放提交。
    Committed,
    /// 手势已取消或被自动回滚。
    Cancelled(GestureCancelReason),
}

/// 单个活跃或刚结束的有状态手势会话。
#[derive(Clone, Debug, PartialEq)]
pub struct GestureSession {
    session_id: String,
    window_id: u64,
    button: PointerButton,
    pointer: Vec2,
    modifiers: Modifiers,
    lease: GestureLeaseState,
    phase: GesturePhase,
    step_count: usize,
}

impl GestureSession {
    /// 当前会话的唯一标识。
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// 会话绑定的窗口 ID。
    #[must_use]
    pub const fn window_id(&self) -> u64 {
        self.window_id
    }

    /// 会话按下的鼠标按键。
    #[must_use]
    pub const fn button(&self) -> PointerButton {
        self.button
    }

    /// 会话当前指针逻辑坐标。
    #[must_use]
    pub const fn pointer(&self) -> Vec2 {
        self.pointer
    }

    /// 会话当前修饰键状态。
    #[must_use]
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// 会话绑定的租约状态。
    #[must_use]
    pub const fn lease(&self) -> &GestureLeaseState {
        &self.lease
    }

    /// 会话当前生命周期阶段。
    #[must_use]
    pub const fn phase(&self) -> GesturePhase {
        self.phase
    }

    /// 已执行的有效步进次数。
    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.step_count
    }
}

/// 手势被自动回滚或抢占取消的终止记录。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureTermination {
    /// 被终止的会话 ID。
    pub session_id: String,
    /// 终止原因。
    pub reason: GestureCancelReason,
    /// 终止发生时的时钟毫秒数。
    pub terminated_at_ms: u64,
}

/// 单步手势执行回执。
#[derive(Clone, Debug, PartialEq)]
pub struct GestureStepOutcome {
    /// 本步关联的会话 ID（若无活跃会话则为 `None`）。
    pub session_id: Option<String>,
    /// 本步动作名称。
    pub action: &'static str,
    /// 本步结束时的指针位置。
    pub pointer: Vec2,
    /// 本步合并后的运行时脏标志。
    pub dirty: DirtyFlags,
    /// 本步消耗的虚拟/逻辑毫秒数。
    pub advanced_ms: u64,
    /// 本步推进的帧数。
    pub frames_stepped: usize,
    /// 若本步开启新会话前自动回滚了旧孤儿会话，记录其终止信息。
    pub preempted_orphan: Option<GestureTermination>,
    /// 本步结束时的只读拖拽诊断快照。
    pub snapshot: DragDiagnosticsSnapshot,
}

/// 有状态手势会话执行错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GestureSessionError {
    /// 当前不存在活跃的手势会话。
    NoActiveSession,
    /// 语义树中未找到目标节点。
    NodeMissing {
        /// 目标节点 ID。
        node: u64,
    },
    /// 目标节点尚未产生有效布局矩形。
    NodeEmptyBounds {
        /// 目标节点 ID。
        node: u64,
    },
    /// 无法识别的按键名称。
    InvalidKey {
        /// 原始按键字符串。
        key: String,
    },
    /// 会话租约已超时并已触发自动安全回滚。
    LeaseExpired {
        /// 已过期的会话 ID。
        session_id: String,
        /// 超出租约阈值的毫秒数。
        overdue_ms: u64,
    },
}

impl fmt::Display for GestureSessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoActiveSession => write!(f, "no active gesture session"),
            Self::NodeMissing { node } => {
                write!(f, "semantic node {node} not found in semantics tree")
            }
            Self::NodeEmptyBounds { node } => {
                write!(f, "semantic node {node} has empty layout bounds")
            }
            Self::InvalidKey { key } => write!(f, "unsupported gesture key `{key}`"),
            Self::LeaseExpired {
                session_id,
                overdue_ms,
            } => write!(
                f,
                "gesture session `{session_id}` lease expired by {overdue_ms}ms and was rolled back"
            ),
        }
    }
}

impl std::error::Error for GestureSessionError {}

/// 有状态手势会话管理器。
///
/// 负责维护唯一 `session_id` 分配、租约超时自动回滚、重入孤儿会话清理、
/// 真机物理输入/`Esc` 抢占取消以及只读拖拽诊断快照采集。
#[derive(Clone, Debug)]
pub struct GestureSessionManager {
    next_session_seq: u64,
    lease_timeout_ms: u64,
    default_window_id: u64,
    active: Option<GestureSession>,
    last_termination: Option<GestureTermination>,
}

impl Default for GestureSessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureSessionManager {
    /// 创建默认手势会话管理器（租约默认 30 秒，主窗口 ID 默认为 `1`）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_session_seq: 1,
            lease_timeout_ms: DEFAULT_GESTURE_LEASE_TIMEOUT_MS,
            default_window_id: 1,
            active: None,
            last_termination: None,
        }
    }

    /// 配置手势租约超时时长（毫秒）。
    #[must_use]
    pub const fn with_lease_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.lease_timeout_ms = timeout_ms;
        self
    }

    /// 配置默认窗口 ID（用于诊断快照中的窗口摘要与命中标识）。
    #[must_use]
    pub const fn with_window_id(mut self, window_id: u64) -> Self {
        self.default_window_id = window_id;
        self
    }

    /// 返回当前配置的租约超时毫秒数。
    #[must_use]
    pub const fn lease_timeout_ms(&self) -> u64 {
        self.lease_timeout_ms
    }

    /// 动态调整后续新建会话的租约超时毫秒数。
    pub fn set_lease_timeout_ms(&mut self, timeout_ms: u64) {
        self.lease_timeout_ms = timeout_ms;
    }

    /// 只读访问当前活跃的手势会话。
    #[must_use]
    pub const fn active_session(&self) -> Option<&GestureSession> {
        self.active.as_ref()
    }

    /// 当前是否存在活跃的手势会话。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 返回最近一次取消/超时/抢占终止记录。
    #[must_use]
    pub const fn last_termination(&self) -> Option<&GestureTermination> {
        self.last_termination.as_ref()
    }

    /// 将 [`SemanticAnchorTarget`] 解析为当前窗口逻辑坐标系下的精确落点。
    pub fn resolve_target<A: Application>(
        &self,
        target: &SemanticAnchorTarget,
        runtime: &AppRuntime<A>,
    ) -> Result<Vec2, GestureSessionError> {
        match target {
            SemanticAnchorTarget::Node {
                node,
                anchor,
                offset_dp,
                ..
            } => {
                let a11y_node = runtime
                    .semantics()
                    .get(*node)
                    .ok_or(GestureSessionError::NodeMissing { node: *node })?;
                if a11y_node.bounds.is_empty() {
                    return Err(GestureSessionError::NodeEmptyBounds { node: *node });
                }
                Ok(resolve_anchor_point(a11y_node.bounds, *anchor, *offset_dp))
            }
            SemanticAnchorTarget::OutsideWindow { dx, dy, .. } => {
                let vp = runtime.context().viewport;
                let window_rect = Rect::new(0.0, 0.0, vp.x, vp.y);
                Ok(resolve_outside_window_point(window_rect, *dx, *dy))
            }
            SemanticAnchorTarget::RawWindowPoint { x, y, .. } => Ok(Vec2::new(*x, *y)),
        }
    }

    /// 检查当前活跃会话的租约是否已超时；若已超时则立即自动回滚并返回终止记录。
    pub fn poll_lease<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        let now_ms = clock.now_ms();
        let expired = self
            .active
            .as_ref()
            .is_some_and(|session| session.lease.is_expired(now_ms));
        if expired {
            Some(self.rollback_active_session(runtime, clock, GestureCancelReason::LeaseExpired))
        } else {
            None
        }
    }

    /// 真机物理鼠标按下抢占钩子：若存在活跃控制面手势会话，立即安全回滚并归还控制权。
    pub fn on_physical_pointer_down<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        if self.active.is_some() {
            Some(self.rollback_active_session(
                runtime,
                clock,
                GestureCancelReason::HumanPointerPreempt,
            ))
        } else {
            None
        }
    }

    /// 真机物理按键抢占钩子：检测到 `Esc` 按下时立即抢占取消活跃手势会话。
    pub fn on_physical_key_down<A: Application>(
        &mut self,
        key: AppKey,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Option<GestureTermination> {
        if key == AppKey::Escape && self.active.is_some() {
            Some(self.rollback_active_session(
                runtime,
                clock,
                GestureCancelReason::HumanEscapePreempt,
            ))
        } else {
            None
        }
    }

    /// 执行一条分阶段手势动作。
    pub fn execute<A: Application>(
        &mut self,
        action: StagedGestureAction,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        match action {
            StagedGestureAction::Begin { target, button } => {
                self.begin(&target, button, runtime, clock)
            }
            StagedGestureAction::Move { target, steps } => {
                self.move_to(&target, steps, runtime, clock)
            }
            StagedGestureAction::Hover { ms } => self.hover(ms, runtime, clock),
            StagedGestureAction::Modifier {
                alt,
                ctrl,
                shift,
                meta,
            } => self.set_modifiers(
                Modifiers {
                    shift,
                    ctrl,
                    alt,
                    meta,
                },
                runtime,
                clock,
            ),
            StagedGestureAction::Key { key, pressed } => self.key(&key, pressed, runtime, clock),
            StagedGestureAction::Wheel { dx, dy } => self.wheel(dx, dy, runtime, clock),
            StagedGestureAction::Status => Ok(self.status(runtime)),
            StagedGestureAction::Commit => self.commit(runtime, clock),
            StagedGestureAction::Cancel => self.cancel(runtime, clock),
        }
    }

    /// 开启新的有状态手势会话。
    ///
    /// 若此前已有未关闭的孤儿会话，会先对其执行安全回滚（派发 `Esc` 与 `pointer_up`），
    /// 再分配全新 `session_id` 并沿真实命中路由按下指针。
    pub fn begin<A: Application>(
        &mut self,
        target: &SemanticAnchorTarget,
        button: GesturePointerButton,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        let pos = self.resolve_target(target, runtime)?;
        let preempted_orphan = if self.active.is_some() {
            Some(self.rollback_active_session(runtime, clock, GestureCancelReason::OrphanReentry))
        } else {
            None
        };

        let window_id = match target {
            SemanticAnchorTarget::Node { window, .. } => window.unwrap_or(self.default_window_id),
            SemanticAnchorTarget::OutsideWindow { window, .. }
            | SemanticAnchorTarget::RawWindowPoint { window, .. } => *window,
        };
        let ptr_button = button.to_pointer_button();
        let mut dirty = runtime.pointer_move(pos);
        dirty = dirty.merge(runtime.pointer_down(pos, ptr_button));
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let session_id = self.allocate_session_id();
        let now_ms = clock.now_ms();
        let lease = GestureLeaseState::new(session_id.clone(), now_ms, self.lease_timeout_ms);
        self.active = Some(GestureSession {
            session_id: session_id.clone(),
            window_id,
            button: ptr_button,
            pointer: pos,
            modifiers: Modifiers::default(),
            lease,
            phase: GesturePhase::Active,
            step_count: 1,
        });

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(session_id),
            action: "begin",
            pointer: pos,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan,
            snapshot,
        })
    }

    /// 在活跃会话中按分段步数平滑移动指针至目标。
    pub fn move_to<A: Application>(
        &mut self,
        target: &SemanticAnchorTarget,
        steps: usize,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let dest = self.resolve_target(target, runtime)?;
        let from = self.active.as_ref().map_or(dest, |session| session.pointer);
        let steps = steps.max(1);

        let mut dirty = DirtyFlags::NONE;
        let mut total_secs = 0.0f64;
        for i in 1..=steps {
            let t = (i as f32) / (steps as f32);
            let pos = Vec2::new(
                from.x + (dest.x - from.x) * t,
                from.y + (dest.y - from.y) * t,
            );
            dirty = dirty.merge(runtime.pointer_move(pos));
            let dt = clock.sample_delta_secs();
            total_secs += f64::from(dt);
            dirty = dirty.merge(runtime.tick(dt));
            let _ = runtime.step_logic_frame(0.0);
        }

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.pointer = dest;
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "move",
            pointer: dest,
            dirty,
            advanced_ms: (total_secs * 1000.0).round() as u64,
            frames_stepped: steps,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 在当前落点保持悬停并按确定性时钟推进 `ms` 毫秒（绝不调用 `sleep`）。
    pub fn hover<A: Application>(
        &mut self,
        ms: u64,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let mut dirty = DirtyFlags::NONE;
        let report = clock.advance_ms_with(ms, |dt| {
            dirty = dirty.merge(runtime.tick(dt));
            let _ = runtime.step_logic_frame(0.0);
        });

        let now_ms = clock.now_ms();
        let (session_id, pointer) = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            (Some(session.session_id.clone()), session.pointer)
        } else {
            (None, runtime.context().pointer)
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "hover",
            pointer,
            dirty,
            advanced_ms: report.requested_ms,
            frames_stepped: report.steps,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 切换手势期间的修饰键状态，并透传给 [`AppRuntime::set_modifiers`]。
    pub fn set_modifiers<A: Application>(
        &mut self,
        modifiers: Modifiers,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        runtime.set_modifiers(modifiers);
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        // 重新在当前坐标触发一次指针移动，让依赖修饰键的拖拽预览立即响应。
        let mut dirty = runtime.pointer_move(pointer);
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.modifiers = modifiers;
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "modifier",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 在手势活跃期间向 [`AppRuntime::key`] 派发按键事件。
    pub fn key<A: Application>(
        &mut self,
        key_name: &str,
        pressed: bool,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let app_key = parse_gesture_key(key_name).map_err(|_| GestureSessionError::InvalidKey {
            key: key_name.to_owned(),
        })?;
        let (modifiers, pointer) = self
            .active
            .as_ref()
            .map_or((Modifiers::default(), runtime.context().pointer), |s| {
                (s.modifiers, s.pointer)
            });

        let mut dirty = runtime.key(app_key, pressed, modifiers);
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "key",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 在当前指针位置向 [`AppRuntime::wheel`] 派发滚轮增量。
    pub fn wheel<A: Application>(
        &mut self,
        dx: f32,
        dy: f32,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        let mut dirty = runtime.wheel(pointer, Vec2::new(dx, dy));
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let now_ms = clock.now_ms();
        let session_id = if let Some(session) = self.active.as_mut() {
            session.step_count += 1;
            session.lease.renew(now_ms);
            Some(session.session_id.clone())
        } else {
            None
        };

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id,
            action: "wheel",
            pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 采样当前手势与拖拽诊断状态。
    ///
    /// 严格只读：绝不结束活跃手势，也不执行任何可能抹掉瞬态预览的 `settle` 或额外帧推进。
    #[must_use]
    pub fn status<A: Application>(&self, runtime: &AppRuntime<A>) -> GestureStepOutcome {
        let snapshot = self.drag_snapshot(runtime);
        let (session_id, pointer) = match self.active.as_ref() {
            Some(session) => (Some(session.session_id.clone()), session.pointer),
            None => (None, runtime.context().pointer),
        };
        GestureStepOutcome {
            session_id,
            action: "status",
            pointer,
            dirty: DirtyFlags::NONE,
            advanced_ms: 0,
            frames_stepped: 0,
            preempted_orphan: None,
            snapshot,
        }
    }

    /// 在当前指针位置释放按键并提交手势，结束会话。
    pub fn commit<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        self.ensure_active_and_valid_lease(runtime, clock)?;
        let session = self
            .active
            .take()
            .ok_or(GestureSessionError::NoActiveSession)?;
        let mut dirty = runtime.pointer_up(session.pointer, session.button);
        runtime.set_modifiers(Modifiers::default());
        let dt = clock.sample_delta_secs();
        dirty = dirty.merge(runtime.tick(dt));
        let _ = runtime.step_logic_frame(0.0);

        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(session.session_id),
            action: "commit",
            pointer: session.pointer,
            dirty,
            advanced_ms: (f64::from(dt) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 显式取消当前活跃手势并执行安全回滚。
    pub fn cancel<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<GestureStepOutcome, GestureSessionError> {
        if self.active.is_none() {
            return Err(GestureSessionError::NoActiveSession);
        }
        let pointer = self
            .active
            .as_ref()
            .map_or(runtime.context().pointer, |session| session.pointer);
        let term =
            self.rollback_active_session(runtime, clock, GestureCancelReason::ExplicitCancel);
        let snapshot = self.drag_snapshot(runtime);
        Ok(GestureStepOutcome {
            session_id: Some(term.session_id),
            action: "cancel",
            pointer,
            dirty: DirtyFlags::PAINT,
            advanced_ms: (f64::from(clock.frame_dt_secs()) * 1000.0).round() as u64,
            frames_stepped: 1,
            preempted_orphan: None,
            snapshot,
        })
    }

    /// 采集当前单窗运行时的只读 [`DragDiagnosticsSnapshot`]。
    ///
    /// 该方法不修改运行时状态、不结束活跃会话、也不触发 `settle`。
    #[must_use]
    pub fn drag_snapshot<A: Application>(
        &self,
        runtime: &AppRuntime<A>,
    ) -> DragDiagnosticsSnapshot {
        let ctx = runtime.context();
        let viewport = ctx.viewport;
        let window_rect = Rect::new(0.0, 0.0, viewport.x, viewport.y);
        let pointer = self
            .active
            .as_ref()
            .map_or(ctx.pointer, |session| session.pointer);
        let window_id = self
            .active
            .as_ref()
            .map_or(self.default_window_id, |session| session.window_id);
        let inside_window = window_rect.contains_point(pointer);
        let hit_window = if inside_window { Some(window_id) } else { None };
        let hit_local = if inside_window {
            Some([pointer.x, pointer.y])
        } else {
            None
        };

        let is_dragging = runtime.router().pointer().is_dragging();
        let active_drag_kind = if is_dragging {
            Some("pointer".to_owned())
        } else if self.active.is_some() {
            Some("gesturePending".to_owned())
        } else {
            None
        };

        let modifiers = self
            .active
            .as_ref()
            .map(|session| DragModifiersSnapshot::from(session.modifiers))
            .unwrap_or_default();

        DragDiagnosticsSnapshot {
            session_id: self
                .active
                .as_ref()
                .map(|session| session.session_id.clone()),
            active_drag_kind,
            pointer_screen: [pointer.x, pointer.y],
            hit_window,
            hit_local,
            occluded_by_external: false,
            modifiers,
            nesting_breadcrumb: Vec::new(),
            dock_candidate: None,
            drop_negotiation: None,
            hud_text: None,
            hud_position: None,
            windows: vec![DragWindowSummary {
                id: self.default_window_id,
                title: "main".to_owned(),
                purpose: "main".to_owned(),
                bounds: [0.0, 0.0, viewport.x, viewport.y],
                z_order: 0,
                visible: true,
                focused: ctx.window_focused,
            }],
        }
    }

    /// 分配进程内单调递增的唯一手势会话 ID。
    fn allocate_session_id(&mut self) -> String {
        let id = self.next_session_seq;
        self.next_session_seq = self.next_session_seq.wrapping_add(1).max(1);
        format!("gesture-{id}")
    }

    /// 校验存在活跃会话且租约尚未超时；若已超时则立即自动回滚并返回 `LeaseExpired` 错误。
    fn ensure_active_and_valid_lease<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
    ) -> Result<(), GestureSessionError> {
        let now_ms = clock.now_ms();
        let verdict = match self.active.as_ref() {
            Some(session) => session.lease.evaluate(now_ms),
            None => return Err(GestureSessionError::NoActiveSession),
        };
        match verdict {
            GestureLeaseVerdict::Active { .. } => Ok(()),
            GestureLeaseVerdict::Expired { overdue_ms } => {
                let term =
                    self.rollback_active_session(runtime, clock, GestureCancelReason::LeaseExpired);
                Err(GestureSessionError::LeaseExpired {
                    session_id: term.session_id,
                    overdue_ms,
                })
            }
        }
    }

    /// 安全回滚当前活跃会话：向运行时派发 `Esc`、在当前坐标释放指针并重置修饰键。
    fn rollback_active_session<A: Application>(
        &mut self,
        runtime: &mut AppRuntime<A>,
        clock: &mut TestClock,
        reason: GestureCancelReason,
    ) -> GestureTermination {
        let session = self
            .active
            .take()
            .expect("rollback_active_session called without active session");
        let _ = runtime.key(AppKey::Escape, true, Modifiers::default());
        let _ = runtime.key(AppKey::Escape, false, Modifiers::default());
        let _ = runtime.pointer_up(session.pointer, session.button);
        runtime.set_modifiers(Modifiers::default());
        let dt = clock.sample_delta_secs();
        let _ = runtime.tick(dt);
        let _ = runtime.step_logic_frame(0.0);

        let term = GestureTermination {
            session_id: session.session_id,
            reason,
            terminated_at_ms: clock.now_ms(),
        };
        self.last_termination = Some(term.clone());
        term
    }
}
