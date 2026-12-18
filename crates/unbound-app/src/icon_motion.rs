//! `AppRuntime` 稀疏托管图标微动效控制器与 0-FPS 休眠闭环（Spec `#1918` / `#1922`）。
//!
//! 复刻 ADR-0129 托管范式，零侵入全仓控件 `State` 与 `UiWidget::tick` 签名：
//! - 稀疏表主键为 `(owner_node_key, slot_id)`，支持 `IconMotionBinding::trigger_node`
//!   绑定复合控件独立子热区（如密码框小眼睛、列头排序键、标签关闭键）；
//! - 复用 [`IconHoverBudgetManager`] 强制每窗 `MAX_CONCURRENT_HOVER_ICONS = 4` 并发 LRU；
//! - 单趟渲染期求值原地改写 [`IconDrawCommand`]：静止/抑制态 O(1) 短路零分配零变换条目，
//!   Tier A 合成 `GpuTransform`（置位 `TRANSFORM_ANIMATED_BIT`），Tier B 经 `FluentIcon::motion_rig()`
//!   求值 `LayeredIconSource` 并硬钳制子层变换，Tier C 原地写入 `progress` 与 `reduced_motion`；
//! - 严格 0-FPS 休眠：`PendingDelay`/`PendingDwell` 等待期仅通过 [`Self::next_discrete_wake_in`]
//!   上报 `AnimationDemand::After`，收敛末帧标 `DirtyFlags::PAINT` 输出 `transform_idx == 0` 后即刻休眠，
//!   窗口失焦/最小化广播 `HardSuppress`，帧末按 `seen_frame == current_frame` 纪元 GC 回收卸载/离屏节点。

use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_anim::{
    IconHoverBudgetManager, IconMotionEvent, IconMotionOverride, IconMotionProfile,
    IconMotionSample, IconMotionSlotKey, IconMotionSpec, IconMotionTier, MotionCategory,
    MotionPolicy, OneShotTrigger, RotationExemption, asymmetric_one_shot_envelope,
};
use unbound_gpu::data::{GpuTransform, TRANSFORM_ANIMATED_BIT, TRANSFORM_INDEX_MASK};
use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, CustomIconRig, IconLayerColor, IconLayerTransform,
    IconMotionRig, IconSource, LayeredIconSource, RigWaveform,
};
use unbound_theme::Token;

/// 次级状态形变通道（双通道复合图标，如密码框眼睛斜杠）使用的稳定槽位高位掩码。
const SECONDARY_SLOT_BIT: u16 = 0x8000;
use unbound_math::{Affine2, Vec2};
use unbound_widgets::IconDrawCommand;

/// 图标微动效控制器单帧步进结果（驱动 `AppRuntime` 零重排 `DirtyFlags::PAINT` 与收敛末帧）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct IconMotionTickOutcome {
    /// 本帧是否需要标记 `DirtyFlags::PAINT` 重绘（等待期 `PendingDelay`/`PendingDwell` 严格为 `false`）。
    pub repaint: bool,
    /// 本帧是否有任意槽位从连续动画收敛回静止态（需要输出 1 帧 `transform_idx == 0` 末帧后立即休眠）。
    pub converged_this_frame: bool,
    /// 本步进之后是否仍存在连续动画槽位（对应 `has_continuous_animations()`）。
    pub has_continuous: bool,
}

#[derive(Copy, Clone, Debug)]
struct SlotMeta {
    trigger_node: u64,
    spec: IconMotionSpec,
    last_state_target: Option<f32>,
    last_disabled: bool,
    was_animating: bool,
    step_dirty: bool,
}

/// 窗口级稀疏托管图标微动效控制器（挂载于 `AppRuntime`）。
#[derive(Clone, Debug)]
pub struct IconMotionController {
    budget: IconHoverBudgetManager,
    slot_meta: FxHashMap<IconMotionSlotKey, SlotMeta>,
    trigger_index: FxHashMap<u64, Vec<IconMotionSlotKey>>,
    active_hovered: FxHashSet<u64>,
    active_pressed: FxHashSet<u64>,
    active_focused: Option<u64>,
    clock_origin: Instant,
    clock_secs: f64,
    current_frame: u64,
}

impl Default for IconMotionController {
    fn default() -> Self {
        Self::new()
    }
}

