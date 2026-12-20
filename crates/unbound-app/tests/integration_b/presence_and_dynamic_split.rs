//! L2 无头集成测试：验证 ADR-0161 / #2486 新增原语与不变量：
//! - `use_presence_motion` 零 `UiWorld` 节点、零布局槽位，与 `collapsible_side_pane` 共享底层状态机；
//! - `TransitionScopeContext` 自动向子树广播 `is_in_layout_transition()` 并抑制下游次级 FLIP；
//! - `collapsible_split_pane` 关闭当帧卸载 + 只读 Ghost 退场、同键反相重开、方向切换交叉淡出
//!   （`scale_x = scale_y = 1.0`）及并发变更抢占合并；
//! - `dynamic_split_panes` 稳定 `pane_key` 增删/重排/方向切换与 `MAX_ANIMATED_ITEMS = 96` 护栏；
//! - 外部纹理/媒体/3D/自定义绘制视口默认安全壳层占位淡出与 `GhostPolicy::Suppress` 精确 0ms 瞬切。

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use unbound_abi::RawNodeDesc;
use unbound_anim::{
    GhostPolicy, MAX_ANIMATED_ITEMS, MotionCategory, MotionPolicy, MotionToken,
    PresenceMotionOptions, PresencePhase, PresenceSuppressionReason,
};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, CollapsiblePaneOptions,
    CollapsiblePaneRuntimeState, DirtyFlags, DynamicSplitPaneEntry, DynamicSplitPanesConfig,
    DynamicSplitPanesRuntimeState, EventOutcome, GhostSnapshotPayload, LayoutTransitionConfig,
    PresenceMotionOutput, ViewBuilder,
};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{SplitPane, SplitSide};
use unbound_workspace::SplitOrientation;

fn step_frame<A: Application>(rt: &mut AppRuntime<A>, dt: f32) -> DirtyFlags {
    let dirty = rt.tick(dt);
    let _ = rt.frame(0.0);
    dirty
}

// ---------------------------------------------------------------------------
// 1. use_presence_motion 零 UiWorld 节点测试
// ---------------------------------------------------------------------------

struct HeadlessPresenceState {
    open: bool,
    ghost_policy: GhostPolicy,
}

struct HeadlessPresenceApp {
    last_output: Arc<Mutex<Option<PresenceMotionOutput>>>,
    mounted: Arc<AtomicBool>,
}

impl Application for HeadlessPresenceApp {
    type State = HeadlessPresenceState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        HeadlessPresenceState {
            open: false,
            ghost_policy: GhostPolicy::Snapshot,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let opts = PresenceMotionOptions::new(
            MotionToken::OverlayEnter,
            MotionToken::OverlayExit,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            state.ghost_policy,
        );
        let out = ui.use_presence_motion(77_001, state.open, opts);
        *self.last_output.lock().expect("lock") = Some(out);
        self.mounted.store(out.should_mount_live, Ordering::Relaxed);
    }
}

#[test]
fn use_presence_motion_creates_zero_ui_world_nodes_and_reverses_smoothly() {
    let last_output = Arc::new(Mutex::new(None));
    let mounted = Arc::new(AtomicBool::new(false));
    let app = HeadlessPresenceApp {
        last_output: Arc::clone(&last_output),
        mounted: Arc::clone(&mounted),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    // 无节点原语不应生成任何可查询的 widget_rect（零 UiWorld 节点 / 零布局槽位）。
    assert!(rt.widget_rect(77_001).is_none());
    let init_out = last_output.lock().expect("lock").expect("output");
    assert_eq!(init_out.phase(), PresencePhase::Settled);
    assert!(!init_out.should_mount_live);
    assert!(!init_out.should_emit_ghost);

    // 打开 -> Entering，中间帧仅 PAINT。
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    let enter_out = last_output.lock().expect("lock").expect("output");
    assert_eq!(enter_out.phase(), PresencePhase::Entering);
    assert!(enter_out.should_mount_live);
    assert!(!enter_out.should_emit_ghost);
    assert!(rt.widget_rect(77_001).is_none());

    let mid_dirty = step_frame(&mut rt, 0.05);
    assert!(mid_dirty.contains(DirtyFlags::PAINT));
    assert!(!mid_dirty.contains(DirtyFlags::LAYOUT));

    // 退场 -> 当帧立即 should_mount_live = false 且 should_emit_ghost = true。
    rt.state_mut().open = false;
    rt.invalidate();
    rt.frame(0.0);
    let exit_out = last_output.lock().expect("lock").expect("output");
    assert_eq!(exit_out.phase(), PresencePhase::Exiting);
    assert!(!exit_out.should_mount_live);
    assert!(exit_out.should_emit_ghost);
    assert!(!mounted.load(Ordering::Relaxed));

    // 退场中途重开 -> 平滑反相回 Entering，进度连续不跳回 0.0。
    let _ = step_frame(&mut rt, 0.04);
    let mid_exit_progress = last_output
        .lock()
        .expect("lock")
        .expect("output")
        .progress();
    assert!(mid_exit_progress > 0.0 && mid_exit_progress < 1.0);
    rt.state_mut().open = true;
    rt.invalidate();
    rt.frame(0.0);
    let reenter = last_output.lock().expect("lock").expect("output");
    assert_eq!(reenter.phase(), PresencePhase::Entering);
    assert!(reenter.progress() >= mid_exit_progress - 1e-4);
    assert!(reenter.should_mount_live);
    assert!(!reenter.should_emit_ghost);

    // 收敛后静息零唤醒。
    let _ = step_frame(&mut rt, 0.30);
    assert!(!rt.is_pane_transitioning(77_001));
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);
}

