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
    MAX_ANIMATED_ITEMS, MotionCategory, MotionPolicy, OFFSCREEN_SLIDE_DISTANCE_DP,
    ScrollViewConfig, ViewBuilder,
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
    let mut rt = make_runtime(
        items,
        LayoutTransitionConfig::new().with_size_interpolation(true),
        true,
    );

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

const AUTO_SCOPE_KEY: u64 = 0xF119_5001;
const AUTO_SCROLL_KEY: u64 = 0xF119_5002;
const AUTO_SURF_BASE: u64 = 0xF119_6000;

struct AutoHeightScrollState {
    items: Vec<DemoItem>,
    list_width: f32,
    in_scroll_scope: bool,
    config: LayoutTransitionConfig,
}

struct AutoHeightScrollApp {
    initial_items: Vec<DemoItem>,
    in_scroll_scope: bool,
    config: LayoutTransitionConfig,
}

impl Application for AutoHeightScrollApp {
    type State = AutoHeightScrollState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AutoHeightScrollState {
            items: self.initial_items.clone(),
            list_width: 360.0,
            in_scroll_scope: self.in_scroll_scope,
            config: self.config,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::Resize { .. }) {
            return EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT));
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 关键：不指定固定 height（默认 Dim::AUTO），过滤增删条目会导致容器主轴高度变化。
        let build_list = |ui: &mut ViewBuilder<'_>| {
            let scope_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(state.list_width));
            ui.layout_transition_scope_with_desc(
                AUTO_SCOPE_KEY,
                scope_desc,
                state.config,
                |list_ui| {
                    for item in &state.items {
                        let item_desc = RawNodeDesc::container()
                            .width(Dim::px(item.width))
                            .height(Dim::px(item.height));
                        list_ui.layout_transition_item_with_desc(item.id, item_desc, |item_ui| {
                            let surf = RawNodeDesc::container()
                                .width(Dim::px(item.width))
                                .height(Dim::px(item.height))
                                .fill_rgba([0x3A, 0x7A, 0xFE, 0xFF]);
                            item_ui.container(AUTO_SURF_BASE.wrapping_add(item.id), surf, |_| {});
                        });
                    }
                },
            );
        };

        if state.in_scroll_scope {
            let vp_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(380.0))
                .height(Dim::px(220.0));
            view.scroll_view(
                AUTO_SCROLL_KEY,
                ScrollViewConfig::vertical().layout(vp_desc),
                |scroll_ui| {
                    build_list(scroll_ui);
                },
            );
        } else {
            build_list(view);
        }
    }
}

#[test]
fn auto_height_and_scroll_scope_filter_animates_flip_and_ghost_while_resize_snaps() {
    for in_scroll_scope in [false, true] {
        let initial = vec![
            DemoItem::new(1, 320.0, 40.0),
            DemoItem::new(2, 320.0, 40.0),
            DemoItem::new(3, 320.0, 40.0),
            DemoItem::new(4, 320.0, 40.0),
        ];
        let mut rt = AppRuntime::new(
            AutoHeightScrollApp {
                initial_items: initial,
                in_scroll_scope,
                config: LayoutTransitionConfig::new(),
            },
            Vec2::new(400.0, 400.0),
        );
        rt.set_motion_policy(MotionPolicy::normal());

        // Frame 1: 首帧建立基线（height: auto，内容总高 160dp）。
        let _ = rt.frame(1.0 / 60.0);
        assert!(!rt.has_active_layout_transitions());

        // Frame 2: 过滤删除 1 和 3 并反转保留项（高度由 160dp 缩至 80dp）。
        // height: auto / ScrollScope 内容区主轴高度随过滤变化，严禁误判 Resize！
        rt.state_mut().items = vec![DemoItem::new(4, 320.0, 40.0), DemoItem::new(2, 320.0, 40.0)];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.has_active_layout_transitions(),
            "height:auto (scroll={in_scroll_scope}) filter must play FLIP instead of false resize snap"
        );
        assert!(
            rt.active_layout_transition_item_count(AUTO_SCOPE_KEY) >= 1,
            "remaining items must animate FLIP on filter (scroll={in_scroll_scope})"
        );
        assert_eq!(
            rt.active_layout_transition_ghost_count(AUTO_SCOPE_KEY),
            2,
            "removed items 1 and 3 must emit 2 exiting Ghosts (scroll={in_scroll_scope})"
        );
        assert!(
            rt.scene().transforms.len() > 1,
            "auto-height filter FLIP must inject non-identity GpuTransform"
        );

        // Frame 3: 模拟侧栏推挤导致交叉轴宽度变更（360 -> 280）：必须 0ms 瞬切抑制。
        rt.state_mut().list_width = 280.0;
        rt.state_mut().items = vec![DemoItem::new(2, 260.0, 40.0), DemoItem::new(4, 260.0, 40.0)];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "cross-axis sidebar push must snap FLIP at 0ms (scroll={in_scroll_scope})"
        );

        // Frame 4: 窗口 Resize 事件：必须 0ms 瞬切抑制。
        let _ = rt.resize(Vec2::new(520.0, 420.0));
        rt.state_mut().items = vec![DemoItem::new(4, 260.0, 40.0), DemoItem::new(2, 260.0, 40.0)];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "window resize must snap FLIP at 0ms (scroll={in_scroll_scope})"
        );
    }
}

