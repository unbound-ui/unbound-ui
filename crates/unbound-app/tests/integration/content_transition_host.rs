//! 声明式内容切换宿主、`ScopedFreeze` + `MountPolicy` 与 `LoadingGateState` 端到端集成测试。
//!
//! 覆盖工单 `#1424`、`#1426` 与 `#1427` 的跨层运行时契约：
//! 1. `ViewBuilder::content_transition_host` 默认 `SingleEnter` 单页无叠影入场与显式 `DualSlide` 双页叠放、
//!    `NodeFlags::CLIP` 裁剪、退场防回收与收敛后静止零脏标记（`DirtyFlags::NONE`）；
//! 2. `ScopedFreeze` + `MountPolicy`：首次懒挂载、切离冻结保活不触发 `LifecycleEvent::Unmounted`、
//!    有界 `max_cached` LRU 淘汰与 `LazyUnmount` 立即回收；
//! 3. `SingleEnter` 单页覆写与不可渲染页自动降级；
//! 4. `LoadingGateState::content_ready` 联动 ADR-0062 `ScrollPersistence::Persist` 不归零；
//! 5. `MotionPolicy::reduced()` 0ms 瞬切与零连续帧。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, ContentPageSpec, ContentTransitionHostDesc,
    DirtyFlags, EventOutcome, LifecycleEvent, LoadingGateConfig, MotionPolicy, MountPolicy,
    PersistedScrollEntry, PersistedUiStateSnapshot, SkeletonPreset, TransitionMode, ViewBuilder,
};
use unbound_gpu::CLIP_NONE;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{PersistKey, ScrollPersistence, ScrollableArea};

const HOST_KEY: u64 = 0xC017_0001;
const PAGE_STATE_LOCAL_KEY: u64 = 0xC017_0100;
const SCROLL_AREA_ID: u64 = 0xC017_0200;

/// 页面局部持久化计数器（用于验证 `ScopedFreeze` 冻结保活与回收行为）。
#[derive(Default)]
struct PageLocalState {
    visits: u32,
    tag: u64,
}

struct HostDemoState {
    pages: Vec<ContentPageSpec>,
    active_page: u64,
    transition_mode: TransitionMode,
    default_mount_policy: MountPolicy,
    /// 最近一帧实际被调用 `render_page` 的页面 ID 集合。
    rendered_pages: RefCell<Vec<u64>>,
    /// 历史上曾经至少构建过一次的页面集合（用于验证首次懒挂载）。
    ever_rendered: RefCell<Vec<u64>>,
    /// 最近一帧在各页面内读取到的局部状态 `(page_id, visits, tag)`。
    observed_local: RefCell<Vec<(u64, u32, u64)>>,
    /// 各页面局部状态在当前作用域混洗后的有效 `WidgetStateStore` 键映射。
    scoped_state_keys: RefCell<HashMap<u64, u64>>,
    /// 运行时派发的全部 `LifecycleEvent::Unmounted` 键列表。
    unmounted_keys: Vec<u64>,
    /// 为页面局部状态写入测试标记（`Some((page_id, tag))`）。
    assign_tag: Option<(u64, u64)>,
}

impl HostDemoState {
    fn scoped_state_key(&self, page_id: u64) -> u64 {
        let map = self.scoped_state_keys.borrow();
        let Some(&key) = map.get(&page_id) else {
            panic!("scoped state key for page {page_id} must be recorded before assertion");
        };
        key
    }
}

struct HostDemoApp {
    initial_pages: Vec<ContentPageSpec>,
    initial_active: u64,
    transition_mode: TransitionMode,
    default_mount_policy: MountPolicy,
}

