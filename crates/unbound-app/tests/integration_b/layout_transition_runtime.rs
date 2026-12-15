//! 声明式 FLIP 集合布局过渡（`layout_transition_scope` / `layout_transition_item`）离屏运行时契约集成测试。
//!
//! 覆盖工单 `#1827` 全部运行时验收标准：
//! 1. 排序/尺寸变化触发 FLIP 时注入非恒等 `GpuTransform`，后续过渡帧严格走 CPU Tier 1 ZeroLayout
//!    （`DirtyFlags::PAINT`、`last_frame_ran_layout() == false`），且与 `ViewBuilder::memo` 命中子树 100% 兼容；
//! 2. 退场项使用只读 Ghost 图元快照（`120ms Accelerate`、`1.0 → 0.94` 缩窄淡出），绝不拦截指针命中、
//!    播完即刻彻底释放零残留；新增项（`0.94 → 1.0` 缩放淡入）与视口外滑入项（主轴 `±28dp` 滑入淡入）行为准确；
//! 3. 滚动偏移变化、`dataset_epoch` 变更、`suppressed == true`、首次挂载、容器 Resize、`MotionPolicy::reduced()`
//!    与关闭 `MotionCategory::LayoutTransition` 均 0ms 瞬切同步基线不误播 FLIP；
//! 4. 超 96 项截断上限 `MAX_ANIMATED_ITEMS = 96` 生效，动画收敛后下一帧严格 `DirtyFlags::NONE`
//!    且 `has_active_animations() == false`。

use std::cell::Cell;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, CategoryMotionPolicy, DirtyFlags,
    ENTER_INITIAL_SCALE, EventOutcome, LayoutTransitionConfig, LayoutTransitionKind,
    MAX_ANIMATED_ITEMS, MotionCategory, MotionPolicy, OFFSCREEN_SLIDE_DISTANCE_DP, ViewBuilder,
};
use unbound_math::{Color, Rect, Vec2};

const SCOPE_KEY: u64 = 0xF119_0001;
const HIT_BASE_KEY: u64 = 0xF119_1000;
const MEMO_BASE_KEY: u64 = 0xF119_2000;

#[derive(Clone, Debug)]
struct DemoItem {
    id: u64,
    width: f32,
    height: f32,
    memo_gen: u64,
}

impl DemoItem {
    fn new(id: u64, width: f32, height: f32) -> Self {
        Self {
            id,
            width,
            height,
            memo_gen: 1,
        }
    }
}

struct FlipDemoState {
    items: Vec<DemoItem>,
    config: LayoutTransitionConfig,
    scope_width: f32,
    scope_height: f32,
    use_memo: bool,
    memo_builds: Cell<u32>,
}

struct FlipDemoApp {
    initial_items: Vec<DemoItem>,
    initial_config: LayoutTransitionConfig,
    use_memo: bool,
}

impl Application for FlipDemoApp {
    type State = FlipDemoState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        FlipDemoState {
            items: self.initial_items.clone(),
            config: self.initial_config,
            scope_width: 400.0,
            scope_height: 400.0,
            use_memo: self.use_memo,
            memo_builds: Cell::new(0),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Resize { size } = event {
            state.scope_width = size.x;
            state.scope_height = size.y;
            return EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT));
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let scope_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(state.scope_width))
            .height(Dim::px(state.scope_height));
        view.layout_transition_scope_with_desc(SCOPE_KEY, scope_desc, state.config, |list_ui| {
            for item in &state.items {
                let item_desc = RawNodeDesc::container()
                    .width(Dim::px(item.width))
                    .height(Dim::px(item.height));
                list_ui.layout_transition_item_with_desc(item.id, item_desc, |item_ui| {
                    let emit_body = |ui: &mut ViewBuilder<'_>| {
                        let surf_desc = RawNodeDesc::container()
                            .width(Dim::px(item.width))
                            .height(Dim::px(item.height))
                            .fill_rgba([0x3A, 0x7A, 0xFE, 0xFF])
                            .flags(NodeFlags::INTERACTIVE);
                        ui.container(HIT_BASE_KEY.wrapping_add(item.id), surf_desc, |_| {});
                    };
                    if state.use_memo {
                        let _ = item_ui.memo(
                            MEMO_BASE_KEY.wrapping_add(item.id),
                            item.memo_gen,
                            |memo_ui| {
                                state.memo_builds.set(state.memo_builds.get() + 1);
                                emit_body(memo_ui);
                            },
                        );
                    } else {
                        emit_body(item_ui);
                    }
                });
            }
        });
    }
}