#[test]
fn disabled_exit_short_circuits_ghost_capture_while_preserving_reorder_flip() {
    let config = LayoutTransitionConfig::new().with_enter_exit(true, false);
    let items = vec![
        DemoItem::new(1, 200.0, 40.0),
        DemoItem::new(2, 200.0, 40.0),
        DemoItem::new(3, 200.0, 40.0),
    ];
    let mut rt = make_runtime(items, config, false);
    let _ = rt.frame(1.0 / 60.0);

    // 移除条目 1：enable_exit == false 应跳过 Ghost 采集且退场 Ghost 数为 0，但条目 2/3 仍正常上移 FLIP。
    rt.state_mut().items = vec![DemoItem::new(2, 200.0, 40.0), DemoItem::new(3, 200.0, 40.0)];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.has_active_layout_transitions());
    assert_eq!(rt.active_layout_transition_ghost_count(SCOPE_KEY), 0);
    assert_eq!(rt.active_layout_transition_item_count(SCOPE_KEY), 2);
}

#[test]
fn layout_transition_config_defaults_disable_size_interpolation_and_allow_opt_in() {
    let default_cfg = LayoutTransitionConfig::new();
    assert!(
        !default_cfg.options.enable_size_interpolation,
        "LayoutTransitionConfig::new() must default enable_size_interpolation to false (#1987)"
    );
    let opt_in = default_cfg.with_size_interpolation(true);
    assert!(opt_in.options.enable_size_interpolation);
}

const EXPANDER_SCOPE_KEY: u64 = 0xE49A_5C00;
const EXPANDER_ITEM_A: u64 = 0xE49A_1001;
const EXPANDER_ITEM_B: u64 = 0xE49A_1002;
const EXPANDER_KEY_A: u64 = 0xE49A_2001;
const EXPANDER_KEY_B: u64 = 0xE49A_2002;

struct ExpanderInFlipState {
    order: Vec<u64>,
    expanded_a: bool,
}

struct ExpanderInFlipApp;

impl Application for ExpanderInFlipApp {
    type State = ExpanderInFlipState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ExpanderInFlipState {
            order: vec![EXPANDER_ITEM_A, EXPANDER_ITEM_B],
            expanded_a: false,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let scope_desc = RawNodeDesc::container()
            .column()
            .width(Dim::px(420.0))
            .gap(8.0);
        view.layout_transition_scope_with_desc(
            EXPANDER_SCOPE_KEY,
            scope_desc,
            LayoutTransitionConfig::new(),
            |list_ui| {
                for &item_id in &state.order {
                    let item_desc = RawNodeDesc::container().column().width(Dim::percent(100.0));
                    list_ui.layout_transition_item_with_desc(item_id, item_desc, |item_ui| {
                        let (exp_key, title, is_exp) = if item_id == EXPANDER_ITEM_A {
                            (EXPANDER_KEY_A, "Group A", state.expanded_a)
                        } else {
                            (EXPANDER_KEY_B, "Group B", false)
                        };
                        item_ui.settings_expander(
                            exp_key,
                            None,
                            title,
                            "Subtitle",
                            is_exp,
                            |card| {
                                card.row(0x101, "Action 1", "Desc 1", |_, _| {});
                                card.row(0x102, "Action 2", "Desc 2", |_, _| {});
                                card.row(0x103, "Action 3", "Desc 3", |_, _| {});
                            },
                        );
                    });
                }
            },
        );
    }
}

