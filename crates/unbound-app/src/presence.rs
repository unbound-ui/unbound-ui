//! 无节点纯状态机 Presence 原语、祖先过渡抑制广播上下文与动态多栏一等原语（ADR-0161）。
//!
//! 本模块与 [`unbound_anim::presence`] 分层协作，不修改 `overlay_motion`、`layout_pending/`
//! 或 `flyout`，并与 [`crate::collapsible_split_pane`] 共享统一的退场 Ghost 策略与抑制语义：
//! - [`TransitionScopeContext`]：挂载于 [`crate::ViewBuilder`] 的轻量栈式上下文，
//!   在分栏/侧栏/动态多栏活跃过渡期自动向后代子树广播 `ParentTransitionActive`；
//! - [`PresenceRuntimeState`] / [`PresenceMotionOutput`]：零 `UiWorld` 节点、零布局占位的
//!   纯状态机托管载体，供 [`crate::ViewBuilder::use_presence_motion`] 与
//!   [`crate::ViewBuilder::collapsible_side_pane`] 共同复用；
//! - [`GhostSnapshotPayload`]：强制执行外部纹理/媒体/3D/自定义绘制视口的安全降级契约
//!   （`ShellPlaceholder` / `Suppress` 绝不捕获或保活原始图元或外部纹理句柄）；
//! - [`OrientationCrossFadeState`]：分栏方向切换（`Vertical ↔ Horizontal`）只读 Ghost 交叉淡出
//!   状态机（默认禁止非等比缩放，`scale_x = scale_y = 1.0`）；
//! - [`DynamicSplitPaneEntry`] / [`DynamicSplitPanesConfig`] / [`DynamicSplitPanesRuntimeState`]：
//!   基于稳定 `pane_key` 的动态多栏一等原语（受 `MAX_ANIMATED_ITEMS = 96` 护栏约束）。

use std::fmt;

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_anim::{
    DurationToken, GhostPolicy, MAX_ANIMATED_ITEMS, MotionCategory, MotionPolicy, MotionToken,
    PresenceMotion, PresenceMotionOptions, PresencePhase, PresenceSample,
    PresenceSuppressionReason,
};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance};
use unbound_math::Rect;
use unbound_workspace::SplitOrientation;

use crate::collapsible_split_pane::CollapsiblePaneSettledCallback;

/// 默认方向切换交叉淡出时长（秒，与 `DurationToken::PopupSlide` 对齐）。
pub const DEFAULT_ORIENTATION_CROSS_FADE_SECS: f32 = 0.15;

/// 挂载于 [`crate::ViewBuilder`] 的轻量级栈式过渡作用域上下文。
///
/// 当分栏、侧栏或动态多栏处于活跃过渡期时，父级通过
/// [`crate::ViewBuilder::with_transition_scope`] 自动压栈广播 `ParentTransitionActive`；
/// 后代子树内的 [`crate::ViewBuilder::layout_transition_scope_with_desc`] 默认读取
/// [`Self::is_in_layout_transition`] 以自动抑制次级 FLIP 重排。
#[derive(Clone, Debug, Default)]
pub struct TransitionScopeContext {
    active_keys: Vec<u64>,
}

impl TransitionScopeContext {
    /// 构造空的作用域上下文。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active_keys: Vec::new(),
        }
    }

    /// 压入一个活跃过渡作用域键。
    #[inline]
    pub fn push(&mut self, scope_key: u64) {
        self.active_keys.push(scope_key);
    }

    /// 弹出当前最内层活跃过渡作用域键。
    #[inline]
    pub fn pop(&mut self) -> Option<u64> {
        self.active_keys.pop()
    }

    /// 当前是否处于任意祖先布局过渡作用域内（`ParentTransitionActive`）。
    #[inline]
    #[must_use]
    pub fn is_in_layout_transition(&self) -> bool {
        !self.active_keys.is_empty()
    }

    /// 查询当前活跃过渡栈中是否包含指定键。
    #[inline]
    #[must_use]
    pub fn contains_key(&self, key: u64) -> bool {
        self.active_keys.contains(&key)
    }

    /// 返回当前嵌套深度。
    #[inline]
    #[must_use]
    pub fn depth(&self) -> usize {
        self.active_keys.len()
    }
}

/// 退场只读 Ghost 载荷，强制落实外部纹理/媒体/3D/自定义绘制视口的安全降级契约。
#[derive(Clone, Debug, Default)]
pub enum GhostSnapshotPayload {
    /// 已显式抑制或当前无退场快照。
    #[default]
    Suppressed,
    /// 安全壳层占位淡出（绝不保活外部纹理句柄或原始绘制图元）。
    ShellPlaceholder {
        /// 关闭前外层面板矩形。
        bounds: Rect,
    },
    /// 标准只读图元快照（仅 [`GhostPolicy::Snapshot`] 允许）。
    Snapshot {
        /// 关闭前外层面板矩形。
        bounds: Rect,
        /// 只读图元切片快照（使用载荷图元的 `extra_payload_idx` 已重映射至局部 `payloads`）。
        primitives: Vec<GpuPrimitiveInstance>,
        /// 快照图元引用的只读辅助载荷（字形图集 UV、图像、圆弧、曲线、渐变等）。
        payloads: Vec<GpuPayload>,
    },
}

impl GhostSnapshotPayload {
    /// 根据 [`GhostPolicy`] 安全构建退场载荷。
    ///
    /// - [`GhostPolicy::Suppress`]：恒返回 [`Self::Suppressed`]，丢弃一切输入图元；
    /// - [`GhostPolicy::ShellPlaceholder`]：恒返回 [`Self::ShellPlaceholder`]，拒绝捕获或保活图元与外部纹理句柄；
    /// - [`GhostPolicy::Snapshot`]：仅在允许时保留只读图元切片。
    #[must_use]
    pub fn capture_for_policy(
        policy: GhostPolicy,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
    ) -> Self {
        match policy {
            GhostPolicy::Suppress => Self::Suppressed,
            GhostPolicy::ShellPlaceholder => Self::ShellPlaceholder { bounds },
            GhostPolicy::Snapshot => Self::Snapshot {
                bounds,
                primitives: primitives.to_vec(),
                payloads: Vec::new(),
            },
        }
    }