impl Application for HostDemoApp {
    type State = HostDemoState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        HostDemoState {
            pages: self.initial_pages.clone(),
            active_page: self.initial_active,
            transition_mode: self.transition_mode,
            default_mount_policy: self.default_mount_policy,
            rendered_pages: RefCell::new(Vec::new()),
            ever_rendered: RefCell::new(Vec::new()),
            observed_local: RefCell::new(Vec::new()),
            scoped_state_keys: RefCell::new(HashMap::new()),
            unmounted_keys: Vec::new(),
            assign_tag: None,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn lifecycle(&mut self, state: &mut Self::State, event: LifecycleEvent) -> DirtyFlags {
        if let LifecycleEvent::Unmounted(key) = event {
            state.unmounted_keys.push(key);
        }
        DirtyFlags::NONE
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        state.rendered_pages.borrow_mut().clear();
        state.observed_local.borrow_mut().clear();

        let desc = ContentTransitionHostDesc::tabs(state.pages.clone(), state.active_page)
            .with_transition_mode(state.transition_mode)
            .with_default_mount_policy(state.default_mount_policy);

        view.content_transition_host(HOST_KEY, desc, |page_ui, page_id| {
            state.rendered_pages.borrow_mut().push(page_id);
            {
                let mut ever = state.ever_rendered.borrow_mut();
                if !ever.contains(&page_id) {
                    ever.push(page_id);
                }
            }
            let local_key = PAGE_STATE_LOCAL_KEY + page_id;
            let eff_key = page_ui.scoped_key(local_key);
            state
                .scoped_state_keys
                .borrow_mut()
                .insert(page_id, eff_key);
            {
                let mut local = page_ui.use_state::<PageLocalState>(local_key);
                local.visits += 1;
                if let Some((target_page, tag)) = state.assign_tag
                    && target_page == page_id
                {
                    local.tag = tag;
                }
                state
                    .observed_local
                    .borrow_mut()
                    .push((page_id, local.visits, local.tag));
            }
            let body_desc = RawNodeDesc::container()
                .width(Dim::px(240.0))
                .height(Dim::px(120.0))
                .fill_rgba([0x33, 0x66, 0x99, 0xFF]);
            page_ui.container(0x9000 + page_id, body_desc, |_| {});
        });
    }
}

fn make_host_runtime(
    pages: Vec<ContentPageSpec>,
    active: u64,
    mode: TransitionMode,
    policy: MountPolicy,
) -> AppRuntime<HostDemoApp> {
    AppRuntime::new(
        HostDemoApp {
            initial_pages: pages,
            initial_active: active,
            transition_mode: mode,
            default_mount_policy: policy,
        },
        Vec2::new(800.0, 600.0),
    )
}

#[test]
fn dual_slide_clips_container_overlays_outgoing_and_settles_to_zero_dirty() {
    let pages = vec![
        ContentPageSpec::new(1),
        ContentPageSpec::new(2),
        ContentPageSpec::new(3),
    ];
    let mut rt = make_host_runtime(
        pages,
        1,
        TransitionMode::DualSlide,
        MountPolicy::lazy_keep_alive(None),
    );

    let _ = rt.frame(1.0 / 60.0);
    // 1. 验证外层宿主容器强制开启 NodeFlags::CLIP。
    let Some(host_node_id) = rt.world().find_key(HOST_KEY) else {
        panic!("content_transition_host node must exist in world");
    };
    assert!(
        rt.world().node(host_node_id).desc.has(NodeFlags::CLIP),
        "content_transition_host outer container must enforce NodeFlags::CLIP"
    );
    // 内部绘制图元均须处于裁剪作用域内（clip_idx != CLIP_NONE）。
    assert!(!rt.scene().primitives.is_empty());
    assert!(
        rt.scene()
            .primitives
            .iter()
            .all(|prim| prim.clip_idx != CLIP_NONE),
        "all page primitives inside content_transition_host must be clipped"
    );

    // 2. 切换至页面 2：DualSlide 过渡期间新旧两页同框叠放，且旧页 1 不触发 Unmounted。
    rt.state_mut().active_page = 2;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let rendered_during_slide = rt.state().rendered_pages.borrow().clone();
    assert!(
        rendered_during_slide.contains(&1) && rendered_during_slide.contains(&2),
        "DualSlide must keep outgoing page 1 rendered alongside incoming page 2, got {rendered_during_slide:?}"
    );
    let page1_key = rt.state().scoped_state_key(1);
    assert!(
        !rt.state().unmounted_keys.contains(&page1_key),
        "outgoing page 1 must be protected from state GC during DualSlide"
    );

    // 3. 持续推进直至转场收敛；收敛后再次 tick 必须返回 DirtyFlags::NONE（静止 0% 功耗）。
    let mut converged = false;
    for _ in 0..80 {
        let dirty = rt.tick(1.0 / 60.0);
        let _ = rt.frame(1.0 / 60.0);
        if dirty == DirtyFlags::NONE {
            converged = true;
            break;
        }
    }
    assert!(converged, "DualSlide transition must converge to idle");
    assert_eq!(
        rt.tick(1.0 / 60.0),
        DirtyFlags::NONE,
        "settled host must emit DirtyFlags::NONE at idle"
    );

    // 收敛后仅渲染当前激活页 2，休眠页 1 已转入冻结保活且仍未触发 Unmounted。
    let rendered_after_settle = rt.state().rendered_pages.borrow().clone();
    assert_eq!(rendered_after_settle, vec![2]);
    assert!(
        !rt.state().unmounted_keys.contains(&page1_key),
        "LazyKeepAlive frozen page 1 must never emit LifecycleEvent::Unmounted"
    );
}

#[test]
fn scoped_freeze_lazy_keep_alive_lru_and_lazy_unmount() {
    // 1. LazyKeepAlive { max_cached: Some(1) }：验证首次懒挂载、无损冻结保活与 LRU 淘汰。
    let pages = vec![
        ContentPageSpec::new(1),
        ContentPageSpec::new(2),
        ContentPageSpec::new(3),
    ];
    let mut rt = make_host_runtime(
        pages,
        1,
        TransitionMode::SingleEnter,
        MountPolicy::lazy_keep_alive(Some(1)),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    rt.state_mut().assign_tag = Some((1, 0xCAFE));
    let _ = rt.frame(1.0 / 60.0);
    rt.state_mut().assign_tag = None;

    // 首次仅挂载页面 1，页面 2 与 3 尚未构建（真懒挂载）。
    assert_eq!(*rt.state().ever_rendered.borrow(), vec![1]);
    assert_eq!(*rt.state().observed_local.borrow(), vec![(1, 1, 0xCAFE)]);

    // 切至页面 2：页面 1 冻结保活（不触发 Unmounted），页面 2 首次挂载并写入标记。
    rt.state_mut().active_page = 2;
    rt.state_mut().assign_tag = Some((2, 0xBEEF));
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    rt.state_mut().assign_tag = None;
    let page1_key = rt.state().scoped_state_key(1);
    let page2_key = rt.state().scoped_state_key(2);
    assert!(
        !rt.state().unmounted_keys.contains(&page1_key),
        "page 1 must stay frozen without Unmounted"
    );

    // 切回页面 1：页面 1 从冻结恢复，局部状态（tag = 0xCAFE, visits 连续递增）无损保留！
    rt.state_mut().active_page = 1;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let observed_back = rt.state().observed_local.borrow().clone();
    assert_eq!(observed_back, vec![(1, 2, 0xCAFE)]);

    // 此时页面 2 处于休眠池（1/1）；切至页面 3 后，休眠池超限 [2, 1] -> 最久未用的页面 2 被 LRU 淘汰！
    rt.state_mut().active_page = 3;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.state().unmounted_keys.contains(&page2_key),
        "LRU eviction must unmount least-recently-used frozen page 2"
    );
    assert!(
        !rt.state().unmounted_keys.contains(&page1_key),
        "more recently used page 1 must remain cached"
    );

    // 2. LazyUnmount：切离并完成过渡后立即回收并触发 LifecycleEvent::Unmounted。
    let unmount_pages = vec![ContentPageSpec::new(10), ContentPageSpec::new(20)];
    let mut rt_unmount = make_host_runtime(
        unmount_pages,
        10,
        TransitionMode::SingleEnter,
        MountPolicy::LazyUnmount,
    );
    rt_unmount.set_motion_policy(MotionPolicy::reduced());
    let _ = rt_unmount.frame(1.0 / 60.0);

    rt_unmount.state_mut().active_page = 20;
    let _ = rt_unmount.resize(Vec2::new(800.0, 600.0));
    let _ = rt_unmount.frame(1.0 / 60.0);
    let page10_key = rt_unmount.state().scoped_state_key(10);
    assert!(
        rt_unmount.state().unmounted_keys.contains(&page10_key),
        "LazyUnmount must immediately reclaim page 10 once exited"
    );
}

#[test]
fn single_enter_override_and_unrenderable_page_degrade_safely() {
    // 单页覆写 SingleEnter 与 renderable == false 均须跳过双页叠放。
    let pages = vec![
        ContentPageSpec::new(1).with_renderable(false),
        ContentPageSpec::new(2).with_transition_mode(TransitionMode::SingleEnter),
        ContentPageSpec::new(3),
    ];
    let mut rt = make_host_runtime(
        pages,
        1,
        TransitionMode::DualSlide,
        MountPolicy::lazy_keep_alive(None),
    );
    let _ = rt.frame(1.0 / 60.0);

    // 从 renderable == false 的页面 1 切向页面 3：自动降级为 SingleEnter，不叠放页面 1。
    rt.state_mut().active_page = 3;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(*rt.state().rendered_pages.borrow(), vec![3]);

    // 从页面 3 切向显式 SingleEnter 的页面 2：仅渲染页面 2，不叠放页面 3。
    rt.state_mut().active_page = 2;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(*rt.state().rendered_pages.borrow(), vec![2]);
}

/// 异步加载与 ADR-0062 `ScrollPersistence::Persist` 联动测试应用。
struct AsyncScrollHostState {
    loading: bool,
    content_height: f32,
    observed_offset: Cell<Vec2>,
}

struct AsyncScrollHostApp;

impl Application for AsyncScrollHostApp {
    type State = AsyncScrollHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AsyncScrollHostState {
            loading: true,
            content_height: 0.0,
            observed_offset: Cell::new(Vec2::ZERO),
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::ScrollChanged { .. } | AppEvent::Resize { .. } => {
                DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT)
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let persist_key = PersistKey::new("host:tab/async_list");
        let page = ContentPageSpec::new(1)
            .with_loading(state.loading)
            .with_loading_config(LoadingGateConfig::immediate().with_min_visible_ms(120))
            .with_loading_preset(SkeletonPreset::list(4))
            .with_scroll_persist_key(persist_key.clone());

        let desc = ContentTransitionHostDesc::tabs(vec![page], 1);
        view.content_transition_host(HOST_KEY, desc, |page_ui, _page_id| {
            state
                .observed_offset
                .set(page_ui.scroll_offset(SCROLL_AREA_ID));
            page_ui.register_scroll_area(ScrollableArea::vertical(
                SCROLL_AREA_ID,
                Rect::new(0.0, 0.0, 400.0, 200.0),
                state.content_height,
                ScrollPersistence::Persist(persist_key.clone()),
            ));
        });
    }
}

#[test]
fn loading_gate_content_ready_releases_scroll_persistence_without_clamping_to_zero() {
    let key = PersistKey::new("host:tab/async_list");
    let mut snap = PersistedUiStateSnapshot::default();
    snap.scroll_offsets.insert(
        key.clone(),
        PersistedScrollEntry::from_vec2(Vec2::new(0.0, 640.0)),
    );

    let mut rt = AppRuntime::new(AsyncScrollHostApp, Vec2::new(800.0, 600.0));
    rt.hydrate_persisted_ui_state(snap);

    // 加载期间：展示骨架屏占位，持久化滚动票据保持 pending 且快照目标绝不归零。
    for _ in 0..3 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }
    assert!(
        rt.has_pending_scroll_restore(&key),
        "scroll restore ticket must remain pending while LoadingGateState is not ready"
    );
    let mid_snap = rt.export_persisted_ui_state();
    assert!(
        (mid_snap.scroll_offsets[&key].y - 640.0).abs() < 1.0,
        "persisted scroll offset must not be clamped to 0 while loading"
    );