#[test]
fn settings_expander_first_expand_avoids_full_height_jump_and_suppresses_enclosing_flip() {
    let mut rt = AppRuntime::new(ExpanderInFlipApp, Vec2::new(480.0, 720.0));
    rt.set_motion_policy(MotionPolicy::normal());

    // Frame 0: 初始折叠基线。
    let _ = rt.frame(1.0 / 60.0);
    let collapsed_h = rt
        .widget_rect(EXPANDER_ITEM_A)
        .expect("item A rect must exist")
        .size
        .y;
    assert!(collapsed_h > 30.0 && collapsed_h < 100.0);
    assert!(!rt.has_active_layout_transitions());

    // Frame 1: 首次展开（此时 measured_body_height == 0.0）。
    // 首帧高度绝不可直接跳变至全展高度，且外层 FLIP 必须被互斥抑制（零活跃项、零 scale_y 拉伸）。
    rt.state_mut().expanded_a = true;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    let frame1_h = rt
        .widget_rect(EXPANDER_ITEM_A)
        .expect("item A rect on frame 1")
        .size
        .y;
    assert!(
        frame1_h <= collapsed_h + 4.0,
        "first expand frame 1 must not jump to full expanded height: collapsed={collapsed_h}, frame1={frame1_h}"
    );
    assert_eq!(
        rt.active_layout_transition_item_count(EXPANDER_SCOPE_KEY),
        0,
        "active SettingsExpander transition must suppress enclosing LayoutTransitionScope on frame 1"
    );
    assert!(
        !rt.has_active_layout_transitions(),
        "enclosing LayoutTransitionScope must remain suppressed during expander frame 1"
    );

    // 推进整个 180ms 展开过程：高度单调递增（绝不回弹骤缩），且全程（含最终收敛帧）外层 FLIP 保持抑制。
    let mut prev_h = frame1_h;
    for step_idx in 0..20 {
        let _ = rt.frame(0.016);
        let h = rt
            .widget_rect(EXPANDER_ITEM_A)
            .expect("item A rect during expand")
            .size
            .y;
        assert!(
            h + 0.5 >= prev_h,
            "expander height must grow monotonically without drop-back at step {step_idx}: prev={prev_h}, now={h}"
        );
        assert_eq!(
            rt.active_layout_transition_item_count(EXPANDER_SCOPE_KEY),
            0,
            "enclosing FLIP must stay suppressed during expand step {step_idx}"
        );
        prev_h = h;
    }
    assert!(
        prev_h > collapsed_h + 100.0,
        "expander must settle at full expanded height: collapsed={collapsed_h}, settled={prev_h}"
    );
    assert!(!rt.has_active_animations());
    assert!(!rt.has_active_layout_transitions());

    // 展开完全收敛后执行列表重排：外层 FLIP 必须恢复正常纯位移过渡（无 scale_y 拉伸）。
    rt.state_mut().order = vec![EXPANDER_ITEM_B, EXPANDER_ITEM_A];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_layout_transitions(),
        "settled list reorder must still trigger FLIP translate transitions"
    );
    assert_eq!(
        rt.active_layout_transition_item_count(EXPANDER_SCOPE_KEY),
        2
    );
    for tx in &rt.scene().transforms {
        // Pure translation FLIP: m00 (scale_x) == 1.0, m11 (scale_y) == 1.0
        assert!(
            (tx.linear[0] - 1.0).abs() < 1e-4 && (tx.linear[3] - 1.0).abs() < 1e-4,
            "default FLIP reorder must not apply non-uniform scale distortion: {tx:?}"
        );
    }

    // 收敛后再折叠，确认折叠全过程同样不触发外层 FLIP。
    for _ in 0..20 {
        let _ = rt.frame(0.016);
    }
    assert!(!rt.has_active_layout_transitions());

    rt.state_mut().expanded_a = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.active_layout_transition_item_count(EXPANDER_SCOPE_KEY),
        0,
        "collapse start must suppress enclosing FLIP"
    );
    for step_idx in 0..20 {
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.active_layout_transition_item_count(EXPANDER_SCOPE_KEY),
            0,
            "enclosing FLIP must stay suppressed during collapse step {step_idx}"
        );
    }
    let final_h = rt
        .widget_rect(EXPANDER_ITEM_A)
        .expect("item A rect after collapse")
        .size
        .y;
    assert!(
        (final_h - collapsed_h).abs() < 1.5,
        "expander must return to collapsed height: expected={collapsed_h}, got={final_h}"
    );
}