    /// 根据 [`GhostPolicy`] 安全构建含辅助载荷的退场快照，重映射使用载荷图元的 `extra_payload_idx`。
    #[must_use]
    pub fn capture_for_policy_with_payloads(
        policy: GhostPolicy,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
    ) -> Self {
        match policy {
            GhostPolicy::Suppress => Self::Suppressed,
            GhostPolicy::ShellPlaceholder => Self::ShellPlaceholder { bounds },
            GhostPolicy::Snapshot => {
                let mut out_primitives = Vec::with_capacity(primitives.len());
                let mut out_payloads = Vec::new();
                collect_primitives_with_payloads(
                    primitives,
                    collector_payloads,
                    &mut out_primitives,
                    &mut out_payloads,
                );
                Self::Snapshot {
                    bounds,
                    primitives: out_primitives,
                    payloads: out_payloads,
                }
            }
        }
    }

    /// 返回当前载荷是否处于激活可用态（非 [`Self::Suppressed`]）。
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !matches!(self, Self::Suppressed)
    }

    /// 返回当前载荷是否保留了原始图元切片。
    #[inline]
    #[must_use]
    pub const fn has_primitives(&self) -> bool {
        matches!(self, Self::Snapshot { .. })
    }

    /// 清空并释放当前快照载荷。
    #[inline]
    pub fn clear(&mut self) {
        *self = Self::Suppressed;
    }
}

/// 采集图元切片及其引用的辅助载荷，将每个使用载荷图元的 `extra_payload_idx` 重映射为快照局部索引。
pub(crate) fn collect_primitives_with_payloads(
    src_primitives: &[GpuPrimitiveInstance],
    src_payloads: &[GpuPayload],
    out_primitives: &mut Vec<GpuPrimitiveInstance>,
    out_payloads: &mut Vec<GpuPayload>,
) {
    out_primitives.clear();
    out_payloads.clear();
    out_primitives.reserve(src_primitives.len());
    for &raw in src_primitives {
        let mut p = raw;
        if unbound_widgets::WidgetOutput::primitive_uses_payload(&p) {
            let Some(&payload) = src_payloads.get(p.extra_payload_idx as usize) else {
                continue;
            };
            let local_idx = u32::try_from(out_payloads.len()).unwrap_or(u32::MAX);
            out_payloads.push(payload);
            p.extra_payload_idx = local_idx;
        }
        out_primitives.push(p);
    }
}

/// 构造一个安全的壳层占位淡出图元（零外部纹理句柄、零原始子图元引用）。
#[must_use]
pub(crate) fn make_shell_placeholder_prim(
    bounds: Rect,
    z: u16,
    opacity: f32,
) -> GpuPrimitiveInstance {
    let r = unbound_math::f16::f32_to_f16(6.0);
    GpuPrimitiveInstance {
        local_pos: [bounds.origin.x, bounds.origin.y],
        size: [bounds.size.x.max(0.0), bounds.size.y.max(0.0)],
        corner_radii: [r, r, r, r],
        fill_token_or_uv: u32::from(unbound_theme::Token::SURFACE.raw()),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0)),
        prim_type_and_flags: u32::from(unbound_gpu::data::PrimType::RoundedRect as u8),
        clip_idx: unbound_gpu::data::CLIP_NONE,
        ..Default::default()
    }
}

/// 将只读 [`GhostSnapshotPayload`] 重放进 `SceneCollector`（支持 `Snapshot` 与 `ShellPlaceholder`）。
pub(crate) fn replay_ghost_payload_into_collector(
    collector: &mut unbound_widgets::SceneCollector,
    payload: &GhostSnapshotPayload,
    z_fallback: u16,
    opacity_scale: f32,
) -> usize {
    let op = opacity_scale.clamp(0.0, 1.0);
    if op <= 1e-4 {
        return 0;
    }
    match payload {
        GhostSnapshotPayload::Suppressed => 0,
        GhostSnapshotPayload::ShellPlaceholder { bounds } => {
            if bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
                return 0;
            }
            collector
                .primitives
                .push(make_shell_placeholder_prim(*bounds, z_fallback, op));
            1
        }
        GhostSnapshotPayload::Snapshot {
            bounds: _,
            primitives,
            payloads,
        } => {
            let clip_idx = collector.active_clip_index();
            let tx_idx = collector.active_transform_index();
            let payload_base = u32::try_from(collector.payloads.len()).unwrap_or(u32::MAX);
            if !payloads.is_empty() {
                collector.payloads.extend_from_slice(payloads);
            }
            let mut replayed = 0usize;
            for &raw in primitives {
                let mut p = raw;
                if unbound_widgets::WidgetOutput::primitive_uses_payload(&p) {
                    if (p.extra_payload_idx as usize) >= payloads.len() {
                        continue;
                    }
                    p.extra_payload_idx = p.extra_payload_idx.saturating_add(payload_base);
                }
                p.clip_idx = clip_idx;
                p.transform_idx = tx_idx;
                let scaled = (p.opacity() * op).clamp(0.0, 1.0);
                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), scaled);
                collector.primitives.push(p);
                replayed += 1;
            }
            replayed
        }
    }
}

/// [`PresenceRuntimeState`] 单帧步进结果。
pub struct PresenceRuntimeStepOutcome {
    /// 本帧是否产生可见状态变化（含精确收敛帧）。
    pub changed: bool,
    /// 是否仍需请求连续帧唤醒。
    pub still_animating: bool,
    /// 宿主是否应立即清空活跃 Ghost 快照。
    pub clear_ghost: bool,
    /// 触发瞬切的抑制位；未命中时为 [`PresenceSuppressionReason::NONE`]。
    pub suppression: PresenceSuppressionReason,
    /// 若本帧为精确收敛帧，携带终态 `open` 与可选收敛回调。
    pub settled: Option<(bool, Option<CollapsiblePaneSettledCallback>)>,
}

