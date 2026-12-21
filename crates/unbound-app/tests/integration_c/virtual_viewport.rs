//! 虚拟视口 / `f64` 逻辑滚动容器无头运行时端到端集成测试（ADR-0062）。

use unbound_app::prelude::{
    AppContext, AppEvent, AppRuntime, Application, Dim, DirtyFlags, EventOutcome,
    LogicalScrollSource, PersistKey, PersistedUiStateSnapshot, PointerButton, RawNodeDesc,
    ScrollPersistence, ScrollbarAxis, Vec2, ViewBuilder, VirtualViewportConfig,
};

const MAIN_VP_KEY: u64 = 0x1246_0001;
const EPHEMERAL_VP_KEY: u64 = 0x1246_0002;
const ROW_BASE_KEY: u64 = 0x1246_1000;

struct VirtualViewportState {
    scroll_ratio: f64,
    viewport_fraction: f64,
    min_thumb_px: f64,
    content_ready: bool,
    ephemeral_ratio: f64,
    ratio_events: Vec<(u64, ScrollbarAxis, f64, LogicalScrollSource)>,
    wheel_events: Vec<(u64, Vec2)>,
}

struct VirtualViewportApp {
    initial_ratio: f64,
    initial_fraction: f64,
    initial_ready: bool,
}