// ============================================================================
// #2087: 原生 Overlay-aware FLIP 通道、ViewBuilder::list* 与升级版 virtual_list* 契约测试
// ============================================================================

const OVERLAY_SCOPE_KEY: u64 = 0x2087_A001;
const OVERLAY_SURFACE_KEY: u64 = 0x2087_A002;
const OVERLAY_ANCESTOR_KEY: u64 = 0x2087_A003;
const OVERLAY_WAVE1_KEY: u64 = 0x2087_A010;
const OVERLAY_WAVE2_KEY: u64 = 0x2087_A011;

struct MultiWaveOverlayState {
    open: bool,
    item_ids: Vec<u64>,
    dataset_epoch: u64,
    popup_rect: Rect,
    clip_rect: Rect,
}

struct MultiWaveOverlayApp {
    initial_ids: Vec<u64>,
}

impl Application for MultiWaveOverlayApp {
    type State = MultiWaveOverlayState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        let popup_rect = Rect::new(40.0, 60.0, 260.0, 120.0);
        MultiWaveOverlayState {
            open: true,
            item_ids: self.initial_ids.clone(),
            dataset_epoch: 0,
            popup_rect,
            clip_rect: Rect::new(44.0, 64.0, 252.0, 112.0),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 外层祖先容器携带非恒等平移 + 缩放变换：验证 push_overlay_surface 强置 transform_idx = 0 后
        // 原生 Overlay-aware FLIP 通道仍能准确合成 overlay_motion + 单行 FLIP 位移且不叠加祖先缩放。
        let mut ancestor_desc = RawNodeDesc::container()
            .width(Dim::px(400.0))
            .height(Dim::px(400.0));
        ancestor_desc.transform = [1.25, 0.0, 0.0, 1.25, 80.0, 40.0];

        view.container(OVERLAY_ANCESTOR_KEY, ancestor_desc, |tx_ui| {
            if !state.open {
                return;
            }
            let row_h = 32.0;
            let list_origin = state.clip_rect.origin;
            let mut items = Vec::with_capacity(state.item_ids.len());
            let mut wave1_prims = Vec::with_capacity(state.item_ids.len());
            let mut wave2_prims = Vec::with_capacity(state.item_ids.len());

            for (idx, &id) in state.item_ids.iter().enumerate() {
                let local_r = Rect::new(0.0, idx as f32 * row_h, state.clip_rect.width(), row_h);
                items.push(unbound_anim::LayoutItemSnapshot::new(id, local_r, true));

                // Wave 1：行高亮底板图元（使用 color 编码不同条目以供验证）。
                let bg_rect = Rect::new(
                    list_origin.x + local_r.origin.x,
                    list_origin.y + local_r.origin.y,
                    local_r.width(),
                    local_r.height(),
                );
                let bg = unbound_widgets::primitive::surface(
                    bg_rect,
                    0.0,
                    unbound_theme::Token::SURFACE_RAISED,
                    2,
                );
                wave1_prims.push(bg);

                // Wave 2：同浮层第二波覆盖文字/图标图元（模拟 AddressBar 拆分发射）。
                let text_rect =
                    Rect::new(bg_rect.origin.x + 12.0, bg_rect.origin.y + 8.0, 120.0, 16.0);
                let txt = unbound_widgets::primitive::surface(
                    text_rect,
                    0.0,
                    unbound_theme::Token::TEXT_PRIMARY,
                    4,
                );
                wave2_prims.push(txt);
            }

            let snapshot = unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot {
                viewport_rect: state.clip_rect,
                scroll_offset: Vec2::ZERO,
                axis: unbound_app::LayoutTransitionAxis::Vertical,
                items,
                suppression: unbound_widgets::layout_transition::ReorderSuppressionSignal::none(),
            };
            let options = unbound_app::OverlayFlipOptions::new()
                .with_dataset_epoch(state.dataset_epoch)
                .with_clip_rect(state.clip_rect);

            tx_ui.overlay_layout_transition_group(
                OVERLAY_SCOPE_KEY,
                OVERLAY_SURFACE_KEY,
                snapshot,
                options,
                |ov_ui| {
                    let wave1_overlay = unbound_widgets::OverlaySurface {
                        key: OVERLAY_SURFACE_KEY,
                        kind: unbound_widgets::OverlayKind::Popover,
                        bounds: state.popup_rect,
                        primitives: wave1_prims,
                        clip_to_bounds: true,
                        motion: unbound_widgets::OverlayMotionKind::PopupSlide,
                        placement: Some(unbound_widgets::Placement::BottomStart),
                        ..Default::default()
                    };
                    ov_ui.push(
                        OVERLAY_WAVE1_KEY,
                        unbound_widgets::WidgetOutput {
                            overlays: vec![wave1_overlay].into(),
                            ..Default::default()
                        },
                    );

                    let wave2_overlay = unbound_widgets::OverlaySurface {
                        key: OVERLAY_SURFACE_KEY,
                        kind: unbound_widgets::OverlayKind::Popover,
                        bounds: state.popup_rect,
                        primitives: wave2_prims,
                        clip_to_bounds: true,
                        motion: unbound_widgets::OverlayMotionKind::PopupSlide,
                        placement: Some(unbound_widgets::Placement::BottomStart),
                        ..Default::default()
                    };
                    ov_ui.push(
                        OVERLAY_WAVE2_KEY,
                        unbound_widgets::WidgetOutput {
                            overlays: vec![wave2_overlay].into(),
                            ..Default::default()
                        },
                    );
                },
            );
        });
    }
}