/// 由 [`crate::WidgetStateStore`] 托管的无节点纯状态机 Presence 运行态。
///
/// 零 `UiWorld` 节点、零布局槽位、零空节点描述；可被
/// [`crate::ViewBuilder::use_presence_motion`] 与
/// [`crate::ViewBuilder::collapsible_side_pane`] 直接复用。
pub struct PresenceRuntimeState {
    motion: PresenceMotion,
    options: PresenceMotionOptions,
    last_open: Option<bool>,
    last_suppression: PresenceSuppressionReason,
    on_settled: Option<CollapsiblePaneSettledCallback>,
    just_settled: bool,
}

impl fmt::Debug for PresenceRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PresenceRuntimeState")
            .field("motion", &self.motion)
            .field("options", &self.options)
            .field("last_open", &self.last_open)
            .field("last_suppression", &self.last_suppression)
            .field("just_settled", &self.just_settled)
            .field("has_on_settled", &self.on_settled.is_some())
            .finish()
    }
}

impl Default for PresenceRuntimeState {
    fn default() -> Self {
        let options = PresenceMotionOptions::default();
        Self {
            motion: PresenceMotion::settled(false, options),
            options,
            last_open: None,
            last_suppression: PresenceSuppressionReason::NONE,
            on_settled: None,
            just_settled: false,
        }
    }
}

impl PresenceRuntimeState {
    /// 使用指定静息状态与配置初始化运行态。
    #[must_use]
    pub const fn new(open: bool, options: PresenceMotionOptions) -> Self {
        Self {
            motion: PresenceMotion::settled(open, options),
            options,
            last_open: None,
            last_suppression: PresenceSuppressionReason::NONE,
            on_settled: None,
            just_settled: false,
        }
    }

    /// 同步声明式 `open` 与配置，内部委托给 [`unbound_anim::PresenceMotion`]。
    ///
    /// - 首次挂载时默认遵循冷启动瞬切不播入场（除非 `appear_on_mount == true` 且未被抑制）；
    /// - 声明态翻转时从当前进度平滑反相，保证零跳变；
    /// - 若策略或抑制位要求 0ms 瞬切且发生状态变更，返回待触发的单次收敛回调。
    pub fn sync_declarative(
        &mut self,
        open: bool,
        options: PresenceMotionOptions,
        appear_on_mount: bool,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        on_settled: Option<CollapsiblePaneSettledCallback>,
    ) -> Option<(bool, CollapsiblePaneSettledCallback)> {
        self.options = options;
        self.on_settled = on_settled;
        self.just_settled = false;
        self.last_suppression = suppression;

        let should_snap_both = policy.should_snap_for(options.movement_category, false)
            && policy.should_snap_for(options.fade_category, false);

        match self.last_open {
            None => {
                self.last_open = Some(open);
                if open && appear_on_mount {
                    self.motion = PresenceMotion::settled(false, options);
                    let outcome = self.motion.reverse_to_enter(
                        options.movement_category,
                        options.fade_category,
                        policy,
                        suppression,
                    );
                    if !outcome.keep_animating {
                        self.last_suppression = outcome.suppression;
                        self.just_settled = true;
                        return self.on_settled.clone().map(|cb| (true, cb));
                    }
                } else {
                    self.motion = PresenceMotion::settled(open, options);
                }
                None
            }
            Some(prev_open) if prev_open != open => {
                self.last_open = Some(open);
                let outcome = self.motion.set_present(
                    open,
                    options.movement_category,
                    options.fade_category,
                    policy,
                    suppression,
                );
                self.last_suppression = outcome.suppression;
                if !outcome.keep_animating {
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (open, cb));
                }
                None
            }
            Some(_) => {
                if self.motion.is_active()
                    && (should_snap_both || suppression.should_snap_for_target(open))
                {
                    let target_open = self.motion.target_present();
                    self.motion.snap_to(target_open);
                    self.last_suppression = if should_snap_both {
                        suppression | PresenceSuppressionReason::POLICY_DISABLED
                    } else {
                        suppression
                    };
                    self.just_settled = true;
                    return self.on_settled.clone().map(|cb| (target_open, cb));
                }
                None
            }
        }
    }

    /// 在 `AppRuntime::tick(dt)` 中推进 `dt` 秒。
    pub fn step(
        &mut self,
        dt: f32,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceRuntimeStepOutcome {
        let was_active = self.motion.is_active();
        if !was_active {
            self.just_settled = false;
            return PresenceRuntimeStepOutcome {
                changed: false,
                still_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                settled: None,
            };
        }

        let outcome = self.motion.step(
            dt,
            self.options.movement_category,
            self.options.fade_category,
            policy,
            suppression,
        );
        self.last_suppression = outcome.suppression;
        let settled = if !outcome.keep_animating {
            self.just_settled = true;
            Some((self.motion.target_present(), self.on_settled.clone()))
        } else {
            self.just_settled = false;
            None
        };

        PresenceRuntimeStepOutcome {
            changed: true,
            still_animating: outcome.keep_animating,
            clear_ghost: outcome.clear_ghost,
            suppression: outcome.suppression,
            settled,
        }
    }

    /// 供 `ScopedFreeze` 后台切页调用：立即吸附至当前目标终态。
    pub fn snap_to_target(&mut self) -> bool {
        if !self.motion.is_active() {
            return false;
        }
        let target = self.motion.target_present();
        self.motion.snap_to(target);
        self.last_suppression = PresenceSuppressionReason::SCOPED_FREEZE;
        self.just_settled = false;
        true
    }

    /// 供抢占调用：立即吸附至指定显隐态。
    pub fn preempt_to(&mut self, present: bool) -> bool {
        let p = self.motion.raw_progress();
        let in_transition = self.motion.is_active() || (p > 1e-5 && p < 1.0 - 1e-5);
        if !in_transition {
            return false;
        }
        self.motion.snap_to(present);
        self.last_open = Some(present);
        self.just_settled = false;
        true
    }

    /// 在显式策略下采样当前帧数值输出。
    #[must_use]
    pub fn sample(&self, policy: MotionPolicy) -> PresenceSample {
        self.motion.sample(
            self.options.movement_category,
            self.options.fade_category,
            policy,
        )
    }

    /// 返回当前生命周期三态阶段。
    #[inline]
    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.motion.phase()
    }

    /// 返回当前归一化可见进度（`0.0..=1.0`）。
    #[inline]
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.motion.raw_progress()
    }

    /// 返回当前是否处于活跃过渡态。
    #[inline]
    #[must_use]
    pub const fn is_transitioning(&self) -> bool {
        self.motion.is_active()
    }

    /// 返回目标显隐态。
    #[inline]
    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.motion.target_present()
    }

    /// 返回当前退场 Ghost 策略。
    #[inline]
    #[must_use]
    pub const fn ghost_policy(&self) -> GhostPolicy {
        self.options.ghost_policy
    }

    /// 返回最近一次触发的抑制位。
    #[inline]
    #[must_use]
    pub const fn last_suppression(&self) -> PresenceSuppressionReason {
        self.last_suppression
    }

    /// 返回是否刚好在最近一次同步或步进抵达终态。
    #[inline]
    #[must_use]
    pub const fn just_settled(&self) -> bool {
        self.just_settled
    }

    /// 只读访问底层 [`PresenceMotion`]。
    #[inline]
    #[must_use]
    pub const fn motion(&self) -> &PresenceMotion {
        &self.motion
    }
}