impl IconMotionController {
    /// 创建空的窗口级图标微动效控制器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            budget: IconHoverBudgetManager::new(),
            slot_meta: FxHashMap::default(),
            trigger_index: FxHashMap::default(),
            active_hovered: FxHashSet::default(),
            active_pressed: FxHashSet::default(),
            active_focused: None,
            clock_origin: Instant::now(),
            clock_secs: 0.0,
            current_frame: 0,
        }
    }

    /// 返回当前托管的稀疏槽位总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.budget.len()
    }

    /// 返回当前托管表是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.budget.is_empty()
    }

    /// 返回当前计入悬停并发配额的活跃 `OneShot` 槽位数（保证 `<= MAX_CONCURRENT_HOVER_ICONS`）。
    #[must_use]
    pub fn active_hover_count(&self) -> usize {
        self.budget.active_hover_count()
    }

    /// 返回累计触发的 LRU 淘汰次数。
    #[must_use]
    pub const fn eviction_count(&self) -> u64 {
        self.budget.eviction_count()
    }

    /// 返回是否存在任意需要连续动画帧驱动的槽位（并入 `AppRuntime::has_active_animations()`）。
    #[must_use]
    pub fn has_continuous_animations(&self) -> bool {
        self.budget.has_continuous_animations()
    }

    /// 返回所有 `PendingDelay` / `PendingDwell` 槽位中最近的离散唤醒剩余时长（并入 `AppRuntime::next_wake_in()`）。
    #[must_use]
    pub fn next_discrete_wake_in(&self) -> Option<Duration> {
        self.budget.next_discrete_wake_in(self.now_instant())
    }

    /// 返回当前与运行时虚拟时钟对齐的确定性 `Instant`。
    #[inline]
    fn now_instant(&self) -> Instant {
        let secs = if self.clock_secs.is_finite() && self.clock_secs > 0.0 {
            self.clock_secs
        } else {
            0.0
        };
        self.clock_origin + Duration::from_secs_f64(secs)
    }

    /// 同步运行时的虚拟时钟（秒，不推进动画进度）。
    pub fn sync_clock(&mut self, clock_secs: f64) {
        if clock_secs.is_finite() && clock_secs > self.clock_secs {
            self.clock_secs = clock_secs;
        }
    }

    /// 标记新渲染帧开始，更新帧纪元供帧末 [`Self::gc_unseen`] 回收卸载/离屏槽位。
    pub fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
        self.budget.begin_frame(frame);
    }

    /// 帧末纪元 GC：精准回收本帧未发射（卸载或离屏）的稀疏槽位、元数据与热区反向索引。
    pub fn gc_unseen(&mut self, current_frame: u64) {
        if self.budget.is_empty() && self.slot_meta.is_empty() {
            return;
        }
        self.budget.gc_unseen(current_frame);
        let budget = &self.budget;
        let mut removed_any = false;
        self.slot_meta.retain(|key, _| {
            let keep = budget.slot_state(*key).is_some();
            if !keep {
                removed_any = true;
            }
            keep
        });
        if removed_any {
            self.trigger_index.retain(|_, keys| {
                keys.retain(|key| self.slot_meta.contains_key(key));
                !keys.is_empty()
            });
        }
    }

    /// 处理 `AppEvent::NodePointerEnter { node, .. }`。
    ///
    /// 返回 `true` 仅当至少一个槽位立刻进入连续动画或可见进度变化；
    /// 进入 `PendingDelay` / `PendingDwell` 等待期时返回 `false` 以确保等待期零重绘。
    pub fn on_node_pointer_enter(&mut self, node: u64, policy: MotionPolicy) -> bool {
        self.active_hovered.insert(node);
        self.dispatch_to_trigger_node(node, IconMotionEvent::HoverEnter, policy)
    }

    /// 处理 `AppEvent::NodePointerLeave { node }`。
    ///
    /// 若槽位仅在 `PendingDelay` / `PendingDwell` 等待期取消回 `Idle`，返回 `false` 保持全程零重绘。
    pub fn on_node_pointer_leave(&mut self, node: u64, policy: MotionPolicy) -> bool {
        self.active_hovered.remove(&node);
        self.dispatch_to_trigger_node(node, IconMotionEvent::HoverLeave, policy)
    }

    /// 处理指针按下事件（100% 豁免悬停冷却，优先级 `P2`）。
    pub fn on_node_press(&mut self, node: u64, policy: MotionPolicy) -> bool {
        self.active_pressed.insert(node);
        self.dispatch_to_trigger_node(node, IconMotionEvent::Press, policy)
    }

    /// 处理指针释放事件（100% 豁免悬停冷却，优先级 `P2`）。
    pub fn on_node_release(&mut self, node: u64, policy: MotionPolicy) -> bool {
        self.active_pressed.remove(&node);
        self.dispatch_to_trigger_node(node, IconMotionEvent::Release, policy)
    }

    /// 指针在空白区域释放时，向全部曾记录为按压态的节点补发 `Release`。
    pub fn on_release_all(&mut self, policy: MotionPolicy) -> bool {
        if self.active_pressed.is_empty() {
            return false;
        }
        let pressed: Vec<u64> = self.active_pressed.drain().collect();
        let mut repaint = false;
        for node in pressed {
            repaint |= self.dispatch_to_trigger_node(node, IconMotionEvent::Release, policy);
        }
        repaint
    }

    /// 处理键盘焦点切换边沿（`FocusVisible` 100% 豁免冷却）。
    pub fn on_focus_changed(
        &mut self,
        prev: Option<u64>,
        next: Option<u64>,
        focus_visible: bool,
        policy: MotionPolicy,
    ) -> bool {
        if prev == next {
            return false;
        }
        self.active_focused = next;
        let mut repaint = false;
        if let Some(prev_node) = prev {
            repaint |=
                self.dispatch_to_trigger_node(prev_node, IconMotionEvent::FocusLeave, policy);
        }
        if let Some(next_node) = next
            && focus_visible
        {
            repaint |=
                self.dispatch_to_trigger_node(next_node, IconMotionEvent::FocusVisible, policy);
        }
        repaint
    }

    /// 向全部托管槽位广播最高优先级 `HardSuppress`（用于窗口失焦或最小化）。
    ///
    /// 立刻清空所有待触发 `PendingDelay` / `PendingDwell` 定时器、将 `OneShot`/`HoverDwellLoop`
    /// `SnapReset` 归零、暂停 `ActiveStateLoop`；若抑制前存在连续动画，返回 `true` 以触发 1 帧归零末帧重绘。
    pub fn on_hard_suppress_all(&mut self, policy: MotionPolicy) -> bool {
        self.active_hovered.clear();
        self.active_pressed.clear();
        if self.slot_meta.is_empty() {
            return false;
        }
        let now = self.now_instant();
        let had_continuous = self.budget.has_continuous_animations();
        let keys: Vec<(IconMotionSlotKey, IconMotionSpec)> = self
            .slot_meta
            .iter()
            .map(|(&k, meta)| (k, meta.spec))
            .collect();
        let mut repaint = had_continuous;
        for (key, spec) in keys {
            let before = self
                .budget
                .slot_state(key)
                .map(|st| st.resolve(now, policy, spec.category()));
            let after = self.budget.handle_event(
                key,
                spec,
                IconMotionEvent::HardSuppress,
                now,
                policy,
                spec.category(),
            );
            if let Some(meta) = self.slot_meta.get_mut(&key) {
                if meta.was_animating
                    || before.is_some_and(|b| {
                        b.is_animating || (b.progress - after.progress).abs() > 1e-4
                    })
                {
                    repaint = true;
                }
                meta.was_animating = false;
            }
        }
        repaint
    }

    /// 推进所有已托管图标微动效槽位一步（按各自 `MotionCategory` 独立应用 `MotionPolicy`）。
    ///
    /// - 等待期（`PendingDelay`/`PendingDwell` 未到期）：`repaint == false`，零重绘；
    /// - 播放期：返回 `repaint == true`、`has_continuous == true`；
    /// - 收敛末帧：返回 `repaint == true`、`converged_this_frame == true`、`has_continuous == false`，
    ///   由 `AppRuntime` 标 `DirtyFlags::PAINT` 输出最终 1 帧 `transform_idx == 0` 后即刻回归 0-FPS 休眠。
    pub fn step(
        &mut self,
        anim_dt: f32,
        clock_secs: f64,
        policy: MotionPolicy,
    ) -> IconMotionTickOutcome {
        self.sync_clock(clock_secs);
        if self.slot_meta.is_empty() {
            return IconMotionTickOutcome::default();
        }
        let now = self.now_instant();
        let keys: Vec<(IconMotionSlotKey, MotionCategory)> = self
            .slot_meta
            .iter()
            .map(|(&k, meta)| (k, meta.spec.category()))
            .collect();

        for meta in self.slot_meta.values_mut() {
            meta.step_dirty = false;
        }

        let mut repaint = false;
        let mut converged_this_frame = false;

        for (key, category) in keys {
            let before = self
                .budget
                .slot_state(key)
                .map(|st| st.resolve(now, policy, category));
            let Some(after) = self.budget.step_slot(key, anim_dt, now, policy, category) else {
                continue;
            };
            if let Some(meta) = self.slot_meta.get_mut(&key) {
                let prev_animating = meta.was_animating;
                let progress_changed =
                    before.is_some_and(|b| (b.progress - after.progress).abs() > 1e-4);
                let mut slot_dirty = false;
                if after.is_animating || progress_changed {
                    repaint = true;
                    slot_dirty = true;
                }
                if prev_animating && !after.is_animating {
                    repaint = true;
                    converged_this_frame = true;
                    slot_dirty = true;
                }
                meta.was_animating = after.is_animating;
                meta.step_dirty = slot_dirty;
            }
        }

        IconMotionTickOutcome {
            repaint,
            converged_this_frame,
            has_continuous: self.budget.has_continuous_animations(),
        }
    }

    /// 返回本步进中所有触发重绘或收敛末帧的槽位归属节点是否均满足给定谓词。
    #[must_use]
    pub fn all_step_dirty_owners_in(&self, mut pred: impl FnMut(u64) -> bool) -> bool {
        self.slot_meta
            .iter()
            .all(|(key, meta)| !meta.step_dirty || pred(key.owner_node_key))
    }

    /// 渲染期单趟求值并原地改写一组 [`IconDrawCommand`]。
    ///
    /// - 未绑定 `motion_slot` 或被 `Disabled`/M0 静默封顶：O(1) 短路零分配；
    /// - 静止/抑制态：严格复位 `cmd.transform_idx = 0`（零额外 `GpuTransform` 条目），恢复 1:1 物理像素锐利；
    /// - Tier C（原生 `IconSource::Animated` 或 M3+ `IconMotionRig::Analytic`）：就地写入 `progress` 与 `reduced_motion`，不新增 `GpuTransform`；
    /// - Tier B（M3+ `IconMotionRig::Layered`）：解析 `LayeredIconSource` 并对各子层 `IconLayerTransform` 执行槽位 `max_tier` 硬钳制，交由 `IconEmitContext::resolve_commands` 合成子层 `GpuTransform`；
    /// - Tier A（M1/M2 或无专属 Rig 图标）：按槽位 `max_tier` 硬钳制后压入 1 条组合 `GpuTransform`（运动期置位 `TRANSFORM_ANIMATED_BIT`）写回 `cmd.transform_idx`。
    pub fn apply_to_commands(
        &mut self,
        owner_node_key: u64,
        commands: &mut [IconDrawCommand],
        transforms: &mut Vec<GpuTransform>,
        parent_transform: Option<Affine2>,
        policy: MotionPolicy,
    ) {
        if commands.is_empty() {
            return;
        }
        let now = self.now_instant();

        for cmd in commands.iter_mut() {
            let Some(binding) = cmd.motion_slot else {
                continue;
            };

            let raw_spec = match binding.override_mode {
                IconMotionOverride::Disabled => None,
                IconMotionOverride::Default => {
                    let mut spec = binding.spec;
                    // 自定义刚体图标若声明 `preferred_duration()`，运行期接入并经槽位 `clamp_spec` 按 `max_tier` 硬钳制。
                    if let (IconSource::Rig(rig), IconMotionSpec::OneShot { duration, .. }) =
                        (&cmd.source, &mut spec)
                        && let Some(pref) = rig.preferred_duration()
                    {
                        *duration = pref;
                    }
                    Some(spec)
                }
                IconMotionOverride::Profile(profile) => {
                    // 槽位本身为 `StateMorph`（如 90° 展开指示器）时保留其状态机生命周期，
                    // 仅将 `profile` 用作角度目标与豁免参数；其余场景沿用 `profile.default_spec()`。
                    if matches!(binding.spec, IconMotionSpec::StateMorph { .. }) {
                        Some(binding.spec)
                    } else {
                        Some(profile.default_spec())
                    }
                }
                IconMotionOverride::Preset(preset) => Some(preset.default_spec()),
            };
            let eff_spec = raw_spec.and_then(|spec| binding.slot.clamp_spec(spec));
            let Some(eff_spec) = eff_spec else {
                // M0 静默槽位或显式 Disabled：强制归零，绝不压入 GpuTransform。
                cmd.transform_idx = 0;
                if let IconSource::Animated(ref mut anim) = cmd.source {
                    anim.reduced_motion = true;
                }
                continue;
            };

            let key = IconMotionSlotKey::new(owner_node_key, binding.slot_id);
            let trigger_node = binding.trigger_node.unwrap_or(owner_node_key);
            let category = eff_spec.category();
            let is_new = !self.slot_meta.contains_key(&key);

            self.budget.ensure_slot(key, eff_spec);
            if matches!(eff_spec, IconMotionSpec::StateMorph { .. }) {
                let spring_profile = binding
                    .spring_profile
                    .or_else(|| match binding.override_mode {
                        IconMotionOverride::Preset(preset) => Some(preset.spring_profile()),
                        _ => None,
                    })
                    .unwrap_or_else(|| eff_spec.default_spring_profile(binding.slot.max_tier()));
                self.budget
                    .set_slot_spring_profile(key, spring_profile, binding.slot.max_tier());
            }
            self.upsert_slot_meta(key, trigger_node, eff_spec);

            // 首帧注册 `StateMorph` 且带有非零初始目标时，直接瞬切至稳态目标避免首帧误播动画。
            if is_new
                && matches!(eff_spec, IconMotionSpec::StateMorph { .. })
                && let Some(initial_target) = binding.state_target
            {
                let _ = self.budget.handle_event(
                    key,
                    eff_spec,
                    IconMotionEvent::StateChange {
                        target: initial_target,
                    },
                    now,
                    MotionPolicy::disabled(),
                    category,
                );
                if let Some(meta) = self.slot_meta.get_mut(&key) {
                    meta.last_state_target = Some(initial_target);
                }
            }

            // 可选次级 `StateMorph` 通道（如密码框眼睛：主通道 `OneShot` 眨眼 + 次级通道 180ms `StateMorph` 斜杠）。
            let eff_sec_spec = binding
                .secondary_spec
                .and_then(|sec| match binding.override_mode {
                    IconMotionOverride::Disabled => None,
                    IconMotionOverride::Default
                    | IconMotionOverride::Profile(_)
                    | IconMotionOverride::Preset(_) => binding.slot.clamp_spec(sec),
                });
            let sec_key =
                IconMotionSlotKey::new(owner_node_key, binding.slot_id ^ SECONDARY_SLOT_BIT);
            if let Some(sec_spec) = eff_sec_spec {
                let sec_category = sec_spec.category();
                let sec_is_new = !self.slot_meta.contains_key(&sec_key);
                self.budget.ensure_slot(sec_key, sec_spec);
                if matches!(sec_spec, IconMotionSpec::StateMorph { .. }) {
                    let sec_spring_profile =
                        binding.secondary_spring_profile.unwrap_or_else(|| {
                            sec_spec.default_spring_profile(binding.slot.max_tier())
                        });
                    self.budget.set_slot_spring_profile(
                        sec_key,
                        sec_spring_profile,
                        binding.slot.max_tier(),
                    );
                }
                self.upsert_slot_meta(sec_key, trigger_node, sec_spec);

                if sec_is_new
                    && matches!(sec_spec, IconMotionSpec::StateMorph { .. })
                    && let Some(initial_target) = binding.state_target
                {
                    let _ = self.budget.handle_event(
                        sec_key,
                        sec_spec,
                        IconMotionEvent::StateChange {
                            target: initial_target,
                        },
                        now,
                        MotionPolicy::disabled(),
                        sec_category,
                    );
                    if let Some(meta) = self.slot_meta.get_mut(&sec_key) {
                        meta.last_state_target = Some(initial_target);
                    }
                }
            }

            // 同步禁用态边沿（`disabled == true` 最高优先级 P4 强制归零）。
            let disabled = cmd.options.disabled;
            let prev_disabled = self
                .slot_meta
                .get(&key)
                .is_some_and(|meta| meta.last_disabled);
            if disabled != prev_disabled {
                if disabled {
                    let _ = self.budget.handle_event(
                        key,
                        eff_spec,
                        IconMotionEvent::HardSuppress,
                        now,
                        policy,
                        category,
                    );
                }
                if let Some(meta) = self.slot_meta.get_mut(&key) {
                    meta.last_disabled = disabled;
                    if disabled
                        && matches!(
                            eff_spec,
                            IconMotionSpec::AmbientLoop {
                                kind: unbound_anim::AmbientLoopKind::ActiveStateLoop,
                                ..
                            }
                        )
                    {
                        meta.last_state_target = None;
                    }
                }
            }
            if let Some(sec_spec) = eff_sec_spec {
                let sec_prev_disabled = self
                    .slot_meta
                    .get(&sec_key)
                    .is_some_and(|meta| meta.last_disabled);
                if disabled != sec_prev_disabled {
                    if disabled {
                        let _ = self.budget.handle_event(
                            sec_key,
                            sec_spec,
                            IconMotionEvent::HardSuppress,
                            now,
                            policy,
                            sec_spec.category(),
                        );
                    }
                    if let Some(meta) = self.slot_meta.get_mut(&sec_key) {
                        meta.last_disabled = disabled;
                    }
                }
            }

            // 同步 `StateMorph`、`ActiveStateLoop` 或双通道（P3 抢占 P1 + 次级 `StateMorph`）目标值边沿。
            if !disabled && let Some(target) = binding.state_target {
                if let Some(sec_spec) = eff_sec_spec {
                    let prev_target = self
                        .slot_meta
                        .get(&sec_key)
                        .and_then(|m| m.last_state_target);
                    let target_changed =
                        prev_target.is_none_or(|prev| (prev - target).abs() > 1e-4);
                    if target_changed {
                        // P3 StateChange 立即抢占正在播放或等待中的 P1 主通道（如眨眼）。
                        let _ = self.budget.handle_event(
                            key,
                            eff_spec,
                            IconMotionEvent::StateChange { target },
                            now,
                            policy,
                            category,
                        );
                        let _ = self.budget.handle_event(
                            sec_key,
                            sec_spec,
                            IconMotionEvent::StateChange { target },
                            now,
                            policy,
                            sec_spec.category(),
                        );
                        if let Some(meta) = self.slot_meta.get_mut(&key) {
                            meta.last_state_target = Some(target);
                        }
                        if let Some(meta) = self.slot_meta.get_mut(&sec_key) {
                            meta.last_state_target = Some(target);
                        }
                    }
                } else {
                    let prev_target = self.slot_meta.get(&key).and_then(|m| m.last_state_target);
                    let target_changed =
                        prev_target.is_none_or(|prev| (prev - target).abs() > 1e-4);
                    if target_changed {
                        match eff_spec {
                            IconMotionSpec::StateMorph { .. } => {
                                let _ = self.budget.handle_event(
                                    key,
                                    eff_spec,
                                    IconMotionEvent::StateChange { target },
                                    now,
                                    policy,
                                    category,
                                );
                            }
                            IconMotionSpec::AmbientLoop {
                                kind: unbound_anim::AmbientLoopKind::ActiveStateLoop,
                                ..
                            } => {
                                let evt = if target > 0.5 {
                                    IconMotionEvent::ActiveStarted
                                } else {
                                    IconMotionEvent::ActiveEnded
                                };
                                let _ = self
                                    .budget
                                    .handle_event(key, eff_spec, evt, now, policy, category);
                            }
                            _ => {}
                        }
                        if let Some(meta) = self.slot_meta.get_mut(&key) {
                            meta.last_state_target = Some(target);
                        }
                    }
                }
            }

            let effective_policy = if disabled {
                MotionPolicy::disabled()
            } else {
                policy
            };
            let reduced_motion = disabled || effective_policy.should_snap_for(category, false);
            let outcome = self
                .budget
                .slot_state(key)
                .map(|st| st.resolve(now, effective_policy, category))
                .unwrap_or(unbound_anim::IconMotionStepOutcome {
                    progress: 0.0,
                    is_animating: false,
                    wake_after: None,
                });

            if let Some(meta) = self.slot_meta.get_mut(&key) {
                meta.was_animating = outcome.is_animating;
            }

            let sec_outcome = eff_sec_spec.map(|sec_spec| {
                let sec_cat = sec_spec.category();
                let out = self
                    .budget
                    .slot_state(sec_key)
                    .map(|st| st.resolve(now, effective_policy, sec_cat))
                    .unwrap_or(unbound_anim::IconMotionStepOutcome {
                        progress: 0.0,
                        is_animating: false,
                        wake_after: None,
                    });
                if let Some(meta) = self.slot_meta.get_mut(&sec_key) {
                    meta.was_animating = out.is_animating;
                }
                (sec_spec, out)
            });

            let any_animating =
                outcome.is_animating || sec_outcome.is_some_and(|(_, o)| o.is_animating);
            let has_static_morph = matches!(eff_spec, IconMotionSpec::StateMorph { .. })
                && outcome.progress.abs() > 1e-4;

            // 静止/抑制态 O(1) 短路：不压入任何 GpuTransform，强制 transform_idx == 0 恢复 1:1 像素对齐。
            if !any_animating && !has_static_morph {
                cmd.transform_idx = 0;
                if let IconSource::Animated(ref mut anim) = cmd.source {
                    anim.progress = sanitize_unit_progress(outcome.progress);
                    if let Some((sec_spec, sec_out)) = sec_outcome {
                        if let AnimatedIconPreset::EyeBlink {
                            ref mut slash_progress,
                        } = anim.preset
                        {
                            *slash_progress = sanitize_unit_progress(sec_out.progress);
                        }
                        anim.reduced_motion = disabled
                            || effective_policy.should_snap_for(sec_spec.category(), false);
                    } else {
                        anim.reduced_motion = reduced_motion;
                    }
                }
                continue;
            }

            let active_profile = match binding.override_mode {
                IconMotionOverride::Profile(profile) => Some(profile),
                IconMotionOverride::Default
                | IconMotionOverride::Disabled
                | IconMotionOverride::Preset(_) => None,
            };
            let max_tier = binding.slot.max_tier();

            if active_profile.is_none() {
                // Tier C（原生 `IconSource::Animated`）：就地写 progress 与 reduced_motion，不新增 GpuTransform。
                if let IconSource::Animated(ref mut anim) = cmd.source {
                    anim.progress = sanitize_unit_progress(outcome.progress);
                    if let Some((sec_spec, sec_out)) = sec_outcome {
                        if let AnimatedIconPreset::EyeBlink {
                            ref mut slash_progress,
                        } = anim.preset
                        {
                            *slash_progress = sanitize_unit_progress(sec_out.progress);
                        }
                        anim.reduced_motion = disabled
                            || effective_policy.should_snap_for(sec_spec.category(), false);
                    } else {
                        anim.reduced_motion = reduced_motion;
                    }
                    cmd.transform_idx = 0;
                    continue;
                }

                // 自定义多图层刚体 Rig（`IconSource::Rig`）：逐层求值刚体变换与 `opacity_mul` 并施加 `max_tier`/`RotationExemption` 硬钳制。
                if let IconSource::Rig(ref rig) = cmd.source {
                    let exemption = RotationExemption::for_spec_and_profile(eff_spec, None);
                    let layered = evaluate_clamped_custom_rig(
                        rig,
                        outcome.progress,
                        cmd.rect.width().min(cmd.rect.height()),
                        max_tier,
                        eff_spec,
                        exemption,
                    );
                    cmd.source = IconSource::Layered(layered);
                    cmd.transform_idx = push_parent_transform_if_needed(
                        transforms,
                        parent_transform,
                        any_animating,
                    );
                    continue;
                }

                // M3+ 槽位查询 `FluentIcon::motion_rig()` / `DuotonePreset::motion_rig()` 分发 Tier B 或 Tier C；M1/M2 自动平滑降级 Tier A。
                if (max_tier as u8) >= (IconMotionTier::M3 as u8) {
                    let rig_dispatch = match cmd.source {
                        IconSource::Fluent { icon, .. } => icon.motion_rig().map(|r| (r, false)),
                        IconSource::Duotone(preset) => preset.motion_rig().map(|r| (r, true)),
                        _ => None,
                    };
                    if let Some((rig, is_duotone)) = rig_dispatch {
                        match rig {
                            IconMotionRig::Analytic(preset) => {
                                cmd.source = IconSource::Animated(
                                    AnimatedIconSource::new(
                                        preset,
                                        sanitize_unit_progress(outcome.progress),
                                    )
                                    .with_reduced_motion(reduced_motion),
                                );
                                cmd.transform_idx = 0;
                                continue;
                            }
                            IconMotionRig::Layered(rig_spec) => {
                                let exemption =
                                    RotationExemption::for_spec_and_profile(eff_spec, None);
                                let mut layered = evaluate_clamped_layered_rig(
                                    rig_spec,
                                    outcome.progress,
                                    cmd.rect.width().min(cmd.rect.height()),
                                    max_tier,
                                    eff_spec,
                                    exemption,
                                );
                                if is_duotone {
                                    apply_duotone_rig_colors(&mut layered, rig_spec);
                                }
                                cmd.source = IconSource::Layered(layered);
                                cmd.transform_idx = push_parent_transform_if_needed(
                                    transforms,
                                    parent_transform,
                                    any_animating,
                                );
                                continue;
                            }
                        }
                    }
                }
            }

            // Tier A：优先按显式 `IconMotionProfile` 求值；`Default` + `OneShot` 未命中专属 Rig（或降级 M1/M2）时
            // 自动路由至 `FluentIcon` / `DuotonePreset` 各自的 `default_motion_profile()`，经槽位 `max_tier` 与 `RotationExemption` 硬钳制后压入 `GpuTransform`。
            let resolved_profile = active_profile.or_else(|| {
                if matches!(binding.override_mode, IconMotionOverride::Default)
                    && matches!(eff_spec, IconMotionSpec::OneShot { .. })
                {
                    match cmd.source {
                        IconSource::Fluent { icon, .. } => Some(icon.default_motion_profile()),
                        IconSource::Duotone(preset) => Some(preset.default_motion_profile()),
                        _ => None,
                    }
                } else {
                    None
                }
            });
            let exemption = RotationExemption::for_spec_and_profile(eff_spec, resolved_profile);
            let sample = if matches!(eff_spec, IconMotionSpec::StateMorph { .. }) {
                evaluate_state_morph_sample(resolved_profile, max_tier, outcome.progress)
            } else {
                match resolved_profile {
                    Some(profile) => profile.evaluate(outcome.progress, max_tier),
                    None => evaluate_tier_a_sample(eff_spec, max_tier, outcome.progress),
                }
            };
            let clamped = max_tier.clamp_sample(sample, exemption);
            if is_sample_identity(clamped) {
                cmd.transform_idx = 0;
                continue;
            }

            let local_affine = Affine2::around(
                cmd.rect.center(),
                clamped.scale_xy,
                clamped.rotation_deg.to_radians(),
                clamped.translate_dp,
            );
            let composed = match parent_transform {
                Some(parent) => parent.then(&local_affine),
                None => local_affine,
            };
            if transforms.is_empty() {
                transforms.push(GpuTransform::IDENTITY);
            }
            let idx = u32::try_from(transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK)
                & TRANSFORM_INDEX_MASK;
            transforms.push(GpuTransform::from_affine(composed));
            cmd.transform_idx = if outcome.is_animating {
                idx | TRANSFORM_ANIMATED_BIT
            } else {
                idx
            };
        }
    }

    fn upsert_slot_meta(
        &mut self,
        key: IconMotionSlotKey,
        trigger_node: u64,
        spec: IconMotionSpec,
    ) {
        if let Some(existing) = self.slot_meta.get_mut(&key) {
            if existing.trigger_node != trigger_node {
                let old_trigger = existing.trigger_node;
                if let Some(keys) = self.trigger_index.get_mut(&old_trigger) {
                    keys.retain(|k| *k != key);
                    if keys.is_empty() {
                        self.trigger_index.remove(&old_trigger);
                    }
                }
                existing.trigger_node = trigger_node;
                let list = self.trigger_index.entry(trigger_node).or_default();
                if !list.contains(&key) {
                    list.push(key);
                }
            }
            existing.spec = spec;
            return;
        }
        self.slot_meta.insert(
            key,
            SlotMeta {
                trigger_node,
                spec,
                last_state_target: None,
                last_disabled: false,
                was_animating: false,
                step_dirty: false,
            },
        );
        let list = self.trigger_index.entry(trigger_node).or_default();
        if !list.contains(&key) {
            list.push(key);
        }
    }

    fn dispatch_to_trigger_node(
        &mut self,
        node: u64,
        event: IconMotionEvent,
        policy: MotionPolicy,
    ) -> bool {
        let Some(keys) = self.trigger_index.get(&node).cloned() else {
            return false;
        };
        let now = self.now_instant();
        let mut repaint = false;
        for key in keys {
            let Some(meta) = self.slot_meta.get(&key).copied() else {
                continue;
            };
            if meta.last_disabled {
                continue;
            }
            let category = meta.spec.category();
            let before = self
                .budget
                .slot_state(key)
                .map(|st| st.resolve(now, policy, category));
            let after = self
                .budget
                .handle_event(key, meta.spec, event, now, policy, category);

            let progress_changed =
                before.is_some_and(|b| (b.progress - after.progress).abs() > 1e-4);
            let started_or_stopped_continuous =
                after.is_animating || (meta.was_animating && !after.is_animating);

            if started_or_stopped_continuous || progress_changed {
                repaint = true;
            }
            if let Some(m) = self.slot_meta.get_mut(&key) {
                m.was_animating = after.is_animating;
            }
        }
        repaint
    }
}