    // 异步数据到达并解除 loading，推进越过最短停留与揭示过渡。
    rt.state_mut().loading = false;
    rt.state_mut().content_height = 2400.0;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    for _ in 0..30 {
        let _ = rt.tick(0.05);
        let _ = rt.frame(0.05);
    }

    assert!(
        !rt.has_pending_scroll_restore(&key),
        "scroll restore ticket must be consumed once LoadingGateState reaches content_ready"
    );
    assert!(
        (rt.state().observed_offset.get().y - 640.0).abs() < 1.0,
        "restored scroll offset must match 640.0, got {}",
        rt.state().observed_offset.get().y
    );
}

#[test]
fn reduced_motion_snaps_instantly_with_zero_animation_frames() {
    let pages = vec![ContentPageSpec::new(1), ContentPageSpec::new(2)];
    let mut rt = make_host_runtime(
        pages,
        1,
        TransitionMode::DualSlide,
        MountPolicy::lazy_keep_alive(None),
    );
    rt.set_motion_policy(MotionPolicy::reduced());
    let _ = rt.frame(1.0 / 60.0);

    rt.state_mut().active_page = 2;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    // 减弱动效模式下 0ms 瞬切：仅渲染新页 2，无退场叠放，后续 tick 立即返回 DirtyFlags::NONE。
    assert_eq!(*rt.state().rendered_pages.borrow(), vec![2]);
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
}