fn make_runtime(
    items: Vec<DemoItem>,
    config: LayoutTransitionConfig,
    use_memo: bool,
) -> AppRuntime<FlipDemoApp> {
    let mut rt = AppRuntime::new(
        FlipDemoApp {
            initial_items: items,
            initial_config: config,
            use_memo,
        },
        Vec2::new(400.0, 400.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());
    rt
}

#[test]
fn reorder_and_size_flip_uses_tier1_zero_layout_and_memo_compatible() {
    let items = vec![
        DemoItem::new(10, 200.0, 40.0),
        DemoItem::new(20, 200.0, 40.0),
        DemoItem::new(30, 200.0, 40.0),
    ];
    let mut rt = make_runtime(items, LayoutTransitionConfig::new(), true);

    // 首帧挂载：不误播 FLIP，建立基线与 memo 缓存。
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_animations());
    assert!(!rt.has_active_layout_transitions());
    assert_eq!(rt.state().memo_builds.get(), 3);

    // 第 2 帧：反转顺序并同时改变条目 10 的宽/高以验证位置 + 非等比尺寸 FLIP。
    rt.state_mut().items = vec![
        DemoItem::new(30, 200.0, 40.0),
        DemoItem::new(20, 200.0, 40.0),
        DemoItem::new(10, 320.0, 80.0),
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    assert!(rt.has_active_animations());
    assert!(rt.has_active_layout_transitions());
    assert_eq!(rt.active_layout_transition_item_count(SCOPE_KEY), 2);
    let tr10 = rt
        .layout_transition_item_transform(SCOPE_KEY, 10)
        .expect("item 10 should have active FLIP transform");
    assert!(
        tr10.offset_y < -40.0,
        "item 10 moved down so invert offset_y should be negative, got {}",
        tr10.offset_y
    );
    assert!(
        (tr10.scale_x - (200.0 / 320.0)).abs() < 1e-2,
        "item 10 width grew 200->320, got scale_x={}",
        tr10.scale_x
    );
    assert!(
        (tr10.scale_y - 0.5).abs() < 1e-2,
        "item 10 height grew 40->80, got scale_y={}",
        tr10.scale_y
    );
    assert!(
        rt.scene().transforms.len() > 1,
        "FLIP should inject non-identity GpuTransform into SceneCollector"
    );

    let memo_builds_after_reorder = rt.state().memo_builds.get();

    // 后续过渡帧：严格走 CPU Tier 1 ZeroLayout（不跑 Taffy 重排）且 100% 命中 ViewBuilder::memo。
    let _ = rt.frame(0.05);
    assert!(rt.has_active_animations());
    assert!(
        !rt.last_frame_ran_layout(),
        "FLIP transition frame must stay on CPU Tier 1 ZeroLayout (no Taffy relayout)"
    );
    assert_eq!(
        rt.state().memo_builds.get(),
        memo_builds_after_reorder,
        "ViewBuilder::memo closures must not re-run on FLIP transition frames"
    );
    assert!(
        rt.memo_stats().hits_last_frame >= 3,
        "all 3 memoized item subtrees must hit cache on FLIP transition frame"
    );

    // 推进至收敛帧（总计 > 180ms）。
    for _ in 0..12 {
        let _ = rt.frame(0.02);
        assert!(
            !rt.last_frame_ran_layout(),
            "all intermediate and convergence FLIP frames must remain ZeroLayout"
        );
        if !rt.has_active_animations() {
            break;
        }
    }
    assert!(!rt.has_active_animations());
    assert!(!rt.has_active_layout_transitions());
    assert_eq!(rt.dirty(), DirtyFlags::NONE);

    // 收敛后下一帧：严格静止 DirtyFlags::NONE 且无活跃动画。
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
    assert!(!rt.has_active_animations());
    assert!(!rt.last_frame_ran_layout());
}

#[test]
fn exit_ghost_fades_without_hit_pollution_and_enter_new_vs_offscreen_distinction() {
    // 显式视口高度 120dp，使第 3 项（y = 240..280）在首帧处于视口外。
    let config =
        LayoutTransitionConfig::new().with_viewport_local_rect(Rect::new(0.0, 0.0, 400.0, 120.0));
    let items = vec![
        DemoItem::new(1, 200.0, 40.0),  // y = 0..40 (visible)
        DemoItem::new(2, 200.0, 200.0), // y = 40..240 (visible)
        DemoItem::new(3, 200.0, 40.0),  // y = 240..280 (offscreen)
    ];
    let mut rt = make_runtime(items, config, false);

    // Frame 1: 基线建立，且条目 1 命中有效。
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_animations());
    let hit_before = rt.router().pick(Vec2::new(50.0, 20.0)).map(|h| h.node);
    assert_eq!(
        hit_before,
        Some(HIT_BASE_KEY.wrapping_add(1)),
        "item 1 should be hittable before removal"
    );

    // Frame 2: 移除条目 1（转为只读 Ghost 退场）、条目 3 移入视口顶部（视口外滑入）、新增条目 4（轻缩放淡入）。
    rt.state_mut().items = vec![
        DemoItem::new(3, 200.0, 40.0), // y = 0..40 (was offscreen -> now visible)
        DemoItem::new(4, 200.0, 40.0), // y = 40..80 (brand new)
        DemoItem::new(2, 200.0, 200.0), // y = 80..280
    ];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    // 1) 退场 Ghost 活跃于 y=0..40，但绝不拦截指针命中（y=20 处条目 3 正从 +28dp 滑入，应返回 None）；
    //    同时验证实时条目 3 在滑入位置 y=35（28..40 独占区）处正常可命中。
    assert_eq!(rt.active_layout_transition_ghost_count(SCOPE_KEY), 1);
    let hit_at_ghost = rt.router().pick(Vec2::new(50.0, 20.0)).map(|h| h.node);
    assert_eq!(
        hit_at_ghost, None,
        "exiting Ghost at y=0..40 must never pollute pointer hit testing"
    );
    let hit_live_item3 = rt.router().pick(Vec2::new(50.0, 35.0)).map(|h| h.node);
    assert_eq!(
        hit_live_item3,
        Some(HIT_BASE_KEY.wrapping_add(3)),
        "live item 3 shifted by +28dp should be hittable at y=35"
    );

    // 2) 视口外滑入项（条目 3）：主轴 +28dp 滑入 + 淡入。
    assert_eq!(
        rt.layout_transition_item_kind(SCOPE_KEY, 3),
        Some(LayoutTransitionKind::EnterOffscreen)
    );
    let tr3 = rt
        .layout_transition_item_transform(SCOPE_KEY, 3)
        .expect("offscreen enter transform");
    assert!((tr3.offset_y - OFFSCREEN_SLIDE_DISTANCE_DP).abs() < 1e-2);
    assert!((tr3.opacity - 0.0).abs() < 1e-3);

    // 3) 真实新增项（条目 4）：0.94 → 1.0 轻缩放 + 淡入。
    assert_eq!(
        rt.layout_transition_item_kind(SCOPE_KEY, 4),
        Some(LayoutTransitionKind::EnterNew)
    );
    let tr4 = rt
        .layout_transition_item_transform(SCOPE_KEY, 4)
        .expect("new enter transform");
    assert!((tr4.scale_x - ENTER_INITIAL_SCALE).abs() < 1e-3);
    assert!((tr4.scale_y - ENTER_INITIAL_SCALE).abs() < 1e-3);
    assert!((tr4.opacity - 0.0).abs() < 1e-3);

    // 推进 60ms（退场中段）：Ghost 仍在渲染。
    let _ = rt.frame(0.06);
    assert_eq!(rt.active_layout_transition_ghost_count(SCOPE_KEY), 1);
    assert!(!rt.last_frame_ran_layout());

    // 推进 70ms（累计 130ms > 120ms 退场时长）：Ghost 彻底释放，无残留。
    let _ = rt.frame(0.07);
    assert_eq!(rt.active_layout_transition_ghost_count(SCOPE_KEY), 0);

    // 继续推进至全部入场完成（累计 200ms > 180ms）。
    let _ = rt.frame(0.07);
    assert!(!rt.has_active_animations());
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
}