/// 若父容器有变换，为子层合成提供父变换索引；否则保持 0，由 `IconEmitContext` 按需仅给动层压入变换。
fn push_parent_transform_if_needed(
    transforms: &mut Vec<GpuTransform>,
    parent_transform: Option<Affine2>,
    any_animating: bool,
) -> u32 {
    if let Some(parent) = parent_transform {
        if transforms.is_empty() {
            transforms.push(GpuTransform::IDENTITY);
        }
        let idx =
            u32::try_from(transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK) & TRANSFORM_INDEX_MASK;
        transforms.push(GpuTransform::from_affine(parent));
        if any_animating {
            idx | TRANSFORM_ANIMATED_BIT
        } else {
            idx
        }
    } else {
        0
    }
}

/// 将单个子层的动态刚体变换按槽位 `max_tier` 与 `RotationExemption` 执行硬钳制。
fn clamp_layer_transform(
    transform: IconLayerTransform,
    side: f32,
    max_tier: IconMotionTier,
    exemption: RotationExemption,
) -> IconLayerTransform {
    if transform.is_identity() {
        return IconLayerTransform::IDENTITY;
    }
    let delta_dp = Vec2::new(transform.translate.x * side, transform.translate.y * side);
    let clamped_dp = max_tier.clamp_translate_dp(delta_dp);
    let clamped = IconLayerTransform {
        translate: Vec2::new(clamped_dp.x / side, clamped_dp.y / side),
        rotation_rad: max_tier.clamp_rotation_rad(transform.rotation_rad, exemption),
        scale_xy: max_tier.clamp_scale_xy(transform.scale_xy),
        pivot: transform.pivot,
    };
    if clamped.is_identity() {
        IconLayerTransform::IDENTITY
    } else {
        clamped
    }
}