// ---------------------------------------------------------------------------
// 2. TransitionScopeContext 自动广播与次级 FLIP 抑制
// ---------------------------------------------------------------------------

struct ScopeBroadcastState {
    open: bool,
    item_order: Vec<u64>,
}

struct ScopeBroadcastApp {
    seen_in_transition: Arc<AtomicBool>,
    seen_pane_transitioning: Arc<AtomicBool>,
}

impl Application for ScopeBroadcastApp {
    type State = ScopeBroadcastState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ScopeBroadcastState {
            open: true,
            item_order: vec![1, 2, 3],
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let seen_in = Arc::clone(&self.seen_in_transition);
        let seen_pane = Arc::clone(&self.seen_pane_transitioning);
        let order = state.item_order.clone();
        ui.collapsible_split_pane(
            88_100,
            SplitPane::horizontal().with_ratio(0.3),
            SplitSide::First,
            state.open,
            CollapsiblePaneOptions::new(),
            |first| {
                first.container(88_101, RawNodeDesc::container().size(120.0, 40.0), |_| {});
            },
            |second| {
                seen_in.store(second.is_in_layout_transition(), Ordering::Relaxed);
                seen_pane.store(second.is_pane_transitioning(88_100), Ordering::Relaxed);
                second.layout_transition_scope(88_200, LayoutTransitionConfig::new(), |list| {
                    for item_key in order {
                        list.layout_transition_item(item_key, |row| {
                            row.container(
                                88_300 + item_key,
                                RawNodeDesc::container().size(200.0, 32.0),
                                |_| {},
                            );
                        });
                    }
                });
            },
        );
    }
}

#[test]
fn transition_scope_context_broadcasts_and_suppresses_downstream_flip() {
    let seen_in = Arc::new(AtomicBool::new(false));
    let seen_pane = Arc::new(AtomicBool::new(false));
    let app = ScopeBroadcastApp {
        seen_in_transition: Arc::clone(&seen_in),
        seen_pane_transitioning: Arc::clone(&seen_pane),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);

    // 静息态不广播。
    assert!(!seen_in.load(Ordering::Relaxed));
    assert!(!seen_pane.load(Ordering::Relaxed));

    // 同时触发父分栏关闭过渡与子列表重排：自动广播并抑制次级 FLIP。
    rt.state_mut().open = false;
    rt.state_mut().item_order = vec![3, 1, 2];
    rt.invalidate();
    rt.frame(0.0);

    assert!(seen_in.load(Ordering::Relaxed));
    assert!(seen_pane.load(Ordering::Relaxed));
    assert_eq!(rt.active_layout_transition_item_count(88_200), 0);
    assert_eq!(rt.active_layout_transition_ghost_count(88_200), 0);
}

// ---------------------------------------------------------------------------
// 3. collapsible_split_pane 方向切换交叉淡出、并发抢占与外部纹理安全降级
// ---------------------------------------------------------------------------