#[test]
fn suppression_scroll_epoch_suppressed_resize_and_policy_snap_in_0ms() {
    let base_items = vec![DemoItem::new(1, 200.0, 40.0), DemoItem::new(2, 200.0, 40.0)];
    let reversed_items = vec![DemoItem::new(2, 200.0, 40.0), DemoItem::new(1, 200.0, 40.0)];
    let mut rt = make_runtime(
        base_items.clone(),
        LayoutTransitionConfig::new().with_scroll_offset(Vec2::ZERO),
        false,
    );
    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_animations());

    // 1. 滚动偏移变更：0ms 瞬切同步基线，不误播 FLIP。
    rt.state_mut().config = rt.state().config.with_scroll_offset(Vec2::new(0.0, 120.0));
    rt.state_mut().items = reversed_items.clone();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "scroll offset change must suppress FLIP"
    );

    // 2. dataset_epoch 变更：0ms 瞬切同步基线。
    rt.state_mut().config = rt.state().config.with_dataset_epoch(2);
    rt.state_mut().items = base_items.clone();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "dataset_epoch change must suppress FLIP"
    );

    // 3. suppressed == true：0ms 瞬切同步基线。
    rt.state_mut().config = rt.state().config.with_suppressed(true);
    rt.state_mut().items = reversed_items.clone();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "suppressed == true must suppress FLIP"
    );
    rt.state_mut().config = rt.state().config.with_suppressed(false);

    // 4. 容器 Resize：0ms 瞬切同步基线。
    let _ = rt.dispatch(AppEvent::Resize {
        size: Vec2::new(600.0, 400.0),
    });
    rt.state_mut().items = base_items.clone();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "container resize must suppress FLIP"
    );

    // 5. reduced_motion == true：0ms 瞬切。
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.state_mut().items = reversed_items.clone();
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "reduced_motion must snap FLIP in 0ms"
    );

    // 6. 关闭 MotionCategory::LayoutTransition 分类：0ms 瞬切。
    let mut cats = [CategoryMotionPolicy::normal(); 5];
    cats[MotionCategory::LayoutTransition.index()].enabled = false;
    rt.set_motion_policy(MotionPolicy::with_categories(true, false, 1.0, cats));
    rt.state_mut().items = base_items;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        !rt.has_active_animations(),
        "disabled LayoutTransition category must snap FLIP in 0ms"
    );
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
}