/// [`crate::ViewBuilder::use_presence_motion`] 返回的当前帧只读状态快照。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceMotionOutput {
    /// 当前帧采样数值（`phase`、`progress`、`movement_progress`、`opacity`、`active`）。
    pub sample: PresenceSample,
    /// 当前生效的 Ghost 策略。
    pub ghost_policy: GhostPolicy,
    /// 最近一次触发的抑制位。
    pub suppression: PresenceSuppressionReason,
    /// 当前帧是否应挂载活体业务子树（退场帧立即为 `false`，杜绝双影与交互残留）。
    pub should_mount_live: bool,
    /// 当前帧是否应重放只读 Ghost 退场视觉层。
    pub should_emit_ghost: bool,
}

impl PresenceMotionOutput {
    /// 当前生命周期三态阶段。
    #[inline]
    #[must_use]
    pub const fn phase(self) -> PresencePhase {
        self.sample.phase
    }

    /// 当前归一化可见进度（`0.0..=1.0`）。
    #[inline]
    #[must_use]
    pub const fn progress(self) -> f32 {
        self.sample.progress
    }

    /// 经位移分类门控后的进度（`0.0..=1.0`）。
    #[inline]
    #[must_use]
    pub const fn movement_progress(self) -> f32 {
        self.sample.movement_progress
    }

    /// 经淡变分类门控后的不透明度（`0.0..=1.0`）。
    #[inline]
    #[must_use]
    pub const fn opacity(self) -> f32 {
        self.sample.opacity
    }

    /// 当前是否仍在过渡中。
    #[inline]
    #[must_use]
    pub const fn is_active(self) -> bool {
        self.sample.active
    }
}

/// 分栏方向切换（`Vertical ↔ Horizontal`）的只读 Ghost 交叉淡出状态机。
///
/// 严格禁止非等比拉伸（[`Self::scale_x`] 与 [`Self::scale_y`] 恒返回 `1.0`），
/// 仅归属 [`MotionCategory::SurfaceFade`]。
#[derive(Clone, Debug, Default)]
pub struct OrientationCrossFadeState {
    last_orientation: Option<SplitOrientation>,
    active: bool,
    elapsed: f32,
    duration: f32,
    progress: f32,
    outgoing_ghost: GhostSnapshotPayload,
}

impl OrientationCrossFadeState {
    /// 构造默认静息态方向切换交叉淡出器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_orientation: None,
            active: false,
            elapsed: 0.0,
            duration: DEFAULT_ORIENTATION_CROSS_FADE_SECS,
            progress: 1.0,
            outgoing_ghost: GhostSnapshotPayload::Suppressed,
        }
    }

    /// 同步声明式方向；若方向变化返回 `true`（表示触发了方向切换合并抢占）。
    pub fn sync_orientation(
        &mut self,
        orientation: SplitOrientation,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
    ) -> bool {
        self.sync_orientation_with_payloads(
            orientation,
            ghost_policy,
            policy,
            suppression,
            bounds,
            primitives,
            &[],
        )
    }

    /// 同步声明式方向并携带图元引用的局部载荷切片；若方向变化返回 `true`。
    #[expect(clippy::too_many_arguments)]
    pub fn sync_orientation_with_payloads(
        &mut self,
        orientation: SplitOrientation,
        ghost_policy: GhostPolicy,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        payloads: &[GpuPayload],
    ) -> bool {
        match self.last_orientation {
            None => {
                self.last_orientation = Some(orientation);
                false
            }
            Some(prev) if prev == orientation => {
                if self.active
                    && (policy.should_snap_for(MotionCategory::SurfaceFade, false)
                        || suppression.suppresses_exit()
                        || !ghost_policy.allows_ghost())
                {
                    self.snap();
                }
                false
            }
            Some(_) => {
                self.last_orientation = Some(orientation);
                let snap = policy.should_snap_for(MotionCategory::SurfaceFade, false)
                    || suppression.suppresses_exit()
                    || !ghost_policy.allows_ghost();
                if snap {
                    self.snap();
                    return true;
                }
                self.outgoing_ghost = if payloads.is_empty() {
                    GhostSnapshotPayload::capture_for_policy(ghost_policy, bounds, primitives)
                } else {
                    GhostSnapshotPayload::capture_for_policy_with_payloads(
                        ghost_policy,
                        bounds,
                        primitives,
                        payloads,
                    )
                };
                self.active = true;
                self.elapsed = 0.0;
                self.duration = DEFAULT_ORIENTATION_CROSS_FADE_SECS;
                self.progress = 0.0;
                true
            }
        }
    }

    /// 推进方向切换交叉淡出 `dt` 秒；返回 `(changed, still_animating)`。
    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> (bool, bool) {
        if !self.active {
            return (false, false);
        }
        if policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            self.snap();
            return (true, false);
        }
        let dur = policy
            .effective_duration_for(MotionCategory::SurfaceFade, DurationToken::PopupSlide)
            .max(1e-4);
        self.elapsed += dt.max(0.0);
        if self.elapsed >= dur {
            self.snap();
            (true, false)
        } else {
            self.progress = (self.elapsed / dur).clamp(0.0, 1.0);
            (true, true)
        }
    }

    /// 立即吸附至新方向终态并清空旧方向 Ghost 快照。
    pub fn snap(&mut self) {
        self.active = false;
        self.elapsed = 0.0;
        self.progress = 1.0;
        self.outgoing_ghost.clear();
    }

    /// 当前是否正在进行方向交叉淡出。
    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 当前归一化交叉淡出进度（`0.0..=1.0`）。
    #[inline]
    #[must_use]
    pub const fn progress(&self) -> f32 {
        self.progress
    }

    /// 新方向内容不透明度（`0.0 -> 1.0`）。
    #[inline]
    #[must_use]
    pub const fn incoming_opacity(&self) -> f32 {
        if self.active { self.progress } else { 1.0 }
    }

    /// 旧方向 Ghost 不透明度（`1.0 -> 0.0`）。
    #[inline]
    #[must_use]
    pub const fn outgoing_opacity(&self) -> f32 {
        if self.active {
            1.0 - self.progress
        } else {
            0.0
        }
    }

    /// 严禁非等比缩放：横向缩放恒为 `1.0`。
    #[inline]
    #[must_use]
    pub const fn scale_x(&self) -> f32 {
        1.0
    }

    /// 严禁非等比缩放：纵向缩放恒为 `1.0`。
    #[inline]
    #[must_use]
    pub const fn scale_y(&self) -> f32 {
        1.0
    }

    /// 只读访问旧方向退场 Ghost 快照。
    #[inline]
    #[must_use]
    pub const fn outgoing_ghost(&self) -> &GhostSnapshotPayload {
        &self.outgoing_ghost
    }

    /// 最近一次记录的分栏方向。
    #[inline]
    #[must_use]
    pub const fn last_orientation(&self) -> Option<SplitOrientation> {
        self.last_orientation
    }
}