#[test]
fn default_single_enter_and_static_header_scaffolds_keep_header_stationary() {
    use unbound_app::mix_key;
    use unbound_widgets::NavigationViewPaneDisplayMode;

    const SCAFFOLD_KEY: u64 = 0x57A7_1000;
    const HEADER_BODY_KEY: u64 = 0x57A7_2000;
    const SETTINGS_SCAFFOLD_KEY: u64 = 0x57A7_3000;
    const SETTINGS_HEADER_ITEM_KEY: u64 = 0x57A7_4000;
    const SETTINGS_BODY_COL_KEY: u64 = 0x57A7_5000;

    struct StaticHeaderApp {
        active_page: u64,
        rendered_pages: RefCell<Vec<u64>>,
    }

    impl Application for StaticHeaderApp {
        type State = Self;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self {
                active_page: 1,
                rendered_pages: RefCell::new(Vec::new()),
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            let dirty = match event {
                AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
                _ => DirtyFlags::NONE,
            };
            EventOutcome::new(dirty)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            state.rendered_pages.borrow_mut().clear();
            let desc = ContentTransitionHostDesc::navigation(
                vec![ContentPageSpec::new(1), ContentPageSpec::new(2)],
                state.active_page,
                NavigationViewPaneDisplayMode::Left,
            );
            assert_eq!(desc.transition_mode, TransitionMode::SingleEnter);
            view.navigation_scaffold_with_static_header(
                SCAFFOLD_KEY,
                900.0,
                220.0,
                false,
                0x57A7_0001,
                0x57A7_0002,
                desc,
                |sb| {
                    let sb_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(40.0));
                    sb.container(0x57A7_0010, sb_desc, |_| {});
                },
                |hdr| {
                    let hdr_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(56.0));
                    hdr.container(HEADER_BODY_KEY, hdr_desc, |_| {});
                },
                |page_ui, page_id| {
                    state.rendered_pages.borrow_mut().push(page_id);
                    let body = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(200.0));
                    page_ui.container(0x57A7_9000 + page_id, body, |_| {});
                },
            );
        }
    }

    let mut rt = AppRuntime::new(
        StaticHeaderApp {
            active_page: 1,
            rendered_pages: RefCell::new(Vec::new()),
        },
        Vec2::new(1200.0, 800.0),
    );
    let _ = rt.frame(1.0 / 60.0);
    let Some(header_rect_before) = rt.widget_rect(HEADER_BODY_KEY) else {
        panic!("static header must have a layout rect");
    };
    let pane_key = mix_key(SCAFFOLD_KEY, 0x57a7_4ead);
    let host_key = mix_key(pane_key, 0xc017_72a5);
    let Some(host_rect) = rt.widget_rect(host_key) else {
        panic!("content_transition_host must have a layout rect");
    };
    assert!(
        header_rect_before.origin.y + header_rect_before.size.y <= host_rect.origin.y + 0.5,
        "static header must sit strictly above content_transition_host"
    );

    // 切页后默认采用 SingleEnter：仅渲染目标页 2，无旧页叠影，且静态 Header 坐标完全不动。
    rt.state_mut().active_page = 2;
    let _ = rt.resize(Vec2::new(1200.0, 800.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(*rt.state().rendered_pages.borrow(), vec![2]);
    let Some(header_rect_during) = rt.widget_rect(HEADER_BODY_KEY) else {
        panic!("static header must remain present during transition");
    };
    assert_eq!(header_rect_before, header_rect_during);

    // 验证 settings_page_scaffold_with_header 的 Header 阅读列左缘与下方内容阅读列对齐。
    struct SettingsHeaderScaffoldApp;
    impl Application for SettingsHeaderScaffoldApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.settings_page_scaffold_with_header(
                SETTINGS_SCAFFOLD_KEY,
                260.0,
                false,
                0x57A7_0003,
                0x57A7_0004,
                1000.0,
                |sb| {
                    let sb_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(40.0));
                    sb.container(0x57A7_0020, sb_desc, |_| {});
                },
                |hdr| {
                    let h = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(48.0));
                    hdr.container(SETTINGS_HEADER_ITEM_KEY, h, |_| {});
                },
                |body| {
                    let mut center_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .align(unbound_abi::Align::Center)
                        .padding(unbound_abi::Edges::ltrb(
                            unbound_theme::typography::geometry::SETTINGS_PAGE_PADDING_WIDE,
                            4.0,
                            unbound_theme::typography::geometry::SETTINGS_PAGE_PADDING_WIDE,
                            32.0,
                        ));
                    center_desc.flex_grow = 1.0;
                    body.container(0x57A7_4100, center_desc, |center| {
                        center.readable_column_with_max_width(
                            SETTINGS_BODY_COL_KEY,
                            1000.0,
                            12.0,
                            |col| {
                                let item = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(60.0));
                                col.container(0x57A7_5100, item, |_| {});
                            },
                        );
                    });
                },
            );
        }
    }

    let mut rt_settings = AppRuntime::new(SettingsHeaderScaffoldApp, Vec2::new(1400.0, 900.0));
    let _ = rt_settings.frame(0.0);
    let Some(hdr_r) = rt_settings.widget_rect(SETTINGS_HEADER_ITEM_KEY) else {
        panic!("settings static header item must exist");
    };
    let Some(body_r) = rt_settings.widget_rect(SETTINGS_BODY_COL_KEY) else {
        panic!("settings body readable column must exist");
    };
    assert!(
        (hdr_r.origin.x - body_r.origin.x).abs() < 1.0,
        "settings static header left edge ({}) must align with body readable column ({})",
        hdr_r.origin.x,
        body_r.origin.x
    );
    assert!(
        hdr_r.origin.y + hdr_r.size.y <= body_r.origin.y + 0.5,
        "settings static header must sit strictly above body"
    );
}