#[test]
fn overlay_flip_channel_groups_multi_wave_overlays_under_ancestor_transform_with_motion_and_clipped_ghost()
 {
    let mut rt = AppRuntime::new(
        MultiWaveOverlayApp {
            initial_ids: vec![101, 102, 103],
        },
        Vec2::new(800.0, 600.0),
    );
    rt.set_motion_policy(MotionPolicy::normal());

    // Frame 1（展开首帧）：overlay_motion 独占进场，FLIP 强制 0ms 静默基线。
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_overlay_motions(),
        "popup slide overlay_motion must be active on open frame 1"
    );
    assert_eq!(rt.active_layout_transition_item_count(OVERLAY_SCOPE_KEY), 0);
    assert_eq!(
        rt.active_layout_transition_ghost_count(OVERLAY_SCOPE_KEY),
        0
    );

    // 推进 30ms（overlay_motion 仍在滑入中段），使基线在非零透明度下稳定采样。
    let _ = rt.frame(0.03);
    assert!(
        rt.has_active_overlay_motions(),
        "overlay_motion should still be mid-slide at 30ms"
    );

    // Frame 3：过滤删除条目 101 并反转 103/102 顺序（同时叠加 overlay_motion 与单行 FLIP + Ghost 退场）。
    rt.state_mut().item_ids = vec![103, 102];
    rt.invalidate();
    let _ = rt.frame(0.016);

    assert!(rt.has_active_layout_transitions());
    assert_eq!(
        rt.active_layout_transition_item_count(OVERLAY_SCOPE_KEY),
        1,
        "item 103 moved from row 2 to row 0 while item 102 stayed at row 1"
    );
    assert_eq!(
        rt.active_layout_transition_ghost_count(OVERLAY_SCOPE_KEY),
        1,
        "removed item 101 must emit 1 exiting Ghost"
    );

    let overlay_z = rt
        .scene()
        .allocated_overlay_z(OVERLAY_SURFACE_KEY)
        .expect("overlay Z must be allocated");
    let overlay_prims: Vec<_> = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| p.depth_u16() >= overlay_z)
        .collect();
    // 2 个在场条目 * 2 波 + 1 个退场 Ghost * 2 波 = 6 个浮层图元。
    assert_eq!(
        overlay_prims.len(),
        6,
        "expected 4 live primitives (2 waves x 2 items) + 2 exiting ghost primitives (2 waves x 1 item)"
    );

    // 验证两波中移动项（103，z=overlay_z+2 与 overlay_z+4）均注入了非零 FLIP transform_idx，
    // 且合成矩阵无祖先 1.25x 缩放扭曲（m00 == 1.0, m11 == 1.0）。
    let moved_live_tx_indices: Vec<u32> = overlay_prims[..4]
        .iter()
        .filter(|p| p.transform_idx != 0)
        .map(|p| p.transform_idx)
        .collect();
    assert_eq!(
        moved_live_tx_indices.len(),
        2,
        "both wave 1 (bg) and wave 2 (text) of moved item 103 must receive composed FLIP transform"
    );
    assert_eq!(
        moved_live_tx_indices[0], moved_live_tx_indices[1],
        "wave 1 and wave 2 of the same moved row should share the composed FLIP transform slot"
    );
    let live_tx = rt.scene().transforms[moved_live_tx_indices[0] as usize];
    assert!(
        (live_tx.linear[0] - 1.0).abs() < 1e-4 && (live_tx.linear[3] - 1.0).abs() < 1e-4,
        "overlay FLIP transform must not inherit ancestor 1.25x scale distortion: {live_tx:?}"
    );
    assert!(
        live_tx.translation[1] > 40.0,
        "item 103 moved up by 64dp so invert FLIP translation.y should be positive (~64dp), got {}",
        live_tx.translation[1]
    );

    // 验证两波退场 Ghost（尾部 2 个图元）均绑定有效浮层 clip_idx，且裁剪矩形严格落在投影后的浮层边界内。
    let ancestor_delta = Vec2::new(
        40.0 * 1.25 + 80.0 - 40.0, // 90.0
        60.0 * 1.25 + 40.0 - 60.0, // 55.0
    );
    let projected_clip = rt.state().clip_rect.translate(ancestor_delta);
    for ghost_p in &overlay_prims[4..] {
        assert_ne!(
            ghost_p.clip_idx,
            unbound_gpu::CLIP_NONE,
            "exiting overlay Ghost must strictly retain overlay clip_rect"
        );
        let clip_node = rt.scene().clips[ghost_p.clip_idx as usize];
        assert!(
            clip_node.aabb_clip[0] >= projected_clip.min().x - 0.5
                && clip_node.aabb_clip[2] <= projected_clip.max().x + 0.5
                && clip_node.aabb_clip[3] <= projected_clip.max().y + 0.5,
            "overlay Ghost clip AABB {:?} must stay within projected clip_rect {:?}",
            clip_node.aabb_clip,
            projected_clip
        );
        assert_ne!(
            ghost_p.transform_idx, 0,
            "exiting overlay Ghost must carry composed screen-space transform"
        );
    }

    // 验证 dataset_epoch 变更执行 0ms 瞬切（不残留活跃项与 Ghost）。
    rt.state_mut().dataset_epoch = 1;
    rt.state_mut().item_ids = vec![102, 103];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.active_layout_transition_item_count(OVERLAY_SCOPE_KEY), 0);
    assert_eq!(
        rt.active_layout_transition_ghost_count(OVERLAY_SCOPE_KEY),
        0
    );

    // 再次触发 FLIP 后立即关闭浮层：验证关闭即时清场（零残留补间与 Ghost）。
    rt.state_mut().item_ids = vec![103];
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.active_layout_transition_ghost_count(OVERLAY_SCOPE_KEY),
        1
    );

    rt.state_mut().open = false;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.active_layout_transition_item_count(OVERLAY_SCOPE_KEY), 0);
    assert_eq!(
        rt.active_layout_transition_ghost_count(OVERLAY_SCOPE_KEY),
        0
    );
    assert!(!rt.has_active_layout_transitions());
}