#[test]
fn collapsible_split_orientation_cross_fade_and_concurrent_preemption() {
    let mut st = CollapsiblePaneRuntimeState::default();
    let opts = CollapsiblePaneOptions::new();
    let policy = MotionPolicy::normal();
    let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);

    // 初始水平展开静息。
    assert!(
        st.sync_declarative_split(
            true,
            Some(SplitOrientation::Horizontal),
            &opts,
            policy,
            PresenceSuppressionReason::NONE,
            bounds,
        )
        .is_none()
    );
    assert!(!st.is_transitioning());

    // 同帧并发：翻转 open = false + 切换方向 Horizontal -> Vertical
    // 必须抢占合并为方向切换交叉淡出，禁止双状态机叠加，且严禁非等比缩放。
    let _ = st.sync_declarative_split(
        false,
        Some(SplitOrientation::Vertical),
        &opts,
        policy,
        PresenceSuppressionReason::NONE,
        bounds,
    );
    assert!(st.is_orientation_fading());
    assert!(!st.is_ghost_exiting());
    assert_eq!(st.orientation_fade().scale_x(), 1.0);
    assert_eq!(st.orientation_fade().scale_y(), 1.0);

    let mid = st.step(0.08, policy);
    assert!(mid.changed);
    assert!(!mid.needs_layout);
    assert!(mid.still_animating);
    assert!(st.orientation_fade().incoming_opacity() > 0.0);
    assert!(st.orientation_fade().incoming_opacity() < 1.0);
    assert!(st.orientation_fade().outgoing_opacity() > 0.0);
    assert!(st.orientation_fade().outgoing_opacity() < 1.0);

    let settle = st.step(0.20, policy);
    assert!(settle.changed);
    assert!(settle.needs_layout);
    assert!(!settle.still_animating);
    assert!(!st.is_transitioning());
}

#[test]
fn external_viewport_ghost_policy_downgrades_to_shell_placeholder_or_suppress() {
    let dummy_prims = [GpuPrimitiveInstance::default()];
    let bounds = Rect::new(0.0, 0.0, 320.0, 240.0);

    // 默认外部视口选项将 Snapshot 降级为 ShellPlaceholder，绝不保活原始图元。
    let ext_opts = CollapsiblePaneOptions::new().with_external_viewport(true);
    let eff = ext_opts.effective_ghost_policy();
    assert_eq!(eff, GhostPolicy::ShellPlaceholder);
    let payload = GhostSnapshotPayload::capture_for_policy(eff, bounds, &dummy_prims);
    assert!(payload.is_active());
    assert!(!payload.has_primitives());

    // 显式 GhostPolicy::Suppress 即使标记了 external_viewport 仍精确关闭 Ghost。
    let suppress_opts = CollapsiblePaneOptions::new()
        .with_external_viewport(true)
        .with_ghost_policy(GhostPolicy::Suppress);
    assert_eq!(
        suppress_opts.effective_ghost_policy(),
        GhostPolicy::Suppress
    );
    let suppressed = GhostSnapshotPayload::capture_for_policy(
        suppress_opts.effective_ghost_policy(),
        bounds,
        &dummy_prims,
    );
    assert!(!suppressed.is_active());
    assert!(!suppressed.has_primitives());
}

// ---------------------------------------------------------------------------
// 4. dynamic_split_panes 动态多栏一等原语与 MAX_ANIMATED_ITEMS = 96 护栏
// ---------------------------------------------------------------------------

struct DynamicSplitState {
    orientation: SplitOrientation,
    pane_keys: Vec<u64>,
    dataset_epoch: u64,
}

struct DynamicSplitApp {
    mounted_count: Arc<AtomicUsize>,
    saw_parent_transition: Arc<AtomicBool>,
}

impl Application for DynamicSplitApp {
    type State = DynamicSplitState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DynamicSplitState {
            orientation: SplitOrientation::Horizontal,
            pane_keys: vec![10, 20],
            dataset_epoch: 0,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        self.mounted_count.store(0, Ordering::Relaxed);
        let config =
            DynamicSplitPanesConfig::new(state.orientation).with_dataset_epoch(state.dataset_epoch);
        let entries: Vec<DynamicSplitPaneEntry<'_>> = state
            .pane_keys
            .iter()
            .map(|&k| {
                let mounted = Arc::clone(&self.mounted_count);
                let saw_tx = Arc::clone(&self.saw_parent_transition);
                DynamicSplitPaneEntry::new(k, move |pane_ui| {
                    mounted.fetch_add(1, Ordering::Relaxed);
                    if pane_ui.is_in_layout_transition() {
                        saw_tx.store(true, Ordering::Relaxed);
                    }
                    pane_ui.container(k + 1000, RawNodeDesc::container().size(80.0, 40.0), |_| {});
                })
            })
            .collect();
        ui.dynamic_split_panes(99_000, config, entries);
    }
}