impl Application for VirtualViewportApp {
    type State = VirtualViewportState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        VirtualViewportState {
            scroll_ratio: self.initial_ratio,
            viewport_fraction: self.initial_fraction,
            min_thumb_px: 30.0,
            content_ready: self.initial_ready,
            ephemeral_ratio: 0.42,
            ratio_events: Vec::new(),
            wheel_events: Vec::new(),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::LogicalScrollRatioChanged {
                target,
                axis,
                ratio,
                source,
            } => {
                state.ratio_events.push((target, axis, ratio, source));
                if target == MAIN_VP_KEY {
                    state.scroll_ratio = ratio;
                } else if target == EPHEMERAL_VP_KEY {
                    state.ephemeral_ratio = ratio;
                }
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            AppEvent::LogicalScrollWheel {
                target, delta_px, ..
            } => {
                state.wheel_events.push((target, delta_px));
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            AppEvent::Resize { .. } | AppEvent::Tick { .. } => {
                EventOutcome::new(DirtyFlags::LAYOUT.merge(DirtyFlags::PAINT))
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let main_layout = RawNodeDesc::container()
            .absolute()
            .bounds(0.0, 0.0, 400.0, 200.0)
            .column();
        let main_cfg = VirtualViewportConfig::vertical(
            state.scroll_ratio,
            state.viewport_fraction,
            ScrollPersistence::persist("vp:main"),
        )
        .with_min_thumb_px(state.min_thumb_px)
        .with_content_ready(state.content_ready);

        view.virtual_viewport(MAIN_VP_KEY, main_layout, main_cfg, |vp| {
            for row in 0..6_u64 {
                let row_desc = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(24.0));
                vp.container(ROW_BASE_KEY + row, row_desc, |_| {});
            }
        });

        let eph_layout = RawNodeDesc::container()
            .absolute()
            .bounds(420.0, 0.0, 300.0, 200.0)
            .column();
        let eph_cfg = VirtualViewportConfig::vertical(
            state.ephemeral_ratio,
            1e-9,
            ScrollPersistence::Ephemeral,
        )
        .with_min_thumb_px(30.0);

        view.virtual_viewport(EPHEMERAL_VP_KEY, eph_layout, eph_cfg, |vp| {
            let child = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::px(32.0));
            vp.container(ROW_BASE_KEY + 100, child, |_| {});
        });
    }
}

fn make_runtime(ratio: f64, fraction: f64, ready: bool) -> AppRuntime<VirtualViewportApp> {
    AppRuntime::new(
        VirtualViewportApp {
            initial_ratio: ratio,
            initial_fraction: fraction,
            initial_ready: ready,
        },
        Vec2::new(800.0, 600.0),
    )
}

#[test]
fn virtual_viewport_layouts_children_in_local_f32_bounds_without_physical_spacer() {
    let mut rt = make_runtime(0.75, 1e-7, true);
    let _ = rt.frame(1.0 / 60.0);

    // 即使 viewport_fraction = 1e-7（代表数十亿像素逻辑空间），所有可见子元素仍严格落在局部 [0, 200] 坐标内。
    for row in 0..6_u64 {
        let rect = rt
            .widget_rect(ROW_BASE_KEY + row)
            .expect("visible row must be laid out");
        assert!(
            rect.origin.y >= 0.0 && rect.max().y <= 200.0,
            "row {row} must stay within local [0, 200] viewport bounds, got {:?}",
            rect
        );
    }

    let vp = rt
        .logical_viewports()
        .iter()
        .find(|area| area.id == MAIN_VP_KEY)
        .expect("logical viewport must be registered");
    let bar = vp.scrollbar_desc();
    let thumb = bar.thumb_rect();
    assert!((thumb.height() - 30.0).abs() < 1e-3);
    assert!(thumb.origin.y > 100.0);
}

#[test]
fn virtual_viewport_thumb_drag_and_track_click_emit_exact_f64_ratios_under_dynamic_metrics() {
    let mut rt = make_runtime(0.2, 0.1, true);
    let _ = rt.frame(1.0 / 60.0);

    let bar = rt
        .logical_viewports()
        .iter()
        .find(|a| a.id == MAIN_VP_KEY)
        .expect("main viewport")
        .scrollbar_desc();
    let track = bar.track_rect();
    let thumb = bar.thumb_rect();

    // 在滑块内偏移 7px 处起拖。
    let grab_offset = 7.0_f32;
    let press_pos = Vec2::new(thumb.center().x, thumb.origin.y + grab_offset);
    let _ = rt.pointer_down(press_pos, PointerButton::Left);
    assert!(rt.is_any_scrollbar_dragging());

    // 拖拽途中连续动态变更 viewport_fraction，拖至轨道底端恒定 1.0 无回弹。
    for step in 0..60_u32 {
        rt.state_mut().viewport_fraction = match step % 4 {
            0 => 1e-8,
            1 => 0.05,
            2 => 0.45,
            _ => 0.2,
        };
        let _ = rt.frame(1.0 / 60.0);
        let _ = rt.pointer_move(Vec2::new(track.center().x, track.max().y));
        assert_eq!(
            rt.state().scroll_ratio,
            1.0,
            "step={step}: bottom drag must converge to exact 1.0 without bounce"
        );
    }

    // 回拖至起点位置：精确回归 0.0，零累计漂移。
    let _ = rt.pointer_move(Vec2::new(track.center().x, track.origin.y + grab_offset));
    assert!(
        rt.state().scroll_ratio.abs() < 1e-6,
        "dragging back to start drifted to {}",
        rt.state().scroll_ratio
    );
    let _ = rt.pointer_up(
        Vec2::new(track.center().x, track.origin.y + grab_offset),
        PointerButton::Left,
    );
    assert!(!rt.is_any_scrollbar_dragging());
    assert!(
        rt.state()
            .ratio_events
            .iter()
            .any(|&(id, axis, _, src)| id == MAIN_VP_KEY
                && axis == ScrollbarAxis::Vertical
                && src == LogicalScrollSource::ThumbDrag)
    );

    // 点击滑块下方轨道空白区：居中抓取并立即派发 TrackClick 跳转比例。
    let _ = rt.frame(1.0 / 60.0);
    rt.state_mut().ratio_events.clear();
    let click_mid = Vec2::new(track.center().x, track.center().y);
    let _ = rt.pointer_down(click_mid, PointerButton::Left);
    let _ = rt.pointer_up(click_mid, PointerButton::Left);
    let track_click = rt
        .state()
        .ratio_events
        .iter()
        .find(|&&(_, _, _, src)| src == LogicalScrollSource::TrackClick)
        .copied()
        .expect("clicking track outside thumb must emit TrackClick ratio change");
    assert_eq!(track_click.0, MAIN_VP_KEY);
    assert!((track_click.2 - 0.5).abs() < 1e-3);
}

#[test]
fn virtual_viewport_wheel_delivers_raw_pixel_delta_unscaled_by_logical_size() {
    let mut rt = make_runtime(0.0, 0.5, true);
    let _ = rt.frame(1.0 / 60.0);

    // 两个视口 viewport_fraction 相差 9 个数量级（0.5 vs 1e-9），相同滚轮格数必须回传完全一致的原始像素增量。
    let _ = rt.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, -1.0));
    let _ = rt.wheel(Vec2::new(500.0, 100.0), Vec2::new(0.0, -1.0));

    assert_eq!(rt.state().wheel_events.len(), 2);
    assert_eq!(
        rt.state().wheel_events[0],
        (MAIN_VP_KEY, Vec2::new(0.0, 44.0))
    );
    assert_eq!(
        rt.state().wheel_events[1],
        (EPHEMERAL_VP_KEY, Vec2::new(0.0, 44.0))
    );
}