/// 计算 Rig 单个子层的最终旋转豁免：仅在 `OneShot`（类型层保证单程）且波形为 `FullSpin` 时放行 `Full360`。
fn resolve_layer_rotation_exemption(
    spec: IconMotionSpec,
    waveform: RigWaveform,
    base_exemption: RotationExemption,
) -> RotationExemption {
    let is_one_shot = matches!(spec, IconMotionSpec::OneShot { .. });
    if is_one_shot && waveform == RigWaveform::FullSpin {
        base_exemption.max(RotationExemption::Full360)
    } else {
        base_exemption
    }
}

/// 将 Tier B 刚体拆层在指定进度下求值，并对每层 `IconLayerTransform` 施加槽位 `max_tier` 与 `RotationExemption` 硬钳制。
fn evaluate_clamped_layered_rig(
    rig_spec: &'static unbound_icons::LayeredRigSpec,
    progress: f32,
    icon_side_dp: f32,
    max_tier: IconMotionTier,
    spec: IconMotionSpec,
    base_exemption: RotationExemption,
) -> LayeredIconSource {
    let mut layered = rig_spec.to_layered_source(progress);
    let side = icon_side_dp.max(1.0);
    for (layer, spec_layer) in layered.layers.iter_mut().zip(rig_spec.layers.iter()) {
        let layer_exemption =
            resolve_layer_rotation_exemption(spec, spec_layer.motion.waveform, base_exemption);
        layer.transform = clamp_layer_transform(layer.transform, side, max_tier, layer_exemption);
        // 透明度严格钳制在 [0.0, 1.0]，杜绝欠阻尼过冲污染 Alpha 通道。
        layer.opacity = sanitize_unit_opacity(layer.opacity);
    }
    layered
}