/// [`crate::ViewBuilder::dynamic_split_panes`] 中的单个声明式动态分栏条目。
pub struct DynamicSplitPaneEntry<'a> {
    /// 跨帧稳定的业务键（严禁使用数组下标）。
    pub key: u64,
    /// 相对弹性权重（必须为正有限值，默认 `1.0`）。
    pub weight: f32,
    /// 可选最小主轴尺寸（逻辑像素）。
    pub min_extent: f32,
    /// 本分栏独立 Ghost 策略覆写（默认跟随容器策略）。
    pub ghost_policy: Option<GhostPolicy>,
    /// 是否包含外部纹理/媒体/3D/自定义绘制视口（为 `true` 时强制至少降级至 `ShellPlaceholder`）。
    pub external_viewport: bool,
    /// 分栏内容构建闭包。
    pub build: Box<dyn FnOnce(&mut crate::ViewBuilder<'_>) + 'a>,
}

impl<'a> DynamicSplitPaneEntry<'a> {
    /// 构造一个带稳定 `key` 的动态分栏条目。
    #[must_use]
    pub fn new(key: u64, build: impl FnOnce(&mut crate::ViewBuilder<'_>) + 'a) -> Self {
        Self {
            key,
            weight: 1.0,
            min_extent: 0.0,
            ghost_policy: None,
            external_viewport: false,
            build: Box::new(build),
        }
    }

    /// 设置相对弹性权重。
    #[must_use]
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = if weight.is_finite() && weight > 0.0 {
            weight
        } else {
            1.0
        };
        self
    }

    /// 设置最小主轴尺寸（逻辑像素）。
    #[must_use]
    pub fn with_min_extent(mut self, min_extent: f32) -> Self {
        self.min_extent = if min_extent.is_finite() && min_extent > 0.0 {
            min_extent
        } else {
            0.0
        };
        self
    }

    /// 显式覆写本分栏的退场 Ghost 策略。
    #[must_use]
    pub const fn with_ghost_policy(mut self, policy: GhostPolicy) -> Self {
        self.ghost_policy = Some(policy);
        self
    }

    /// 标记本分栏包含外部纹理/媒体/3D/自定义绘制视口。
    #[must_use]
    pub const fn with_external_viewport(mut self, external: bool) -> Self {
        self.external_viewport = external;
        self
    }

    /// 解析本分栏最终生效的退场 Ghost 策略。
    #[must_use]
    pub const fn resolve_ghost_policy(&self, default_policy: GhostPolicy) -> GhostPolicy {
        let base = match self.ghost_policy {
            Some(p) => p,
            None => default_policy,
        };
        if self.external_viewport && matches!(base, GhostPolicy::Snapshot) {
            GhostPolicy::ShellPlaceholder
        } else {
            base
        }
    }
}

/// [`crate::ViewBuilder::dynamic_split_panes`] 的容器配置。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DynamicSplitPanesConfig {
    /// 排布方向（与工作区 `SplitOrientation` / `SplitNode` 拓扑对齐）。
    pub orientation: SplitOrientation,
    /// 分隔条宽度（逻辑像素）。
    pub handle_size: f32,
    /// 默认退场 Ghost 策略。
    pub ghost_policy: GhostPolicy,
    /// 确定性数据集世代号（变更时 0ms 瞬切同步基线）。
    pub dataset_epoch: u64,
    /// 显式抑制开关（为 `true` 时 0ms 瞬切并清空退场 Ghost）。
    pub suppressed: bool,
}

impl Default for DynamicSplitPanesConfig {
    fn default() -> Self {
        Self::new(SplitOrientation::Horizontal)
    }
}

impl DynamicSplitPanesConfig {
    /// 构造指定方向的默认动态多栏配置。
    #[must_use]
    pub const fn new(orientation: SplitOrientation) -> Self {
        Self {
            orientation,
            handle_size: 4.0,
            ghost_policy: GhostPolicy::Snapshot,
            dataset_epoch: 0,
            suppressed: false,
        }
    }