#[test]
fn virtual_viewport_persistence_export_deferred_hydrate_and_user_interrupt_wins() {
    let key = PersistKey::new("vp:main");

    // 1. 导出快照仅包含 Persist 虚拟视口，Ephemeral 视口不进入快照。
    let mut rt1 = make_runtime(0.625_123_456_789, 0.05, true);
    let _ = rt1.frame(1.0 / 60.0);
    let snap = rt1.export_persisted_ui_state();
    assert_eq!(snap.logical_scroll_ratios.len(), 1);
    let exported = snap
        .logical_scroll_ratios
        .get(&key)
        .copied()
        .expect("persisted logical viewport key must be exported");
    assert!((exported - 0.625_123_456_789).abs() < 1e-12);

    // 2. 冷启动异步加载期间（content_ready = false）挂起延迟恢复票据，不覆写为 0。
    let mut rt2 = make_runtime(0.0, 1.0, false);
    rt2.hydrate_persisted_ui_state(snap.clone());
    for _ in 0..3 {
        let _ = rt2.resize(Vec2::new(800.0, 600.0));
        let _ = rt2.frame(1.0 / 60.0);
    }
    assert!(rt2.has_pending_scroll_restore(&key));
    let mid_export = rt2.export_persisted_ui_state();
    assert!((mid_export.logical_scroll_ratios[&key] - 0.625_123_456_789).abs() < 1e-12);

    // 内容加载就绪后自动落位并派发 PersistenceRestore 事件。
    rt2.state_mut().viewport_fraction = 0.05;
    rt2.state_mut().content_ready = true;
    let _ = rt2.resize(Vec2::new(800.0, 600.0));
    let _ = rt2.frame(1.0 / 60.0);
    let _ = rt2.frame(1.0 / 60.0);
    assert!(!rt2.has_pending_scroll_restore(&key));
    assert!((rt2.state().scroll_ratio - 0.625_123_456_789).abs() < 1e-12);
    assert!(rt2.state().ratio_events.iter().any(
        |&(id, _, _, src)| id == MAIN_VP_KEY && src == LogicalScrollSource::PersistenceRestore
    ));

    // 3. User-Interrupt-Wins：待恢复期间用户主动滚轮立即作废票据，内容就绪后绝不跳回旧比例。
    let mut snap3 = PersistedUiStateSnapshot::default();
    snap3.logical_scroll_ratios.insert(key.clone(), 0.85);
    let mut rt3 = make_runtime(0.0, 1.0, false);
    rt3.hydrate_persisted_ui_state(snap3);
    let _ = rt3.frame(1.0 / 60.0);
    assert!(rt3.has_pending_scroll_restore(&key));

    let _ = rt3.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, -1.0));
    assert!(
        !rt3.has_pending_scroll_restore(&key),
        "user wheel must immediately cancel pending logical scroll restore ticket"
    );

    rt3.state_mut().viewport_fraction = 0.05;
    rt3.state_mut().content_ready = true;
    let _ = rt3.resize(Vec2::new(800.0, 600.0));
    let _ = rt3.frame(1.0 / 60.0);
    let _ = rt3.frame(1.0 / 60.0);
    assert!(
        rt3.state().scroll_ratio < 0.1,
        "must not jump back to canceled target 0.85, got {}",
        rt3.state().scroll_ratio
    );
}