/// 将自定义 [`CustomIconRig`] 在指定进度下求值（保持静态 `offset`/`scale` 零变更），
/// 并逐子层执行槽位 `max_tier` 与 `RotationExemption` 硬钳制。
fn evaluate_clamped_custom_rig(
    rig: &CustomIconRig,
    progress: f32,
    icon_side_dp: f32,
    max_tier: IconMotionTier,
    spec: IconMotionSpec,
    base_exemption: RotationExemption,
) -> LayeredIconSource {
    let mut layered = rig.evaluate(progress);
    let side = icon_side_dp.max(1.0);
    for (layer, spec_layer) in layered.layers.iter_mut().zip(rig.layers().iter()) {
        let layer_exemption =
            resolve_layer_rotation_exemption(spec, spec_layer.motion.waveform, base_exemption);
        layer.transform = clamp_layer_transform(layer.transform, side, max_tier, layer_exemption);
        // 透明度严格钳制在 [0.0, 1.0]，杜绝欠阻尼过冲污染 Alpha 通道。
        layer.opacity = sanitize_unit_opacity(layer.opacity);
    }
    layered
}

/// 为 `IconSource::Duotone` 命中的 Tier B 拆层保留对称且与静态双色布局一致的 `ICON_PRIMARY` / `ICON_ACCENT` 语义着色。
fn apply_duotone_rig_colors(
    layered: &mut LayeredIconSource,
    rig_spec: &'static unbound_icons::LayeredRigSpec,
) {
    if layered.layers.len() < 2 {
        return;
    }
    let has_static_layer = rig_spec.layers.iter().any(|l| l.motion.is_static());
    for (idx, (layer, spec_layer)) in layered
        .layers
        .iter_mut()
        .zip(rig_spec.layers.iter())
        .enumerate()
    {
        let is_primary = if has_static_layer {
            spec_layer.motion.is_static()
        } else {
            match rig_spec.id {
                // 剪刀：双刃为主色，双指环为强调色（对齐 DuotonePreset::Cut 静态布局）
                "cut" => matches!(spec_layer.name, "blade_left" | "blade_right"),
                // 全屏：主对角双角为主色，副对角双角为强调色（对齐 DuotonePreset::Fullscreen 静态布局）
                "fullscreen" => matches!(spec_layer.name, "corner_tl" | "corner_br"),
                // 过滤漏斗：漏斗双层为主色，滤滴为强调色（对齐 DuotonePreset::Filter 静态布局）
                "filter" => matches!(spec_layer.name, "funnel_top" | "funnel_mid"),
                // 放大镜：手柄为主色，镜圈为强调色（对齐 DuotonePreset::Search 静态布局）
                "search" => spec_layer.name == "handle",
                // 单向排序：三横杠为主色，方向箭头为强调色
                "sort_asc" | "sort_desc" => spec_layer.name.starts_with("bar_"),
                // 其余双层全动 Rig（如 sort/bell/shield/sparkles）：首层主色、次层强调色
                _ => idx == 0,
            }
        };
        layer.color = if is_primary {
            IconLayerColor::Token(Token::ICON_PRIMARY)
        } else {
            IconLayerColor::Token(Token::ICON_ACCENT)
        };
    }
}