    /// 设置分隔条尺寸（逻辑像素）。
    #[must_use]
    pub fn with_handle_size(mut self, handle_size: f32) -> Self {
        self.handle_size = if handle_size.is_finite() && handle_size >= 0.0 {
            handle_size
        } else {
            0.0
        };
        self
    }

    /// 设置默认退场 Ghost 策略。
    #[must_use]
    pub const fn with_ghost_policy(mut self, policy: GhostPolicy) -> Self {
        self.ghost_policy = policy;
        self
    }

    /// 设置数据集世代号。
    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    /// 设置显式抑制开关。
    #[must_use]
    pub const fn with_suppressed(mut self, suppressed: bool) -> Self {
        self.suppressed = suppressed;
        self
    }
}

/// 单个活跃退场动态分栏的只读 Ghost 状态。
#[derive(Clone, Debug)]
pub struct DynamicExitingPane {
    /// 被移除分栏的稳定 `pane_key`。
    pub key: u64,
    /// 退场状态机。
    pub motion: PresenceMotion,
    /// 退场只读 Ghost 载荷。
    pub ghost: GhostSnapshotPayload,
}

/// 动态多栏（`dynamic_split_panes`）单帧对账结果。
#[derive(Clone, Debug, Default)]
pub struct DynamicSplitPanesSyncOutcome {
    /// 是否存在任意活跃过渡（新增、移除、重排或方向交叉淡出）。
    pub is_transitioning: bool,
    /// 是否因方向切换抢占合并了其他过渡。
    pub orientation_preempted: bool,
    /// 当前帧是否应为每个分栏应用的新方向不透明度。
    pub content_opacity: f32,
}

/// 由 [`crate::WidgetStateStore`] 托管的动态多栏运行时状态。
#[derive(Clone, Debug, Default)]
pub struct DynamicSplitPanesRuntimeState {
    last_order: Vec<u64>,
    last_policies: FxHashMap<u64, GhostPolicy>,
    last_dataset_epoch: Option<u64>,
    entering_panes: FxHashMap<u64, PresenceMotion>,
    exiting_panes: Vec<DynamicExitingPane>,
    reordering_keys: FxHashSet<u64>,
    reorder_elapsed: f32,
    reorder_duration: f32,
    orientation_fade: OrientationCrossFadeState,
    needs_layout_align: bool,
    last_container_bounds: Rect,
    last_container_primitives: Vec<GpuPrimitiveInstance>,
    last_container_payloads: Vec<GpuPayload>,
    last_pane_snapshots: FxHashMap<u64, (Rect, Vec<GpuPrimitiveInstance>, Vec<GpuPayload>)>,
}

impl DynamicSplitPanesRuntimeState {
    /// 构造空动态多栏运行态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录上一帧容器整体只读图元快照（用于方向切换交叉淡出）。
    pub fn record_container_snapshot(
        &mut self,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        policy: GhostPolicy,
    ) {
        self.last_container_bounds = bounds;
        self.last_container_payloads.clear();
        if policy.captures_primitives() {
            self.last_container_primitives.clear();
            self.last_container_primitives.extend_from_slice(primitives);
        } else {
            self.last_container_primitives.clear();
        }
    }

    /// 记录上一帧容器整体只读图元及辅助载荷快照（用于方向切换交叉淡出）。
    pub fn record_container_snapshot_with_payloads(
        &mut self,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        policy: GhostPolicy,
    ) {
        self.last_container_bounds = bounds;
        if policy.captures_primitives() {
            collect_primitives_with_payloads(
                primitives,
                collector_payloads,
                &mut self.last_container_primitives,
                &mut self.last_container_payloads,
            );
        } else {
            self.last_container_primitives.clear();
            self.last_container_payloads.clear();
        }
    }

    /// 记录上一帧单个分栏槽位的只读图元快照（用于分栏移除 Ghost 退场）。
    pub fn record_pane_snapshot(
        &mut self,
        pane_key: u64,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        policy: GhostPolicy,
    ) {
        let entry = self
            .last_pane_snapshots
            .entry(pane_key)
            .or_insert_with(|| (Rect::ZERO, Vec::new(), Vec::new()));
        entry.0 = bounds;
        entry.2.clear();
        if policy.captures_primitives() {
            entry.1.clear();
            entry.1.extend_from_slice(primitives);
        } else {
            entry.1.clear();
        }
    }

    /// 记录上一帧单个分栏槽位的只读图元及辅助载荷快照（用于分栏移除 Ghost 退场）。
    pub fn record_pane_snapshot_with_payloads(
        &mut self,
        pane_key: u64,
        bounds: Rect,
        primitives: &[GpuPrimitiveInstance],
        collector_payloads: &[GpuPayload],
        policy: GhostPolicy,
    ) {
        let entry = self
            .last_pane_snapshots
            .entry(pane_key)
            .or_insert_with(|| (Rect::ZERO, Vec::new(), Vec::new()));
        entry.0 = bounds;
        if policy.captures_primitives() {
            collect_primitives_with_payloads(
                primitives,
                collector_payloads,
                &mut entry.1,
                &mut entry.2,
            );
        } else {
            entry.1.clear();
            entry.2.clear();
        }
    }