const DECL_LIST_SCOPE_KEY: u64 = 0x2087_B001;
const DECL_LIST_ITEM_SALT: u64 = 0x2087_B100;

struct DeclarativeListState {
    items: Vec<DemoItem>,
    list_config: unbound_app::ListConfig,
    use_default_list: bool,
    transition: LayoutTransitionConfig,
}

struct DeclarativeListApp {
    initial_items: Vec<DemoItem>,
    list_config: unbound_app::ListConfig,
    use_default_list: bool,
}

impl Application for DeclarativeListApp {
    type State = DeclarativeListState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DeclarativeListState {
            items: self.initial_items.clone(),
            list_config: self.list_config.clone(),
            use_default_list: self.use_default_list,
            transition: LayoutTransitionConfig::new(),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let render_item = |item_ui: &mut ViewBuilder<'_>, item: &DemoItem| {
            let surf = RawNodeDesc::container()
                .width(Dim::px(item.width))
                .height(Dim::px(item.height))
                .fill_rgba([0x2B, 0x6C, 0xF6, 0xFF]);
            item_ui.container(DECL_LIST_ITEM_SALT.wrapping_add(item.id), surf, |_| {});
        };
        if state.use_default_list {
            view.list(
                DECL_LIST_SCOPE_KEY,
                &state.items,
                state.transition,
                |item| item.id,
                render_item,
            );
        } else {
            view.list_with_config(
                DECL_LIST_SCOPE_KEY,
                &state.items,
                state.list_config.clone(),
                state.transition,
                |item| item.id,
                render_item,
            );
        }
    }
}