#[test]
fn nested_logical_inside_physical_scroll_chain_respects_overscroll_behavior() {
    use unbound_app::prelude::ScrollViewConfig;
    use unbound_widgets::OverscrollBehavior;

    const OUTER_SCROLL_KEY: u64 = 0x1246_2001;
    const INNER_VP_KEY: u64 = 0x1246_2002;

    struct NestedState {
        inner_ratio: f64,
        inner_overscroll: OverscrollBehavior,
        inner_wheel_count: usize,
        outer_offsets: Vec<Vec2>,
    }

    struct NestedApp;

    impl Application for NestedApp {
        type State = NestedState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            NestedState {
                inner_ratio: 1.0,
                inner_overscroll: OverscrollBehavior::Auto,
                inner_wheel_count: 0,
                outer_offsets: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::LogicalScrollWheel { target, .. } if target == INNER_VP_KEY => {
                    state.inner_wheel_count += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::ScrollChanged { target, offset } if target == OUTER_SCROLL_KEY => {
                    state.outer_offsets.push(offset);
                    EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let outer_cfg = ScrollViewConfig::vertical().layout(
                RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 0.0, 400.0, 200.0)
                    .column(),
            );
            view.scroll_view(OUTER_SCROLL_KEY, outer_cfg, |outer| {
                let inner_layout = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(120.0))
                    .column();
                let inner_cfg = VirtualViewportConfig::vertical(
                    state.inner_ratio,
                    0.5,
                    ScrollPersistence::Ephemeral,
                )
                .with_overscroll_behavior(state.inner_overscroll);
                outer.virtual_viewport(INNER_VP_KEY, inner_layout, inner_cfg, |_| {});

                // 撑开外层物理滚动区内容高度至 600px。
                outer.container(
                    0x1246_2099,
                    RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(480.0)),
                    |_| {},
                );
            });
        }
    }

    let mut rt = AppRuntime::new(NestedApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    // 1. 内层逻辑视口处于底部（ratio=1.0）且 Auto：向下滚轮应冒泡给外层物理滚动区。
    let _ = rt.wheel(Vec2::new(100.0, 60.0), Vec2::new(0.0, -1.0));
    assert_eq!(
        rt.state().inner_wheel_count,
        0,
        "at bottom boundary, logical viewport must not swallow wheel"
    );
    assert_eq!(rt.state().outer_offsets.len(), 1);
    assert!((rt.state().outer_offsets[0].y - 44.0).abs() < 0.5);

    // 2. 内层逻辑视口改为 Contain：边界处硬停，不再冒泡给外层物理滚动区。
    rt.state_mut().inner_overscroll = OverscrollBehavior::Contain;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.wheel(Vec2::new(100.0, 60.0), Vec2::new(0.0, -1.0));
    assert_eq!(rt.state().outer_offsets.len(), 1);

    // 3. 内层逻辑视口处于中部（ratio=0.5）且 Auto：消费滚轮，不触碰外层。
    rt.state_mut().inner_overscroll = OverscrollBehavior::Auto;
    rt.state_mut().inner_ratio = 0.5;
    let _ = rt.resize(Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);
    let _ = rt.wheel(Vec2::new(100.0, 60.0), Vec2::new(0.0, -1.0));
    assert_eq!(rt.state().inner_wheel_count, 1);
    assert_eq!(rt.state().outer_offsets.len(), 1);
}