#[test]
fn dynamic_split_panes_handles_add_remove_reorder_and_orientation_flip() {
    let mounted = Arc::new(AtomicUsize::new(0));
    let saw_tx = Arc::new(AtomicBool::new(false));
    let app = DynamicSplitApp {
        mounted_count: Arc::clone(&mounted),
        saw_parent_transition: Arc::clone(&saw_tx),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1000.0, 600.0));
    rt.frame(0.0);
    assert_eq!(mounted.load(Ordering::Relaxed), 2);
    assert!(!rt.is_pane_transitioning(99_000));

    // 新增分栏 30 -> 立即进入过渡并向子树广播 ParentTransitionActive。
    rt.state_mut().pane_keys = vec![10, 20, 30];
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(mounted.load(Ordering::Relaxed), 3);
    assert!(rt.is_pane_transitioning(99_000));
    assert!(saw_tx.load(Ordering::Relaxed));

    let _ = step_frame(&mut rt, 0.30);
    assert!(!rt.is_pane_transitioning(99_000));

    // 移除分栏 20 -> 当帧只挂载剩余 2 栏，活跃期通过只读 Ghost 退场。
    rt.state_mut().pane_keys = vec![10, 30];
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(mounted.load(Ordering::Relaxed), 2);
    assert!(rt.is_pane_transitioning(99_000));

    // 并发方向切换 -> 抢占合并并完成收敛。
    rt.state_mut().orientation = SplitOrientation::Vertical;
    rt.state_mut().pane_keys = vec![30, 10];
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.is_pane_transitioning(99_000));
    let _ = step_frame(&mut rt, 0.30);
    assert!(!rt.is_pane_transitioning(99_000));
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);
}

#[test]
fn dynamic_split_panes_enforces_max_animated_items_budget() {
    let mut rt_state = DynamicSplitPanesRuntimeState::new();
    let cfg = DynamicSplitPanesConfig::new(SplitOrientation::Horizontal);
    let policy = MotionPolicy::normal();

    let empty: Vec<(u64, GhostPolicy)> = Vec::new();
    let _ = rt_state.sync_panes(&empty, &cfg, policy, PresenceSuppressionReason::NONE);

    let many: Vec<(u64, GhostPolicy)> = (1..=140u64).map(|k| (k, GhostPolicy::Snapshot)).collect();
    let _ = rt_state.sync_panes(&many, &cfg, policy, PresenceSuppressionReason::NONE);
    assert_eq!(rt_state.entering_pane_count(), MAX_ANIMATED_ITEMS);
}

struct StyledDynamicSplitState {
    pane_keys: Vec<u64>,
    orientation: SplitOrientation,
    ghost_policy: GhostPolicy,
}

struct StyledDynamicSplitApp;

impl Application for StyledDynamicSplitApp {
    type State = StyledDynamicSplitState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        StyledDynamicSplitState {
            pane_keys: vec![10, 20],
            orientation: SplitOrientation::Horizontal,
            ghost_policy: GhostPolicy::Snapshot,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg =
            DynamicSplitPanesConfig::new(state.orientation).with_ghost_policy(state.ghost_policy);
        let entries = state
            .pane_keys
            .iter()
            .copied()
            .map(|k| {
                DynamicSplitPaneEntry::new(k, move |pane_ui| {
                    pane_ui.container(
                        k + 2000,
                        RawNodeDesc::container()
                            .size(120.0, 80.0)
                            .fill_rgba([64, 128, 220, 255]),
                        |_| {},
                    );
                })
            })
            .collect();
        ui.dynamic_split_panes(99_100, cfg, entries);
    }
}

#[test]
fn dynamic_split_panes_replays_real_nonempty_ghost_and_uses_tier1_zero_layout() {
    let mut rt = AppRuntime::new(StyledDynamicSplitApp, Vec2::new(800.0, 600.0));
    let baseline_report = rt.frame(0.0);
    assert!(
        baseline_report.primitives >= 2,
        "styled panes must emit real primitives"
    );

    // 移除分栏 20：必须采集并重放非空真实 Ghost 图元，而不是硬编码空切片。
    rt.state_mut().pane_keys = vec![10];
    rt.invalidate();
    let close_report = rt.frame(0.0);
    assert!(close_report.primitives > 0);
    assert!(rt.is_pane_transitioning(99_100));

    // 中间纯视觉过渡帧严禁置位 force_rebuild（Tier1ZeroLayout）。
    let mid_dirty = rt.tick(0.03);
    assert_eq!(mid_dirty, DirtyFlags::PAINT);
    let mid_report = rt.frame(0.0);
    assert_eq!(
        mid_report.cpu_redraw_tier,
        unbound_app::CpuRedrawTier::Tier1ZeroLayout
    );

    // 收敛后精确归零 DirtyFlags::NONE。
    let _ = step_frame(&mut rt, 0.30);
    assert!(!rt.is_pane_transitioning(99_100));
    assert_eq!(step_frame(&mut rt, 1.0 / 60.0), DirtyFlags::NONE);
}