    /// 对账当前帧声明式稳定 `pane_key` 列表。
    pub fn sync_panes(
        &mut self,
        panes: &[(u64, GhostPolicy)],
        config: &DynamicSplitPanesConfig,
        policy: MotionPolicy,
        external_suppression: PresenceSuppressionReason,
    ) -> DynamicSplitPanesSyncOutcome {
        let mut seen_keys = FxHashSet::with_capacity_and_hasher(panes.len(), Default::default());
        for &(k, _) in panes {
            debug_assert!(
                seen_keys.insert(k),
                "DynamicSplitPanesRuntimeState::sync_panes: duplicate pane_key {k:#x}"
            );
        }
        let mut suppression = external_suppression;
        if config.suppressed {
            suppression |= PresenceSuppressionReason::DRAG_PREEMPT;
        }
        let is_first_frame = self.last_dataset_epoch.is_none();
        if let Some(prev_epoch) = self.last_dataset_epoch {
            if prev_epoch != config.dataset_epoch {
                suppression |= PresenceSuppressionReason::DATASET_EPOCH_CHANGE;
            }
        }
        self.last_dataset_epoch = Some(config.dataset_epoch);

        let orientation_preempted = self.orientation_fade.sync_orientation_with_payloads(
            config.orientation,
            config.ghost_policy,
            policy,
            suppression,
            self.last_container_bounds,
            &self.last_container_primitives,
            &self.last_container_payloads,
        );

        let current_order: Vec<u64> = panes.iter().map(|(k, _)| *k).collect();
        let current_set: FxHashSet<u64> = current_order.iter().copied().collect();

        if is_first_frame {
            self.last_order = current_order;
            self.last_policies = panes.iter().copied().collect();
            return DynamicSplitPanesSyncOutcome {
                is_transitioning: self.is_transitioning(),
                orientation_preempted,
                content_opacity: self.orientation_fade.incoming_opacity(),
            };
        }

        // 并发方向切换或显式抑制/世代换代：抢占合并，杜绝双状态机叠加。
        if orientation_preempted || suppression.suppresses_exit() {
            self.entering_panes.clear();
            self.exiting_panes.clear();
            self.reordering_keys.clear();
            self.reorder_elapsed = 0.0;
            self.last_order = current_order;
            self.last_policies = panes.iter().copied().collect();
            return DynamicSplitPanesSyncOutcome {
                is_transitioning: self.orientation_fade.is_active(),
                orientation_preempted,
                content_opacity: self.orientation_fade.incoming_opacity(),
            };
        }

        let prev_positions: FxHashMap<u64, usize> = self
            .last_order
            .iter()
            .enumerate()
            .map(|(i, &k)| (k, i))
            .collect();

        let mut animated_budget =
            self.entering_panes.len() + self.exiting_panes.len() + self.reordering_keys.len();

        // 1. 移除分栏：立即进入只读 Ghost 退场队列（受 MAX_ANIMATED_ITEMS 护栏限制）。
        let removed_keys: Vec<u64> = self
            .last_order
            .iter()
            .copied()
            .filter(|k| !current_set.contains(k))
            .collect();
        for removed_key in removed_keys {
            self.entering_panes.remove(&removed_key);
            self.reordering_keys.remove(&removed_key);
            let prev_snapshot = self.last_pane_snapshots.remove(&removed_key);
            let pane_policy = self
                .last_policies
                .get(&removed_key)
                .copied()
                .unwrap_or(config.ghost_policy);
            if !pane_policy.allows_ghost() || animated_budget >= MAX_ANIMATED_ITEMS {
                continue;
            }
            let opts = PresenceMotionOptions::new(
                MotionToken::OverlayEnter,
                MotionToken::OverlayExit,
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                pane_policy,
            );
            let mut motion = PresenceMotion::settled(true, opts);
            let outcome = motion.reverse_to_exit(
                opts.movement_category,
                opts.fade_category,
                policy,
                suppression,
            );
            if outcome.keep_animating {
                let (pane_bounds, pane_prims, pane_payloads) = prev_snapshot
                    .as_ref()
                    .map_or((Rect::ZERO, &[][..], &[][..]), |(b, p, pl)| {
                        (*b, p.as_slice(), pl.as_slice())
                    });
                let ghost = if pane_payloads.is_empty() {
                    GhostSnapshotPayload::capture_for_policy(pane_policy, pane_bounds, pane_prims)
                } else {
                    GhostSnapshotPayload::capture_for_policy_with_payloads(
                        pane_policy,
                        pane_bounds,
                        pane_prims,
                        pane_payloads,
                    )
                };
                if ghost.is_active() {
                    self.exiting_panes.retain(|e| e.key != removed_key);
                    self.exiting_panes.push(DynamicExitingPane {
                        key: removed_key,
                        motion,
                        ghost,
                    });
                    animated_budget += 1;
                }
            }
        }

        // 2. 新增分栏与同键反相重开。
        for (idx, &(pane_key, pane_policy)) in panes.iter().enumerate() {
            if let Some(exiting_pos) = self.exiting_panes.iter().position(|e| e.key == pane_key) {
                let mut exiting = self.exiting_panes.remove(exiting_pos);
                let outcome = exiting.motion.reverse_to_enter(
                    MotionCategory::LayoutTransition,
                    MotionCategory::SurfaceFade,
                    policy,
                    suppression,
                );
                if outcome.keep_animating {
                    self.entering_panes.insert(pane_key, exiting.motion);
                }
                continue;
            }
            match prev_positions.get(&pane_key).copied() {
                None => {
                    if animated_budget >= MAX_ANIMATED_ITEMS {
                        continue;
                    }
                    let opts = PresenceMotionOptions::new(
                        MotionToken::OverlayEnter,
                        MotionToken::OverlayExit,
                        MotionCategory::LayoutTransition,
                        MotionCategory::SurfaceFade,
                        pane_policy,
                    );
                    let mut motion = PresenceMotion::settled(false, opts);
                    let outcome = motion.reverse_to_enter(
                        opts.movement_category,
                        opts.fade_category,
                        policy,
                        suppression,
                    );
                    if outcome.keep_animating {
                        self.entering_panes.insert(pane_key, motion);
                        animated_budget += 1;
                    }
                }
                Some(prev_idx) if prev_idx != idx => {
                    if !policy.should_snap_for(MotionCategory::LayoutTransition, false)
                        && animated_budget < MAX_ANIMATED_ITEMS
                        && self.reordering_keys.insert(pane_key)
                    {
                        self.reorder_elapsed = 0.0;
                        self.reorder_duration = DEFAULT_ORIENTATION_CROSS_FADE_SECS;
                        animated_budget += 1;
                    }
                }
                Some(_) => {}
            }
        }

        self.last_order = current_order;
        self.last_policies = panes.iter().copied().collect();

        DynamicSplitPanesSyncOutcome {
            is_transitioning: self.is_transitioning(),
            orientation_preempted,
            content_opacity: self.orientation_fade.incoming_opacity(),
        }
    }