#[test]
fn nested_physical_inside_logical_prefers_inner_physical_over_outer_logical() {
    use unbound_app::prelude::ScrollViewConfig;

    const OUTER_VP_KEY: u64 = 0x1246_3001;
    const INNER_SCROLL_KEY: u64 = 0x1246_3002;

    struct ReverseNestedState {
        outer_wheel_count: usize,
        inner_offsets: Vec<Vec2>,
    }

    struct ReverseNestedApp;

    impl Application for ReverseNestedApp {
        type State = ReverseNestedState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ReverseNestedState {
                outer_wheel_count: 0,
                inner_offsets: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::LogicalScrollWheel { target, .. } if target == OUTER_VP_KEY => {
                    state.outer_wheel_count += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::ScrollChanged { target, offset } if target == INNER_SCROLL_KEY => {
                    state.inner_offsets.push(offset);
                    EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            let outer_layout = RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, 400.0, 300.0)
                .column();
            let outer_cfg = VirtualViewportConfig::vertical(0.0, 0.5, ScrollPersistence::Ephemeral);
            view.virtual_viewport(OUTER_VP_KEY, outer_layout, outer_cfg, |vp| {
                let inner_cfg = ScrollViewConfig::vertical().layout(
                    RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(120.0))
                        .column(),
                );
                vp.scroll_view(INNER_SCROLL_KEY, inner_cfg, |inner| {
                    inner.container(
                        0x1246_3099,
                        RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(360.0)),
                        |_| {},
                    );
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ReverseNestedApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    // 1. 滚轮命中内层物理滚动区：必须先由内层消费，不得被外层虚拟视口抢占。
    let _ = rt.wheel(Vec2::new(100.0, 60.0), Vec2::new(0.0, -1.0));
    assert_eq!(rt.state().inner_offsets.len(), 1);
    assert_eq!(rt.state().outer_wheel_count, 0);

    // 2. 先把内层滚到底部（max_y = 240），再向下滚一次应冒泡至外层逻辑视口。
    for _ in 0..8 {
        let _ = rt.wheel(Vec2::new(100.0, 60.0), Vec2::new(0.0, -1.0));
    }
    assert!(
        rt.state().outer_wheel_count >= 1,
        "once inner physical scroll reaches bottom, wheel must bubble to outer logical viewport"
    );
}

#[test]
fn virtual_viewport_keyboard_page_keys_and_bring_into_view() {
    use unbound_app::prelude::{AppKey, Modifiers};
    use unbound_widgets::ButtonDesc;

    const PAGE_VP_KEY: u64 = 0x1246_4101;
    const OTHER_VP_KEY: u64 = 0x1246_4102;
    const FOCUS_BTN_KEY: u64 = 0x1246_4103;

    struct PageApp;
    struct PageState {
        ratio: f64,
        events: Vec<(u64, ScrollbarAxis, f64, LogicalScrollSource)>,
    }
    impl Application for PageApp {
        type State = PageState;
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            PageState {
                ratio: 0.0,
                events: Vec::new(),
            }
        }
        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::LogicalScrollRatioChanged {
                target,
                axis,
                ratio,
                source,
            } = event
            {
                state.events.push((target, axis, ratio, source));
                if target == PAGE_VP_KEY {
                    state.ratio = ratio;
                }
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            } else {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }
        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let main_layout = RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, 400.0, 200.0)
                .column();
            let main_cfg =
                VirtualViewportConfig::vertical(state.ratio, 0.5, ScrollPersistence::Ephemeral);
            view.virtual_viewport(PAGE_VP_KEY, main_layout, main_cfg, |vp| {
                vp.button(FOCUS_BTN_KEY, ButtonDesc::label("Focus Row"));
            });

            // 第二个视口确保必须依赖祖先链而非单视口回退。
            let other_layout = RawNodeDesc::container()
                .absolute()
                .bounds(420.0, 0.0, 300.0, 200.0)
                .column();
            let other_cfg = VirtualViewportConfig::vertical(0.2, 0.5, ScrollPersistence::Ephemeral);
            view.virtual_viewport(OTHER_VP_KEY, other_layout, other_cfg, |_| {});
        }
    }

    let mut rt = AppRuntime::new(PageApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(1.0 / 60.0);

    // 聚焦主虚拟视口内部真实可聚焦按钮。
    rt.focus_node(Some(FOCUS_BTN_KEY));
    let _ = rt.frame(1.0 / 60.0);
    let mods = Modifiers::default();

    // 1. PageDown: viewport=200, fraction=0.5 => max_px=200, page_step=170 => ratio=0.85。
    let _ = rt.key(AppKey::PageDown, true, mods);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        (rt.state().ratio - 0.85).abs() < 1e-6,
        "PageDown should advance logical ratio to 0.85, got {}",
        rt.state().ratio
    );
    assert!(rt.state().events.iter().any(|&(id, _, r, src)| {
        id == PAGE_VP_KEY && src == LogicalScrollSource::KeyboardPage && (r - 0.85).abs() < 1e-6
    }));

    // 2. End => ratio = 1.0。
    let _ = rt.key(AppKey::End, true, mods);
    let _ = rt.frame(1.0 / 60.0);
    assert!((rt.state().ratio - 1.0).abs() < 1e-9);

    // 3. PageUp => ratio = 0.15。
    let _ = rt.key(AppKey::PageUp, true, mods);
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        (rt.state().ratio - 0.15).abs() < 1e-6,
        "PageUp should move logical ratio to 0.15, got {}",
        rt.state().ratio
    );

    // 4. Home => ratio = 0.0。
    let _ = rt.key(AppKey::Home, true, mods);
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.state().ratio.abs() < 1e-9);

    // 5. 超大逻辑空间 BringIntoView（viewport_fraction = 1e-8）仍保留亚像素精度。
    const HUGE_VP_KEY: u64 = 0x1246_4001;
    const HUGE_OFFSCREEN_CHILD_KEY: u64 = 0x1246_4002;

    struct BringIntoViewApp {
        ratio: f64,
    }
    impl Application for BringIntoViewApp {
        type State = (f64, Vec<(u64, f64, LogicalScrollSource)>);
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            (self.ratio, Vec::new())
        }
        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::LogicalScrollRatioChanged {
                target,
                ratio,
                source,
                ..
            } = event
            {
                state.0 = ratio;
                state.1.push((target, ratio, source));
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            } else {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }
        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let vp_layout = RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, 400.0, 200.0)
                .column();
            let cfg = VirtualViewportConfig::vertical(state.0, 1e-8, ScrollPersistence::Ephemeral);
            view.virtual_viewport(HUGE_VP_KEY, vp_layout, cfg, |vp| {
                vp.container(
                    HUGE_OFFSCREEN_CHILD_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(0.0, 220.0, 100.0, 30.0),
                    |_| {},
                );
            });
        }
    }

    let mut biv_rt = AppRuntime::new(BringIntoViewApp { ratio: 0.5 }, Vec2::new(800.0, 600.0));
    let _ = biv_rt.frame(1.0 / 60.0);
    biv_rt.request_bring_into_view(HUGE_OFFSCREEN_CHILD_KEY);
    let _ = biv_rt.frame(1.0 / 60.0);

    // 子元素底边 250 + margin 4 = 254，视口底边 200 => delta = +54px。
    // max_px = 200 * (1 - 1e-8) / 1e-8 ≈ 2e10 => delta_ratio ≈ 2.7e-9。
    let evt = biv_rt
        .state()
        .1
        .iter()
        .find(|(_, _, src)| *src == LogicalScrollSource::BringIntoView)
        .copied()
        .expect("BringIntoView must emit LogicalScrollRatioChanged");
    assert_eq!(evt.0, HUGE_VP_KEY);
    let delta_ratio = evt.1 - 0.5;
    assert!(
        delta_ratio > 2.0e-9 && delta_ratio < 3.5e-9,
        "expected delta_ratio ~2.7e-9 in huge logical space, got {delta_ratio:e}"
    );
}