#[test]
fn max_animated_items_96_truncates_and_converges_to_zero_dirty() {
    let items: Vec<DemoItem> = (1u64..=120)
        .map(|i| DemoItem::new(i, 200.0, 10.0))
        .collect();
    let config =
        LayoutTransitionConfig::new().with_viewport_local_rect(Rect::new(0.0, 0.0, 400.0, 400.0));
    let mut rt = make_runtime(items.clone(), config, false);

    let _ = rt.frame(1.0 / 60.0);
    assert!(!rt.has_active_animations());

    // 反转全部 120 项，触发超预算截断。
    let mut reversed = items;
    reversed.reverse();
    rt.state_mut().items = reversed;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);

    assert!(rt.has_active_animations());
    assert_eq!(
        rt.active_layout_transition_item_count(SCOPE_KEY),
        MAX_ANIMATED_ITEMS,
        "active animated items must be capped at MAX_ANIMATED_ITEMS (96)"
    );

    // 推进至完全收敛。
    for _ in 0..15 {
        let _ = rt.frame(0.02);
        if !rt.has_active_animations() {
            break;
        }
    }
    assert!(!rt.has_active_animations());
    assert_eq!(rt.dirty(), DirtyFlags::NONE);

    // 下一静止帧严格 DirtyFlags::NONE。
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
    assert!(!rt.has_active_animations());
}

#[test]
fn layout_transition_config_builders_and_color_unused_guard() {
    let _ = Color::WHITE;
    let cfg = LayoutTransitionConfig::new()
        .with_dataset_epoch(42)
        .with_suppressed(false)
        .with_max_animated_items(128)
        .with_stagger(0.01, 0.05)
        .with_enter_exit(true, true)
        .with_size_interpolation(true);
    assert_eq!(cfg.dataset_epoch, 42);
    assert_eq!(cfg.options.effective_max_items(), MAX_ANIMATED_ITEMS);
    assert!((cfg.options.effective_max_stagger_secs() - 0.030).abs() < 1e-6);
}