    /// 在 `AppRuntime::tick(dt)` 中推进全部活跃子状态机。
    ///
    /// 返回 `(changed, still_animating, needs_layout)`：中间帧保持 `needs_layout = false`
    /// （`Tier1ZeroLayout`），仅在收敛帧置 `needs_layout = true` 对齐最终布局。
    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> (bool, bool, bool) {
        let mut changed = false;

        let (fade_changed, fade_still) = self.orientation_fade.step(dt, policy);
        changed |= fade_changed;

        let mut settled_entering = Vec::new();
        for (&k, motion) in &mut self.entering_panes {
            let outcome = motion.step(
                dt,
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                policy,
                PresenceSuppressionReason::NONE,
            );
            changed = true;
            if !outcome.keep_animating {
                settled_entering.push(k);
            }
        }
        for k in settled_entering {
            self.entering_panes.remove(&k);
        }

        if !self.exiting_panes.is_empty() {
            let mut still_exiting = Vec::with_capacity(self.exiting_panes.len());
            for mut exiting in self.exiting_panes.drain(..) {
                let outcome = exiting.motion.step(
                    dt,
                    MotionCategory::LayoutTransition,
                    MotionCategory::SurfaceFade,
                    policy,
                    PresenceSuppressionReason::NONE,
                );
                changed = true;
                if outcome.keep_animating && !outcome.clear_ghost {
                    still_exiting.push(exiting);
                }
            }
            self.exiting_panes = still_exiting;
        }

        if !self.reordering_keys.is_empty() {
            changed = true;
            if policy.should_snap_for(MotionCategory::LayoutTransition, false) {
                self.reordering_keys.clear();
                self.reorder_elapsed = 0.0;
            } else {
                let dur = policy
                    .effective_duration_for(
                        MotionCategory::LayoutTransition,
                        DurationToken::PopupSlide,
                    )
                    .max(1e-4);
                self.reorder_elapsed += dt.max(0.0);
                if self.reorder_elapsed >= dur {
                    self.reordering_keys.clear();
                    self.reorder_elapsed = 0.0;
                }
            }
        }

        let still_animating = fade_still
            || !self.entering_panes.is_empty()
            || !self.exiting_panes.is_empty()
            || !self.reordering_keys.is_empty();
        let needs_layout = changed && !still_animating;
        if needs_layout {
            self.needs_layout_align = true;
        }
        (changed, still_animating, needs_layout)
    }

    /// 供 `ScopedFreeze` 后台切页调用：立即吸附全部过渡并释放退场 Ghost。
    pub fn snap_all(&mut self) -> bool {
        let was_active = self.is_transitioning();
        self.orientation_fade.snap();
        self.entering_panes.clear();
        self.exiting_panes.clear();
        self.reordering_keys.clear();
        self.reorder_elapsed = 0.0;
        was_active
    }

    /// 返回当前是否存在任意活跃过渡（增删/重排/方向切换）。
    #[inline]
    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        self.orientation_fade.is_active()
            || !self.entering_panes.is_empty()
            || !self.exiting_panes.is_empty()
            || !self.reordering_keys.is_empty()
    }

    /// 返回当前正在退场的 Ghost 分栏数量。
    #[inline]
    #[must_use]
    pub fn exiting_pane_count(&self) -> usize {
        self.exiting_panes.len()
    }

    /// 返回当前正在入场的分栏数量。
    #[inline]
    #[must_use]
    pub fn entering_pane_count(&self) -> usize {
        self.entering_panes.len()
    }

    /// 返回当前正在重排过渡的分栏数量。
    #[inline]
    #[must_use]
    pub fn reordering_pane_count(&self) -> usize {
        self.reordering_keys.len()
    }

    /// 查询当前活跃退场 Ghost 只读切片。
    #[inline]
    #[must_use]
    pub fn exiting_panes(&self) -> &[DynamicExitingPane] {
        &self.exiting_panes
    }

    /// 查询当前方向切换状态。
    #[inline]
    #[must_use]
    pub const fn orientation_fade(&self) -> &OrientationCrossFadeState {
        &self.orientation_fade
    }

    /// 查询指定分栏当前是否处于入场过渡及不透明度。
    #[must_use]
    pub fn pane_enter_opacity(&self, pane_key: u64, policy: MotionPolicy) -> f32 {
        let enter_op = self.entering_panes.get(&pane_key).map_or(1.0, |m| {
            m.sample(
                MotionCategory::LayoutTransition,
                MotionCategory::SurfaceFade,
                policy,
            )
            .opacity
        });
        (enter_op * self.orientation_fade.incoming_opacity()).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_snapshot_payload_preserves_and_relocates_glyph_payloads() {
        let mut src_payloads = vec![GpuPayload::default(); 8];
        let uv_payload = GpuPayload {
            p0: [0.25, 0.5],
            p1: [0.375, 0.625],
            ..Default::default()
        };
        src_payloads.push(uv_payload);
        let glyph = GpuPrimitiveInstance {
            prim_type_and_flags: u32::from(unbound_gpu::data::PrimType::Glyph as u8),
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, 1.0),
            extra_payload_idx: 8,
            ..Default::default()
        };
        let ghost = GhostSnapshotPayload::capture_for_policy_with_payloads(
            GhostPolicy::Snapshot,
            Rect::new(0.0, 0.0, 120.0, 80.0),
            &[glyph],
            &src_payloads,
        );
        let mut collector = unbound_widgets::SceneCollector::new(0);
        collector.payloads.push(GpuPayload {
            p0: [7.0, 7.0],
            p1: [8.0, 8.0],
            ..Default::default()
        });
        let replayed = replay_ghost_payload_into_collector(&mut collector, &ghost, 10, 0.5);
        assert_eq!(replayed, 1);
        assert_eq!(collector.primitives.len(), 1);
        let idx = collector.primitives[0].extra_payload_idx as usize;
        assert_eq!(idx, 1);
        let got = collector.payloads[idx];
        assert_eq!((got.p0, got.p1), (uv_payload.p0, uv_payload.p1));
    }
}