#[test]
fn frame_pacer_has_active_animations_tracks_content_host_and_tabs_spring() {
    use unbound_widgets::tabs::TabsDesc;

    const TABS_KEY: u64 = 0x7AB5_0001;

    struct TabsAndHostState {
        active_tab: usize,
    }

    struct TabsAndHostApp;

    impl Application for TabsAndHostApp {
        type State = TabsAndHostState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            TabsAndHostState { active_tab: 0 }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            let dirty = match event {
                AppEvent::Resize { .. } => DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT),
                _ => DirtyFlags::NONE,
            };
            EventOutcome::new(dirty)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let tabs = TabsDesc::new(
                Rect::new(0.0, 0.0, 480.0, 36.0),
                &["Overview", "Inspector", "Settings"],
            );
            {
                let mut tabs_state = view.use_state::<unbound_widgets::TabsState>(TABS_KEY);
                tabs_state.active = state.active_tab;
            }
            let mut tabs_layout = RawNodeDesc::container()
                .width(Dim::px(480.0))
                .height(Dim::px(36.0));
            tabs_layout.flex_shrink = 0.0;
            view.add_with_layout(TABS_KEY, tabs_layout, tabs);

            let pages = vec![
                ContentPageSpec::new(1),
                ContentPageSpec::new(2),
                ContentPageSpec::new(3),
            ];
            let desc = ContentTransitionHostDesc::tabs(pages, state.active_tab as u64 + 1);
            view.content_transition_host(HOST_KEY, desc, |page_ui, page_id| {
                let body = RawNodeDesc::container()
                    .width(Dim::px(320.0))
                    .height(Dim::px(160.0));
                page_ui.container(0x7AB5_1000 + page_id, body, |_| {});
            });
        }
    }

    let mut rt = AppRuntime::new(TabsAndHostApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    // 初始静止态无活跃动画，FramePacer 可直接进入 0-FPS 休眠。
    assert!(!rt.has_active_animations());

    // 切换标签：同时触发 Tabs 指示条弹簧与 content_transition_host 入场动画。
    rt.state_mut().active_tab = 2;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.has_active_animations(),
        "has_active_animations must be true immediately after tab/content switch"
    );

    // 单步推进后动画仍在进行，has_active_animations 必须保持 true 维持 Pacer 唤醒。
    let first_dirty = rt.tick(1.0 / 60.0);
    assert_ne!(first_dirty, DirtyFlags::NONE);
    assert!(
        rt.has_active_animations(),
        "has_active_animations must remain true while content/tab animations are running"
    );

    // 推进直至全部收敛，静止态必须恢复 false 以保证 0-FPS 休眠。
    let mut settled = false;
    for _ in 0..120 {
        let _ = rt.tick(1.0 / 60.0);
        let _ = rt.frame(1.0 / 60.0);
        if !rt.has_active_animations() {
            settled = true;
            break;
        }
    }
    assert!(
        settled,
        "has_active_animations must return to false once content host and tabs spring settle"
    );
    assert_eq!(rt.tick(1.0 / 60.0), DirtyFlags::NONE);
}