#[test]
fn declarative_list_and_list_with_config_animate_vertical_horizontal_flow_and_respect_policy() {
    let cases = [
        (
            "default_list_vertical",
            true,
            unbound_app::ListConfig::new(),
        ),
        (
            "vertical_gap",
            false,
            unbound_app::ListConfig::vertical(6.0),
        ),
        (
            "horizontal_gap",
            false,
            unbound_app::ListConfig::horizontal(8.0),
        ),
        ("flow_wrap", false, unbound_app::ListConfig::flow(8.0)),
    ];

    for (label, use_default, list_config) in cases {
        let initial = vec![
            DemoItem::new(1, 140.0, 36.0),
            DemoItem::new(2, 140.0, 36.0),
            DemoItem::new(3, 140.0, 36.0),
            DemoItem::new(4, 140.0, 36.0),
        ];
        let mut rt = AppRuntime::new(
            DeclarativeListApp {
                initial_items: initial,
                list_config,
                use_default_list: use_default,
            },
            Vec2::new(320.0, 320.0),
        );
        rt.set_motion_policy(MotionPolicy::normal());

        // 首帧挂载建立基线，0ms 无活跃过渡。
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "{label}: mount frame must not animate"
        );

        // 过滤移除条目 1 并重排剩余项：必须触发平滑 FLIP 与 Ghost 退场。
        rt.state_mut().items = vec![
            DemoItem::new(4, 140.0, 36.0),
            DemoItem::new(3, 140.0, 36.0),
            DemoItem::new(2, 140.0, 36.0),
        ];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            rt.has_active_layout_transitions(),
            "{label}: filter + reorder must trigger FLIP"
        );
        assert!(
            rt.active_layout_transition_item_count(DECL_LIST_SCOPE_KEY) >= 2,
            "{label}: moved items must be animated"
        );
        assert_eq!(
            rt.active_layout_transition_ghost_count(DECL_LIST_SCOPE_KEY),
            1,
            "{label}: removed item 1 must emit exiting Ghost"
        );
        assert!(
            rt.scene().transforms.len() > 1,
            "{label}: FLIP must inject non-identity GpuTransform"
        );

        // reduced_motion：必须 0ms 瞬切。
        rt.set_motion_policy(MotionPolicy::reduced());
        rt.state_mut().items = vec![DemoItem::new(3, 140.0, 36.0), DemoItem::new(4, 140.0, 36.0)];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "{label}: reduced_motion must snap in 0ms"
        );

        // 关闭 LayoutTransition 分类：必须 0ms 瞬切。
        let mut cats = [CategoryMotionPolicy::normal(); 5];
        cats[MotionCategory::LayoutTransition.index()].enabled = false;
        rt.set_motion_policy(MotionPolicy::with_categories(true, false, 1.0, cats));
        rt.state_mut().items = vec![DemoItem::new(4, 140.0, 36.0), DemoItem::new(3, 140.0, 36.0)];
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "{label}: disabled LayoutTransition category must snap in 0ms"
        );
    }
}

const VLIST_SCOPE_KEY: u64 = 0x2087_C001;
const VLIST_ROW_SALT: u64 = 0x2087_C100;