/// 将任意进度值安全钳制至 `[0.0, 1.0]`（非有限值归零，供非过冲通道使用）。
#[inline]
fn sanitize_unit_progress(progress: f32) -> f32 {
    if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 将图层不透明度倍率安全钳制至 `[0.0, 1.0]`（非有限值回退 `1.0`）。
#[inline]
fn sanitize_unit_opacity(opacity: f32) -> f32 {
    if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// 为 Tier A 整体仿射微动效按三族规范与档位求值未钳制几何采样（随后统一过 `max_tier.clamp_sample`）。
fn evaluate_state_morph_sample(
    profile: Option<IconMotionProfile>,
    max_tier: IconMotionTier,
    progress: f32,
) -> IconMotionSample {
    if !progress.is_finite() {
        return IconMotionSample::IDENTITY;
    }
    // `StateMorph` 按档位 `max_overshoot` 放行合法几何过冲（M0/M1/M2 为 0.0，M3/M4 放行 <= 8%）。
    let allowed_over = max_tier.limits().max_overshoot;
    let p = progress.clamp(-allowed_over, 1.0 + allowed_over);
    if p.abs() <= 1e-4 {
        return IconMotionSample::IDENTITY;
    }
    let over = (p - p.clamp(0.0, 1.0)).abs();
    let target_deg = match profile {
        Some(IconMotionProfile::QuarterTurn { direction }) => direction.sign() * 90.0,
        Some(IconMotionProfile::HalfTurn { direction }) => direction.sign() * 180.0,
        _ => 180.0,
    };
    IconMotionSample {
        translate_dp: Vec2::ZERO,
        scale_xy: Vec2::ONE,
        rotation_deg: target_deg * p,
        overshoot: over,
    }
}

fn evaluate_tier_a_sample(
    spec: IconMotionSpec,
    max_tier: IconMotionTier,
    progress: f32,
) -> IconMotionSample {
    if !progress.is_finite() {
        return IconMotionSample::IDENTITY;
    }
    match spec {
        IconMotionSpec::StateMorph { .. } => {
            // `StateMorph` 按档位 `max_overshoot` 放行合法几何过冲（M0/M1/M2 为 0.0，M3/M4 放行 <= 8%）。
            let allowed_over = max_tier.limits().max_overshoot;
            let p = progress.clamp(-allowed_over, 1.0 + allowed_over);
            if p.abs() <= 1e-4 {
                return IconMotionSample::IDENTITY;
            }
            let over = (p - p.clamp(0.0, 1.0)).abs();
            IconMotionSample {
                translate_dp: Vec2::ZERO,
                scale_xy: Vec2::ONE,
                rotation_deg: 180.0 * p,
                overshoot: over,
            }
        }
        IconMotionSpec::AmbientLoop {
            kind: unbound_anim::AmbientLoopKind::ActiveStateLoop,
            ..
        } => {
            let p = progress.clamp(0.0, 1.0);
            if p <= 1e-4 {
                return IconMotionSample::IDENTITY;
            }
            IconMotionSample {
                translate_dp: Vec2::ZERO,
                scale_xy: Vec2::ONE,
                rotation_deg: 360.0 * p,
                overshoot: 0.0,
            }
        }
        IconMotionSpec::AmbientLoop {
            kind: unbound_anim::AmbientLoopKind::HoverDwellLoop { .. },
            ..
        } => {
            let p = progress.clamp(0.0, 1.0);
            if p <= 1e-4 {
                return IconMotionSample::IDENTITY;
            }
            let wave = (std::f32::consts::TAU * p).sin();
            let scale = 1.0 + 0.05 * wave;
            IconMotionSample {
                translate_dp: Vec2::ZERO,
                scale_xy: Vec2::new(scale, scale),
                rotation_deg: 0.0,
                overshoot: 0.0,
            }
        }
        IconMotionSpec::OneShot { trigger, .. } => {
            // 单程自闭环非对称包络（前 35% 快起冲顶，后 65% 慢落归零，`p = 0.0 / 1.0` 严格恒等）。
            let e = asymmetric_one_shot_envelope(progress.clamp(0.0, 1.0));
            if e <= 1e-4 {
                return IconMotionSample::IDENTITY;
            }
            match trigger {
                OneShotTrigger::Press | OneShotTrigger::Release => {
                    let scale = match max_tier {
                        IconMotionTier::M0 => 1.0,
                        IconMotionTier::M1 => 1.0 - 0.04 * e,
                        _ => 1.0 - 0.06 * e,
                    };
                    IconMotionSample {
                        translate_dp: Vec2::ZERO,
                        scale_xy: Vec2::new(scale, scale),
                        rotation_deg: 0.0,
                        overshoot: 0.0,
                    }
                }
                OneShotTrigger::HoverEnter
                | OneShotTrigger::HoverDwell(_)
                | OneShotTrigger::FocusVisible => match max_tier {
                    IconMotionTier::M0 => IconMotionSample::IDENTITY,
                    IconMotionTier::M1 => IconMotionSample {
                        translate_dp: Vec2::new(0.0, -0.75 * e),
                        scale_xy: Vec2::new(1.0 + 0.03 * e, 1.0 + 0.03 * e),
                        rotation_deg: 0.0,
                        overshoot: 0.0,
                    },
                    _ => IconMotionSample {
                        translate_dp: Vec2::new(0.0, -1.8 * e),
                        scale_xy: Vec2::new(1.0 + 0.07 * e, 1.0 + 0.07 * e),
                        rotation_deg: 0.0,
                        overshoot: 0.0,
                    },
                },
            }
        }
    }
}

#[inline]
fn is_sample_identity(sample: IconMotionSample) -> bool {
    sample.translate_dp.x.abs() <= 1e-4
        && sample.translate_dp.y.abs() <= 1e-4
        && (sample.scale_xy.x - 1.0).abs() <= 1e-4
        && (sample.scale_xy.y - 1.0).abs() <= 1e-4
        && sample.rotation_deg.abs() <= 1e-4
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::{
        CooldownToken, DurationToken, DwellToken, EasingToken, EnterDelayToken, IconMotionSlot,
        SemanticIconMotion,
    };
    use unbound_icons::{FluentIcon, IconRenderOptions, IconVariant};
    use unbound_math::Rect;
    use unbound_widgets::IconMotionBinding;

    fn make_delayed_hover_cmd(_owner: u64, trigger: Option<u64>) -> IconDrawCommand {
        let spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            DurationToken::Gentle,
            EasingToken::Linear,
            EnterDelayToken::Intent,
            CooldownToken::None,
        );
        let mut binding = IconMotionBinding::new(1, IconMotionSlot::new(IconMotionTier::M2), spec);
        if let Some(t) = trigger {
            binding = binding.with_trigger_node(t);
        }
        IconDrawCommand::new(
            IconSource::Fluent {
                icon: FluentIcon::Settings,
                variant: IconVariant::Regular,
            },
            Rect::new(10.0, 10.0, 20.0, 20.0),
            IconRenderOptions::default(),
        )
        .with_motion_slot(binding)
    }

    #[test]
    fn pending_delay_stays_zero_fps_and_early_leave_causes_zero_repaint() {
        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];
        let mut cmds = vec![make_delayed_hover_cmd(100, Some(200))];

        ctrl.begin_frame(1);
        ctrl.apply_to_commands(100, &mut cmds, &mut transforms, None, policy);
        assert_eq!(
            transforms.len(),
            1,
            "idle frame must not push any GpuTransform"
        );
        assert_eq!(cmds[0].transform_idx, 0);

        // 指针移入子热区 200：进入 PendingDelay(40ms)，不触发连续动画也不触发重绘。
        assert!(!ctrl.on_node_pointer_enter(200, policy));
        assert!(!ctrl.has_continuous_animations());
        assert_eq!(
            ctrl.next_discrete_wake_in(),
            Some(Duration::from_millis(40))
        );

        // 提前在 20ms 时离开：取消离散唤醒，全程零重绘。
        let tick_mid = ctrl.step(0.02, 0.02, policy);
        assert!(!tick_mid.repaint);
        assert!(!ctrl.on_node_pointer_leave(200, policy));
        assert!(!ctrl.has_continuous_animations());
        assert_eq!(ctrl.next_discrete_wake_in(), None);
    }

    #[test]
    fn dwell_and_playback_converge_to_identity_and_gc_unseen_slots() {
        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];
        let spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverDwell(DwellToken::Short),
            DurationToken::Quick,
            EasingToken::FastOutSlowIn,
            EnterDelayToken::None,
            CooldownToken::None,
        );
        let binding = IconMotionBinding::new(0, IconMotionSlot::new(IconMotionTier::M2), spec);
        let base_cmd = IconDrawCommand::new(
            IconSource::Fluent {
                icon: FluentIcon::Home,
                variant: IconVariant::Regular,
            },
            Rect::new(0.0, 0.0, 20.0, 20.0),
            IconRenderOptions::default(),
        )
        .with_motion_slot(binding);

        ctrl.begin_frame(1);
        let mut cmds = vec![base_cmd.clone()];
        ctrl.apply_to_commands(10, &mut cmds, &mut transforms, None, policy);
        assert!(!ctrl.on_node_pointer_enter(10, policy));
        assert!(!ctrl.has_continuous_animations());
        assert_eq!(
            ctrl.next_discrete_wake_in(),
            Some(Duration::from_millis(220))
        );

        // 驻留 220ms 到期进入播放态。
        let wake_tick = ctrl.step(0.016, 0.220, policy);
        assert!(wake_tick.repaint);
        assert!(ctrl.has_continuous_animations());
        assert_eq!(ctrl.next_discrete_wake_in(), None);

        // 推进播放中段：Tier A 压入带 TRANSFORM_ANIMATED_BIT 的 GpuTransform。
        let mid_tick = ctrl.step(0.045, 0.265, policy);
        assert!(mid_tick.repaint);
        ctrl.begin_frame(2);
        let mut cmds = vec![base_cmd.clone()];
        transforms.truncate(1);
        ctrl.apply_to_commands(10, &mut cmds, &mut transforms, None, policy);
        assert_eq!(transforms.len(), 2);
        assert_ne!(cmds[0].transform_idx & TRANSFORM_ANIMATED_BIT, 0);

        // 推进至收敛末帧：标记 repaint 与 converged_this_frame，回归 0-FPS 且复位 transform_idx == 0。
        let end_tick = ctrl.step(0.10, 0.365, policy);
        assert!(end_tick.repaint);
        assert!(end_tick.converged_this_frame);
        assert!(!ctrl.has_continuous_animations());
        ctrl.begin_frame(3);
        let mut cmds = vec![base_cmd];
        transforms.truncate(1);
        ctrl.apply_to_commands(10, &mut cmds, &mut transforms, None, policy);
        assert_eq!(transforms.len(), 1);
        assert_eq!(cmds[0].transform_idx, 0);

        // 下一帧卸载该节点：纪元 GC 精准清空稀疏表。
        ctrl.begin_frame(4);
        ctrl.gc_unseen(4);
        assert!(ctrl.is_empty());
        assert_eq!(ctrl.active_hover_count(), 0);
    }

    #[test]
    fn tier_b_and_tier_c_dispatch_from_fluent_motion_rig_and_hard_suppress_resets() {
        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];

        let bell_binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::SemanticRig.default_spec(),
        );
        let eye_binding = IconMotionBinding::new(
            1,
            IconMotionSlot::new(IconMotionTier::M3),
            SemanticIconMotion::EyeBlink.default_spec(),
        );
        let mut cmds = vec![
            IconDrawCommand::new(
                IconSource::Fluent {
                    icon: FluentIcon::Bell,
                    variant: IconVariant::Regular,
                },
                Rect::new(0.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(bell_binding),
            IconDrawCommand::new(
                IconSource::Fluent {
                    icon: FluentIcon::Eye,
                    variant: IconVariant::Regular,
                },
                Rect::new(30.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(eye_binding),
        ];

        ctrl.begin_frame(1);
        ctrl.apply_to_commands(55, &mut cmds, &mut transforms, None, policy);
        let _ = ctrl.on_node_pointer_enter(55, policy);
        let _ = ctrl.step(0.016, 0.030, policy); // 越过 24ms Micro delay
        let _ = ctrl.step(0.030, 0.060, policy);

        ctrl.begin_frame(2);
        let mut active_cmds = vec![
            IconDrawCommand::new(
                IconSource::Fluent {
                    icon: FluentIcon::Bell,
                    variant: IconVariant::Regular,
                },
                Rect::new(0.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(bell_binding),
            IconDrawCommand::new(
                IconSource::Fluent {
                    icon: FluentIcon::Eye,
                    variant: IconVariant::Regular,
                },
                Rect::new(30.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(eye_binding),
        ];
        ctrl.apply_to_commands(55, &mut active_cmds, &mut transforms, None, policy);
        assert!(matches!(active_cmds[0].source, IconSource::Layered(_)));
        assert!(matches!(active_cmds[1].source, IconSource::Animated(_)));
        assert_eq!(
            transforms.len(),
            1,
            "Tier B/C must not push a parent GpuTransform during evaluation"
        );

        // 广播 HardSuppress 立即归零并清空连续动画。
        assert!(ctrl.on_hard_suppress_all(policy));
        assert!(!ctrl.has_continuous_animations());
        assert_eq!(ctrl.next_discrete_wake_in(), None);
    }

    #[test]
    fn password_eye_dual_channel_runtime_blink_and_p3_slash_preemption() {
        use unbound_widgets::password_box::{password_eye_blink_spec, password_eye_slash_spec};

        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];
        let owner = 77_u64;
        let eye_trigger = 7701_u64;

        let make_eye_cmd = |reveal: bool| {
            let target = if reveal { 1.0 } else { 0.0 };
            let binding = IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M3),
                password_eye_blink_spec(),
            )
            .with_secondary_spec(password_eye_slash_spec())
            .with_trigger_node(eye_trigger)
            .with_state_target(target);
            IconDrawCommand::new(
                IconSource::Animated(AnimatedIconSource::new(
                    AnimatedIconPreset::EyeBlink {
                        slash_progress: target,
                    },
                    0.0,
                )),
                Rect::new(0.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(binding)
        };

        // Frame 1: initial hidden state (slash = 0.0, blink = 0.0)
        ctrl.begin_frame(1);
        let mut cmds = vec![make_eye_cmd(false)];
        ctrl.apply_to_commands(owner, &mut cmds, &mut transforms, None, policy);
        assert!(!ctrl.has_continuous_animations());

        // Hover eye sub-hotspot: Micro(24ms) delay then blink plays (P1)
        let _ = ctrl.on_node_pointer_enter(eye_trigger, policy);
        let _ = ctrl.step(0.025, 0.025, policy);
        let _ = ctrl.step(0.030, 0.055, policy);
        ctrl.begin_frame(2);
        let mut cmds = vec![make_eye_cmd(false)];
        ctrl.apply_to_commands(owner, &mut cmds, &mut transforms, None, policy);
        if let IconSource::Animated(anim) = cmds[0].source {
            assert!(anim.progress > 0.0, "hover blink must advance progress");
            assert_eq!(
                anim.preset,
                AnimatedIconPreset::EyeBlink {
                    slash_progress: 0.0
                }
            );
        } else {
            panic!("expected Animated EyeBlink source");
        }

        // Toggle reveal -> true: StateChange (P3) preempts blink (P1) and starts 180ms slash draw
        ctrl.begin_frame(3);
        let mut cmds = vec![make_eye_cmd(true)];
        ctrl.apply_to_commands(owner, &mut cmds, &mut transforms, None, policy);
        assert!(ctrl.has_continuous_animations());
        if let IconSource::Animated(anim) = cmds[0].source {
            assert!(
                anim.progress.abs() < 1e-4,
                "P3 StateChange must preempt P1 blink back to 0.0, got {}",
                anim.progress
            );
        } else {
            panic!("expected Animated EyeBlink source");
        }

        // Mid-transition at +90ms: slash_progress strictly between 0 and 1
        let _ = ctrl.step(0.090, 0.145, policy);
        ctrl.begin_frame(4);
        let mut cmds = vec![make_eye_cmd(true)];
        ctrl.apply_to_commands(owner, &mut cmds, &mut transforms, None, policy);
        if let IconSource::Animated(anim) = cmds[0].source {
            assert!(anim.progress.abs() < 1e-4);
            match anim.preset {
                AnimatedIconPreset::EyeBlink { slash_progress } => {
                    assert!(
                        slash_progress > 0.05 && slash_progress < 0.95,
                        "expected mid-flight slash_progress in (0.05, 0.95), got {slash_progress}"
                    );
                }
                other => panic!("unexpected preset: {other:?}"),
            }
        } else {
            panic!("expected Animated EyeBlink source");
        }

        // Converge StateMorph spring to 1.0 and 0-FPS sleep
        let mut clock = 0.145;
        for _ in 0..60 {
            clock += 0.016;
            let _ = ctrl.step(0.016, clock, policy);
            if !ctrl.has_continuous_animations() {
                break;
            }
        }
        assert!(!ctrl.has_continuous_animations());
        ctrl.begin_frame(5);
        let mut cmds = vec![make_eye_cmd(true)];
        ctrl.apply_to_commands(owner, &mut cmds, &mut transforms, None, policy);
        if let IconSource::Animated(anim) = cmds[0].source {
            assert_eq!(
                anim.preset,
                AnimatedIconPreset::EyeBlink {
                    slash_progress: 1.0
                }
            );
        } else {
            panic!("expected Animated EyeBlink source");
        }
    }

    #[test]
    fn column_header_sort_asc_and_desc_remain_distinct_at_rest() {
        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];
        let spec = SemanticIconMotion::SortArrows.default_spec();

        let make_cmd = |icon: FluentIcon, target: f32| {
            IconDrawCommand::new(
                IconSource::fluent(icon),
                Rect::new(0.0, 0.0, 12.0, 12.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(
                IconMotionBinding::new(0, IconMotionSlot::new(IconMotionTier::M3), spec)
                    .with_state_target(target),
            )
        };

        ctrl.begin_frame(1);
        let mut asc_cmds = vec![make_cmd(FluentIcon::SortAsc, 0.0)];
        ctrl.apply_to_commands(88, &mut asc_cmds, &mut transforms, None, policy);
        let asc_resting = asc_cmds[0].source.clone();

        ctrl.begin_frame(2);
        let mut desc_cmds = vec![make_cmd(FluentIcon::SortDesc, 1.0)];
        ctrl.apply_to_commands(88, &mut desc_cmds, &mut transforms, None, policy);
        let _ = ctrl.step(0.600, 0.600, policy);
        ctrl.begin_frame(3);
        let mut desc_final = vec![make_cmd(FluentIcon::SortDesc, 1.0)];
        ctrl.apply_to_commands(88, &mut desc_final, &mut transforms, None, policy);
        let desc_resting = desc_final[0].source.clone();

        assert_ne!(
            asc_resting, desc_resting,
            "sorted ascending and descending states must remain visually distinct at rest"
        );
    }

    #[test]
    fn apply_duotone_rig_colors_preserves_symmetric_grouping_for_all_dynamic_rigs() {
        use unbound_icons::{RIG_CUT, RIG_FILTER, RIG_FULLSCREEN, RIG_SEARCH};

        let mut cut = RIG_CUT.to_layered_source(0.5);
        apply_duotone_rig_colors(&mut cut, &RIG_CUT);
        assert_eq!(
            cut.layers[0].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );
        assert_eq!(
            cut.layers[1].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );
        assert_eq!(
            cut.layers[2].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
        assert_eq!(
            cut.layers[3].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );

        let mut fs = RIG_FULLSCREEN.to_layered_source(0.5);
        apply_duotone_rig_colors(&mut fs, &RIG_FULLSCREEN);
        assert_eq!(
            fs.layers[0].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
        assert_eq!(
            fs.layers[1].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );
        assert_eq!(
            fs.layers[2].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
        assert_eq!(
            fs.layers[3].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );

        let mut filter = RIG_FILTER.to_layered_source(0.5);
        apply_duotone_rig_colors(&mut filter, &RIG_FILTER);
        assert_eq!(
            filter.layers[0].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
        assert_eq!(
            filter.layers[1].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
        assert_eq!(
            filter.layers[2].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );

        let mut search = RIG_SEARCH.to_layered_source(0.5);
        apply_duotone_rig_colors(&mut search, &RIG_SEARCH);
        assert_eq!(
            search.layers[0].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );
        assert_eq!(
            search.layers[1].color,
            IconLayerColor::Token(Token::ICON_PRIMARY)
        );
    }

    #[test]
    fn custom_rig_preferred_duration_is_clamped_by_slot_max_tier_at_runtime() {
        use unbound_icons::{CustomIconRigLayer, PathIconSource, RIG_VIEW_BOX_20, RigLayerMotion};

        let make_rig_cmd = |tier: IconMotionTier, rig: CustomIconRig| {
            let spec = IconMotionSpec::one_shot(
                MotionCategory::Decorative,
                OneShotTrigger::HoverEnter,
                DurationToken::Expressive,
                EasingToken::Linear,
                EnterDelayToken::None,
                CooldownToken::None,
            );
            IconDrawCommand::new(
                IconSource::rig(rig),
                Rect::new(0.0, 0.0, 20.0, 20.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(IconMotionBinding::new(
                0,
                IconMotionSlot::new(tier),
                spec,
            ))
        };

        let rig_long = CustomIconRig::builder()
            .with_duration(DurationToken::Long)
            .with_layer(
                CustomIconRigLayer::from_path(
                    PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5),
                )
                .with_motion(RigLayerMotion::new().with_rotation_deg(15.0)),
            );

        // M2 槽位硬钳制 `Long (480ms)` -> `Gentle (240ms)`：步进 260ms 后应已收敛休眠。
        let mut ctrl_m2 = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];
        ctrl_m2.begin_frame(1);
        let mut cmds = vec![make_rig_cmd(IconMotionTier::M2, rig_long.clone())];
        ctrl_m2.apply_to_commands(1, &mut cmds, &mut transforms, None, policy);
        let _ = ctrl_m2.on_node_pointer_enter(1, policy);
        let _ = ctrl_m2.step(0.260, 0.260, policy);
        assert!(
            !ctrl_m2.has_continuous_animations(),
            "M2 slot must clamp CustomIconRig Long(480ms) to Gentle(240ms)"
        );

        // M3 槽位放行 `Long (480ms)`：步进 260ms 时仍在播放，步进 520ms 后收敛归零。
        let mut ctrl_m3 = IconMotionController::new();
        ctrl_m3.begin_frame(1);
        let mut cmds = vec![make_rig_cmd(IconMotionTier::M3, rig_long)];
        ctrl_m3.apply_to_commands(2, &mut cmds, &mut transforms, None, policy);
        let _ = ctrl_m3.on_node_pointer_enter(2, policy);
        let _ = ctrl_m3.step(0.260, 0.260, policy);
        assert!(
            ctrl_m3.has_continuous_animations(),
            "M3 slot must preserve CustomIconRig Long(480ms) duration beyond 260ms"
        );
        let _ = ctrl_m3.step(0.260, 0.520, policy);
        assert!(!ctrl_m3.has_continuous_animations());
    }

    #[test]
    fn managed_active_spin_uses_1200ms_loop_cycle_and_scales_with_speed_scale() {
        let mut ctrl = IconMotionController::new();
        let mut transforms = vec![GpuTransform::IDENTITY];

        let make_spinner_cmd = || {
            let binding = IconMotionBinding::new(
                0,
                IconMotionSlot::new(IconMotionTier::M4),
                SemanticIconMotion::ActiveSpin.default_spec(),
            )
            .with_state_target(1.0);
            IconDrawCommand::new(
                IconSource::Animated(AnimatedIconSource::new(AnimatedIconPreset::Spinner, 0.0)),
                Rect::new(0.0, 0.0, 24.0, 24.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(binding)
        };

        // 默认 1.0x 速度：0.3s 应前进 0.3 / 1.2 = 0.25 圈（而非旧 280ms 下的 1.07 圈）。
        let normal = MotionPolicy::normal();
        ctrl.begin_frame(1);
        let mut cmds = vec![make_spinner_cmd()];
        ctrl.apply_to_commands(90, &mut cmds, &mut transforms, None, normal);
        assert!(ctrl.has_continuous_animations());

        let _ = ctrl.step(0.30, 0.30, normal);
        ctrl.begin_frame(2);
        let mut cmds = vec![make_spinner_cmd()];
        ctrl.apply_to_commands(90, &mut cmds, &mut transforms, None, normal);
        let progress_normal = match cmds[0].source {
            IconSource::Animated(anim) => anim.progress,
            _ => panic!("expected Animated Spinner"),
        };
        assert!(
            (progress_normal - 0.25).abs() < 0.02,
            "ActiveSpin must advance by dt/1.2s (~0.25 at 0.3s), got {progress_normal}"
        );

        // 0.5x 慢放：再推进 0.3s 仅前进 0.125 圈（累计 ~0.375）。
        let slow = MotionPolicy::new(false, 0.5);
        let _ = ctrl.step(0.30, 0.60, slow);
        ctrl.begin_frame(3);
        let mut cmds = vec![make_spinner_cmd()];
        ctrl.apply_to_commands(90, &mut cmds, &mut transforms, None, slow);
        let progress_slow = match cmds[0].source {
            IconSource::Animated(anim) => anim.progress,
            _ => panic!("expected Animated Spinner"),
        };
        assert!(
            (progress_slow - 0.375).abs() < 0.02,
            "ActiveSpin at 0.5x speed_scale must advance by ~0.125 (total ~0.375), got {progress_slow}"
        );
    }

    #[test]
    fn state_morph_spring_overshoot_safe_and_opacity_clamped() {
        use unbound_anim::IconSpringProfile;

        // M3 SpatialExpressive 放行几何过冲且 <= 8%；M2 SpatialStandard 严格零过冲。
        let mut ctrl = IconMotionController::new();
        let policy = MotionPolicy::normal();
        let mut transforms = vec![GpuTransform::IDENTITY];

        let make_sort_cmd = |target: f32| {
            IconDrawCommand::new(
                IconSource::fluent(FluentIcon::SortDesc),
                Rect::new(0.0, 0.0, 16.0, 16.0),
                IconRenderOptions::default(),
            )
            .with_motion_slot(
                IconMotionBinding::new(
                    0,
                    IconMotionSlot::new(IconMotionTier::M3),
                    SemanticIconMotion::SortArrows.default_spec(),
                )
                .with_spring_profile(IconSpringProfile::SpatialExpressive)
                .with_state_target(target),
            )
        };

        ctrl.begin_frame(1);
        let mut cmds = vec![make_sort_cmd(0.0)];
        ctrl.apply_to_commands(120, &mut cmds, &mut transforms, None, policy);

        // 触发状态切换 0.0 -> 1.0，采样全程验证过冲受控、所有子层 opacity_mul ∈ [0, 1]，最终收敛。
        ctrl.begin_frame(2);
        let mut cmds = vec![make_sort_cmd(1.0)];
        ctrl.apply_to_commands(120, &mut cmds, &mut transforms, None, policy);
        let mut max_seen_progress = 0.0_f32;
        let mut clock = 0.0_f64;
        for frame in 3..80_u64 {
            clock += 0.016;
            let _ = ctrl.step(0.016, clock, policy);
            let slot_key = IconMotionSlotKey::new(120, 0);
            if let Some(st) = ctrl.budget.slot_state(slot_key) {
                let p = st
                    .resolve(ctrl.now_instant(), policy, MotionCategory::Movement)
                    .progress;
                max_seen_progress = max_seen_progress.max(p);
                assert!(
                    (-0.081..=1.081).contains(&p),
                    "M3 SpatialExpressive progress must stay within [-0.08, 1.08], got {p}"
                );
            }
            ctrl.begin_frame(frame);
            let mut cmds = vec![make_sort_cmd(1.0)];
            transforms.truncate(1);
            ctrl.apply_to_commands(120, &mut cmds, &mut transforms, None, policy);
            if let IconSource::Layered(ref layered) = cmds[0].source {
                for layer in &layered.layers {
                    assert!(
                        (0.0..=1.0).contains(&layer.opacity),
                        "layer opacity must stay clamped in [0, 1], got {}",
                        layer.opacity
                    );
                }
            }
            if !ctrl.has_continuous_animations() {
                break;
            }
        }
        assert!(
            max_seen_progress > 1.0 && max_seen_progress <= 1.081,
            "M3 SpatialExpressive must exhibit controlled overshoot in (1.0, 1.08], got {max_seen_progress}"
        );
        assert!(!ctrl.has_continuous_animations());
    }
}