struct VirtualListFlipState {
    item_ids: Vec<u64>,
    use_variable: bool,
    transition: LayoutTransitionConfig,
}

struct VirtualListFlipApp {
    initial_ids: Vec<u64>,
    use_variable: bool,
}

impl Application for VirtualListFlipApp {
    type State = VirtualListFlipState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        VirtualListFlipState {
            item_ids: self.initial_ids.clone(),
            use_variable: self.use_variable,
            transition: LayoutTransitionConfig::new(),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        if state.use_variable {
            let list = unbound_widgets::VariableVirtualList::new(state.item_ids.len(), 40.0);
            view.virtual_list(
                VLIST_SCOPE_KEY,
                &list,
                2,
                state.transition,
                |idx| state.item_ids[idx],
                |row, idx, item_rect| {
                    let biz_id = state.item_ids[idx];
                    let surf = RawNodeDesc::container()
                        .width(Dim::px(item_rect.width()))
                        .height(Dim::px(item_rect.height()))
                        .fill_rgba([0x3A, 0x7A, 0xFE, 0xFF]);
                    row.container(VLIST_ROW_SALT.wrapping_add(biz_id), surf, |_| {});
                },
            );
        } else {
            let list = unbound_widgets::FixedVirtualList::new(state.item_ids.len(), 40.0);
            view.virtual_list_fixed(
                VLIST_SCOPE_KEY,
                &list,
                state.transition,
                |idx| state.item_ids[idx],
                |row, idx, item_rect| {
                    let biz_id = state.item_ids[idx];
                    let surf = RawNodeDesc::container()
                        .width(Dim::px(item_rect.width()))
                        .height(Dim::px(item_rect.height()))
                        .fill_rgba([0x3A, 0x7A, 0xFE, 0xFF]);
                    row.container(VLIST_ROW_SALT.wrapping_add(biz_id), surf, |_| {});
                },
            );
        }
    }
}

#[test]
fn upgraded_virtual_list_and_virtual_list_fixed_animate_flip_with_stable_item_keys_and_snap_on_scroll()
 {
    for use_variable in [false, true] {
        let label = if use_variable {
            "virtual_list"
        } else {
            "virtual_list_fixed"
        };
        let initial_ids: Vec<u64> = (10u64..30).collect();
        let mut rt = AppRuntime::new(
            VirtualListFlipApp {
                initial_ids: initial_ids.clone(),
                use_variable,
            },
            Vec2::new(400.0, 240.0),
        );
        rt.set_motion_policy(MotionPolicy::normal());

        // Frame 1：首帧建立基线。
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "{label}: mount frame must not animate"
        );

        // Frame 2：过滤删除条目 10 并交换条目 11 与 13（同时缩短 total_height）：
        // 必须按稳定业务键触发 FLIP 位移与 Ghost 退场，严禁因 total_height 收缩误判 Resize。
        let mut filtered: Vec<u64> = (11u64..26).collect();
        filtered.swap(0, 2);
        rt.state_mut().item_ids = filtered;
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);

        assert!(
            rt.has_active_layout_transitions(),
            "{label}: filter + reorder must trigger FLIP"
        );
        assert!(
            rt.layout_transition_item_transform(VLIST_SCOPE_KEY, 13)
                .is_some(),
            "{label}: moved business key 13 must have active FLIP transform"
        );
        assert_eq!(
            rt.active_layout_transition_ghost_count(VLIST_SCOPE_KEY),
            1,
            "{label}: removed visible business key 10 must emit exiting Ghost"
        );

        // Frame 3：滚动作用于虚拟列表时必须 0ms 抑制 FLIP。
        rt.with_state::<unbound_widgets::ScrollState, _>(VLIST_SCOPE_KEY, |st| {
            let desc = unbound_widgets::ScrollViewDesc::new(
                Rect::new(0.0, 0.0, 400.0, 240.0),
                Vec2::new(400.0, 600.0),
            );
            st.jump_to(&desc, Vec2::new(0.0, 120.0));
        });
        rt.invalidate();
        let _ = rt.frame(1.0 / 60.0);
        assert!(
            !rt.has_active_layout_transitions(),
            "{label}: scrolling virtual list must suppress FLIP in 0ms"
        );
    }
}
